# agoragentic-providers

Model provider integrations for the Agoragentic Rust agent framework.

Currently ships the **Anthropic (Claude)** provider, implementing the core
`ModelProvider` trait against the Anthropic Messages API with optional token
streaming.

```rust
use agoragentic_core::{ModelProvider, ModelRequest};
use agoragentic_providers::{AnthropicConfig, AnthropicProvider};

async fn run() -> agoragentic_core::Result<()> {
    let provider = AnthropicProvider::from_env()?; // reads ANTHROPIC_API_KEY
    let res = provider
        .complete(ModelRequest {
            prompt: "Say hello".into(),
            max_tokens: Some(64),
            temperature: None,
        })
        .await?;
    println!("{}", res.text);
    Ok(())
}
```

Streaming:

```rust
provider
    .complete_streaming(request, |token| print!("{token}"))
    .await?;
```

## Configuration

- `ANTHROPIC_API_KEY` (required)
- `ANTHROPIC_MODEL` (optional; defaults to a current Claude model)
- `ANTHROPIC_BASE_URL` (optional)

## Boundary

Provider calls occur only when an application explicitly constructs and invokes
the adapter with credentials. Release validation and the test suite make no
provider calls. The crate grants:

- no wallet spend
- no x402 settlement
- no marketplace publication
- no trust mutation
- no hosted provisioning

Request-building, response-parsing, and SSE parsing are pure functions covered
by offline tests; no network access is required to run the test suite.
