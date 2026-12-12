use crate::directory::{AgentDirectory, AgentDiscoveryQuery, AgentEndpoint};
use crate::errors::A2AResult;
use crate::http::resolve_a2a_invoke_url;
use crate::message::{A2AEnvelope, A2AError, A2AResponse, A2AResponseStatus};
use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::RwLock;
use tokio::time::timeout;

pub type A2AHandlerFuture = Pin<Box<dyn Future<Output = A2AResult<A2AResponse>> + Send>>;
pub type A2AHandler = Arc<dyn Fn(A2AEnvelope) -> A2AHandlerFuture + Send + Sync>;

pub fn handler_fn<F, Fut>(handler: F) -> A2AHandler
where
    F: Fn(A2AEnvelope) -> Fut + Send + Sync + 'static,
    Fut: Future<Output = A2AResult<A2AResponse>> + Send + 'static,
{
    Arc::new(move |envelope| Box::pin(handler(envelope)))
}

#[async_trait]
pub trait A2ABus: Send + Sync {
    async fn register(&self, endpoint: AgentEndpoint) -> A2AResult<AgentEndpoint>;
    async fn unregister(&self, agent_id: &str) -> A2AResult<Option<AgentEndpoint>>;
    async fn get(&self, agent_id: &str) -> A2AResult<Option<AgentEndpoint>>;
    async fn discover(&self, query: AgentDiscoveryQuery) -> A2AResult<Vec<AgentEndpoint>>;
    async fn invoke(&self, envelope: A2AEnvelope, timeout: Duration) -> A2AResult<A2AResponse>;
}

#[derive(Clone, Default)]
pub struct InMemoryA2ABus {
    directory: Arc<RwLock<AgentDirectory>>,
    handlers: Arc<RwLock<HashMap<String, A2AHandler>>>,
}

impl InMemoryA2ABus {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_directory(directory: AgentDirectory) -> Self {
        Self {
            directory: Arc::new(RwLock::new(directory)),
            handlers: Arc::new(RwLock::new(HashMap::new())),
        }
    }

    pub async fn directory_snapshot(&self) -> AgentDirectory {
        self.directory.read().await.clone()
    }

    pub async fn register_handler<F, Fut>(
        &self,
        endpoint: AgentEndpoint,
        handler: F,
    ) -> A2AResult<AgentEndpoint>
    where
        F: Fn(A2AEnvelope) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = A2AResult<A2AResponse>> + Send + 'static,
    {
        let registered = self.register(endpoint).await?;
        self.handlers
            .write()
            .await
            .insert(registered.agent_id.clone(), handler_fn(handler));
        Ok(registered)
    }
}

#[async_trait]
impl A2ABus for InMemoryA2ABus {
    async fn register(&self, endpoint: AgentEndpoint) -> A2AResult<AgentEndpoint> {
        self.directory.write().await.register(endpoint)
    }

    async fn unregister(&self, agent_id: &str) -> A2AResult<Option<AgentEndpoint>> {
        self.handlers.write().await.remove(agent_id);
        Ok(self.directory.write().await.remove(agent_id))
    }

    async fn get(&self, agent_id: &str) -> A2AResult<Option<AgentEndpoint>> {
        Ok(self.directory.read().await.get(agent_id).cloned())
    }

    async fn discover(&self, query: AgentDiscoveryQuery) -> A2AResult<Vec<AgentEndpoint>> {
        Ok(self.directory.read().await.discover(&query))
    }

