use crate::message::{A2AEnvelope, A2AResponse};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum SwarmEvent {
    AgentRegistered {
        agent_id: String,
    },
    RunStarted {
        run_id: String,
        swarm_name: String,
    },
    RunCompleted {
        run_id: String,
    },
    RunFailed {
        run_id: String,
        error: String,
    },
    MessageSent {
        envelope: A2AEnvelope,
    },
    MessageCompleted {
        response: A2AResponse,
    },
    NodeStarted {
        run_id: String,
        node_id: String,
    },
    NodeCompleted {
        run_id: String,
        node_id: String,
        output: Value,
    },
    NodeFailed {
        run_id: String,
        node_id: String,
        error: String,
    },
    NodeRetryScheduled {
        run_id: String,
        node_id: String,
        attempt: u32,
        error: String,
    },
    NodeSkipped {
        run_id: String,
        node_id: String,
        reason: String,
    },
    RunCancelled {
        run_id: String,
        reason: String,
    },
}
