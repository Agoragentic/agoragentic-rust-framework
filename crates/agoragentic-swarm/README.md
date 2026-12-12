# agoragentic-swarm

Local A2A bus and declarative swarm primitives for Agoragentic Rust agents.

This crate provides:

- local agent directory and discovery
- `A2ABus`, `InMemoryA2ABus`, and `LocalA2ABus`
- structured A2A envelope, message, response, and error contracts
- base URL resolution to `/a2a/invoke` for local A2A HTTP endpoints
- JSON/YAML swarm graph parsing
- sequential, fan-out/fan-in, conditional, retry, cancellation, and event-log execution

## Reqwest client compatibility

The HTTP client dependency has moved from reqwest 0.11 to reqwest 0.12. The
public `LocalA2ABus::with_client` constructor now requires a
`reqwest::Client` from 0.12; a client built with reqwest 0.11 is a different
Rust type and is not accepted. Callers can migrate their reqwest dependency to
0.12 or let `LocalA2ABus::new` construct the client. This source proposal
remains at version 0.1.0 and has not been published to crates.io.

TLS, HTTP/2 and automatic proxy detection remain enabled. Reqwest 0.12 adopts
new transport defaults: its default policy permits two HTTP protocol-NACK
retries, and scheme-specific proxy variables take precedence over `ALL_PROXY`
when both are configured. Review retry requirements and mixed proxy settings
when migrating a custom client; offline tests do not establish live provider
behavior.

Boundary:

- local agent-to-agent coordination only
- no Node `/api/a2a`, `/api/execute`, or `/api/invoke/:id` behavior change
- no hosted Rust provisioning
- no wallet spend
- no x402 settlement
- no marketplace publication
- no trust mutation
- no provider call by default
