use agoragentic_core::{AgentError, TraceContext};
use agoragentic_swarm::{
    resolve_a2a_invoke_url, A2ABus, A2AEnvelope, A2AMessage, A2AResponse, A2AResponseStatus,
    AgentCapability, AgentDirectory, AgentDiscoveryQuery, AgentEndpoint, InMemoryA2ABus,
    LocalA2ABus, Swarm, SwarmConfig, SwarmEdge, SwarmGraph, SwarmNode,
};
use axum::{routing::post, Json, Router};
use serde_json::{json, Value};
use std::net::SocketAddr;
use std::time::Duration;
use tokio::net::TcpListener;

fn endpoint(agent_id: &str) -> AgentEndpoint {
    AgentEndpoint::new(agent_id, format!("{} agent", agent_id))
        .with_roles(["planner"])
        .with_capabilities(["plan", "summarize"])
        .with_tags(["local", "test"])
}

fn envelope(to_agent_id: &str) -> A2AEnvelope {
    A2AEnvelope::new(
        "caller",
        to_agent_id,
        A2AMessage::task("plan", json!({ "goal": "ship" })),
    )
    .with_task_id("task-123")
    .with_trace(TraceContext {
        trace_id: "trace-123".to_string(),
        parent_span_id: None,
        marketplace_invocation_id: None,
    })
}

#[test]
fn a2a_contracts_round_trip_through_json() {
    let capability = AgentCapability {
        name: "plan".to_string(),
        description: "Draft a local plan".to_string(),
        tags: vec!["local".to_string()],
    };
    let decoded_capability: AgentCapability =
        serde_json::from_value(serde_json::to_value(&capability).unwrap()).unwrap();
    assert_eq!(decoded_capability, capability);

    let envelope = envelope("planner");
    let decoded_envelope: A2AEnvelope =
        serde_json::from_value(serde_json::to_value(&envelope).unwrap()).unwrap();
    assert_eq!(decoded_envelope, envelope);

    let response = A2AResponse::completed(&envelope, "planner", json!({ "ok": true }));
    let decoded_response: A2AResponse =
        serde_json::from_value(serde_json::to_value(&response).unwrap()).unwrap();
    assert_eq!(decoded_response, response);
}

#[tokio::test]
async fn directory_registers_and_discovers_agents() {
    let mut directory = AgentDirectory::new();
    directory.register(endpoint("planner")).unwrap();
    directory
        .register(
            AgentEndpoint::new("critic", "critic agent")
                .with_roles(["critic"])
                .with_capabilities(["review"])
                .with_tags(["local"]),
        )
        .unwrap();

    assert_eq!(
        directory
            .discover(&AgentDiscoveryQuery::by_agent_id("planner"))
            .len(),
        1
    );
    assert_eq!(
        directory
            .discover(&AgentDiscoveryQuery::by_role("planner"))
            .len(),
        1
    );
    assert_eq!(
        directory
            .discover(&AgentDiscoveryQuery::by_capability("review"))
            .len(),
        1
    );
    assert_eq!(
        directory
            .discover(&AgentDiscoveryQuery::by_tag("local"))
            .len(),
        2
    );
}

#[test]
fn directory_rejects_invalid_a2a_urls() {
    let mut directory = AgentDirectory::new();
    let err = directory
        .register(endpoint("planner").with_a2a_url("file:///tmp/a2a"))
        .unwrap_err();
    assert_eq!(err.code(), "invalid_request");

    let err = directory
        .register(endpoint("planner").with_a2a_url("http://127.0.0.1:8080#fragment"))
        .unwrap_err();
    assert_eq!(err.code(), "invalid_request");

    let err = directory
        .register(endpoint("planner").with_a2a_url("http://127.0.0.1:8080?debug=true"))
        .unwrap_err();
    assert_eq!(err.code(), "invalid_request");
}

#[test]
fn a2a_http_url_resolution_defaults_base_url_to_runtime_path() {
    let base_endpoint = endpoint("planner").with_a2a_url("http://127.0.0.1:8080");
    assert_eq!(
        resolve_a2a_invoke_url(&base_endpoint).unwrap(),
        "http://127.0.0.1:8080/a2a/invoke"
    );

    let explicit_endpoint = endpoint("planner").with_a2a_url("http://127.0.0.1:8080/custom/a2a");
    assert_eq!(
        resolve_a2a_invoke_url(&explicit_endpoint).unwrap(),
        "http://127.0.0.1:8080/custom/a2a"
    );
}

#[tokio::test]
async fn in_memory_bus_invokes_registered_handler_with_trace_and_task() {
    let bus = InMemoryA2ABus::new();
    bus.register_handler(endpoint("planner"), |envelope| async move {
        Ok(A2AResponse::completed(
            &envelope,
            "planner",
            json!({ "accepted_goal": envelope.message.input["goal"] }),
        ))
    })
    .await
    .unwrap();

    let response = bus
        .invoke(envelope("planner"), Duration::from_secs(1))
        .await
        .unwrap();

    assert_eq!(response.task_id, "task-123");
    assert_eq!(response.trace.trace_id, "trace-123");
    assert_eq!(response.status, A2AResponseStatus::Completed);
    assert_eq!(response.output, Some(json!({ "accepted_goal": "ship" })));
    assert!(response.duration_ms.is_some());
}

