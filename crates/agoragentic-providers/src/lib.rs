//! Model provider integrations for the Agoragentic Rust agent framework.
//!
//! Ships the Anthropic (Claude) provider, which implements the core
//! [`ModelProvider`] trait against the Anthropic Messages API and adds optional
//! token streaming via [`AnthropicProvider::complete_streaming`].
//!
//! Request-building, response-parsing, and SSE delta-parsing are pure functions
//! ([`build_messages_body`], [`parse_message_response`], [`parse_sse_text_delta`])
//! so the wire contract is tested without network access. The thin HTTP layer
//! only calls the model API — it performs no wallet, x402, marketplace, trust,
//! or provisioning actions.

use agoragentic_core::{
    AgentError, EmbeddingRequest, EmbeddingResponse, ModelProvider, ModelRequest, ModelResponse,
    Result,
};
use async_trait::async_trait;
use serde_json::{json, Value};

/// Default Claude model used when none is configured. Override per deployment.
pub const DEFAULT_MODEL: &str = "claude-sonnet-4-6";
pub const DEFAULT_BASE_URL: &str = "https://api.anthropic.com";
pub const ANTHROPIC_VERSION: &str = "2023-06-01";
pub const DEFAULT_MAX_TOKENS: u64 = 1024;

/// Configuration for the Anthropic provider.
#[derive(Debug, Clone)]
pub struct AnthropicConfig {
    pub api_key: String,
    pub model: String,
    pub max_tokens: u64,
    pub base_url: String,
}

impl AnthropicConfig {
    pub fn new(api_key: impl Into<String>) -> Self {
        Self {
            api_key: api_key.into(),
            model: DEFAULT_MODEL.to_string(),
            max_tokens: DEFAULT_MAX_TOKENS,
            base_url: DEFAULT_BASE_URL.to_string(),
        }
    }

    /// Builds config from the environment: `ANTHROPIC_API_KEY` (required),
    /// `ANTHROPIC_MODEL` and `ANTHROPIC_BASE_URL` (optional).
    pub fn from_env() -> Result<Self> {
        let api_key = std::env::var("ANTHROPIC_API_KEY")
            .map_err(|_| AgentError::Provider("ANTHROPIC_API_KEY is not set".to_string()))?;
        let mut config = Self::new(api_key);
        if let Ok(model) = std::env::var("ANTHROPIC_MODEL") {
            if !model.trim().is_empty() {
                config.model = model;
            }
        }
        if let Ok(base) = std::env::var("ANTHROPIC_BASE_URL") {
            if !base.trim().is_empty() {
                config.base_url = base;
            }
        }
        Ok(config)
    }

    pub fn with_model(mut self, model: impl Into<String>) -> Self {
        self.model = model.into();
        self
    }

    pub fn with_max_tokens(mut self, max_tokens: u64) -> Self {
        self.max_tokens = max_tokens;
        self
    }
}

/// Anthropic Messages API model provider.
pub struct AnthropicProvider {
    config: AnthropicConfig,
    http: reqwest::Client,
}

impl AnthropicProvider {
    pub fn new(config: AnthropicConfig) -> Self {
        Self {
            config,
            http: reqwest::Client::new(),
        }
    }

    pub fn from_env() -> Result<Self> {
        Ok(Self::new(AnthropicConfig::from_env()?))
    }

    pub fn config(&self) -> &AnthropicConfig {
        &self.config
    }

    fn messages_url(&self) -> String {
        format!("{}/v1/messages", self.config.base_url.trim_end_matches('/'))
    }

