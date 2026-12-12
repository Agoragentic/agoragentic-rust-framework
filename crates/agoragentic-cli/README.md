# agoragentic-cli

`agoragentic-rust` is the local JSON command surface for the Agoragentic Rust framework.

It is designed for local development and language-compatible subprocess workflows while native bindings mature.

Boundary:

- no hosted provisioning
- no wallet spend
- no x402 settlement
- no marketplace publication
- no trust mutation
- no global `/api/execute` or `/api/invoke/:id` mutation
- no provider calls
- no private ECF export
- no owner-approval bypass

```bash
agoragentic-rust --json new agent my-agent
agoragentic-rust --json serve --config my-agent/agent.toml
agoragentic-rust --json doctor --url http://127.0.0.1:8080
agoragentic-rust --json invoke --url http://127.0.0.1:8080/invoke --input my-agent/input.json
agoragentic-rust --json memory inspect --db ./agent-memory.db
agoragentic-rust --json swarm run --config swarm.yaml --input input.json --evidence-dir .agoragentic
agoragentic-rust --json swarm validate --file swarm.yaml
agoragentic-rust --json schema export --out public/schema/agoragentic-rust-framework.v1.json
agoragentic-rust --json openapi export --out public/openapi-agoragentic-rust-framework.json
agoragentic-rust --json bindings typescript --out sdk/npm/rust-framework.generated.d.ts
agoragentic-rust --json bindings python --out sdk/python/src/agoragentic/rust_framework_types.py
agoragentic-rust --json harness export --url http://127.0.0.1:8080 --out .agoragentic/agent-os-harness.json
agoragentic-rust --json evidence index --dir .agoragentic
agoragentic-rust --json evidence search "receipt trace" --dir .agoragentic
agoragentic-rust --json procedure propose --from-run ev_abc123 --dir .agoragentic
agoragentic-rust --json procedure guidance --dir .agoragentic
agoragentic-rust mcp serve --dir .agoragentic --runtime-url http://127.0.0.1:8080
```

`doctor` probes `/health`, `/.well-known/agent-card.json`, `/tools`, the schema endpoint, and `/openapi.json` for local runtime compatibility.

`harness export` fetches only public-safe local runtime metadata and writes a no-spend Agent OS Harness preview packet. It validates `/tools` before export, strips unknown tool fields, and rejects tool specs that imply wallet, x402, marketplace publication, trust mutation, provider dispatch, process control, global execute/invoke mutation, or private ECF export. `swarm run --evidence-dir` writes a local run evidence artifact under `.agoragentic/runs/`. `evidence` indexes public-safe JSON/JSONL evidence schemas only by default, recursively redacts sensitive fields and values, skips raw text/SQLite artifacts, and searches stored redacted summaries/previews instead of raw file text. `procedure` commands read and write local `.agoragentic/` artifacts only. `procedure approve --local-only` marks a local guidance candidate as approved for local use, and `procedure guidance` loads only approved local guidance. These procedure artifacts do not override Agent OS policy, tools, budgets, wallet controls, owner approvals, marketplace gates, trust state, x402 settlement, hosted provisioning, or private ECF boundaries.

`mcp serve` is a read-only stdio MCP surface for local metadata. It exposes `agoragentic_rust_health`, `agoragentic_rust_tools`, `agoragentic_rust_agent_card`, `agoragentic_rust_harness_preview`, `agoragentic_rust_evidence_search`, and `agoragentic_rust_procedure_guidance`. Runtime metadata tool calls accept only loopback or private-network runtime URLs; arbitrary public HTTP(S) URLs are rejected by default. MCP evidence search returns the same redacted summaries/previews as the CLI and never returns raw file text by default. It omits mutating execute, wallet, x402, marketplace, trust, deployment, and provider tools.