#[tokio::test]
async fn in_memory_bus_gets_and_unregisters_agents() {
    let bus = InMemoryA2ABus::new();
    bus.register_handler(endpoint("planner"), |envelope| async move {
        Ok(A2AResponse::completed(
            &envelope,
            "planner",
            json!({ "accepted": true }),
        ))
    })
    .await
    .unwrap();

    assert_eq!(
        bus.get("planner").await.unwrap().unwrap().agent_id,
        "planner"
    );
    assert_eq!(
        bus.unregister("planner").await.unwrap().unwrap().agent_id,
        "planner"
    );
    assert!(bus.get("planner").await.unwrap().is_none());

    let response = bus
        .invoke(envelope("planner"), Duration::from_secs(1))
        .await
        .unwrap();
    assert_eq!(response.status, A2AResponseStatus::Failed);
    assert_eq!(response.error.unwrap().code, "agent_unavailable");
}

#[tokio::test]
async fn in_memory_bus_returns_structured_handler_error() {
    let bus = InMemoryA2ABus::new();
    bus.register_handler(endpoint("planner"), |_envelope| async move {
        Err(AgentError::Runtime("boom".to_string()))
    })
    .await
    .unwrap();

    let response = bus
        .invoke(envelope("planner"), Duration::from_secs(1))
        .await
        .unwrap();

    assert_eq!(response.status, A2AResponseStatus::Failed);
    assert_eq!(response.error.unwrap().code, "runtime_error");
}

#[tokio::test]
async fn in_memory_bus_times_out_slow_handler() {
    let bus = InMemoryA2ABus::new();
    bus.register_handler(endpoint("planner"), |envelope| async move {
        tokio::time::sleep(Duration::from_millis(100)).await;
        Ok(A2AResponse::completed(
            &envelope,
            "planner",
            json!({ "late": true }),
        ))
    })
    .await
    .unwrap();

    let response = bus
        .invoke(envelope("planner"), Duration::from_millis(10))
        .await
        .unwrap();

    assert_eq!(response.status, A2AResponseStatus::TimedOut);
    let error = response.error.unwrap();
    assert_eq!(error.code, "timeout");
    assert!(error.retryable);
}

#[tokio::test]
async fn in_memory_bus_reports_unavailable_agent() {
    let bus = InMemoryA2ABus::new();
    let response = bus
        .invoke(envelope("missing"), Duration::from_secs(1))
        .await
        .unwrap();

    assert_eq!(response.status, A2AResponseStatus::Failed);
    let error = response.error.unwrap();
    assert_eq!(error.code, "agent_unavailable");
    assert!(error.retryable);
}

#[tokio::test]
async fn local_http_bus_invokes_a2a_json_rpc_endpoint() {
    async fn handler(Json(body): Json<Value>) -> Json<Value> {
        Json(json!({
            "jsonrpc": "2.0",
            "id": body["id"],
            "result": {
                "id": "remote-task",
                "status": { "state": "completed" },
                "artifacts": [{
                    "parts": [{
                        "type": "data",
                        "mimeType": "application/json",
                        "data": {
                            "received": body["params"]["message"]["parts"][0]["data"]
                        }
                    }]
                }]
            }
        }))
    }

    let (addr, server) = spawn_test_server(Router::new().route("/a2a/invoke", post(handler))).await;
    let mut directory = AgentDirectory::new();
    directory
        .register(endpoint("planner").with_a2a_url(format!("http://{}/a2a/invoke", addr)))
        .unwrap();
    let bus = LocalA2ABus::new(directory);

    let response = bus
        .invoke(envelope("planner"), Duration::from_secs(2))
        .await
        .unwrap();
    server.abort();

    assert_eq!(response.status, A2AResponseStatus::Completed);
    assert_eq!(
        response.output,
        Some(json!({ "received": { "goal": "ship" } }))
    );
}

