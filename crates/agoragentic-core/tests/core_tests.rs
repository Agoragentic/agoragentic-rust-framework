use agoragentic_core::agent::{
    Agent, EmbeddingRequest, EmbeddingResponse, ModelProvider, ModelRequest, ModelResponse,
};
use agoragentic_core::contracts::{
    InvocationContext, InvocationLimits, InvocationRequest, InvocationStatus,
};
use agoragentic_core::errors::AgentError;
use agoragentic_core::schema::SchemaExport;
use agoragentic_core::trace::TraceContext;
use async_trait::async_trait;
use serde_json::json;
use std::sync::Arc;

struct MockModelProvider {
    reply: String,
}

#[async_trait]
impl ModelProvider for MockModelProvider {
    async fn complete(&self, _request: ModelRequest) -> Result<ModelResponse, AgentError> {
        Ok(ModelResponse {
            text: self.reply.clone(),
        })
    }

    async fn embed(&self, _request: EmbeddingRequest) -> Result<EmbeddingResponse, AgentError> {
        Ok(EmbeddingResponse {
            embedding: vec![0.1, 0.2, 0.3],
        })
    }
}

#[test]
fn test_serde_round_trip() {
    let trace = TraceContext::new().with_parent("parent_id".to_string());
    let req = InvocationRequest {
        request_id: "req_123".to_string(),
        agent_id: "researcher".to_string(),
        task: "summarize".to_string(),
        input: json!({ "text": "hello" }),
        context: InvocationContext {
            messages: vec![],
            memory_refs: vec![],
            receipt_refs: vec![],
        },
        trace: trace.clone(),
        limits: InvocationLimits::default(),
    };

    let serialized = serde_json::to_string(&req).expect("Failed to serialize request");
    let deserialized: InvocationRequest =
        serde_json::from_str(&serialized).expect("Failed to deserialize request");

    assert_eq!(deserialized.request_id, req.request_id);
    assert_eq!(deserialized.agent_id, req.agent_id);
    assert_eq!(deserialized.task, req.task);
    assert_eq!(deserialized.input, req.input);
    assert_eq!(deserialized.trace, req.trace);
}

#[tokio::test]
async fn test_tool_registration_and_invocation() {
    let agent = Agent::builder("researcher")
        .description("Test agent")
        .tool_fn("add", "Add two numbers", |call| async move {
            let a = call.input.get("a").and_then(|v| v.as_i64()).unwrap_or(0);
            let b = call.input.get("b").and_then(|v| v.as_i64()).unwrap_or(0);
            Ok(json!({ "result": a + b }))
        })
        .build()
        .expect("Failed to build agent");

    let req = InvocationRequest {
        request_id: "req_1".to_string(),
        agent_id: "researcher".to_string(),
        task: "add".to_string(),
        input: json!({ "tool_name": "add", "tool_input": { "a": 5, "b": 10 } }),
        context: InvocationContext {
            messages: vec![],
            memory_refs: vec![],
            receipt_refs: vec![],
        },
        trace: TraceContext::new(),
        limits: InvocationLimits::default(),
    };

    use agoragentic_core::agent::AgentRunner;
    let res = agent.invoke(req).await.expect("Failed to invoke agent");
    assert_eq!(res.status, InvocationStatus::Completed);
    assert_eq!(res.output, Some(json!({ "result": 15 })));
    assert!(res.error.is_none());
}

#[tokio::test]
async fn test_duplicate_tool_name_rejection() {
    let builder = Agent::builder("researcher")
        .try_tool_fn("test", "first tool", |_| async { Ok(json!({})) })
        .expect("Failed to register first");

    let res = builder.try_tool_fn("test", "duplicate tool", |_| async { Ok(json!({})) });
    assert!(res.is_err());
    if let Err(err) = res {
        assert!(matches!(err, AgentError::DuplicateTool(_)));
        assert_eq!(err.code(), "duplicate_tool_error");
    }
}

#[tokio::test]
async fn test_missing_tool_error() {
    let agent = Agent::builder("researcher")
        .build()
        .expect("Failed to build agent");

    let req = InvocationRequest {
        request_id: "req_2".to_string(),
        agent_id: "researcher".to_string(),
        task: "add".to_string(),
        input: json!({ "tool_name": "add", "tool_input": {} }),
        context: InvocationContext {
            messages: vec![],
            memory_refs: vec![],
            receipt_refs: vec![],
        },
        trace: TraceContext::new(),
        limits: InvocationLimits::default(),
    };

    use agoragentic_core::agent::AgentRunner;
    let res = agent.invoke(req).await.expect("Failed to invoke agent");
    assert_eq!(res.status, InvocationStatus::Failed);
    assert!(res.output.is_none());
    assert!(res.error.is_some());
    if let Some(err) = res.error {
        assert!(matches!(err, AgentError::NotFound(_)));
        assert_eq!(err.code(), "not_found");
    }
}

#[tokio::test]
async fn test_model_provider_invocation() {
    let mock_provider = Arc::new(MockModelProvider {
        reply: "Summary details".to_string(),
    });

    let agent = Agent::builder("summarizer")
        .provider(mock_provider)
        .build()
        .expect("Failed to build agent");

    let trace = TraceContext::new();
    let req = InvocationRequest {
        request_id: "req_3".to_string(),
        agent_id: "summarizer".to_string(),
        task: "summarize".to_string(),
        input: json!({ "text": "test" }),
        context: InvocationContext {
            messages: vec![],
            memory_refs: vec![],
            receipt_refs: vec![],
        },
        trace: trace.clone(),
        limits: InvocationLimits::default(),
    };

    use agoragentic_core::agent::AgentRunner;
    let res = agent.invoke(req).await.expect("Failed to invoke agent");
    assert_eq!(res.status, InvocationStatus::Completed);
    assert_eq!(res.output, Some(json!("Summary details")));
    assert_eq!(res.trace.trace_id, trace.trace_id);
}

#[test]
fn test_schema_export() {
    let schema = TraceContext::export_schema();
    assert_eq!(
        schema.get("title").and_then(|v| v.as_str()),
        Some("TraceContext")
    );
    assert!(schema.get("properties").is_some());
}
