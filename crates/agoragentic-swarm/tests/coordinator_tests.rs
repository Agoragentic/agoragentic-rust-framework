use agoragentic_swarm::{
    A2AError, A2AResponse, AgentEndpoint, InMemoryA2ABus, RetryPolicy, Swarm, SwarmCancelToken,
    SwarmConfig, SwarmCoordinator, SwarmEdge, SwarmEvent, SwarmGraph, SwarmNode, SwarmRunOptions,
    SwarmRunStatus,
};
use serde_json::json;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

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

fn endpoint(agent_id: &str) -> AgentEndpoint {
    AgentEndpoint::new(agent_id, format!("{} agent", agent_id))
}

#[test]
fn swarm_config_parses_from_json_and_yaml() {
    let json_config = r#"{
      "config": { "name": "json-review", "max_concurrency": 2 },
      "graph": {
        "start": "planner",
        "nodes": [
          { "node_id": "planner", "agent_id": "planner", "role": "planner" },
          { "node_id": "critic", "agent_id": "critic", "role": "critic" }
        ],
        "edges": [{ "from": "planner", "to": "critic" }]
      }
    }"#;
    let swarm = Swarm::from_json_str(json_config).unwrap();
    assert_eq!(swarm.config.name, "json-review");
    assert_eq!(swarm.graph.nodes.len(), 2);

    let yaml_config = r#"
config:
  name: yaml-review
  max_concurrency: 1
graph:
  start: planner
  nodes:
    - node_id: planner
      agent_id: planner
      role: planner
    - node_id: critic
      agent_id: critic
      role: critic
  edges:
    - from: planner
      to: critic
"#;
    let swarm = Swarm::from_yaml_str(yaml_config).unwrap();
    assert_eq!(swarm.config.name, "yaml-review");
    assert_eq!(swarm.graph.start, "planner");
}

#[tokio::test]
async fn coordinator_runs_sequential_graph_and_records_events() {
    let bus = InMemoryA2ABus::new();
    bus.register_handler(endpoint("planner"), |envelope| async move {
        Ok(A2AResponse::completed(
            &envelope,
            "planner",
            json!({ "plan": ["implement", "review"] }),
        ))
    })
    .await
    .unwrap();
    bus.register_handler(endpoint("implementer"), |envelope| async move {
        assert_eq!(
            envelope.message.input["node_outputs"]["planner"]["plan"][0],
            "implement"
        );
        Ok(A2AResponse::completed(
            &envelope,
            "implementer",
            json!({ "patch": "done" }),
        ))
    })
    .await
    .unwrap();
    bus.register_handler(endpoint("critic"), |envelope| async move {
        assert_eq!(
            envelope.message.input["node_outputs"]["implementer"]["patch"],
            "done"
        );
        Ok(A2AResponse::completed(
            &envelope,
            "critic",
            json!({ "approved": true }),
        ))
    })
    .await
    .unwrap();

    let swarm = Swarm::new(
        SwarmConfig::new("sequential-review"),
        SwarmGraph {
            start: "planner".to_string(),
            nodes: vec![
                node("planner", "planner", "planner"),
                node("implementer", "implementer", "implementer"),
                node("critic", "critic", "critic"),
            ],
            edges: vec![
                edge("planner", "implementer"),
                edge("implementer", "critic"),
            ],
        },
    )
    .unwrap();

    let run = SwarmCoordinator::new(bus)
        .run_swarm(swarm, json!({ "goal": "ship" }))
        .await
        .unwrap();

    assert_eq!(run.status, SwarmRunStatus::Completed);
    assert_eq!(
        run.state.completed_nodes,
        vec!["planner", "implementer", "critic"]
    );
    assert_eq!(run.state.node_outputs["critic"]["approved"], true);
    assert!(run
        .events
        .iter()
        .any(|event| matches!(event, SwarmEvent::RunCompleted { .. })));
}

