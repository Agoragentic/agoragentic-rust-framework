use crate::trace::TraceContext;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum InvocationStatus {
    Accepted,
    Running,
    Completed,
    Failed,
    Blocked,
    Cancelled,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, JsonSchema)]
pub struct ReceiptRef {
    pub receipt_id: String,
    pub vendor_id: String,
    pub amount_usdc: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default, JsonSchema)]
pub struct InvocationContext {
    pub messages: Vec<Value>,
    pub memory_refs: Vec<String>,
    pub receipt_refs: Vec<ReceiptRef>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, JsonSchema)]
pub struct InvocationLimits {
    #[serde(default = "default_timeout_ms")]
    pub timeout_ms: u64,
    #[serde(default = "default_max_tokens")]
    pub max_tokens: u64,
    #[serde(default = "default_max_cost_usdc")]
    pub max_cost_usdc: String,
}

fn default_timeout_ms() -> u64 {
    30_000
}

fn default_max_tokens() -> u64 {
    8_000
}

fn default_max_cost_usdc() -> String {
    "0".to_string()
}

impl Default for InvocationLimits {
    fn default() -> Self {
        Self {
            timeout_ms: default_timeout_ms(),
            max_tokens: default_max_tokens(),
            max_cost_usdc: default_max_cost_usdc(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct InvocationRequest {
    pub request_id: String,
    pub agent_id: String,
    pub task: String,
    pub input: Value,
    #[serde(default)]
    pub context: InvocationContext,
    #[serde(default)]
    pub trace: TraceContext,
    #[serde(default)]
    pub limits: InvocationLimits,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct InvocationResponse {
    pub request_id: String,
    pub agent_id: String,
    pub status: InvocationStatus,
    pub output: Option<Value>,
    pub tool_calls: Vec<Value>,
    pub memory_refs: Vec<String>,
    pub events: Vec<Value>,
    pub error: Option<crate::errors::AgentError>,
    pub trace: TraceContext,
}