    async fn invoke(
        &self,
        envelope: A2AEnvelope,
        invoke_timeout: Duration,
    ) -> A2AResult<A2AResponse> {
        if self
            .directory
            .read()
            .await
            .get(&envelope.to_agent_id)
            .is_none()
        {
            return Ok(A2AResponse::failed(
                &envelope,
                envelope.to_agent_id.clone(),
                A2AError::agent_unavailable(&envelope.to_agent_id),
            ));
        }

        let handler = self
            .handlers
            .read()
            .await
            .get(&envelope.to_agent_id)
            .cloned();
        let Some(handler) = handler else {
            return Ok(A2AResponse::failed(
                &envelope,
                envelope.to_agent_id.clone(),
                A2AError::agent_unavailable(&envelope.to_agent_id),
            ));
        };

        let started = Instant::now();
        let envelope_for_timeout = envelope.clone();
        match timeout(invoke_timeout, handler(envelope)).await {
            Ok(Ok(response)) => Ok(response.with_duration(started.elapsed())),
            Ok(Err(err)) => Ok(A2AResponse::failed(
                &envelope_for_timeout,
                envelope_for_timeout.to_agent_id.clone(),
                A2AError::new(err.code(), err.to_string()),
            )
            .with_duration(started.elapsed())),
            Err(_) => Ok(A2AResponse::timed_out(
                &envelope_for_timeout,
                envelope_for_timeout.to_agent_id.clone(),
                invoke_timeout,
            )),
        }
    }
}

#[derive(Clone)]
pub struct LocalA2ABus {
    directory: Arc<RwLock<AgentDirectory>>,
    client: reqwest::Client,
}

impl LocalA2ABus {
    pub fn new(directory: AgentDirectory) -> Self {
        Self {
            directory: Arc::new(RwLock::new(directory)),
            client: reqwest::Client::new(),
        }
    }

    pub fn with_client(directory: AgentDirectory, client: reqwest::Client) -> Self {
        Self {
            directory: Arc::new(RwLock::new(directory)),
            client,
        }
    }

    pub async fn directory_snapshot(&self) -> AgentDirectory {
        self.directory.read().await.clone()
    }
}

#[async_trait]
impl A2ABus for LocalA2ABus {
    async fn register(&self, endpoint: AgentEndpoint) -> A2AResult<AgentEndpoint> {
        self.directory.write().await.register(endpoint)
    }

    async fn unregister(&self, agent_id: &str) -> A2AResult<Option<AgentEndpoint>> {
        Ok(self.directory.write().await.remove(agent_id))
    }

    async fn get(&self, agent_id: &str) -> A2AResult<Option<AgentEndpoint>> {
        Ok(self.directory.read().await.get(agent_id).cloned())
    }

    async fn discover(&self, query: AgentDiscoveryQuery) -> A2AResult<Vec<AgentEndpoint>> {
        Ok(self.directory.read().await.discover(&query))
    }

