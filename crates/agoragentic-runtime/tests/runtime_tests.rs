use agoragentic_core::Agent;
use agoragentic_runtime::{
    framework_openapi_json, framework_schema_json, serve_with_shutdown, serve_with_shutdown_config,
    RuntimeConfig,
};
use serde_json::json;
use std::net::SocketAddr;
use tokio::sync::oneshot;

fn create_test_agent() -> Agent {
    Agent::builder("test-agent")
        .description("For integration testing")
        .tool_fn("add", "adds numbers", |call| async move {
            let a = call.input.get("a").and_then(|v| v.as_i64()).unwrap_or(0);
            let b = call.input.get("b").and_then(|v| v.as_i64()).unwrap_or(0);
            Ok(serde_json::json!(a + b))
        })
        .build()
        .unwrap()
}

#[test]
fn static_schema_artifact_matches_runtime_export() {
    let artifact: serde_json::Value =
        serde_json::from_str(include_str!("fixtures/agoragentic-rust-framework.v1.json")).unwrap();
    assert_eq!(artifact, framework_schema_json());
}

#[test]
fn openapi_profile_exposes_local_runtime_routes_and_schemas() {
    let openapi = framework_openapi_json();
    assert_eq!(openapi["openapi"], "3.1.0");
    assert_eq!(
        openapi["info"]["x-agoragentic-framework"]["framework"],
        "agoragentic-rust"
    );
    assert_eq!(
        openapi["info"]["x-agoragentic-framework"]["hosted_provisioning_enabled"],
        false
    );
    assert!(openapi["paths"]["/health"].is_object());
    assert!(openapi["paths"]["/.well-known/agent-card.json"].is_object());
    assert!(openapi["paths"]["/tools"].is_object());
    assert!(openapi["paths"]["/invoke"].is_object());
    assert!(openapi["paths"]["/a2a/invoke"].is_object());
    assert!(openapi["paths"]["/schema/agoragentic-rust-framework.json"].is_object());
    assert!(openapi["paths"]["/openapi.json"].is_object());
    assert!(openapi["components"]["schemas"]["AgentCardResponse"].is_object());
    assert!(openapi["components"]["schemas"]["InvocationRequest"].is_object());
    assert_eq!(
        openapi["components"]["schemas"]["InvocationRequest"]["properties"]["trace"]["allOf"][0]
            ["$ref"],
        "#/components/schemas/TraceContext"
    );
}