#[tokio::test]
async fn coordinator_runs_fanout_fanin_graph() {
    let bus = InMemoryA2ABus::new();
    bus.register_handler(endpoint("planner"), |envelope| async move {
        Ok(A2AResponse::completed(
            &envelope,
            "planner",
            json!({ "work": "split" }),
        ))
    })
    .await
    .unwrap();
    bus.register_handler(endpoint("implementer"), |envelope| async move {
        assert_eq!(
            envelope.message.input["node_outputs"]["planner"]["work"],
            "split"
        );
        Ok(A2AResponse::completed(
            &envelope,
            "implementer",
            json!({ "code": "ready" }),
        ))
    })
    .await
    .unwrap();
    bus.register_handler(endpoint("critic"), |envelope| async move {
        assert_eq!(
            envelope.message.input["node_outputs"]["planner"]["work"],
            "split"
        );
        Ok(A2AResponse::completed(
            &envelope,
            "critic",
            json!({ "review": "ready" }),
        ))
    })
    .await
    .unwrap();
    bus.register_handler(endpoint("aggregator"), |envelope| async move {
        let outputs = &envelope.message.input["node_outputs"];
        assert_eq!(outputs["implementer"]["code"], "ready");
        assert_eq!(outputs["critic"]["review"], "ready");
        Ok(A2AResponse::completed(
            &envelope,
            "aggregator",
            json!({ "merged": true }),
        ))
    })
    .await
    .unwrap();

    let mut config = SwarmConfig::new("fanout-fanin");
    config.max_concurrency = 2;
    let swarm = Swarm::new(
        config,
        SwarmGraph {
            start: "planner".to_string(),
            nodes: vec![
                node("planner", "planner", "planner"),
                node("implementer", "implementer", "implementer"),
                node("critic", "critic", "critic"),
                node("aggregator", "aggregator", "aggregator"),
            ],
            edges: vec![
                edge("planner", "implementer"),
                edge("planner", "critic"),
                edge("implementer", "aggregator"),
                edge("critic", "aggregator"),
            ],
        },
    )
    .unwrap();

    let run = SwarmCoordinator::new(bus)
        .run_swarm(swarm, json!({ "goal": "parallel review" }))
        .await
        .unwrap();

    assert_eq!(run.status, SwarmRunStatus::Completed);
    assert_eq!(run.state.node_outputs["aggregator"]["merged"], true);
}

#[tokio::test]
async fn coordinator_skips_false_conditional_edges() {
    let bus = InMemoryA2ABus::new();
    bus.register_handler(endpoint("planner"), |envelope| async move {
        Ok(A2AResponse::completed(
            &envelope,
            "planner",
            json!({ "needs_review": false }),
        ))
    })
    .await
    .unwrap();
    bus.register_handler(endpoint("critic"), |_envelope| async move {
        panic!("critic should not run when the planner condition is false");
    })
    .await
    .unwrap();

    let swarm = Swarm::new(
        SwarmConfig::new("conditional-review"),
        SwarmGraph {
            start: "planner".to_string(),
            nodes: vec![
                node("planner", "planner", "planner"),
                node("critic", "critic", "critic"),
            ],
            edges: vec![SwarmEdge {
                from: "planner".to_string(),
                to: "critic".to_string(),
                condition: Some("output.needs_review == true".to_string()),
                metadata: json!({}),
            }],
        },
    )
    .unwrap();

    let run = SwarmCoordinator::new(bus)
        .run_swarm(swarm, json!({ "goal": "no review needed" }))
        .await
        .unwrap();

    assert_eq!(run.status, SwarmRunStatus::Completed);
    assert_eq!(run.state.completed_nodes, vec!["planner"]);
    assert_eq!(run.state.skipped_nodes, vec!["critic"]);
    assert!(run.events.iter().any(
        |event| matches!(event, SwarmEvent::NodeSkipped { node_id, .. } if node_id == "critic")
    ));
}

