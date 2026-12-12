# Rust Local Swarm Example

This example runs a declarative local swarm from `swarm.yaml` and `input.json`.

The graph uses three local in-memory handlers:

- planner
- implementer
- critic

It prints one JSON object with the parsed config path, input, run output, and explicit authority boundary.

Run:

```bash
cargo run -p rust-local-swarm-example
```

Boundary:

- local in-memory A2A only
- no hosted Router calls
- no global `/api/execute` or `/api/invoke/:id`
- no wallet spend
- no x402 settlement
- no marketplace publication
- no trust mutation
- no provider call
