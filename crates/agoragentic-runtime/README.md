# agoragentic-runtime

Harness-compatible HTTP runtime for local or self-hosted Agoragentic Rust agents.

This crate serves:

- `GET /health`
- `GET /.well-known/agent-card.json`
- `GET /tools`
- `POST /invoke`
- `POST /a2a/invoke`
- `GET /schema/agoragentic-rust-framework.json`
- `GET /openapi.json`

Boundary:

- local/self-hosted HTTP and JSON only
- no hosted Rust provisioning
- no global `/api/execute` or `/api/invoke/:id` mutation
- no wallet spend
- no x402 settlement
- no marketplace publication
- no trust mutation
- no provider call by default