#[tokio::test]
async fn coordinator_retries_retryable_node_failures() {
    let attempts = Arc::new(AtomicUsize::new(0));
    let attempts_for_handler = attempts.clone();
    let bus = InMemoryA2ABus::new();
    bus.register_handler(endpoint("flaky"), move |envelope| {
        let attempts = attempts_for_handler.clone();
        async move {
            let attempt = attempts.fetch_add(1, Ordering::SeqCst) + 1;
            if attempt == 1 {
                return Ok(A2AResponse::failed(
                    &envelope,
                    "flaky",
                    A2AError::new("temporary_failure", "try again").retryable(true),
                ));
            }
            Ok(A2AResponse::completed(
                &envelope,
                "flaky",
                json!({ "attempt": attempt }),
            ))
        }
    })
    .await
    .unwrap();

    let retry_policy = RetryPolicy {
        max_attempts: 2,
        initial_backoff_ms: 0,
        ..RetryPolicy::default()
    };
    let mut flaky = node("flaky", "flaky", "implementer");
    flaky.retry_policy = Some(retry_policy);
    let swarm = Swarm::new(
        SwarmConfig::new("retry-review"),
        SwarmGraph {
            start: "flaky".to_string(),
            nodes: vec![flaky],
            edges: vec![],
        },
    )
    .unwrap();

    let run = SwarmCoordinator::new(bus)
        .run_swarm(swarm, json!({ "goal": "retry" }))
        .await
        .unwrap();

    assert_eq!(run.status, SwarmRunStatus::Completed);
    assert_eq!(attempts.load(Ordering::SeqCst), 2);
    assert_eq!(run.state.node_outputs["flaky"]["attempt"], 2);
    assert!(run
        .events
        .iter()
        .any(|event| matches!(event, SwarmEvent::NodeRetryScheduled { node_id, attempt, .. } if node_id == "flaky" && *attempt == 2)));
}

#[tokio::test]
async fn coordinator_runs_conditional_loop_until_node_visit_cap() {
    let visits = Arc::new(AtomicUsize::new(0));
    let visits_for_handler = visits.clone();
    let bus = InMemoryA2ABus::new();
    bus.register_handler(endpoint("worker"), move |envelope| {
        let visits = visits_for_handler.clone();
        async move {
            let visit = visits.fetch_add(1, Ordering::SeqCst) + 1;
            Ok(A2AResponse::completed(
                &envelope,
                "worker",
                json!({
                    "visit": visit,
                    "continue": visit < 3
                }),
            ))
        }
    })
    .await
    .unwrap();

    let mut config = SwarmConfig::new("conditional-loop");
    config.max_node_visits = 3;
    let swarm = Swarm::new(
        config,
        SwarmGraph {
            start: "worker".to_string(),
            nodes: vec![node("worker", "worker", "worker")],
            edges: vec![SwarmEdge {
                from: "worker".to_string(),
                to: "worker".to_string(),
                condition: Some("output.continue == true".to_string()),
                metadata: json!({}),
            }],
        },
    )
    .unwrap();

    let run = SwarmCoordinator::new(bus)
        .run_swarm(swarm, json!({ "goal": "bounded loop" }))
        .await
        .unwrap();

    assert_eq!(run.status, SwarmRunStatus::Completed);
    assert_eq!(visits.load(Ordering::SeqCst), 3);
    assert_eq!(run.state.node_outputs["worker"]["visit"], 3);
    let completed_events = run
        .events
        .iter()
        .filter(|event| matches!(event, SwarmEvent::NodeCompleted { node_id, .. } if node_id == "worker"))
        .count();
    assert_eq!(completed_events, 3);
}

#[tokio::test]
async fn coordinator_cancels_running_swarm() {
    let bus = InMemoryA2ABus::new();
    bus.register_handler(endpoint("slow"), |envelope| async move {
        tokio::time::sleep(Duration::from_secs(5)).await;
        Ok(A2AResponse::completed(
            &envelope,
            "slow",
            json!({ "late": true }),
        ))
    })
    .await
    .unwrap();

    let swarm = Swarm::new(
        SwarmConfig::new("cancel-review"),
        SwarmGraph {
            start: "slow".to_string(),
            nodes: vec![node("slow", "slow", "worker")],
            edges: vec![],
        },
    )
    .unwrap();
    let cancel_token = SwarmCancelToken::new();
    let cancel_for_task = cancel_token.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(20)).await;
        cancel_for_task.cancel();
    });

    let run = SwarmCoordinator::new(bus)
        .run_swarm_with_options(
            swarm,
            SwarmRunOptions::new(json!({ "goal": "cancel" })).with_cancel_token(cancel_token),
        )
        .await
        .unwrap();

    assert_eq!(run.status, SwarmRunStatus::Cancelled);
    assert!(run
        .events
        .iter()
        .any(|event| matches!(event, SwarmEvent::RunCancelled { .. })));
}
