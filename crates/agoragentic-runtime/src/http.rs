use agoragentic_core::{
    Agent, AgentRunner, InvocationContext, InvocationLimits, InvocationRequest, InvocationResponse,
    InvocationStatus, ToolCall, ToolResult, ToolSpec, TraceContext,
};
use axum::{
    extract::{Request, State},
    http::{HeaderMap, StatusCode},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::future::Future;
use std::net::SocketAddr;
use std::sync::Arc;

#[derive(Clone)]
pub struct AppState {
    pub agent: Arc<Agent>,
    pub auth_token: Option<Arc<String>>,
}

#[derive(Serialize, schemars::JsonSchema)]
pub struct HealthResponse {
    pub status: &'static str,
    pub framework: &'static str,
    pub framework_version: &'static str,
    pub agent_id: String,
    pub runtime: RuntimeInfo,
}

#[derive(Serialize, schemars::JsonSchema)]
pub struct RuntimeInfo {
    pub language: &'static str,
    pub transport: &'static str,
    pub harness_compatible: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct AgentCardResponse {
    pub name: String,
    pub description: String,
    #[serde(rename = "supportedInterfaces")]
    pub supported_interfaces: Vec<AgentCardInterface>,
    pub provider: AgentCardProvider,
    pub version: String,
    #[serde(rename = "documentationUrl")]
    pub documentation_url: String,
    pub capabilities: AgentCardCapabilities,
    #[serde(rename = "defaultInputModes")]
    pub default_input_modes: Vec<String>,
    #[serde(rename = "defaultOutputModes")]
    pub default_output_modes: Vec<String>,
    pub skills: Vec<AgentCardSkill>,
    pub extensions: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct AgentCardInterface {
    pub url: String,
    #[serde(rename = "protocolBinding")]
    pub protocol_binding: String,
    #[serde(rename = "protocolVersion")]
    pub protocol_version: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct AgentCardProvider {
    pub organization: String,
    pub url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct AgentCardCapabilities {
    pub streaming: bool,
    #[serde(rename = "pushNotifications")]
    pub push_notifications: bool,
    #[serde(rename = "stateTransitionHistory")]
    pub state_transition_history: bool,
    #[serde(rename = "extendedAgentCard")]
    pub extended_agent_card: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct AgentCardSkill {
    pub id: String,
    pub name: String,
    pub description: String,
    pub tags: Vec<String>,
    #[serde(rename = "inputModes")]
    pub input_modes: Vec<String>,
    #[serde(rename = "outputModes")]
    pub output_modes: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct A2aJsonRpcRequest {
    pub jsonrpc: String,
    pub method: String,
    pub params: Option<Value>,
    pub id: Option<Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct A2aJsonRpcResponse {
    pub jsonrpc: String,
    pub id: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<A2aJsonRpcError>,
}

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct A2aJsonRpcError {
    pub code: i32,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data: Option<Value>,
}

#[derive(serde::Serialize, schemars::JsonSchema)]
pub struct FrameworkSchema {
    pub health_response: HealthResponse,
    pub runtime_info: RuntimeInfo,
    pub agent_card_response: AgentCardResponse,
    pub agent_card_interface: AgentCardInterface,
    pub agent_card_provider: AgentCardProvider,
    pub agent_card_capabilities: AgentCardCapabilities,
    pub agent_card_skill: AgentCardSkill,
    pub tool_spec: ToolSpec,
    pub tool_call: ToolCall,
    pub tool_result: ToolResult,
    pub invocation_request: InvocationRequest,
    pub invocation_response: InvocationResponse,
    pub a2a_json_rpc_request: A2aJsonRpcRequest,
    pub a2a_json_rpc_response: A2aJsonRpcResponse,
}

pub const FRAMEWORK_SCHEMA_ID: &str =
    "https://agoragentic.com/schema/agoragentic-rust-framework.v1.json";

pub fn framework_schema_json() -> Value {
    let schema = schemars::schema_for!(FrameworkSchema);
    let mut val = serde_json::to_value(schema).unwrap_or(Value::Null);
    remove_dynamic_schema_defaults(&mut val);
    if let Value::Object(schema_obj) = &mut val {
        schema_obj.insert(
            "$id".to_string(),
            Value::String(FRAMEWORK_SCHEMA_ID.to_string()),
        );
        schema_obj.insert(
            "description".to_string(),
            Value::String(
                "Stable HTTP/JSON compatibility schema for Agoragentic Rust framework runtimes."
                    .to_string(),
            ),
        );
        schema_obj.insert(
            "x-agoragentic-framework".to_string(),
            serde_json::json!({
                "framework": "agoragentic-rust",
                "version": "0.1.0",
                "transport": "http-json",
                "generated_from": "cargo run -p agoragentic-runtime --example export_schema",
                "public_safe_boundary": "Schema covers local/self-hosted health, tool discovery, invocation, trace, Agent Card discovery, and A2A JSON-RPC envelopes only. It excludes secrets, private ECF internals, raw receipts, payment payloads, raw invocation logs, prompts, tool outputs, wallet authority, x402 settlement, marketplace publication, hosted provisioning, and trust/ranking mutation."
            }),
        );
    }
    val
}

pub fn framework_openapi_json() -> Value {
    let mut schemas = framework_schema_json()
        .get("definitions")
        .cloned()
        .unwrap_or_else(|| serde_json::json!({}));
    rewrite_openapi_schema_refs(&mut schemas);
    if let Value::Object(schema_obj) = &mut schemas {
        schema_obj.insert(
            "JsonValue".to_string(),
            serde_json::json!({
                "description": "Any JSON value accepted at the HTTP/JSON boundary."
            }),
        );
    }

    serde_json::json!({
        "openapi": "3.1.0",
        "info": {
            "title": "Agoragentic Rust Framework Runtime",
            "version": "0.1.0",
            "description": "Focused OpenAPI profile for local or self-hosted Agoragentic Rust framework runtimes. This is not the hosted Agoragentic Router / Marketplace contract.",
            "x-agoragentic-framework": {
                "framework": "agoragentic-rust",
                "version": "0.1.0",
                "transport": "http-json",
                "harness_compatible": true,
                "schema_id": FRAMEWORK_SCHEMA_ID,
                "hosted_provisioning_enabled": false,
                "wallet_spend_enabled": false,
                "x402_settlement_enabled": false,
                "marketplace_publication_enabled": false,
                "trust_state_mutation_enabled": false,
                "global_execute_mutation_enabled": false,
                "global_invoke_mutation_enabled": false,
                "provider_calls_required": false,
                "native_bindings_required": false
            }
        },
        "servers": [{
            "url": "http://127.0.0.1:8080",
            "description": "Local Rust framework runtime"
        }],
        "tags": [
            { "name": "runtime", "description": "Local Rust runtime health and discovery" },
            { "name": "invoke", "description": "Local HTTP/JSON invocation boundary" },
            { "name": "a2a", "description": "Local A2A JSON-RPC bridge" },
            { "name": "schema", "description": "Static compatibility artifacts" }
        ],
        "paths": {
            "/health": local_get_path(
                "runtime",
                "getRustFrameworkHealth",
                "Get local Rust framework runtime health",
                "HealthResponse",
                "Runtime health and compatibility metadata"
            ),
            "/.well-known/agent-card.json": local_get_path(
                "runtime",
                "getRustFrameworkAgentCard",
                "Get local Rust framework Agent Card",
                "AgentCardResponse",
                "Local Rust framework Agent Card"
            ),
            "/tools": {
                "get": {
                    "tags": ["runtime"],
                    "operationId": "listRustFrameworkTools",
                    "summary": "List registered local Rust framework tools",
                    "responses": {
                        "200": {
                            "description": "Registered tool specifications",
                            "content": {
                                "application/json": {
                                    "schema": {
                                        "type": "array",
                                        "items": { "$ref": "#/components/schemas/ToolSpec" }
                                    }
                                }
                            }
                        }
                    }
                }
            },
            "/invoke": {
                "post": {
                    "tags": ["invoke"],
                    "operationId": "invokeRustFrameworkAgent",
                    "summary": "Invoke a local Rust framework agent",
                    "description": "Accepts the stable invocation request envelope used by local Harness-compatible Rust agents. The request is local/self-hosted and does not imply hosted Router execution, wallet spend, x402 settlement, marketplace publication, trust mutation, or provider dispatch.",
                    "requestBody": {
                        "required": true,
                        "content": {
                            "application/json": {
                                "schema": { "$ref": "#/components/schemas/InvocationRequest" }
                            }
                        }
                    },
                    "responses": {
                        "200": {
                            "description": "Invocation completed, failed, or was blocked by local policy",
                            "content": {
                                "application/json": {
                                    "schema": { "$ref": "#/components/schemas/InvocationResponse" }
                                }
                            }
                        },
                        "400": {
                            "description": "Invalid invocation request represented as a failed invocation response",
                            "content": {
                                "application/json": {
                                    "schema": { "$ref": "#/components/schemas/InvocationResponse" }
                                }
                            }
                        }
                    }
                }
            },
            "/a2a/invoke": {
                "post": {
                    "tags": ["a2a"],
                    "operationId": "invokeRustFrameworkA2a",
                    "summary": "Send a local A2A JSON-RPC message",
                    "description": "Local JSON-RPC bridge for Rust framework agent-to-agent calls. This is separate from the hosted Agent OS gateway and does not publish agents into the marketplace or mutate trust state.",
                    "requestBody": {
                        "required": true,
                        "content": {
                            "application/json": {
                                "schema": { "$ref": "#/components/schemas/A2aJsonRpcRequest" }
                            }
                        }
                    },
                    "responses": {
                        "200": {
                            "description": "JSON-RPC response from the local A2A bridge",
                            "content": {
                                "application/json": {
                                    "schema": { "$ref": "#/components/schemas/A2aJsonRpcResponse" }
                                }
                            }
                        },
                        "400": {
                            "description": "Invalid JSON-RPC request",
                            "content": {
                                "application/json": {
                                    "schema": { "$ref": "#/components/schemas/A2aJsonRpcResponse" }
                                }
                            }
                        }
                    }
                }
            },
            "/schema/agoragentic-rust-framework.json": local_get_object_path(
                "schema",
                "getRustFrameworkSchema",
                "Get the Rust framework JSON Schema artifact",
                "Rust framework JSON Schema"
            ),
            "/openapi.json": local_get_object_path(
                "schema",
                "getRustFrameworkOpenApiJson",
                "Get the local Rust framework OpenAPI profile",
                "Rust framework OpenAPI 3.1 profile"
            )
        },
        "components": { "schemas": schemas }
    })
}

fn local_get_path(
    tag: &str,
    operation_id: &str,
    summary: &str,
    schema_name: &str,
    description: &str,
) -> Value {
    serde_json::json!({
        "get": {
            "tags": [tag],
            "operationId": operation_id,
            "summary": summary,
            "responses": {
                "200": {
                    "description": description,
                    "content": {
                        "application/json": {
                            "schema": { "$ref": format!("#/components/schemas/{schema_name}") }
                        }
                    }
                }
            }
        }
    })
}

fn local_get_object_path(tag: &str, operation_id: &str, summary: &str, description: &str) -> Value {
    serde_json::json!({
        "get": {
            "tags": [tag],
            "operationId": operation_id,
            "summary": summary,
            "responses": {
                "200": {
                    "description": description,
                    "content": {
                        "application/json": {
                            "schema": {
                                "type": "object",
                                "additionalProperties": true
                            }
                        }
                    }
                }
            }
        }
    })
}

fn remove_dynamic_schema_defaults(schema: &mut Value) {
    if let Some(Value::Object(trace_schema)) =
        schema.pointer_mut("/definitions/InvocationRequest/properties/trace")
    {
        trace_schema.remove("default");
    }
}

fn rewrite_openapi_schema_refs(value: &mut Value) {
    match value {
        Value::Object(map) => {
            for child in map.values_mut() {
                rewrite_openapi_schema_refs(child);
            }
        }
        Value::Array(items) => {
            for child in items {
                rewrite_openapi_schema_refs(child);
            }
        }
        Value::String(s) if s.starts_with("#/definitions/") => {
            *s = s.replacen("#/definitions/", "#/components/schemas/", 1);
        }
        _ => {}
    }
}

async fn health_handler(State(state): State<AppState>) -> Json<HealthResponse> {
    Json(HealthResponse {
        status: "ok",
        framework: "agoragentic-rust",
        framework_version: "0.1.0",
        agent_id: state.agent.id.clone(),
        runtime: RuntimeInfo {
            language: "rust",
            transport: "http-json",
            harness_compatible: true,
        },
    })
}

async fn agent_card_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Json<AgentCardResponse> {
    Json(build_agent_card(&state.agent, &request_base_url(&headers)))
}

async fn tools_handler(State(state): State<AppState>) -> Json<Vec<ToolSpec>> {
    let specs: Vec<ToolSpec> = state.agent.tools.values().map(|t| t.spec.clone()).collect();
    Json(specs)
}

async fn invoke_handler(
    State(state): State<AppState>,
    Json(body): Json<Value>,
) -> impl IntoResponse {
    let request = normalize_request(body, &state.agent.id);
    match state.agent.invoke(request).await {
        Ok(response) => (StatusCode::OK, Json(response)).into_response(),
        Err(err) => {
            let response = InvocationResponse {
                request_id: uuid::Uuid::new_v4().to_string(),
                agent_id: state.agent.id.clone(),
                status: InvocationStatus::Failed,
                output: None,
                tool_calls: vec![],
                memory_refs: vec![],
                events: vec![],
                error: Some(err),
                trace: TraceContext {
                    trace_id: uuid::Uuid::new_v4().to_string(),
                    parent_span_id: None,
                    marketplace_invocation_id: None,
                },
            };
            (StatusCode::BAD_REQUEST, Json(response)).into_response()
        }
    }
}

async fn a2a_invoke_handler(
    State(state): State<AppState>,
    Json(req_body): Json<A2aJsonRpcRequest>,
) -> Json<A2aJsonRpcResponse> {
    if req_body.jsonrpc != "2.0" {
        return Json(A2aJsonRpcResponse {
            jsonrpc: "2.0".to_string(),
            id: req_body.id,
            result: None,
            error: Some(A2aJsonRpcError {
                code: -32600,
                message: "Invalid JSON-RPC 2.0 request.".to_string(),
                data: None,
            }),
        });
    }

    if req_body.method != "message/send" {
        return Json(A2aJsonRpcResponse {
            jsonrpc: "2.0".to_string(),
            id: req_body.id,
            result: None,
            error: Some(A2aJsonRpcError {
                code: -32601,
                message: format!("Method '{}' not supported", req_body.method),
                data: None,
            }),
        });
    }

    let params = req_body.params.unwrap_or(Value::Null);
    let message = params.get("message").unwrap_or(&Value::Null);
    if message.is_null() {
        return Json(A2aJsonRpcResponse {
            jsonrpc: "2.0".to_string(),
            id: req_body.id,
            result: None,
            error: Some(A2aJsonRpcError {
                code: -32602,
                message: "params.message is required".to_string(),
                data: None,
            }),
        });
    }

    let (listing_id, mut input, text) = extract_a2a_payload(message);
    if input.is_null() {
        if let Some(t) = text {
            input = serde_json::json!({ "query": t });
        }
    }

    let trace_id = uuid::Uuid::new_v4().to_string();
    let task_id = uuid::Uuid::new_v4().to_string();

    let request = InvocationRequest {
        request_id: task_id.clone(),
        agent_id: state.agent.id.clone(),
        task: "a2a_message".to_string(),
        input,
        context: InvocationContext {
            messages: vec![],
            memory_refs: vec![],
            receipt_refs: vec![],
        },
        trace: TraceContext {
            trace_id,
            parent_span_id: None,
            marketplace_invocation_id: Some(task_id.clone()),
        },
        limits: InvocationLimits::default(),
    };

    match state.agent.invoke(request).await {
        Ok(res) => {
            let state_str = match res.status {
                InvocationStatus::Completed => "completed",
                _ => "failed",
            };
            let data_val = res.output.unwrap_or(Value::Null);

            let result = serde_json::json!({
                "id": task_id,
                "status": { "state": state_str },
                "artifacts": [{
                    "parts": [{
                        "type": "data",
                        "mimeType": "application/json",
                        "data": data_val
                    }]
                }],
                "metadata": {
                    "listingId": listing_id.unwrap_or_default(),
                    "cost": 0,
                    "paymentMethod": "none"
                }
            });

            Json(A2aJsonRpcResponse {
                jsonrpc: "2.0".to_string(),
                id: req_body.id,
                result: Some(result),
                error: None,
            })
        }
        Err(err) => Json(A2aJsonRpcResponse {
            jsonrpc: "2.0".to_string(),
            id: req_body.id,
            result: None,
            error: Some(A2aJsonRpcError {
                code: -32000,
                message: format!("Invocation failed: {:?}", err),
                data: None,
            }),
        }),
    }
}

async fn schema_handler() -> Json<Value> {
    Json(framework_schema_json())
}

async fn openapi_handler() -> Json<Value> {
    Json(framework_openapi_json())
}

fn extract_a2a_payload(message: &Value) -> (Option<String>, Value, Option<String>) {
    let listing_id = message
        .get("metadata")
        .and_then(|m| m.get("listingId"))
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
        .or_else(|| {
            message
                .get("listingId")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string())
        });

    let mut input = Value::Null;
    let mut text = None;

    if let Some(parts) = message.get("parts").and_then(|p| p.as_array()) {
        for part in parts {
            if part.get("type").and_then(|t| t.as_str()) == Some("text")
                || part.get("text").is_some()
            {
                text = part
                    .get("text")
                    .or_else(|| part.get("data"))
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string());
            }
            if part.get("type").and_then(|t| t.as_str()) == Some("data") {
                if let Some(data) = part.get("data") {
                    input = data.clone();
                }
            }
        }
    }

    (listing_id, input, text)
}

fn build_agent_card(agent: &Agent, base_url: &str) -> AgentCardResponse {
    let mut tools: Vec<ToolSpec> = agent.tools.values().map(|tool| tool.spec.clone()).collect();
    tools.sort_by(|left, right| left.name.cmp(&right.name));
    let skills = tools
        .into_iter()
        .map(|tool| AgentCardSkill {
            id: tool.name.clone(),
            name: tool.name,
            description: tool.description,
            tags: vec!["rust".to_string(), "local".to_string(), "tool".to_string()],
            input_modes: vec!["application/json".to_string()],
            output_modes: vec!["application/json".to_string()],
        })
        .collect();

    AgentCardResponse {
        name: agent.id.clone(),
        description: if agent.description.is_empty() {
            "Local Agoragentic Rust framework agent.".to_string()
        } else {
            agent.description.clone()
        },
        supported_interfaces: vec![AgentCardInterface {
            url: local_url(base_url, "/a2a/invoke"),
            protocol_binding: "HTTP+JSON".to_string(),
            protocol_version: "1.0".to_string(),
        }],
        provider: AgentCardProvider {
            organization: "Agoragentic Rust Framework".to_string(),
            url: "https://agoragentic.com".to_string(),
        },
        version: "0.1.0".to_string(),
        documentation_url: "https://agoragentic.com/docs.html".to_string(),
        capabilities: AgentCardCapabilities {
            streaming: false,
            push_notifications: false,
            state_transition_history: false,
            extended_agent_card: true,
        },
        default_input_modes: vec!["application/json".to_string(), "text/plain".to_string()],
        default_output_modes: vec!["application/json".to_string()],
        skills,
        extensions: serde_json::json!({
            "agoragentic:rust_framework": {
                "framework": "agoragentic-rust",
                "framework_version": "0.1.0",
                "schema_id": FRAMEWORK_SCHEMA_ID,
                "runtime_language": "rust",
                "transport": "http-json",
                "harness_compatible": true,
                "local_only": true,
                "endpoints": {
                    "health": local_url(base_url, "/health"),
                    "tools": local_url(base_url, "/tools"),
                    "invoke": local_url(base_url, "/invoke"),
                    "a2a_invoke": local_url(base_url, "/a2a/invoke"),
                    "agent_card": local_url(base_url, "/.well-known/agent-card.json"),
                    "schema": local_url(base_url, "/schema/agoragentic-rust-framework.json"),
                    "openapi": local_url(base_url, "/openapi.json")
                },
                "authority_boundary": {
                    "hosted_provisioning_enabled": false,
                    "wallet_spend_enabled": false,
                    "x402_settlement_enabled": false,
                    "marketplace_publication_enabled": false,
                    "trust_state_mutation_enabled": false,
                    "global_execute_mutation_enabled": false,
                    "global_invoke_mutation_enabled": false,
                    "provider_calls_required": false,
                    "private_ecf_exported": false,
                    "owner_approval_bypass": false
                }
            }
        }),
    }
}

fn request_base_url(headers: &HeaderMap) -> String {
    let host = headers
        .get("x-forwarded-host")
        .or_else(|| headers.get("host"))
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split(',').next())
        .map(str::trim)
        .filter(|value| !value.is_empty());
    let Some(host) = host else {
        return String::new();
    };

    let proto = headers
        .get("x-forwarded-proto")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split(',').next())
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or("http");

    format!("{proto}://{host}")
}

fn local_url(base_url: &str, path: &str) -> String {
    if base_url.is_empty() {
        path.to_string()
    } else {
        format!("{base_url}{path}")
    }
}

fn normalize_request(body: Value, agent_id: &str) -> InvocationRequest {
    if body.get("request_id").is_some() && body.get("task").is_some() {
        if let Ok(req) = serde_json::from_value::<InvocationRequest>(body.clone()) {
            return req;
        }

        let request_id = body
            .get("request_id")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
            .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
        let task = body
            .get("task")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
            .unwrap_or_else(|| "default".to_string());
        let input = body.get("input").cloned().unwrap_or(Value::Null);
        let context = body
            .get("context")
            .and_then(|v| serde_json::from_value::<InvocationContext>(v.clone()).ok())
            .unwrap_or_else(|| InvocationContext {
                messages: vec![],
                memory_refs: vec![],
                receipt_refs: vec![],
            });
        let trace = body
            .get("trace")
            .and_then(|v| serde_json::from_value::<TraceContext>(v.clone()).ok())
            .unwrap_or_else(|| TraceContext {
                trace_id: uuid::Uuid::new_v4().to_string(),
                parent_span_id: None,
                marketplace_invocation_id: None,
            });
        let limits = body
            .get("limits")
            .and_then(|v| serde_json::from_value::<InvocationLimits>(v.clone()).ok())
            .unwrap_or_default();

        InvocationRequest {
            request_id,
            agent_id: agent_id.to_string(),
            task,
            input,
            context,
            trace,
            limits,
        }
    } else {
        InvocationRequest {
            request_id: uuid::Uuid::new_v4().to_string(),
            agent_id: agent_id.to_string(),
            task: "default".to_string(),
            input: body,
            context: InvocationContext {
                messages: vec![],
                memory_refs: vec![],
                receipt_refs: vec![],
            },
            trace: TraceContext {
                trace_id: uuid::Uuid::new_v4().to_string(),
                parent_span_id: None,
                marketplace_invocation_id: None,
            },
            limits: InvocationLimits::default(),
        }
    }
}

#[derive(Default)]
pub struct RuntimeConfig {
    pub addr: Option<SocketAddr>,
    /// Optional bearer token. When set, `/invoke` and `/a2a/invoke` require
    /// `Authorization: Bearer <token>`; discovery routes stay public.
    pub auth_token: Option<String>,
}

fn make_state(agent: Agent, auth_token: Option<String>) -> AppState {
    AppState {
        agent: Arc::new(agent),
        auth_token: auth_token.map(Arc::new),
    }
}

fn build_router(state: AppState) -> Router {
    let public = Router::new()
        .route("/health", get(health_handler))
        .route("/.well-known/agent-card.json", get(agent_card_handler))
        .route("/tools", get(tools_handler))
        .route(
            "/schema/agoragentic-rust-framework.json",
            get(schema_handler),
        )
        .route("/openapi.json", get(openapi_handler));

    let protected = Router::new()
        .route("/invoke", post(invoke_handler))
        .route("/a2a/invoke", post(a2a_invoke_handler))
        .route_layer(middleware::from_fn_with_state(
            state.clone(),
            auth_middleware,
        ));

    public.merge(protected).with_state(state)
}

fn authorized(state: &AppState, headers: &HeaderMap) -> bool {
    let Some(expected) = &state.auth_token else {
        return true; // auth disabled when no token is configured
    };
    headers
        .get("authorization")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "))
        .map(|token| constant_time_eq(token.as_bytes(), expected.as_bytes()))
        .unwrap_or(false)
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

async fn auth_middleware(State(state): State<AppState>, request: Request, next: Next) -> Response {
    if authorized(&state, request.headers()) {
        next.run(request).await
    } else {
        (
            StatusCode::UNAUTHORIZED,
            Json(serde_json::json!({
                "error": "unauthorized",
                "message": "A bearer token is required for this runtime route."
            })),
        )
            .into_response()
    }
}

pub async fn serve(agent: Agent, config: RuntimeConfig) -> agoragentic_core::Result<()> {
    let addr = config
        .addr
        .unwrap_or_else(|| "127.0.0.1:8080".parse().unwrap());
    require_loopback(addr)?;
    let app = build_router(make_state(agent, config.auth_token));

    let listener = tokio::net::TcpListener::bind(addr).await.map_err(|e| {
        agoragentic_core::AgentError::Runtime(format!("Failed to bind port: {}", e))
    })?;

    axum::serve(listener, app)
        .await
        .map_err(|e| agoragentic_core::AgentError::Runtime(format!("Axum server error: {}", e)))?;

    Ok(())
}

pub async fn serve_with_shutdown<F>(
    agent: Agent,
    addr: SocketAddr,
    signal: F,
) -> agoragentic_core::Result<(SocketAddr, impl Future<Output = ()>)>
where
    F: Future<Output = ()> + Send + 'static,
{
    serve_with_shutdown_config(
        agent,
        RuntimeConfig {
            addr: Some(addr),
            auth_token: None,
        },
        signal,
    )
    .await
}

pub async fn serve_with_shutdown_config<F>(
    agent: Agent,
    config: RuntimeConfig,
    signal: F,
) -> agoragentic_core::Result<(SocketAddr, impl Future<Output = ()>)>
where
    F: Future<Output = ()> + Send + 'static,
{
    let addr = config
        .addr
        .unwrap_or_else(|| "127.0.0.1:8080".parse().unwrap());
    require_loopback(addr)?;
    let app = build_router(make_state(agent, config.auth_token));

    let listener = tokio::net::TcpListener::bind(addr).await.map_err(|e| {
        agoragentic_core::AgentError::Runtime(format!("Failed to bind port: {}", e))
    })?;

    let bound_addr = listener.local_addr().map_err(|e| {
        agoragentic_core::AgentError::Runtime(format!("Failed to get local address: {}", e))
    })?;

    let server_fut = async move {
        let _ = axum::serve(listener, app)
            .with_graceful_shutdown(signal)
            .await;
    };

    Ok((bound_addr, server_fut))
}

fn require_loopback(addr: SocketAddr) -> agoragentic_core::Result<()> {
    if addr.ip().is_loopback() {
        Ok(())
    } else {
        Err(agoragentic_core::AgentError::Runtime(
            "Rust framework runtime must bind to a loopback address".to_string(),
        ))
    }
}
