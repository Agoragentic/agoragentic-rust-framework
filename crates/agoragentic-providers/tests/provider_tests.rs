use agoragentic_core::{EmbeddingRequest, ModelProvider, ModelRequest};
use agoragentic_providers::{
    build_messages_body, parse_message_response, parse_sse_text_delta, AnthropicConfig,
    AnthropicProvider, DEFAULT_MODEL,
};
use serde_json::json;

#[test]
fn builds_messages_body_with_defaults() {
    let config = AnthropicConfig::new("test-key");
    let req = ModelRequest {
        prompt: "Hello".into(),
        max_tokens: None,
        temperature: None,
    };
    let body = build_messages_body(&config, &req, false);
    assert_eq!(body["model"], DEFAULT_MODEL);
    assert_eq!(body["messages"][0]["role"], "user");
    assert_eq!(body["messages"][0]["content"], "Hello");
    assert!(body.get("stream").is_none());
}

#[test]
fn builds_streaming_body_with_overrides() {
    let config = AnthropicConfig::new("k")
        .with_model("claude-test")
        .with_max_tokens(7);
    let req = ModelRequest {
        prompt: "x".into(),
        max_tokens: Some(99),
        temperature: Some(0.5),
    };
    let body = build_messages_body(&config, &req, true);
    assert_eq!(body["model"], "claude-test");
    assert_eq!(body["max_tokens"], 99); // request max_tokens overrides config
    assert_eq!(body["temperature"], 0.5);
    assert_eq!(body["stream"], true);
}

#[test]
fn parses_text_blocks_from_response() {
    let value = json!({
        "content": [
            { "type": "text", "text": "Hello " },
            { "type": "tool_use", "name": "x" },
            { "type": "text", "text": "world" }
        ]
    });
    let res = parse_message_response(&value).unwrap();
    assert_eq!(res.text, "Hello world");
}

#[test]
fn parse_response_errors_without_content() {
    let value = json!({ "error": "nope" });
    assert!(parse_message_response(&value).is_err());
}

#[test]
fn parses_sse_text_deltas_only() {
    let line = r#"data: {"type":"content_block_delta","delta":{"type":"text_delta","text":"Hi"}}"#;
    assert_eq!(parse_sse_text_delta(line).as_deref(), Some("Hi"));
    assert_eq!(
        parse_sse_text_delta(r#"data: {"type":"message_start"}"#),
        None
    );
    assert_eq!(parse_sse_text_delta("data: [DONE]"), None);
    assert_eq!(parse_sse_text_delta(": ping"), None);
    assert_eq!(parse_sse_text_delta("event: content_block_delta"), None);
}

#[test]
fn config_from_env_reads_model_override() {
    std::env::set_var("ANTHROPIC_API_KEY", "k");
    std::env::set_var("ANTHROPIC_MODEL", "claude-custom");
    let config = AnthropicConfig::from_env().unwrap();
    assert_eq!(config.model, "claude-custom");
    assert_eq!(config.api_key, "k");
    std::env::remove_var("ANTHROPIC_MODEL");
    std::env::remove_var("ANTHROPIC_API_KEY");
}

#[tokio::test]
async fn embed_is_unsupported() {
    let provider = AnthropicProvider::new(AnthropicConfig::new("k"));
    let result = provider.embed(EmbeddingRequest { text: "x".into() }).await;
    assert!(result.is_err());
}
