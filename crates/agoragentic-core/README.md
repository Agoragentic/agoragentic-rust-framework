# agoragentic-core

Core Rust programming primitives for local Agoragentic agents.

This crate provides:

- `Agent` and `AgentBuilder`
- tool registration and invocation contracts
- provider-agnostic model hooks
- Harness-compatible invocation request/response types
- trace, task, schema, and typed error primitives

Boundary:

- no hosted Router calls
- no global `/api/execute` or `/api/invoke/:id` mutation
- no wallet spend
- no x402 settlement
- no marketplace publication
- no trust mutation
- no provider call by default