    /// Streams a completion, invoking `on_token` for each text delta and
    /// returning the full accumulated response.
    pub async fn complete_streaming<F>(
        &self,
        request: ModelRequest,
        mut on_token: F,
    ) -> Result<ModelResponse>
    where
        F: FnMut(&str) + Send,
    {
        use futures_util::StreamExt;

        let body = build_messages_body(&self.config, &request, true);
        let response = self
            .http
            .post(self.messages_url())
            .header("x-api-key", &self.config.api_key)
            .header("anthropic-version", ANTHROPIC_VERSION)
            .header("content-type", "application/json")
            .json(&body)
            .send()
            .await
            .map_err(|e| AgentError::Provider(format!("request failed: {e}")))?;

        if !response.status().is_success() {
            let status = response.status();
            let text = response.text().await.unwrap_or_default();
            return Err(AgentError::Provider(format!(
                "Anthropic API error {status}: {}",
                truncate(&text, 500)
            )));
        }

        let mut stream = response.bytes_stream();
        let mut buffer: Vec<u8> = Vec::new();
        let mut text = String::new();
        while let Some(chunk) = stream.next().await {
            let chunk = chunk.map_err(|e| AgentError::Provider(format!("stream error: {e}")))?;
            buffer.extend_from_slice(&chunk);
            // A full SSE line ends at '\n' and holds a complete JSON frame, so
            // decoding per line avoids splitting a multibyte char across chunks.
            while let Some(pos) = buffer.iter().position(|&b| b == b'\n') {
                let line_bytes: Vec<u8> = buffer.drain(..=pos).collect();
                let line = String::from_utf8_lossy(&line_bytes);
                if let Some(delta) = parse_sse_text_delta(line.trim()) {
                    on_token(&delta);
                    text.push_str(&delta);
                }
            }
        }
        Ok(ModelResponse { text })
    }
}

#[async_trait]
impl ModelProvider for AnthropicProvider {
    async fn complete(&self, request: ModelRequest) -> Result<ModelResponse> {
        let body = build_messages_body(&self.config, &request, false);
        let response = self
            .http
            .post(self.messages_url())
            .header("x-api-key", &self.config.api_key)
            .header("anthropic-version", ANTHROPIC_VERSION)
            .header("content-type", "application/json")
            .json(&body)
            .send()
            .await
            .map_err(|e| AgentError::Provider(format!("request failed: {e}")))?;

        if !response.status().is_success() {
            let status = response.status();
            let text = response.text().await.unwrap_or_default();
            return Err(AgentError::Provider(format!(
                "Anthropic API error {status}: {}",
                truncate(&text, 500)
            )));
        }

        let value: Value = response
            .json()
            .await
            .map_err(|e| AgentError::Provider(format!("invalid JSON response: {e}")))?;
        parse_message_response(&value)
    }

    async fn embed(&self, _request: EmbeddingRequest) -> Result<EmbeddingResponse> {
        Err(AgentError::Provider(
            "Anthropic provider does not offer embeddings; use a local embedding provider"
                .to_string(),
        ))
    }
}

/// Builds the Anthropic Messages API request body (pure, testable).
pub fn build_messages_body(
    config: &AnthropicConfig,
    request: &ModelRequest,
    stream: bool,
) -> Value {
    let mut body = json!({
        "model": config.model,
        "max_tokens": request.max_tokens.unwrap_or(config.max_tokens),
        "messages": [
            { "role": "user", "content": request.prompt }
        ],
    });
    if let Some(temperature) = request.temperature {
        body["temperature"] = json!(temperature);
    }
    if stream {
        body["stream"] = json!(true);
    }
    body
}

/// Concatenates the text blocks of an Anthropic Messages response (pure, testable).
pub fn parse_message_response(value: &Value) -> Result<ModelResponse> {
    let content = value
        .get("content")
        .and_then(|c| c.as_array())
        .ok_or_else(|| AgentError::Provider("response missing content array".to_string()))?;
    let mut text = String::new();
    for block in content {
        if block.get("type").and_then(|t| t.as_str()) == Some("text") {
            if let Some(part) = block.get("text").and_then(|t| t.as_str()) {
                text.push_str(part);
            }
        }
    }
    Ok(ModelResponse { text })
}

/// Parses one SSE line, returning the text delta if it is a `text_delta`
/// inside a `content_block_delta` event (pure, testable).
pub fn parse_sse_text_delta(line: &str) -> Option<String> {
    let data = line.strip_prefix("data:")?.trim();
    if data.is_empty() || data == "[DONE]" {
        return None;
    }
    let value: Value = serde_json::from_str(data).ok()?;
    if value.get("type").and_then(|t| t.as_str()) != Some("content_block_delta") {
        return None;
    }
    let delta = value.get("delta")?;
    if delta.get("type").and_then(|t| t.as_str()) != Some("text_delta") {
        return None;
    }
    delta
        .get("text")
        .and_then(|t| t.as_str())
        .map(|s| s.to_string())
}

fn truncate(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        text.to_string()
    } else {
        let mut out: String = text.chars().take(max_chars).collect();
        out.push_str("...");
        out
    }
}
