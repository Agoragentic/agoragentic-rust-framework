use agoragentic_core::{Agent, AgentError, ToolCall};
use agoragentic_runtime::serve_with_shutdown;
use serde_json::{json, Value};
use std::fs;
use std::net::SocketAddr;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};
use tokio::sync::oneshot;
use tokio::time::{sleep, Duration};

#[tokio::main]
async fn main() -> agoragentic_core::Result<()> {
    let agent = Agent::builder("rust-harness-export-agent")
        .description("Local Rust agent used to prove Harness export compatibility.")
        .try_tool_fn(
            "draft_preview",
            "Draft a local-only Harness preview response.",
            |call: ToolCall| async move {
                Ok(json!({
                    "preview": call.input,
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
    let schema = get_json_with_retry(
        &client,
        &format!("{}/schema/agoragentic-rust-framework.json", base_url),
    )
    .await?;

    let agent_id = health
        .get("agent_id")
        .and_then(Value::as_str)
        .unwrap_or("rust-harness-export-agent")
        .to_string();
    let packet = json!({
        "schema": "agoragentic.agent-os.harness.v1",
        "generated_by": "rust-harness-export-example",
        "generated_at_unix": unix_now(),
        "agent_manifest": {
            "name": agent_id.clone(),
            "primary_goal": "Prove public-safe local Rust Harness export.",
            "framework": "agoragentic-rust",
            "runtime_language": "rust",
            "runtime_shape": "self_hosted_http"
        },
        "runtime_refs": {
            "health_url": format!("{}/health", base_url),
            "agent_card_url": format!("{}/.well-known/agent-card.json", base_url),
            "tools_url": format!("{}/tools", base_url),
            "openapi_url": format!("{}/openapi.json", base_url),
            "schema_url": format!("{}/schema/agoragentic-rust-framework.json", base_url),
            "invoke_url": format!("{}/invoke", base_url),
            "a2a_invoke_url": format!("{}/a2a/invoke", base_url)
        },
        "public_runtime_metadata": {
            "health": health,
            "agent_card": {
                "name": agent_card.get("name").cloned().unwrap_or(Value::Null),
                "version": agent_card.get("version").cloned().unwrap_or(Value::Null),
                "skill_count": agent_card
                    .get("skills")
                    .and_then(Value::as_array)
                    .map(Vec::len)
                    .unwrap_or(0)
            },
            "tools": tools,
            "openapi": {
                "version": openapi.get("openapi").cloned().unwrap_or(Value::Null),
                "global_execute_mutation_enabled": openapi
                    .pointer("/info/x-agoragentic-framework/global_execute_mutation_enabled")
                    .cloned()
                    .unwrap_or(Value::Null),
                "global_invoke_mutation_enabled": openapi
                    .pointer("/info/x-agoragentic-framework/global_invoke_mutation_enabled")
                    .cloned()
                    .unwrap_or(Value::Null)
            },
            "schema_id": schema.get("$id").cloned().unwrap_or(Value::Null)
        },
        "context_policy": {
            "allowed_sources": ["runtime_tool_specs", "public_runtime_metadata", "local_proof_refs"],
            "denied_sources": ["private_ecf", "wallet_private_data", "raw_payment_payloads", "raw_local_sqlite_memory", "raw_prompts", "raw_tool_outputs"]
        },
        "public_boundary": {
            "full_ecf_internals_excluded": true,
            "raw_prompts_excluded": true,
            "raw_tool_outputs_excluded": true,
            "raw_receipts_excluded": true,
            "wallet_private_data_excluded": true,
            "local_sqlite_memory_contents_excluded": true
        },
        "authority_boundary": authority_boundary()
    });
    validate_harness_packet(&packet)?;

    let out = Path::new("examples/rust-harness-export/.local/agent-os-harness.json");
    if let Some(parent) = out.parent() {
        fs::create_dir_all(parent).map_err(fs_error)?;
    }
    fs::write(
        out,
        serde_json::to_string_pretty(&packet)
            .map_err(|error| AgentError::Serialization(error.to_string()))?,
    )
    .map_err(fs_error)?;

    let _ = shutdown_tx.send(());
    let _ = server_handle.await;

    println!(
        "{}",
        serde_json::to_string_pretty(&json!({
            "schema": "agoragentic.rust.example.harness-export.v1",
            "packet_path": out.display().to_string(),
            "agent_id": agent_id,
            "validation": {
                "harness_schema": packet["schema"],
                "public_safe": true,
                "endpoint_count": 7,
                "agent_card_url": packet["runtime_refs"]["agent_card_url"]
            },
            "authority_boundary": authority_boundary()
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

fn validate_harness_packet(packet: &Value) -> agoragentic_core::Result<()> {
    if packet.get("schema").and_then(Value::as_str) != Some("agoragentic.agent-os.harness.v1") {
        return Err(AgentError::InvalidRequest(
            "Harness packet schema mismatch".to_string(),
        ));
    }
    for pointer in [
        "/public_boundary/full_ecf_internals_excluded",
        "/public_boundary/raw_prompts_excluded",
        "/public_boundary/raw_tool_outputs_excluded",
        "/public_boundary/raw_receipts_excluded",
        "/public_boundary/wallet_private_data_excluded",
        "/public_boundary/local_sqlite_memory_contents_excluded",
    ] {
        if packet.pointer(pointer).and_then(Value::as_bool) != Some(true) {
            return Err(AgentError::InvalidRequest(format!(
                "Harness packet missing public boundary {pointer}"
            )));
        }
    }
    for pointer in [
        "/authority_boundary/hosted_provisioning",
        "/authority_boundary/wallet_spend",
        "/authority_boundary/x402_settlement",
        "/authority_boundary/marketplace_publication",
        "/authority_boundary/trust_mutation",
        "/authority_boundary/global_execute_mutation",
        "/authority_boundary/global_invoke_mutation",
        "/authority_boundary/provider_calls",
        "/authority_boundary/private_ecf_export",
    ] {
        if packet.pointer(pointer).and_then(Value::as_bool) != Some(false) {
            return Err(AgentError::InvalidRequest(format!(
                "Harness packet grants blocked authority {pointer}"
            )));
        }
    }
    Ok(())
}

fn authority_boundary() -> Value {
    json!({
        "local_only": true,
        "hosted_provisioning": false,
        "global_execute_mutation": false,
        "global_invoke_mutation": false,
        "wallet_spend": false,
        "x402_settlement": false,
        "marketplace_publication": false,
        "trust_mutation": false,
        "provider_calls": false,
        "private_ecf_export": false
    })
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or_default()
}

fn http_error(context: &'static str) -> impl Fn(reqwest::Error) -> AgentError {
    move |error| AgentError::Runtime(format!("{}: {}", context, error))
}

fn fs_error(error: std::io::Error) -> AgentError {
    AgentError::Runtime(error.to_string())
}
