# Rust Harness Export Example

This example starts a local Rust agent runtime, fetches public-safe runtime metadata, writes a local Agent OS Harness preview packet, validates the no-spend boundary, and prints a JSON summary.

Run:

```bash
cargo run -p rust-harness-export-example
```

The generated packet is written to:

```text
examples/rust-harness-export/.local/agent-os-harness.json
```

Boundary:

- no hosted provisioning
- no global `/api/execute` or `/api/invoke/:id`
- no wallet spend
- no x402 settlement
- no marketplace publication
- no trust mutation
- no provider call
- no private ECF export
- no raw prompt, raw tool output, raw receipt, wallet-private data, payment payload, or local SQLite memory export
