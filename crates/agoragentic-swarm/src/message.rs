use agoragentic_core::TraceContext;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::time::Duration;
use uuid::Uuid;

fn default_metadata() -> Value {
    Value::Object(Map::new())
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct A2AMessage {
    pub role: String,
    pub task: String,
    pub input: Value,
    #[serde(default)]
    pub text: Option<String>,
}

impl A2AMessage {
    pub fn task(task: impl Into<String>, input: Value) -> Self {
        Self {
            role: "user".to_string(),
            task: task.into(),
            input,
            text: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct A2AEnvelope {
    pub task_id: String,
    pub from_agent_id: String,
    pub to_agent_id: String,
    pub trace: TraceContext,
    pub message: A2AMessage,
    #[serde(default = "default_metadata")]
    pub metadata: Value,
}

impl A2AEnvelope {
    pub fn new(
        from_agent_id: impl Into<String>,
        to_agent_id: impl Into<String>,
        message: A2AMessage,
    ) -> Self {
        Self {
            task_id: Uuid::new_v4().to_string(),
            from_agent_id: from_agent_id.into(),
            to_agent_id: to_agent_id.into(),
            trace: TraceContext::new(),
            message,
            metadata: default_metadata(),
        }
    }

    pub fn with_task_id(mut self, task_id: impl Into<String>) -> Self {
        self.task_id = task_id.into();
        self
    }

    pub fn with_trace(mut self, trace: TraceContext) -> Self {
        self.trace = trace;
        self
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum A2AResponseStatus {
    Completed,
    Failed,
    TimedOut,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct A2AError {
    pub code: String,
    pub message: String,
    #[serde(default)]
    pub retryable: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub details: Option<Value>,
}

impl A2AError {
    pub fn new(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
            retryable: false,
            details: None,
        }
    }

    pub fn retryable(mut self, retryable: bool) -> Self {
        self.retryable = retryable;
        self
    }

    pub fn with_details(mut self, details: Value) -> Self {
        self.details = Some(details);
        self
    }

    pub fn agent_unavailable(agent_id: &str) -> Self {
        Self::new(
            "agent_unavailable",
            format!("Agent '{}' is not available on the local A2A bus", agent_id),
        )
        .retryable(true)
    }

    pub fn timeout(agent_id: &str, timeout: Duration) -> Self {
        Self::new(
            "timeout",
            format!(
                "Agent '{}' did not respond within {}ms",
                agent_id,
                timeout.as_millis()
            ),
        )
        .retryable(true)
    }

    pub fn invalid_response(message: impl Into<String>) -> Self {
        Self::new("invalid_response", message)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct A2AResponse {
    pub task_id: String,
    pub agent_id: String,
    pub status: A2AResponseStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub output: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<A2AError>,
    pub trace: TraceContext,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<u64>,
    #[serde(default = "default_metadata")]
    pub metadata: Value,
}

impl A2AResponse {
    pub fn completed(envelope: &A2AEnvelope, agent_id: impl Into<String>, output: Value) -> Self {
        Self {
            task_id: envelope.task_id.clone(),
            agent_id: agent_id.into(),
            status: A2AResponseStatus::Completed,
            output: Some(output),
            error: None,
            trace: envelope.trace.clone(),
            duration_ms: None,
            metadata: default_metadata(),
        }
    }

    pub fn failed(envelope: &A2AEnvelope, agent_id: impl Into<String>, error: A2AError) -> Self {
        Self {
            task_id: envelope.task_id.clone(),
            agent_id: agent_id.into(),
            status: A2AResponseStatus::Failed,
            output: None,
            error: Some(error),
            trace: envelope.trace.clone(),
            duration_ms: None,
            metadata: default_metadata(),
        }
    }

    pub fn timed_out(
        envelope: &A2AEnvelope,
        agent_id: impl Into<String>,
        timeout: Duration,
    ) -> Self {
        Self {
            task_id: envelope.task_id.clone(),
            agent_id: agent_id.into(),
            status: A2AResponseStatus::TimedOut,
            output: None,
            error: Some(A2AError::timeout(&envelope.to_agent_id, timeout)),
            trace: envelope.trace.clone(),
            duration_ms: Some(timeout.as_millis().try_into().unwrap_or(u64::MAX)),
            metadata: default_metadata(),
        }
    }

    pub fn with_duration(mut self, duration: Duration) -> Self {
        self.duration_ms = Some(duration.as_millis().try_into().unwrap_or(u64::MAX));
        self
    }
}
