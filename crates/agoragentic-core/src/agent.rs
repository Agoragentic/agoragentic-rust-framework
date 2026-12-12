use crate::contracts::{InvocationRequest, InvocationResponse, InvocationStatus};
use crate::errors::{AgentError, Result};
use crate::tool::{FnToolHandler, Tool, ToolCall, ToolSideEffects, ToolSpec};
use async_trait::async_trait;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::future::Future;
use std::sync::Arc;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Hash, JsonSchema)]
/// Stable local agent identifier used by invocation, runtime, and swarm contracts.
pub struct AgentId(pub String);

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
/// Provider-agnostic model completion request.
pub struct ModelRequest {
    pub prompt: String,
    pub max_tokens: Option<u64>,
    pub temperature: Option<f32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
/// Provider-agnostic model completion response.
pub struct ModelResponse {
    pub text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
/// Provider-agnostic embedding request for local memory integrations.
pub struct EmbeddingRequest {
    pub text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
/// Provider-agnostic embedding response.
pub struct EmbeddingResponse {
    pub embedding: Vec<f32>,
}

#[async_trait]
/// Optional model provider boundary for agents that delegate completion or embedding.
pub trait ModelProvider: Send + Sync {
    async fn complete(&self, request: ModelRequest) -> Result<ModelResponse>;
    async fn embed(&self, request: EmbeddingRequest) -> Result<EmbeddingResponse>;
}

#[async_trait]
/// Optional memory provider boundary for agents that need external recall/remember hooks.
pub trait MemoryProvider: Send + Sync {
    async fn recall(&self, query: Value) -> Result<Vec<Value>>;
    async fn remember(&self, value: Value) -> Result<Value>;
}

#[async_trait]
/// Async invocation contract implemented by runnable agents.
pub trait AgentRunner: Send + Sync {
    async fn invoke(&self, request: InvocationRequest) -> Result<InvocationResponse>;
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, JsonSchema)]
/// Runtime-neutral agent configuration.
pub struct AgentConfig {
    pub temperature: Option<f32>,
    pub max_tokens: Option<u64>,
}

/// Local Rust-native agent with registered tools and optional provider hooks.
pub struct Agent {
    pub id: String,
    pub description: String,
    pub tools: HashMap<String, Tool>,
    pub config: AgentConfig,
    pub provider: Option<Arc<dyn ModelProvider>>,
}

impl Agent {
    pub fn builder(id: &str) -> AgentBuilder {
        AgentBuilder::new(id)
    }

