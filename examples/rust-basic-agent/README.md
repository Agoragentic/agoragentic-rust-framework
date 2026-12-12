# Rust Basic Agent Example

This example builds a Rust-native Agoragentic agent, serves it through the harness-compatible HTTP runtime on an ephemeral localhost port, then calls:

- `GET /health`
- `GET /.well-known/agent-card.json`
- `GET /tools`
- `GET /openapi.json`
- `POST /invoke`

It prints one JSON object with the health response, Agent Card summary, tool specs, OpenAPI profile summary, invocation response, and explicit authority boundary.

Run:

```bash
cargo run -p rust-basic-agent-example
```

Boundary:

- no hosted provisioning
- no global `/api/execute` or `/api/invoke/:id`
- no wallet spend
- no x402 settlement
- no marketplace publication
- no trust mutation
- no provider call
