use agoragentic_core::{Agent, AgentError, ToolCall};
use agoragentic_runtime::serve_with_shutdown;
use serde_json::{json, Value};
use std::net::SocketAddr;
use tokio::sync::oneshot;
use tokio::time::{sleep, Duration};

#[tokio::main]
async fn main() -> agoragentic_core::Result<()> {
    let agent = Agent::builder("rust-basic-agent")
        .description("Minimal Agoragentic Rust framework agent.")
        .try_tool_fn(
            "summarize",
            "Return a deterministic local summary of the requested goal.",
            |call: ToolCall| async move {
                let goal = call
                    .input
                    .get("goal")
                    .and_then(Value::as_str)
                    .unwrap_or("unspecified goal");
                Ok(json!({
                    "summary": format!("Local Rust agent received goal: {}", goal),
                    "local_only": true
                }))
            },
        )?
        .build()?;

    let (shutdown_tx, shutdown_rx) = oneshot::channel::<()>();
    let (addr, server) = serve_with_shutdown(
        agent,
        "127.0.0.1:0".parse::<SocketAddr>().unwrap(),
        async move {
            let _ = shutdown_rx.await;
        },
    )
    .await?;
    let server_handle = tokio::spawn(server);

    let client = reqwest::Client::new();
    let base_url = format!("http://{}", addr);
    let health = get_json_with_retry(&client, &format!("{}/health", base_url)).await?;
    let agent_card = get_json_with_retry(
        &client,
        &format!("{}/.well-known/agent-card.json", base_url),
    )
    .await?;
    let tools = get_json_with_retry(&client, &format!("{}/tools", base_url)).await?;
    let openapi = get_json_with_retry(&client, &format!("{}/openapi.json", base_url)).await?;
    let invocation = client
        .post(format!("{}/invoke", base_url))
        .json(&json!({
            "request_id": "basic-example-1",
            "agent_id": "rust-basic-agent",
            "task": "summarize",
            "input": {
                "tool_name": "summarize",
                "tool_input": {
                    "goal": "prove HTTP/JSON compatibility"
                }
            },
            "context": {
                "messages": [],
                "memory_refs": [],
                "receipt_refs": []
            },
            "trace": {
                "trace_id": "basic-example-trace",
                "parent_span_id": null,
                "marketplace_invocation_id": null
            },
            "limits": {
                "timeout_ms": 30000,
                "max_tokens": 8000,
                "max_cost_usdc": "0"
            }
        }))
        .send()
        .await
        .map_err(http_error("invoke request"))?
        .json::<Value>()
        .await
        .map_err(http_error("invoke JSON"))?;

    let _ = shutdown_tx.send(());
    let _ = server_handle.await;

    println!(
        "{}",
        serde_json::to_string_pretty(&json!({
            "schema": "agoragentic.rust.example.basic-agent.v1",
            "base_url": base_url,
            "health": health,
            "agent_card": {
                "name": agent_card.get("name").cloned().unwrap_or(Value::Null),
                "a2a_url": agent_card
                    .pointer("/supportedInterfaces/0/url")
                    .cloned()
                    .unwrap_or(Value::Null),
                "skill_count": agent_card
                    .get("skills")
                    .and_then(Value::as_array)
                    .map(Vec::len)
                    .unwrap_or(0),
                "global_execute_mutation_enabled": agent_card
                    .pointer("/extensions/agoragentic:rust_framework/authority_boundary/global_execute_mutation_enabled")
                    .cloned()
                    .unwrap_or(Value::Null)
            },
            "tools": tools,
            "openapi": {
                "version": openapi.get("openapi").cloned().unwrap_or(Value::Null),
                "invoke_operation_id": openapi
                    .pointer("/paths/~1invoke/post/operationId")
                    .cloned()
                    .unwrap_or(Value::Null),
                "global_execute_mutation_enabled": openapi
                    .pointer("/info/x-agoragentic-framework/global_execute_mutation_enabled")
                    .cloned()
                    .unwrap_or(Value::Null)
            },
            "invocation": invocation,
            "authority_boundary": {
                "local_only": true,
                "hosted_provisioning": false,
                "global_execute_mutation": false,
                "global_invoke_mutation": false,
                "wallet_spend": false,
                "x402_settlement": false,
                "marketplace_publication": false,
                "trust_mutation": false,
                "provider_calls": false
            }
        }))
        .map_err(|error| AgentError::Serialization(error.to_string()))?
    );

    Ok(())
}

async fn get_json_with_retry(
    client: &reqwest::Client,
    url: &str,
) -> agoragentic_core::Result<Value> {
    let mut last_error = None;
    for _ in 0..20 {
        match client.get(url).send().await {
            Ok(response) if response.status().is_success() => {
                return response
                    .json::<Value>()
                    .await
                    .map_err(http_error("JSON body"));
            }
            Ok(response) => {
                last_error = Some(format!("HTTP {}", response.status()));
            }
            Err(error) => {
                last_error = Some(error.to_string());
            }
        }
        sleep(Duration::from_millis(25)).await;
    }
    Err(AgentError::Runtime(format!(
        "failed to fetch {}: {}",
        url,
        last_error.unwrap_or_else(|| "unknown error".to_string())
    )))
}

fn http_error(context: &'static str) -> impl Fn(reqwest::Error) -> AgentError {
    move |error| AgentError::Runtime(format!("{}: {}", context, error))
}