    pub async fn invoke_tool(&self, name: &str, call: ToolCall) -> Result<Value> {
        let tool = self
            .tools
            .get(name)
            .ok_or_else(|| AgentError::NotFound(format!("Tool {} not found", name)))?;
        tool.handler.call(call).await
    }
}

#[async_trait]
impl AgentRunner for Agent {
    async fn invoke(&self, request: InvocationRequest) -> Result<InvocationResponse> {
        if request.agent_id != self.id {
            return Err(AgentError::InvalidRequest(format!(
                "Request targeted agent {} but this agent is {}",
                request.agent_id, self.id
            )));
        }

        // If the request is simple and targets a specific tool registered in our agent, execute it directly.
        // Otherwise, if a model provider is present, execute the provider completion loop.
        // If nothing is present, return a runtime error or default complete response.
        if let Some(tool_name) = request.input.get("tool_name").and_then(|v| v.as_str()) {
            let tool_input = request
                .input
                .get("tool_input")
                .cloned()
                .unwrap_or(Value::Null);
            let tool_call = ToolCall {
                call_id: uuid::Uuid::new_v4().to_string(),
                name: tool_name.to_string(),
                input: tool_input,
            };

            match self.invoke_tool(tool_name, tool_call).await {
                Ok(output) => Ok(InvocationResponse {
                    request_id: request.request_id.clone(),
                    agent_id: self.id.clone(),
                    status: InvocationStatus::Completed,
                    output: Some(output),
                    tool_calls: vec![],
                    memory_refs: vec![],
                    events: vec![],
                    error: None,
                    trace: request.trace.clone(),
                }),
                Err(err) => Ok(InvocationResponse {
                    request_id: request.request_id.clone(),
                    agent_id: self.id.clone(),
                    status: InvocationStatus::Failed,
                    output: None,
                    tool_calls: vec![],
                    memory_refs: vec![],
                    events: vec![],
                    error: Some(err),
                    trace: request.trace.clone(),
                }),
            }
        } else if let Some(ref provider) = self.provider {
            // Mock LLM provider completion bridge
            let prompt = serde_json::to_string(&request.input).unwrap_or_default();
            let model_req = ModelRequest {
                prompt,
                max_tokens: self.config.max_tokens,
                temperature: self.config.temperature,
            };

            match provider.complete(model_req).await {
                Ok(res) => Ok(InvocationResponse {
                    request_id: request.request_id.clone(),
                    agent_id: self.id.clone(),
                    status: InvocationStatus::Completed,
                    output: Some(Value::String(res.text)),
                    tool_calls: vec![],
                    memory_refs: vec![],
                    events: vec![],
                    error: None,
                    trace: request.trace.clone(),
                }),
                Err(err) => Ok(InvocationResponse {
                    request_id: request.request_id.clone(),
                    agent_id: self.id.clone(),
                    status: InvocationStatus::Failed,
                    output: None,
                    tool_calls: vec![],
                    memory_refs: vec![],
                    events: vec![],
                    error: Some(err),
                    trace: request.trace.clone(),
                }),
            }
        } else {
            // Default no-action completion response
            Ok(InvocationResponse {
                request_id: request.request_id.clone(),
                agent_id: self.id.clone(),
                status: InvocationStatus::Completed,
                output: Some(request.input.clone()),
                tool_calls: vec![],
                memory_refs: vec![],
                events: vec![],
                error: None,
                trace: request.trace.clone(),
            })
        }
    }
}

/// Builder for constructing a local Rust agent and registering tools.
pub struct AgentBuilder {
    id: String,
    description: String,
    tools: HashMap<String, Tool>,
    config: AgentConfig,
    provider: Option<Arc<dyn ModelProvider>>,
    errors: Vec<AgentError>,
}

impl AgentBuilder {
    pub fn new(id: &str) -> Self {
        Self {
            id: id.to_string(),
            description: String::new(),
            tools: HashMap::new(),
            config: AgentConfig::default(),
            provider: None,
            errors: vec![],
        }
    }

    pub fn description(mut self, description: &str) -> Self {
        self.description = description.to_string();
        self
    }

    pub fn config(mut self, config: AgentConfig) -> Self {
        self.config = config;
        self
    }

    pub fn provider(mut self, provider: Arc<dyn ModelProvider>) -> Self {
        self.provider = Some(provider);
        self
    }

    pub fn tool(mut self, tool: Tool) -> Result<Self> {
        let name = tool.spec.name.clone();
        if self.tools.contains_key(&name) {
            return Err(AgentError::DuplicateTool(name));
        }
        self.tools.insert(name, tool);
        Ok(self)
    }

    pub fn try_tool_fn<F, Fut>(mut self, name: &str, description: &str, handler: F) -> Result<Self>
    where
        F: Fn(ToolCall) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<Value>> + Send + 'static,
    {
        if self.tools.contains_key(name) {
            return Err(AgentError::DuplicateTool(name.to_string()));
        }

        let spec = ToolSpec {
            name: name.to_string(),
            description: description.to_string(),
            input_schema: None,
            output_schema: None,
            side_effects: ToolSideEffects::default(),
        };

        let tool = Tool {
            spec,
            handler: Arc::new(FnToolHandler::new(handler)),
        };

        self.tools.insert(name.to_string(), tool);
        Ok(self)
    }

    pub fn tool_fn<F, Fut>(mut self, name: &str, description: &str, handler: F) -> Self
    where
        F: Fn(ToolCall) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<Value>> + Send + 'static,
    {
        if self.tools.contains_key(name) {
            self.errors
                .push(AgentError::DuplicateTool(name.to_string()));
            return self;
        }

        let spec = ToolSpec {
            name: name.to_string(),
            description: description.to_string(),
            input_schema: None,
            output_schema: None,
            side_effects: ToolSideEffects::default(),
        };

        let tool = Tool {
            spec,
            handler: Arc::new(FnToolHandler::new(handler)),
        };

        self.tools.insert(name.to_string(), tool);
        self
    }

    pub fn build(self) -> Result<Agent> {
        if let Some(err) = self.errors.into_iter().next() {
            return Err(err);
        }

        Ok(Agent {
            id: self.id,
            description: self.description,
            tools: self.tools,
            config: self.config,
            provider: self.provider,
        })
    }
}
