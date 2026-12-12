# Rust Local A2A Example

This example runs two local in-memory agents through the Rust A2A bus:

- planner
- critic

It prints one JSON object with registered local agents, the planner response, the critic response, and an explicit authority boundary.

Run:

```bash
cargo run -p rust-local-a2a-example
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
