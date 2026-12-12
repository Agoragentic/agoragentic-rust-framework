//! Core primitives for local Agoragentic Rust agents.
//!
//! This crate is transport-agnostic. It defines the agent, tool, task, trace,
//! invocation, model-provider, and memory-provider contracts used by the local
//! HTTP runtime, CLI, memory, and swarm crates.
//!
//! ```no_run
//! use agoragentic_core::{Agent, ToolCall};
//! use serde_json::json;
//!
//! # async fn build() -> agoragentic_core::Result<Agent> {
//! let agent = Agent::builder("researcher")
//!     .description("Local research helper")
//!     .try_tool_fn("echo", "Echo input locally.", |call: ToolCall| async move {
//!         Ok(json!({ "echo": call.input, "local_only": true }))
//!     })?
//!     .build()?;
//! # Ok(agent)
//! # }
//! ```
//!
//! The first supported external boundary is HTTP/JSON plus JSON Schema,
//! OpenAPI, TypeScript declarations, Python models, and CLI JSON I/O. The core
//! crate grants no hosted provisioning, wallet spend, x402 settlement,
//! marketplace publication, trust mutation, provider dispatch, or private ECF
//! export authority.

pub mod agent;
pub mod contracts;
pub mod errors;
pub mod schema;
pub mod task;
pub mod tool;
pub mod trace;

// Re-export key types at crate root for ease of use
pub use agent::{
    Agent, AgentBuilder, AgentConfig, AgentId, AgentRunner, EmbeddingRequest, EmbeddingResponse,
    MemoryProvider, ModelProvider, ModelRequest, ModelResponse,
};
pub use contracts::{
    InvocationContext, InvocationLimits, InvocationRequest, InvocationResponse, InvocationStatus,
    ReceiptRef,
};
pub use errors::{AgentError, Result};
pub use schema::SchemaExport;
pub use task::{Task, TaskId, TaskInput, TaskOutput};
pub use tool::{FnToolHandler, Tool, ToolCall, ToolHandler, ToolResult, ToolSideEffects, ToolSpec};
pub use trace::TraceContext;
