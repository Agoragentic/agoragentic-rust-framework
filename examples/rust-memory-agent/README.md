# Rust Memory Agent Example

This example shows the local-only `agoragentic-memory` crate:

- opens a SQLite memory file under `examples/rust-memory-agent/.local/`
- writes two durable records
- runs text and deterministic embedding search
- builds a pruned conversation context window
- prints JSON to stdout

It does not call providers, download models, expose HTTP memory routes, publish marketplace listings, spend wallet funds, or activate x402 settlement.

Run:

```bash
cargo run -p rust-memory-agent-example
```
