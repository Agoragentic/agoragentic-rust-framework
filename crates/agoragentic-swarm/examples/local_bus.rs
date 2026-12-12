use agoragentic_swarm::{
    A2ABus, A2AEnvelope, A2AMessage, A2AResponse, AgentEndpoint, InMemoryA2ABus,
};
use serde_json::json;
use std::time::Duration;

#[tokio::main]
async fn main() -> agoragentic_core::Result<()> {
    let bus = InMemoryA2ABus::new();
    bus.register_handler(
        AgentEndpoint::new("planner", "Planner")
            .with_roles(["planner"])
            .with_capabilities(["plan"]),
        |envelope| async move {
            Ok(A2AResponse::completed(
                &envelope,
                "planner",
                json!({
                    "plan": [
                        "inspect request",
                        "call implementer",
                        "summarize result"
                    ]
                }),
            ))
        },
    )
    .await?;

    let envelope = A2AEnvelope::new(
        "owner",
        "planner",
        A2AMessage::task("plan", json!({ "goal": "demo a local A2A call" })),
    );
    let response = bus.invoke(envelope, Duration::from_secs(2)).await?;
    println!("{}", serde_json::to_string_pretty(&response).unwrap());
    Ok(())
}