#[tokio::test]
async fn test_runtime_server_flow() {
    let agent = create_test_agent();
    let addr: SocketAddr = "127.0.0.1:0".parse().unwrap();
    let (tx, rx) = oneshot::channel::<()>();

    let (bound_addr, server_fut) = serve_with_shutdown(agent, addr, async move {
        let _ = rx.await;
    })
    .await
    .unwrap();

    let server_handle = tokio::spawn(server_fut);
    let client = reqwest::Client::new();

    // 1. GET /health
    let res = client
        .get(format!("http://{}/health", bound_addr))
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), reqwest::StatusCode::OK);
    let body: serde_json::Value = res.json().await.unwrap();
    assert_eq!(body["status"], "ok");
    assert_eq!(body["framework"], "agoragentic-rust");
    assert_eq!(body["agent_id"], "test-agent");
    assert_eq!(body["runtime"]["language"], "rust");

    // 2. GET /.well-known/agent-card.json
    let res = client
        .get(format!("http://{}/.well-known/agent-card.json", bound_addr))
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), reqwest::StatusCode::OK);
    let body: serde_json::Value = res.json().await.unwrap();
    assert_eq!(body["name"], "test-agent");
    assert_eq!(body["description"], "For integration testing");
    assert_eq!(
        body["supportedInterfaces"][0]["url"],
        format!("http://{}/a2a/invoke", bound_addr)
    );
    assert_eq!(body["capabilities"]["streaming"], false);
    assert_eq!(body["skills"][0]["id"], "add");
    assert_eq!(
        body["extensions"]["agoragentic:rust_framework"]["authority_boundary"]
            ["global_execute_mutation_enabled"],
        false
    );

    // 3. GET /tools
    let res = client
        .get(format!("http://{}/tools", bound_addr))
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), reqwest::StatusCode::OK);
    let body: serde_json::Value = res.json().await.unwrap();
    assert!(body.is_array());
    let tools = body.as_array().unwrap();
    assert_eq!(tools.len(), 1);
    assert_eq!(tools[0]["name"], "add");

    // 4. GET /schema/agoragentic-rust-framework.json
    let res = client
        .get(format!(
            "http://{}/schema/agoragentic-rust-framework.json",
            bound_addr
        ))
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), reqwest::StatusCode::OK);
    let body: serde_json::Value = res.json().await.unwrap();
    assert!(body.get("definitions").is_some() || body.get("$defs").is_some());

    // 5. GET /openapi.json
    let res = client
        .get(format!("http://{}/openapi.json", bound_addr))
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), reqwest::StatusCode::OK);
    let body: serde_json::Value = res.json().await.unwrap();
    assert_eq!(body["openapi"], "3.1.0");
    assert_eq!(
        body["paths"]["/invoke"]["post"]["operationId"],
        "invokeRustFrameworkAgent"
    );
    assert_eq!(
        body["info"]["x-agoragentic-framework"]["global_execute_mutation_enabled"],
        false
    );

    // 6. POST /invoke (Envelope)
    let req_payload = json!({
        "request_id": "req-123",
        "agent_id": "test-agent",
        "task": "run-tool",
        "input": {
            "tool_name": "add",
            "tool_input": {
                "a": 5,
                "b": 10
            }
        },
        "context": {
            "messages": [],
            "memory_refs": [],
            "receipt_refs": []
        },
        "trace": {
            "trace_id": "trace-123",
            "parent_span_id": null,
            "marketplace_invocation_id": null
        },
        "limits": {}
    });
    let res = client
        .post(format!("http://{}/invoke", bound_addr))
        .json(&req_payload)
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), reqwest::StatusCode::OK);
    let body: serde_json::Value = res.json().await.unwrap();
    assert_eq!(body["status"], "completed");
    assert_eq!(body["output"], 15);

    // 7. POST /invoke (Raw Input)
    let raw_payload = json!({
        "tool_name": "add",
        "tool_input": {
            "a": 20,
            "b": 30
        }
    });
    let res = client
        .post(format!("http://{}/invoke", bound_addr))
        .json(&raw_payload)
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), reqwest::StatusCode::OK);
    let body: serde_json::Value = res.json().await.unwrap();
    assert_eq!(body["status"], "completed");
    assert_eq!(body["output"], 50);

    // 8. POST /a2a/invoke JSON-RPC 2.0
    let a2a_payload = json!({
        "jsonrpc": "2.0",
        "method": "message/send",
        "params": {
            "message": {
                "listingId": "test-listing-id",
                "parts": [
                    {
                        "type": "text",
                        "text": "Hello world"
                    },
                    {
                        "type": "data",
                        "data": {
                            "tool_name": "add",
                            "tool_input": {
                                "a": 100,
                                "b": 200
                            }
                        }
                    }
                ]
            }
        },
        "id": 1
    });
    let res = client
        .post(format!("http://{}/a2a/invoke", bound_addr))
        .json(&a2a_payload)
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), reqwest::StatusCode::OK);
    let body: serde_json::Value = res.json().await.unwrap();
    assert_eq!(body["jsonrpc"], "2.0");
    assert_eq!(body["id"], 1);
    assert!(body.get("error").is_none());
    let result = &body["result"];
    assert_eq!(result["status"]["state"], "completed");
    assert_eq!(result["artifacts"][0]["parts"][0]["data"], 300);
    assert_eq!(result["metadata"]["listingId"], "test-listing-id");
    assert_eq!(result["metadata"]["paymentMethod"], "none");

    // Clean up/Shutdown
    let _ = tx.send(());
    let _ = server_handle.await;
}

#[tokio::test]
async fn protected_routes_require_bearer_when_configured() {
    let agent = create_test_agent();
    let (tx, rx) = oneshot::channel::<()>();
    let config = RuntimeConfig {
        addr: Some("127.0.0.1:0".parse().unwrap()),
        auth_token: Some("s3cret-token".to_string()),
    };

    let (bound_addr, server_fut) = serve_with_shutdown_config(agent, config, async move {
        let _ = rx.await;
    })
    .await
    .unwrap();

    let server_handle = tokio::spawn(server_fut);
    let client = reqwest::Client::new();
    let payload = json!({ "tool_name": "add", "tool_input": { "a": 1, "b": 2 } });

    // Discovery route stays public even with auth enabled.
    let res = client
        .get(format!("http://{}/health", bound_addr))
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), reqwest::StatusCode::OK);

    // No token -> 401.
    let res = client
        .post(format!("http://{}/invoke", bound_addr))
        .json(&payload)
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), reqwest::StatusCode::UNAUTHORIZED);

    // Wrong token -> 401.
    let res = client
        .post(format!("http://{}/invoke", bound_addr))
        .bearer_auth("wrong-token")
        .json(&payload)
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), reqwest::StatusCode::UNAUTHORIZED);

    // Correct token -> 200.
    let res = client
        .post(format!("http://{}/invoke", bound_addr))
        .bearer_auth("s3cret-token")
        .json(&payload)
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), reqwest::StatusCode::OK);
    let body: serde_json::Value = res.json().await.unwrap();
    assert_eq!(body["status"], "completed");
    assert_eq!(body["output"], 3);

    let _ = tx.send(());
    let _ = server_handle.await;
}

#[tokio::test]
async fn runtime_rejects_non_loopback_binding() {
    let agent = create_test_agent();
    let config = RuntimeConfig {
        addr: Some("0.0.0.0:0".parse().unwrap()),
        auth_token: Some("test-token".to_string()),
    };
    let result = serve_with_shutdown_config(agent, config, async {}).await;
    let error = result.err().expect("non-loopback binding must fail");
    assert!(error
        .to_string()
        .contains("must bind to a loopback address"));
}
