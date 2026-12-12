use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Error, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "type", content = "message")]
pub enum AgentError {
    #[error("Serialization failure: {0}")]
    Serialization(String),

    #[error("Tool execution failed: {0}")]
    Tool(String),

    #[error("Duplicate tool registered: {0}")]
    DuplicateTool(String),

    #[error("Model provider error: {0}")]
    Provider(String),

    #[error("Invalid request payload: {0}")]
    InvalidRequest(String),

    #[error("Resource not found: {0}")]
    NotFound(String),

    #[error("Policy violation: {0}")]
    PolicyBlocked(String),

    #[error("Internal runtime error: {0}")]
    Runtime(String),
}

impl AgentError {
    pub fn code(&self) -> &'static str {
        match self {
            AgentError::Serialization(_) => "serialization_error",
            AgentError::Tool(_) => "tool_error",
            AgentError::DuplicateTool(_) => "duplicate_tool_error",
            AgentError::Provider(_) => "provider_error",
            AgentError::InvalidRequest(_) => "invalid_request",
            AgentError::NotFound(_) => "not_found",
            AgentError::PolicyBlocked(_) => "policy_blocked",
            AgentError::Runtime(_) => "runtime_error",
        }
    }
}

pub type Result<T> = std::result::Result<T, AgentError>;
