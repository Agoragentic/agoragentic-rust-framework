use agoragentic_swarm::{
    A2AResponse, AgentEndpoint, InMemoryA2ABus, Swarm, SwarmCoordinator, SwarmRunOptions,
};
use serde_json::{json, Value};

#[tokio::main]
async fn main() -> agoragentic_core::Result<()> {
    let swarm = Swarm::from_yaml_str(include_str!("../swarm.yaml"))?;
    let input: Value = serde_json::from_str(include_str!("../input.json"))
        .map_err(|error| agoragentic_core::AgentError::Serialization(error.to_string()))?;
    let bus = InMemoryA2ABus::new();

    bus.register_handler(
        AgentEndpoint::new("planner-agent", "Planner")
            .with_roles(["planner"])
            .with_capabilities(["plan"]),
        |envelope| async move {
            Ok(A2AResponse::completed(
                &envelope,
                "planner-agent",
                json!({
                    "plan": [
                        "draft the local Rust framework task",
                        "implement the focused change",
                        "review boundary and validation"
                    ],
                    "needs_review": true
                }),
            ))
        },
    )
    .await?;

    bus.register_handler(
        AgentEndpoint::new("implementer-agent", "Implementer")
            .with_roles(["implementer"])
            .with_capabilities(["implement"]),
        |envelope| async move {
            Ok(A2AResponse::completed(
                &envelope,
                "implementer-agent",
                json!({
                    "implemented": true,
                    "goal": envelope.message.input["input"]["goal"],
                    "planner_steps": envelope.message.input["node_outputs"]["planner"]["plan"]
                }),
            ))
        },
    )
    .await?;

    bus.register_handler(
        AgentEndpoint::new("critic-agent", "Critic")
            .with_roles(["critic"])
            .with_capabilities(["review"]),
        |envelope| async move {
            Ok(A2AResponse::completed(
                &envelope,
                "critic-agent",
                json!({
                    "approved": envelope.message.input["node_outputs"]["implementer"]["implemented"] == true,
                    "boundary_reviewed": true
                }),
            ))
        },
    )
    .await?;

    let run = SwarmCoordinator::new(bus)
        .run_swarm_with_options(
            swarm,
            SwarmRunOptions::new(input.clone()).with_caller_agent_id("rust-local-swarm-example"),
        )
        .await?;

    println!(
        "{}",
        serde_json::to_string_pretty(&json!({
            "schema": "agoragentic.rust.example.local-swarm.v1",
            "config": "examples/rust-local-swarm/swarm.yaml",
            "input": input,
            "run": run,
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
