use agoragentic_swarm::{
    A2ABus, A2AEnvelope, A2AMessage, A2AResponse, AgentDiscoveryQuery, AgentEndpoint,
    InMemoryA2ABus,
};
use serde_json::{json, Value};
use std::time::Duration;

#[tokio::main]
async fn main() -> agoragentic_core::Result<()> {
    let bus = InMemoryA2ABus::new();

    bus.register_handler(
        AgentEndpoint::new("planner-agent", "Planner")
            .with_roles(["planner"])
            .with_capabilities(["plan"])
            .with_tags(["local", "example"]),
        |envelope| async move {
            Ok(A2AResponse::completed(
                &envelope,
                "planner-agent",
                json!({
                    "accepted_goal": envelope.message.input["goal"],
                    "steps": [
                        "define the local task",
                        "call the next local agent",
                        "return structured JSON"
                    ]
                }),
            ))
        },
    )
    .await?;

    bus.register_handler(
        AgentEndpoint::new("critic-agent", "Critic")
            .with_roles(["critic"])
            .with_capabilities(["review"])
            .with_tags(["local", "example"]),
        |envelope| async move {
            Ok(A2AResponse::completed(
                &envelope,
                "critic-agent",
                json!({
                    "approved": envelope.message.input["planner_output"]["steps"].is_array(),
                    "notes": ["local bus trace preserved", "no hosted authority used"]
                }),
            ))
        },
    )
    .await?;

    let planner_response = bus
        .invoke(
            A2AEnvelope::new(
                "rust-local-a2a-example",
                "planner-agent",
                A2AMessage::task("plan", json!({ "goal": "ship local A2A bus hardening" })),
            )
            .with_task_id("example-planner-task"),
            Duration::from_secs(1),
        )
        .await?;

    let critic_response = bus
        .invoke(
            A2AEnvelope::new(
                "rust-local-a2a-example",
                "critic-agent",
                A2AMessage::task(
                    "review",
                    json!({
                        "planner_output": planner_response.output.clone().unwrap_or(Value::Null)
                    }),
                ),
            )
            .with_task_id("example-critic-task"),
            Duration::from_secs(1),
        )
        .await?;

    let local_agents = bus.discover(AgentDiscoveryQuery::by_tag("local")).await?;

    println!(
        "{}",
        serde_json::to_string_pretty(&json!({
            "schema": "agoragentic.rust.example.local-a2a.v1",
            "agents": local_agents,
            "planner_response": planner_response,
            "critic_response": critic_response,
            "authority_boundary": {
                "local_only": true,
                "hosted_router_calls": false,
                "global_execute_mutation": false,
                "global_invoke_mutation": false,
                "wallet_spend": false,
                "x402_settlement": false,
                "marketplace_publication": false,
                "trust_mutation": false,
                "provider_calls": false
            }
        }))
        .map_err(|error| agoragentic_core::AgentError::Serialization(error.to_string()))?
    );

    Ok(())
}
