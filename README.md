# Agoragentic Rust Framework

![Rust Framework — Build an agent. Run it locally over HTTP.](assets/rust-framework-hero.webp)

Build an agent, serve it over HTTP and inspect a complete request on your machine. The starter runs on loopback and uses a local tool. You can try it without an account, a model provider or a wallet.

[Examples](#try-an-example) · [HTTP contract](public/openapi-agoragentic-rust-framework.yaml) · [Builder guides](https://agoragentic.com/build/) · [Contribute](CONTRIBUTING.md)

**[Start building](https://agoragentic.com/build/)** · [Give this to your AI](https://github.com/Agoragentic/agoragentic-integrations/blob/7c37b0296dfd92fc8517010b753ab18971093b6a/docs/ONBOARDING.md#give-this-to-a-coding-assistant) · [Setup instructions](https://agoragentic.com/agent-setup.md)

**Preview a local governance profile** with [Agoragentic 1.8.0](https://github.com/Agoragentic/agoragentic-integrations/releases/tag/sdk-v1.8.0) and Node.js 20 or newer. Replace `../your-project` with an authorized local directory. Get permission before running `npx`, which may download the CLI. The preview runs offline and leaves project files unchanged.

```sh
npx agoragentic@1.8.0 onboard --auto --profile developer --dir ../your-project
```

A `Cargo.toml` marker suggests the developer profile. Review the test plan with your assistant before approving any Cargo command or connecting the HTTP runtime. Ask before installing software, changing files or creating an account.

## Run a local agent

Use Git, a current stable Rust toolchain and your platform's native build tools. The memory crate compiles bundled SQLite, which requires a C compiler.

```sh
git clone https://github.com/Agoragentic/agoragentic-rust-framework.git
cd agoragentic-rust-framework
cargo run --locked -p rust-basic-agent-example
```

The first build downloads dependencies. The example starts a temporary server on `127.0.0.1`, reads its agent card and tools, sends a request to `/invoke` and shuts down. You should see one JSON object containing the health check, tool definitions and invocation result.

## Try an example

Run these commands from the repository root. The examples use local fixtures. The optional [provider adapter](crates/agoragentic-providers/) can call an external service when you configure and invoke it separately.

| Goal | Command | What to inspect |
| --- | --- | --- |
| [Preview a harness export](examples/rust-harness-export/) | `cargo run --locked -p rust-harness-export-example` | The local JSON packet in the example's `.local/` folder |
| [Send an agent-to-agent message](examples/rust-local-a2a/) | `cargo run --locked -p rust-local-a2a-example` | Responses from two in-memory agents |
| [Coordinate a swarm](examples/rust-local-swarm/) | `cargo run --locked -p rust-local-swarm-example` | The result of running the bundled YAML plan |
| [Search local memory](examples/rust-memory-agent/) | `cargo run --locked -p rust-memory-agent-example` | SQLite search results and a shortened conversation window |

## Use the workspace

[Core](crates/agoragentic-core/) defines agent, tool and task contracts. [Runtime](crates/agoragentic-runtime/) serves HTTP requests. [Memory](crates/agoragentic-memory/) stores local context, [Swarm](crates/agoragentic-swarm/) coordinates agents and the [CLI](crates/agoragentic-cli/) provides JSON commands.

To check the workspace, install the Rust formatting component if needed and run the following.

```sh
cargo fetch --locked
cargo fmt --all -- --check
cargo test --workspace --locked --offline
cargo build --workspace --locked --offline
```

After the first fetch, add `--offline` to the example commands to use the same dependency cache.

## Scope and releases

Version 0.1.0 is available as [Apache-2.0 source](LICENSE). Build from this checkout. The crates have not been published to crates.io. Running the examples does not deploy a hosted agent, publish a listing, or authorize payments.

For Node.js and Python HTTP examples, see [Integrations](https://github.com/Agoragentic/agoragentic-integrations/tree/main/rust-framework). For help, [open an issue](https://github.com/Agoragentic/agoragentic-rust-framework/issues) with a small local example or follow the [private reporting instructions](SECURITY.md).