#[tokio::test]
async fn local_http_bus_with_client_uses_configured_reqwest_client() {
    async fn handler(headers: axum::http::HeaderMap, Json(body): Json<Value>) -> Json<Value> {
        let client_header = headers
            .get("x-a2a-test-client")
            .and_then(|value| value.to_str().ok())
            .unwrap_or_default();

        Json(json!({
            "jsonrpc": "2.0",
            "id": body["id"],
            "result": {
                "id": "remote-task",
                "status": { "state": "completed" },
                "artifacts": [{
                    "parts": [{
                        "type": "data",
                        "mimeType": "application/json",
                        "data": {
                            "received": body["params"]["message"]["parts"][0]["data"],
                            "client_header": client_header
                        }
                    }]
                }]
            }
        }))
    }

    let (addr, server) = spawn_test_server(Router::new().route("/a2a/invoke", post(handler))).await;
    let mut directory = AgentDirectory::new();
    directory
        .register(endpoint("planner").with_a2a_url(format!("http://{}/a2a/invoke", addr)))
        .unwrap();
    let mut headers = reqwest::header::HeaderMap::new();
    headers.insert(
        "x-a2a-test-client",
        reqwest::header::HeaderValue::from_static("configured-client-value"),
    );
    let client = reqwest::Client::builder()
        .default_headers(headers)
        .build()
        .unwrap();
    let bus = LocalA2ABus::with_client(directory, client);

    let response = bus
        .invoke(envelope("planner"), Duration::from_secs(2))
        .await
        .unwrap();
    server.abort();

    assert_eq!(response.status, A2AResponseStatus::Completed);
    assert_eq!(
        response.output,
        Some(json!({
            "received": { "goal": "ship" },
            "client_header": "configured-client-value"
        }))
    );
}

#[tokio::test]
async fn local_http_bus_defaults_base_url_to_a2a_invoke_endpoint() {
    async fn handler(Json(body): Json<Value>) -> Json<Value> {
        Json(json!({
            "jsonrpc": "2.0",
            "id": body["id"],
            "result": {
                "id": "remote-task",
                "status": { "state": "completed" },
                "artifacts": [{
                    "parts": [{
                        "type": "data",
                        "mimeType": "application/json",
                        "data": { "path_defaulted": true }
                    }]
                }]
            }
        }))
    }

    let (addr, server) = spawn_test_server(Router::new().route("/a2a/invoke", post(handler))).await;
    let mut directory = AgentDirectory::new();
    directory
        .register(endpoint("planner").with_a2a_url(format!("http://{}", addr)))
        .unwrap();
    let bus = LocalA2ABus::new(directory);

    let response = bus
        .invoke(envelope("planner"), Duration::from_secs(2))
        .await
        .unwrap();
    server.abort();

    assert_eq!(response.status, A2AResponseStatus::Completed);
    assert_eq!(response.output, Some(json!({ "path_defaulted": true })));
}

#[tokio::test]
async fn local_http_bus_returns_structured_json_rpc_error() {
    async fn handler() -> Json<Value> {
        Json(json!({
            "jsonrpc": "2.0",
            "id": "task-123",
            "error": {
                "code": -32001,
                "message": "remote rejected"
            }
        }))
    }

    let (addr, server) = spawn_test_server(Router::new().route("/a2a/invoke", post(handler))).await;
    let mut directory = AgentDirectory::new();
    directory
        .register(endpoint("planner").with_a2a_url(format!("http://{}/a2a/invoke", addr)))
        .unwrap();
    let bus = LocalA2ABus::new(directory);

    let response = bus
        .invoke(envelope("planner"), Duration::from_secs(2))
        .await
        .unwrap();
    server.abort();

    assert_eq!(response.status, A2AResponseStatus::Failed);
    let error = response.error.unwrap();
    assert_eq!(error.code, "json_rpc_error");
    assert_eq!(error.message, "remote rejected");
}

#[tokio::test]
async fn local_http_bus_reports_invalid_response_shape() {
    async fn handler() -> Json<Value> {
        Json(json!({ "jsonrpc": "2.0" }))
    }

    let (addr, server) = spawn_test_server(Router::new().route("/a2a/invoke", post(handler))).await;
    let mut directory = AgentDirectory::new();
    directory
        .register(endpoint("planner").with_a2a_url(format!("http://{}/a2a/invoke", addr)))
        .unwrap();
    let bus = LocalA2ABus::new(directory);

    let response = bus
        .invoke(envelope("planner"), Duration::from_secs(2))
        .await
        .unwrap();
    server.abort();

    assert_eq!(response.status, A2AResponseStatus::Failed);
    assert_eq!(response.error.unwrap().code, "invalid_response");
}

#[test]
fn swarm_graph_contract_validates_node_references_without_executing_graphs() {
    let graph = SwarmGraph {
        start: "planner".to_string(),
        nodes: vec![
            SwarmNode {
                node_id: "planner".to_string(),
                agent_id: "planner".to_string(),
                role: Some("planner".to_string()),
                retry_policy: None,
                metadata: json!({}),
            },
            SwarmNode {
                node_id: "critic".to_string(),
                agent_id: "critic".to_string(),
                role: Some("critic".to_string()),
                retry_policy: None,
                metadata: json!({}),
            },
        ],
        edges: vec![SwarmEdge {
            from: "planner".to_string(),
            to: "critic".to_string(),
            condition: None,
            metadata: json!({}),
        }],
    };

    let swarm = Swarm::new(SwarmConfig::new("review-swarm"), graph).unwrap();
    assert_eq!(swarm.graph.start, "planner");
}

async fn spawn_test_server(app: Router) -> (SocketAddr, tokio::task::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    (addr, server)
}
