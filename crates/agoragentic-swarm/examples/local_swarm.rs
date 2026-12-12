use agoragentic_swarm::{
    A2AResponse, AgentEndpoint, InMemoryA2ABus, Swarm, SwarmConfig, SwarmCoordinator, SwarmEdge,
    SwarmGraph, SwarmNode,
};
use serde_json::json;

fn node(node_id: &str, agent_id: &str, role: &str) -> SwarmNode {
    SwarmNode {
        node_id: node_id.to_string(),
        agent_id: agent_id.to_string(),
        role: Some(role.to_string()),
        retry_policy: None,
        metadata: json!({}),
    }
}

fn edge(from: &str, to: &str) -> SwarmEdge {
    SwarmEdge {
        from: from.to_string(),
        to: to.to_string(),
        condition: None,
        metadata: json!({}),
    }
}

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
                    "steps": ["draft patch", "review patch"],
                    "needs_review": true
                }),
            ))
        },
    )
    .await?;

    bus.register_handler(
        AgentEndpoint::new("implementer", "Implementer")
            .with_roles(["implementer"])
            .with_capabilities(["patch"]),
        |envelope| async move {
            Ok(A2AResponse::completed(
                &envelope,
                "implementer",
                json!({
                    "patch": "local Rust swarm coordinator example",
                    "planner_steps": envelope.message.input["node_outputs"]["planner"]["steps"]
                }),
            ))
        },
    )
    .await?;

    bus.register_handler(
        AgentEndpoint::new("critic", "Critic")
            .with_roles(["critic"])
            .with_capabilities(["review"]),
        |envelope| async move {
            Ok(A2AResponse::completed(
                &envelope,
                "critic",
                json!({
                    "approved": envelope.message.input["node_outputs"]["implementer"]["patch"]
                        == "local Rust swarm coordinator example"
                }),
            ))
        },
    )
    .await?;

    let swarm = Swarm::new(
        SwarmConfig::new("local-planner-implementer-critic"),
        SwarmGraph {
            start: "planner".to_string(),
            nodes: vec![
                node("planner", "planner", "planner"),
                node("implementer", "implementer", "implementer"),
                node("critic", "critic", "critic"),
            ],
            edges: vec![
                edge("planner", "implementer"),
                SwarmEdge {
                    from: "implementer".to_string(),
                    to: "critic".to_string(),
                    condition: Some("node_outputs.planner.needs_review == true".to_string()),
                    metadata: json!({}),
                },
            ],
        },
    )?;

    let run = SwarmCoordinator::new(bus)
        .run_swarm(swarm, json!({ "goal": "demo local declarative swarm" }))
        .await?;
    println!("{}", serde_json::to_string_pretty(&run).unwrap());

    Ok(())
}
