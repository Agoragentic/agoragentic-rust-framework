# agoragentic-memory

Local cognitive memory primitives for Agoragentic Rust agents.

This crate provides:

- SQLite-backed memory storage
- deterministic record identifiers
- namespace/key/tag/metadata storage
- local text search
- deterministic embedding hooks for tests
- conversation memory and context-window pruning

Boundary:

- local SQLite only
- no Agent OS governed learning-memory mutation
- no HTTP memory route
- no external vector database
- no model download
- no wallet spend
- no x402 settlement
- no marketplace publication
- no trust mutation