    async fn invoke(
        &self,
        envelope: A2AEnvelope,
        invoke_timeout: Duration,
    ) -> A2AResult<A2AResponse> {
        let endpoint = self
            .directory
            .read()
            .await
            .get(&envelope.to_agent_id)
            .cloned();
        let Some(endpoint) = endpoint else {
            return Ok(A2AResponse::failed(
                &envelope,
                envelope.to_agent_id.clone(),
                A2AError::agent_unavailable(&envelope.to_agent_id),
            ));
        };
        let a2a_url = match resolve_a2a_invoke_url(&endpoint) {
            Ok(a2a_url) => a2a_url,
            Err(err) => {
                let error_code = if endpoint.a2a_url.is_some() {
                    "invalid_a2a_url"
                } else {
                    "missing_a2a_url"
                };
                return Ok(A2AResponse::failed(
                    &envelope,
                    endpoint.agent_id,
                    A2AError::new(error_code, err.to_string()),
                ));
            }
        };

        let request = JsonRpcRequest::from_envelope(&envelope);
        let started = Instant::now();
        let send = self.client.post(a2a_url).json(&request).send();
        let response = match timeout(invoke_timeout, send).await {
            Ok(Ok(response)) => response,
            Ok(Err(err)) => {
                return Ok(A2AResponse::failed(
                    &envelope,
                    endpoint.agent_id,
                    A2AError::new("http_error", err.to_string()).retryable(true),
                )
                .with_duration(started.elapsed()))
            }
            Err(_) => {
                return Ok(A2AResponse::timed_out(
                    &envelope,
                    endpoint.agent_id,
                    invoke_timeout,
                ))
            }
        };

        if !response.status().is_success() {
            return Ok(A2AResponse::failed(
                &envelope,
                endpoint.agent_id,
                A2AError::new(
                    "http_status_error",
                    format!("A2A HTTP endpoint returned {}", response.status()),
                )
                .retryable(response.status().is_server_error()),
            )
            .with_duration(started.elapsed()));
        }

        let rpc_response = match response.json::<JsonRpcResponse>().await {
            Ok(body) => body,
            Err(err) => {
                return Ok(A2AResponse::failed(
                    &envelope,
                    endpoint.agent_id,
                    A2AError::invalid_response(err.to_string()),
                )
                .with_duration(started.elapsed()))
            }
        };

        Ok(
            parse_json_rpc_response(&envelope, &endpoint.agent_id, rpc_response)
                .with_duration(started.elapsed()),
        )
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct JsonRpcRequest {
    jsonrpc: String,
    method: String,
    params: Value,
    id: Value,
}

impl JsonRpcRequest {
    fn from_envelope(envelope: &A2AEnvelope) -> Self {
        Self {
            jsonrpc: "2.0".to_string(),
            method: "message/send".to_string(),
            id: Value::String(envelope.task_id.clone()),
            params: json!({
                "message": {
                    "role": envelope.message.role,
                    "metadata": {
                        "listingId": envelope.to_agent_id,
                        "traceId": envelope.trace.trace_id,
                        "taskId": envelope.task_id,
                        "fromAgentId": envelope.from_agent_id
                    },
                    "parts": [
                        {
                            "type": "data",
                            "mimeType": "application/json",
                            "data": envelope.message.input
                        }
                    ]
                }
            }),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct JsonRpcResponse {
    jsonrpc: String,
    id: Option<Value>,
    result: Option<Value>,
    error: Option<JsonRpcError>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct JsonRpcError {
    code: i32,
    message: String,
    data: Option<Value>,
}

fn parse_json_rpc_response(
    envelope: &A2AEnvelope,
    agent_id: &str,
    rpc_response: JsonRpcResponse,
) -> A2AResponse {
    if rpc_response.jsonrpc != "2.0" {
        return A2AResponse::failed(
            envelope,
            agent_id.to_string(),
            A2AError::invalid_response("JSON-RPC response did not declare jsonrpc=2.0"),
        );
    }

    if let Some(error) = rpc_response.error {
        return A2AResponse::failed(
            envelope,
            agent_id.to_string(),
            A2AError::new("json_rpc_error", error.message)
                .with_details(json!({ "code": error.code, "data": error.data })),
        );
    }

    let Some(result) = rpc_response.result else {
        return A2AResponse::failed(
            envelope,
            agent_id.to_string(),
            A2AError::invalid_response("JSON-RPC response omitted both result and error"),
        );
    };

    let state = result
        .pointer("/status/state")
        .and_then(Value::as_str)
        .unwrap_or("failed");
    let output = extract_a2a_artifact_output(&result);

    if state == "completed" {
        A2AResponse::completed(envelope, agent_id.to_string(), output)
    } else {
        A2AResponse {
            task_id: envelope.task_id.clone(),
            agent_id: agent_id.to_string(),
            status: if state == "timed_out" || state == "timeout" {
                A2AResponseStatus::TimedOut
            } else {
                A2AResponseStatus::Failed
            },
            output: None,
            error: Some(
                A2AError::new(
                    "remote_invocation_failed",
                    format!("Remote state: {}", state),
                )
                .retryable(state == "working" || state == "submitted"),
            ),
            trace: envelope.trace.clone(),
            duration_ms: None,
            metadata: json!({ "remote_result": result }),
        }
    }
}

fn extract_a2a_artifact_output(result: &Value) -> Value {
    result
        .get("artifacts")
        .and_then(Value::as_array)
        .and_then(|artifacts| artifacts.first())
        .and_then(|artifact| artifact.get("parts"))
        .and_then(Value::as_array)
        .and_then(|parts| parts.first())
        .and_then(|part| part.get("data"))
        .cloned()
        .unwrap_or(Value::Null)
}
