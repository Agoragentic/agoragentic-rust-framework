use agoragentic_core::{Agent, ToolCall};
use agoragentic_memory::{MemorySearch, MemoryStore, SqliteMemory};
use agoragentic_providers::AnthropicProvider;
use agoragentic_runtime::{framework_openapi_json, framework_schema_json, serve, RuntimeConfig};
use agoragentic_swarm::{AgentEndpoint, InMemoryA2ABus, Swarm, SwarmCoordinator, SwarmRunOptions};
use clap::{Parser, Subcommand};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeSet, HashSet};
use std::fs;
use std::io::{self, BufRead, Write};
use std::net::{IpAddr, SocketAddr};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

const TYPESCRIPT_BINDINGS: &str = include_str!("generated/rust-framework.generated.d.ts");
const PYTHON_BINDINGS: &str = include_str!("generated/rust_framework_types.py");
const PROCEDURE_CANDIDATE_SCHEMA: &str = "agoragentic.rust.procedure-candidate.v1";
const REDACTED_EVIDENCE_VALUE: &str = "[redacted-public-safe-evidence]";

type CliResult<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

#[derive(Parser, Debug)]
#[command(name = "agoragentic-rust")]
#[command(about = "Local CLI for Agoragentic Rust framework runtimes")]
struct Cli {
    #[arg(long, global = true, help = "Emit machine-readable JSON output")]
    json: bool,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand, Debug)]
enum Command {
    New {
        #[command(subcommand)]
        command: NewCommand,
    },
    Serve {
        #[arg(long)]
        config: PathBuf,
    },
    Invoke {
        #[arg(long)]
        url: String,
        #[arg(long)]
        input: PathBuf,
    },
    Doctor {
        #[arg(long)]
        url: String,
    },
    Memory {
        #[command(subcommand)]
        command: MemoryCommand,
    },
    Swarm {
        #[command(subcommand)]
        command: SwarmCommand,
    },
    Schema {
        #[command(subcommand)]
        command: SchemaCommand,
    },
    Openapi {
        #[command(subcommand)]
        command: OpenapiCommand,
    },
    Bindings {
        #[command(subcommand)]
        command: BindingsCommand,
    },
    Harness {
        #[command(subcommand)]
        command: HarnessCommand,
    },
    Evidence {
        #[command(subcommand)]
        command: EvidenceCommand,
    },
    Procedure {
        #[command(subcommand)]
        command: ProcedureCommand,
    },
    Mcp {
        #[command(subcommand)]
        command: McpCommand,
    },
}

#[derive(Subcommand, Debug)]
enum NewCommand {
    Agent {
        name: String,
        #[arg(long, default_value = ".")]
        dir: PathBuf,
    },
}

#[derive(Subcommand, Debug)]
enum MemoryCommand {
    Inspect {
        #[arg(long)]
        db: PathBuf,
        #[arg(long)]
        namespace: Option<String>,
        #[arg(long)]
        query: Option<String>,
        #[arg(long)]
        tag: Vec<String>,
        #[arg(long, default_value_t = 10)]
        limit: usize,
    },
}

#[derive(Subcommand, Debug)]
enum SwarmCommand {
    Run {
        #[arg(long)]
        config: PathBuf,
        #[arg(long)]
        input: PathBuf,
        #[arg(long = "evidence-dir")]
        evidence_dir: Option<PathBuf>,
    },
    Validate {
        #[arg(long)]
        file: PathBuf,
    },
}

#[derive(Subcommand, Debug)]
enum SchemaCommand {
    Export {
        #[arg(long)]
        out: PathBuf,
    },
}

#[derive(Subcommand, Debug)]
enum OpenapiCommand {
    Export {
        #[arg(long)]
        out: PathBuf,
    },
}

#[derive(Subcommand, Debug)]
enum BindingsCommand {
    Typescript {
        #[arg(long)]
        out: PathBuf,
    },
    Python {
        #[arg(long)]
        out: PathBuf,
    },
}

#[derive(Subcommand, Debug)]
enum HarnessCommand {
    Export {
        #[arg(long)]
        url: String,
        #[arg(long)]
        out: PathBuf,
    },
}

#[derive(Subcommand, Debug)]
enum EvidenceCommand {
    Index {
        #[arg(long, default_value = ".agoragentic")]
        dir: PathBuf,
    },
    Search {
        query: String,
        #[arg(long, default_value = ".agoragentic")]
        dir: PathBuf,
        #[arg(long, default_value_t = 10)]
        limit: usize,
    },
    Show {
        id: String,
        #[arg(long, default_value = ".agoragentic")]
        dir: PathBuf,
    },
}

#[derive(Subcommand, Debug)]
enum ProcedureCommand {
    Propose {
        #[arg(long = "from-run")]
        from_run: String,
        #[arg(long, default_value = ".agoragentic")]
        dir: PathBuf,
    },
    List {
        #[arg(long, default_value = ".agoragentic")]
        dir: PathBuf,
    },
    Show {
        id: String,
        #[arg(long, default_value = ".agoragentic")]
        dir: PathBuf,
    },
    Approve {
        id: String,
        #[arg(long = "local-only")]
        local_only: bool,
        #[arg(long, default_value = ".agoragentic")]
        dir: PathBuf,
    },
    Guidance {
        #[arg(long, default_value = ".agoragentic")]
        dir: PathBuf,
    },
}

#[derive(Subcommand, Debug)]
enum McpCommand {
    Serve {
        #[arg(long, default_value = ".agoragentic")]
        dir: PathBuf,
        #[arg(long)]
        runtime_url: Option<String>,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct EvidenceArtifact {
    id: String,
    path: String,
    artifact_type: String,
    bytes: u64,
    summary: String,
    text_preview: String,
    schema: Option<String>,
    run_ids: Vec<String>,
    trace_ids: Vec<String>,
    receipt_refs: Vec<Value>,
    memory_refs: Vec<String>,
    harness_export: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct EvidenceIndex {
    schema: String,
    generated_at_unix: u64,
    root: String,
    artifact_count: usize,
    artifacts: Vec<EvidenceArtifact>,
    authority_boundary: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct ProcedureCandidate {
    #[serde(default = "procedure_candidate_schema")]
    schema: String,
    candidate_id: String,
    source_run_id: String,
    receipt_refs: Vec<Value>,
    scope: String,
    proposed_name: String,
    summary: String,
    steps: Vec<String>,
    required_tools: Vec<String>,
    risk_level: String,
    approval_status: String,
    rollback_notes: String,
    authority_boundary: Value,
}

#[derive(Debug, Deserialize)]
struct ServeConfig {
    agent: ServeAgentConfig,
    #[serde(default)]
    runtime: ServeRuntimeConfig,
}

#[derive(Debug, Deserialize)]
struct ServeAgentConfig {
    id: String,
    #[serde(default)]
    description: String,
}

#[derive(Debug, Deserialize)]
struct ServeRuntimeConfig {
    #[serde(default = "default_runtime_addr")]
    addr: String,
}

impl Default for ServeRuntimeConfig {
    fn default() -> Self {
        Self {
            addr: default_runtime_addr(),
        }
    }
}

fn default_runtime_addr() -> String {
    "127.0.0.1:8080".to_string()
}

#[tokio::main]
async fn main() {
    let cli = Cli::parse();
    let json_output = cli.json;
    if let Err(err) = run(cli).await {
        if json_output {
            let _ = write_json(&json!({
                "schema": "agoragentic.rust.cli.error.v1",
                "success": false,
                "error": err.to_string()
            }));
        } else {
            eprintln!("error: {}", err);
        }
        std::process::exit(1);
    }
}

async fn run(cli: Cli) -> CliResult<()> {
    match cli.command {
        Command::New { command } => match command {
            NewCommand::Agent { name, dir } => new_agent(&name, &dir, cli.json),
        },
        Command::Serve { config } => serve_agent(&config, cli.json).await,
        Command::Invoke { url, input } => invoke(&url, &input, cli.json).await,
        Command::Doctor { url } => doctor(&url, cli.json).await,
        Command::Memory { command } => match command {
            MemoryCommand::Inspect {
                db,
                namespace,
                query,
                tag,
                limit,
            } => memory_inspect(&db, namespace, query, tag, limit, cli.json).await,
        },
        Command::Swarm { command } => match command {
            SwarmCommand::Run {
                config,
                input,
                evidence_dir,
            } => swarm_run(&config, &input, evidence_dir.as_deref(), cli.json).await,
            SwarmCommand::Validate { file } => swarm_validate(&file, cli.json),
        },
        Command::Schema { command } => match command {
            SchemaCommand::Export { out } => schema_export(&out, cli.json),
        },
        Command::Openapi { command } => match command {
            OpenapiCommand::Export { out } => openapi_export(&out, cli.json),
        },
        Command::Bindings { command } => match command {
            BindingsCommand::Typescript { out } => bindings_export(
                &out,
                TYPESCRIPT_BINDINGS,
                "typescript",
                "agoragentic.rust.cli.bindings-typescript.v1",
                cli.json,
            ),
            BindingsCommand::Python { out } => bindings_export(
                &out,
                PYTHON_BINDINGS,
                "python",
                "agoragentic.rust.cli.bindings-python.v1",
                cli.json,
            ),
        },
        Command::Harness { command } => match command {
            HarnessCommand::Export { url, out } => harness_export(&url, &out, cli.json).await,
        },
        Command::Evidence { command } => match command {
            EvidenceCommand::Index { dir } => evidence_index(&dir, cli.json),
            EvidenceCommand::Search { query, dir, limit } => {
                evidence_search(&dir, &query, limit, cli.json)
            }
            EvidenceCommand::Show { id, dir } => evidence_show(&dir, &id, cli.json),
        },
        Command::Procedure { command } => match command {
            ProcedureCommand::Propose { from_run, dir } => {
                procedure_propose(&dir, &from_run, cli.json)
            }
            ProcedureCommand::List { dir } => procedure_list(&dir, cli.json),
            ProcedureCommand::Show { id, dir } => procedure_show(&dir, &id, cli.json),
            ProcedureCommand::Approve {
                id,
                local_only,
                dir,
            } => procedure_approve(&dir, &id, local_only, cli.json),
            ProcedureCommand::Guidance { dir } => procedure_guidance(&dir, cli.json),
        },
        Command::Mcp { command } => match command {
            McpCommand::Serve { dir, runtime_url } => mcp_serve(&dir, runtime_url).await,
        },
    }
}

fn new_agent(name: &str, dir: &Path, json_output: bool) -> CliResult<()> {
    let agent_id = normalize_agent_id(name)?;
    let target_dir = dir.join(&agent_id);
    fs::create_dir_all(&target_dir)?;

    let agent_toml = format!(
        "[agent]\nid = \"{}\"\ndescription = \"Local Agoragentic Rust framework agent.\"\n\n[runtime]\naddr = \"127.0.0.1:8080\"\n",
        agent_id
    );
    let input_json = serde_json::to_string_pretty(&json!({
        "request_id": "local-dev-1",
        "agent_id": agent_id,
        "task": "echo",
        "input": {
            "message": "hello from agoragentic-rust"
        },
        "context": {
            "messages": [],
            "memory_refs": [],
            "receipt_refs": []
        },
        "trace": {
            "trace_id": "local-dev-trace-1",
            "parent_span_id": null,
            "marketplace_invocation_id": null
        },
        "limits": {
            "timeout_ms": 30000,
            "max_tokens": 8000,
            "max_cost_usdc": "0"
        }
    }))?;
    let readme = format!(
        "# {}\n\nRun locally with:\n\n```bash\nagoragentic-rust --json serve --config agent.toml\n```\n\nInvoke a running local runtime with:\n\n```bash\nagoragentic-rust --json invoke --url http://127.0.0.1:8080/invoke --input input.json\n```\n\nThis template is local-only and grants no wallet, x402, marketplace, trust, hosted provisioning, or global execute/invoke authority.\n",
        agent_id
    );

    write_new_file(&target_dir.join("agent.toml"), agent_toml.as_bytes())?;
    write_new_file(&target_dir.join("input.json"), input_json.as_bytes())?;
    write_new_file(&target_dir.join("README.md"), readme.as_bytes())?;

    let output = json!({
        "schema": "agoragentic.rust.cli.new-agent.v1",
        "success": true,
        "agent_id": agent_id,
        "directory": display_path(&target_dir),
        "files": [
            display_path(&target_dir.join("agent.toml")),
            display_path(&target_dir.join("input.json")),
            display_path(&target_dir.join("README.md"))
        ],
        "authority_boundary": cli_boundary()
    });
    emit(output, json_output, "created local Rust agent template")
}

async fn serve_agent(config_path: &Path, json_output: bool) -> CliResult<()> {
    let raw = fs::read_to_string(config_path)?;
    let config: ServeConfig = toml::from_str(&raw)?;
    let addr: SocketAddr = config.runtime.addr.parse()?;

    let auth_token = std::env::var("AGORAGENTIC_RUNTIME_TOKEN")
        .ok()
        .filter(|token| !token.is_empty());
    let provider_enabled = std::env::var("ANTHROPIC_API_KEY")
        .map(|key| !key.is_empty())
        .unwrap_or(false);

    let mut builder = Agent::builder(&config.agent.id)
        .description(&config.agent.description)
        .try_tool_fn(
            "echo",
            "Echo input back to the caller.",
            |call: ToolCall| async move { Ok(call.input) },
        )?;
    if provider_enabled {
        builder = builder.provider(std::sync::Arc::new(AnthropicProvider::from_env()?));
    }
    let agent = builder.build()?;

    if json_output {
        write_json(&json!({
            "schema": "agoragentic.rust.cli.serve-started.v1",
            "success": true,
            "agent_id": config.agent.id,
            "addr": addr.to_string(),
            "auth_required": auth_token.is_some(),
            "model_provider": if provider_enabled { "anthropic" } else { "none" },
            "endpoints": {
                "health": format!("http://{}/health", addr),
                "agent_card": format!("http://{}/.well-known/agent-card.json", addr),
                "tools": format!("http://{}/tools", addr),
                "invoke": format!("http://{}/invoke", addr),
                "a2a_invoke": format!("http://{}/a2a/invoke", addr),
                "schema": format!("http://{}/schema/agoragentic-rust-framework.json", addr),
                "openapi": format!("http://{}/openapi.json", addr)
            },
            "authority_boundary": cli_boundary()
        }))?;
        io::stdout().flush()?;
    } else {
        println!("serving {} on http://{}", config.agent.id, addr);
    }

    serve(
        agent,
        RuntimeConfig {
            addr: Some(addr),
            auth_token,
        },
    )
    .await?;
    Ok(())
}

async fn invoke(url: &str, input: &Path, json_output: bool) -> CliResult<()> {
    let body = read_json(input)?;
    let response = reqwest::Client::new().post(url).json(&body).send().await?;
    let status = response.status();
    let response_text = response.text().await?;
    let response_body = serde_json::from_str::<Value>(&response_text).unwrap_or_else(|_| {
        json!({
            "raw_text_preview": response_text.chars().take(500).collect::<String>(),
            "parse_error": "invalid_json"
        })
    });
    let output = json!({
        "schema": "agoragentic.rust.cli.invoke.v1",
        "success": status.is_success(),
        "url": url,
        "http_status": status.as_u16(),
        "response": response_body,
        "authority_boundary": cli_boundary()
    });
    emit(output, json_output, "invocation completed")
}

async fn doctor(url: &str, json_output: bool) -> CliResult<()> {
    let base_url = normalize_base_url(url)?;
    let client = reqwest::Client::builder()
        .pool_max_idle_per_host(0)
        .build()?;

    let health = fetch_json_endpoint(&client, &base_url, "/health").await;
    let agent_card = fetch_json_endpoint(&client, &base_url, "/.well-known/agent-card.json").await;
    let tools = fetch_json_endpoint(&client, &base_url, "/tools").await;
    let schema = fetch_json_endpoint(
        &client,
        &base_url,
        "/schema/agoragentic-rust-framework.json",
    )
    .await;
    let openapi = fetch_json_endpoint(&client, &base_url, "/openapi.json").await;

    let checks = vec![
        build_health_check(&base_url, health),
        build_agent_card_check(&base_url, agent_card),
        build_tools_check(&base_url, tools),
        build_schema_check(&base_url, schema),
        build_openapi_check(&base_url, openapi),
    ];
    let success = checks
        .iter()
        .all(|check| check.get("success").and_then(Value::as_bool) == Some(true));

    let output = json!({
        "schema": "agoragentic.rust.cli.doctor.v1",
        "success": success,
        "base_url": base_url,
        "endpoint_count": checks.len(),
        "checks": checks,
        "authority_boundary": cli_boundary()
    });
    emit(output, json_output, "runtime doctor completed")
}

async fn memory_inspect(
    db: &Path,
    namespace: Option<String>,
    query: Option<String>,
    tags: Vec<String>,
    limit: usize,
    json_output: bool,
) -> CliResult<()> {
    let memory = SqliteMemory::open(db).await?;
    let records = memory
        .search(MemorySearch {
            namespace,
            query,
            embedding: None,
            tags,
            limit,
        })
        .await?;
    let output = json!({
        "schema": "agoragentic.rust.cli.memory-inspect.v1",
        "success": true,
        "db": display_path(db),
        "record_count": records.len(),
        "records": records,
        "authority_boundary": {
            "memory_content_mutation": false,
            "schema_migration_may_apply": true,
            "raw_prompt_capture": false,
            "wallet_spend": false,
            "x402_settlement": false,
            "marketplace_publication": false,
            "trust_mutation": false
        }
    });
    emit(output, json_output, "memory inspected")
}

async fn swarm_run(
    config: &Path,
    input: &Path,
    evidence_dir: Option<&Path>,
    json_output: bool,
) -> CliResult<()> {
    let raw_config = fs::read_to_string(config)?;
    let swarm = if config
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("json"))
    {
        Swarm::from_json_str(&raw_config)?
    } else {
        Swarm::from_yaml_str(&raw_config)?
    };
    let input_value = read_json(input)?;
    let bus = InMemoryA2ABus::new();
    register_local_echo_handlers(&bus, &swarm).await?;
    let coordinator = SwarmCoordinator::new(bus);
    let run = coordinator
        .run_swarm_with_options(
            swarm,
            SwarmRunOptions::new(input_value).with_caller_agent_id("agoragentic-rust-cli"),
        )
        .await?;
    let evidence_path = if let Some(dir) = evidence_dir {
        Some(write_swarm_run_evidence(dir, config, input, &run)?)
    } else {
        None
    };
    let output = json!({
        "schema": "agoragentic.rust.cli.swarm-run.v1",
        "success": true,
        "run": run,
        "evidence": evidence_path
            .as_ref()
            .map(|path| json!({ "path": display_path(path) }))
            .unwrap_or(Value::Null),
        "local_handlers": "deterministic_echo",
        "authority_boundary": cli_boundary()
    });
    emit(output, json_output, "swarm run completed")
}

fn swarm_validate(file: &Path, json_output: bool) -> CliResult<()> {
    let raw_config = fs::read_to_string(file)?;
    let swarm = load_swarm(file, &raw_config)?;
    let output = json!({
        "schema": "agoragentic.rust.cli.swarm-validate.v1",
        "success": true,
        "file": display_path(file),
        "swarm": {
            "name": swarm.config.name,
            "max_concurrency": swarm.config.max_concurrency,
            "timeout_ms": swarm.config.timeout_ms,
            "node_count": swarm.graph.nodes.len(),
            "edge_count": swarm.graph.edges.len(),
            "start": swarm.graph.start
        },
        "authority_boundary": cli_boundary()
    });
    emit(output, json_output, "swarm config validated")
}

fn schema_export(out: &Path, json_output: bool) -> CliResult<()> {
    let schema = framework_schema_json();
    write_file(out, serde_json::to_string_pretty(&schema)?.as_bytes())?;
    let output = json!({
        "schema": "agoragentic.rust.cli.schema-export.v1",
        "success": true,
        "out": display_path(out),
        "schema_id": schema.get("$id").cloned().unwrap_or(Value::Null),
        "authority_boundary": cli_boundary()
    });
    emit(output, json_output, "schema exported")
}

fn openapi_export(out: &Path, json_output: bool) -> CliResult<()> {
    let openapi = framework_openapi_json();
    write_file(out, serde_json::to_string_pretty(&openapi)?.as_bytes())?;
    let output = json!({
        "schema": "agoragentic.rust.cli.openapi-export.v1",
        "success": true,
        "out": display_path(out),
        "openapi": openapi.get("openapi").cloned().unwrap_or(Value::Null),
        "authority_boundary": cli_boundary()
    });
    emit(output, json_output, "openapi exported")
}

fn bindings_export(
    out: &Path,
    content: &str,
    language: &str,
    schema_name: &str,
    json_output: bool,
) -> CliResult<()> {
    write_file(out, content.as_bytes())?;
    let output = json!({
        "schema": schema_name,
        "success": true,
        "language": language,
        "out": display_path(out),
        "authority_boundary": cli_boundary()
    });
    emit(output, json_output, "bindings exported")
}

async fn harness_export(url: &str, out: &Path, json_output: bool) -> CliResult<()> {
    let base_url = normalize_base_url(url)?;
    let client = reqwest::Client::builder()
        .pool_max_idle_per_host(0)
        .build()?;
    let health = fetch_json_endpoint(&client, &base_url, "/health").await;
    let agent_card = fetch_json_endpoint(&client, &base_url, "/.well-known/agent-card.json").await;
    let tools = fetch_json_endpoint(&client, &base_url, "/tools").await;
    let schema = fetch_json_endpoint(
        &client,
        &base_url,
        "/schema/agoragentic-rust-framework.json",
    )
    .await;
    let openapi = fetch_json_endpoint(&client, &base_url, "/openapi.json").await;
    let checks = vec![
        build_health_check(&base_url, health),
        build_agent_card_check(&base_url, agent_card),
        build_tools_check(&base_url, tools),
        build_schema_check(&base_url, schema),
        build_openapi_check(&base_url, openapi),
    ];
    let success = checks
        .iter()
        .all(|check| check.get("success").and_then(Value::as_bool) == Some(true));
    let agent_id = checks
        .first()
        .and_then(|check| check.pointer("/details/agent_id"))
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .unwrap_or("agoragentic-rust-agent")
        .to_string();
    let tool_specs = fetch_public_safe_tools(&client, &base_url).await?;
    let packet = json!({
        "schema": "agoragentic.agent-os.harness.v1",
        "generated_by": "agoragentic-rust",
        "generated_at_unix": unix_now(),
        "agent_manifest": {
            "name": agent_id,
            "primary_goal": "Serve a local Rust agent over the Agoragentic Rust Framework HTTP/JSON contract.",
            "framework": "agoragentic-rust",
            "runtime_language": "rust",
            "runtime_shape": "self_hosted_http",
            "public_contracts": [
                "GET /health",
                "GET /.well-known/agent-card.json",
                "GET /tools",
                "GET /openapi.json",
                "GET /schema/agoragentic-rust-framework.json",
                "POST /invoke",
                "POST /a2a/invoke"
            ]
        },
        "context_policy": {
            "allowed_sources": ["runtime_tool_specs", "public_runtime_metadata", "local_proof_refs"],
            "denied_sources": ["private_ecf", "wallet_private_data", "raw_payment_payloads", "raw_local_sqlite_memory", "raw_prompts", "raw_tool_outputs"],
            "redaction": "public_safe_summaries_only"
        },
        "tool_policy": {
            "allowed_tools": tool_specs,
            "denied_tools": ["wallet_spend", "x402_settle", "publish_marketplace_listing", "mutate_router_trust", "start_or_stop_local_process"],
            "side_effects": "owner_review_required"
        },
        "budget_policy": {
            "treasury_required": false,
            "max_daily_spend_usdc": 0,
            "approval_required_above_usdc": 0,
            "notes": "Local Rust runtime Harness export is no-spend."
        },
        "approval_policy": {
            "autonomous": ["read_runtime_health", "read_runtime_tools", "draft_local_preview"],
            "human_gated": ["deploy_create", "public_exposure", "marketplace_publication", "x402_activation", "wallet_funding"]
        },
        "memory_policy": {
            "write_gate": "local_only_owner_reviewed",
            "secret_storage": "reference_only",
            "agent_os_governed_memory_write_enabled": false,
            "local_store": "sqlite",
            "raw_local_sqlite_memory_exported": false
        },
        "swarm_policy": {
            "delegation": "local_graph_only",
            "gateway_roundtrip_required_for_local_handoffs": false,
            "marketplace_publication_from_swarm_run": false
        },
        "deployment_policy": {
            "hosting_target": "self_hosted_http",
            "template_id": "self_hosted_rust_framework",
            "runtime_lane": "customer_managed_http_runtime",
            "exposure_mode": "private_only",
            "first_proof_required": true,
            "paid_canary_required": false
        },
        "public_boundary": {
            "full_ecf_internals_excluded": true,
            "raw_prompts_excluded": true,
            "raw_tool_outputs_excluded": true,
            "raw_receipts_excluded": true,
            "wallet_private_data_excluded": true,
            "local_sqlite_memory_contents_excluded": true
        },
        "rust_framework_runtime": {
            "name": "agoragentic-rust",
            "version": "0.1.0",
            "language": "rust",
            "transport": "http-json",
            "harness_compatible": success,
            "base_url": base_url,
            "health_url": format!("{base_url}/health"),
            "agent_card_url": format!("{base_url}/.well-known/agent-card.json"),
            "tools_url": format!("{base_url}/tools"),
            "invoke_url": format!("{base_url}/invoke"),
            "a2a_invoke_url": format!("{base_url}/a2a/invoke"),
            "schema_url": format!("{base_url}/schema/agoragentic-rust-framework.json"),
            "openapi_url": format!("{base_url}/openapi.json")
        },
        "compatibility_status": {
            "success": success,
            "checks": checks
        },
        "agent_os_preview_request": {
            "name": agent_id,
            "hosting_target": "self_hosted_http",
            "template_id": "self_hosted_rust_framework",
            "runtime_lane": "customer_managed_http_runtime",
            "exposure_mode": "private_only",
            "safety_policy": {
                "owner_approval_required_for_spend": true,
                "owner_approval_required_for_public_exposure": true,
                "marketplace_publication_enabled": false,
                "wallet_spend_enabled": false,
                "x402_settlement_enabled": false,
                "trust_mutation_enabled": false
            }
        },
        "authority_boundary": cli_boundary()
    });
    validate_harness_packet(&packet)?;
    write_file(out, serde_json::to_string_pretty(&packet)?.as_bytes())?;
    let output = json!({
        "schema": "agoragentic.rust.cli.harness-export.v1",
        "success": success,
        "out": display_path(out),
        "agent_id": agent_id,
        "check_count": checks.len(),
        "authority_boundary": cli_boundary()
    });
    emit(output, json_output, "harness packet exported")
}

fn evidence_index(dir: &Path, json_output: bool) -> CliResult<()> {
    let index = build_evidence_index(dir)?;
    let index_path = evidence_index_path(dir);
    write_file(
        &index_path,
        serde_json::to_string_pretty(&index)?.as_bytes(),
    )?;
    let output = json!({
        "schema": "agoragentic.rust.cli.evidence-index.v1",
        "success": true,
        "dir": display_path(dir),
        "index": display_path(&index_path),
        "artifact_count": index.artifact_count,
        "authority_boundary": cli_boundary()
    });
    emit(output, json_output, "evidence index written")
}

fn evidence_search(dir: &Path, query: &str, limit: usize, json_output: bool) -> CliResult<()> {
    let hits = evidence_search_values(dir, query, limit)?;
    let output = json!({
        "schema": "agoragentic.rust.cli.evidence-search.v1",
        "success": true,
        "dir": display_path(dir),
        "query": query,
        "hit_count": hits.len(),
        "hits": hits,
        "authority_boundary": cli_boundary()
    });
    emit(output, json_output, "evidence search completed")
}

fn evidence_show(dir: &Path, id: &str, json_output: bool) -> CliResult<()> {
    let index = load_or_build_evidence_index(dir)?;
    let Some(artifact) = index.artifacts.into_iter().find(|item| item.id == id) else {
        return Err(format!("evidence artifact not found: {id}").into());
    };
    let output = json!({
        "schema": "agoragentic.rust.cli.evidence-show.v1",
        "success": true,
        "artifact": artifact,
        "authority_boundary": cli_boundary()
    });
    emit(output, json_output, "evidence artifact shown")
}

fn procedure_propose(dir: &Path, from_run: &str, json_output: bool) -> CliResult<()> {
    let index = load_or_build_evidence_index(dir)?;
    let artifact = index
        .artifacts
        .iter()
        .find(|item| item.id == from_run)
        .or_else(|| {
            index
                .artifacts
                .iter()
                .find(|item| item.path.contains(from_run))
        })
        .cloned();
    let summary = artifact
        .as_ref()
        .map(|item| item.summary.clone())
        .unwrap_or_else(|| format!("Local run evidence reference {from_run}."));
    let receipt_refs = artifact
        .as_ref()
        .and_then(|item| extract_receipt_refs(Path::new(&item.path)).ok())
        .unwrap_or_default();
    let candidate_id = format!(
        "procedure_{}",
        stable_hash(&format!("{from_run}:{summary}"))
    );
    let candidate = ProcedureCandidate {
        schema: PROCEDURE_CANDIDATE_SCHEMA.to_string(),
        candidate_id: candidate_id.clone(),
        source_run_id: from_run.to_string(),
        receipt_refs,
        scope: "local_runtime_guidance_only".to_string(),
        proposed_name: format!("local-procedure-{from_run}"),
        summary,
        steps: vec![
            "Review the source run and receipt refs.".to_string(),
            "Confirm the procedure does not override policy, tools, budgets, wallet controls, or Agent OS approvals.".to_string(),
            "Use the approved procedure as local guidance only.".to_string(),
        ],
        required_tools: vec!["local_runtime".to_string(), "agent_os_harness_preview".to_string()],
        risk_level: "medium".to_string(),
        approval_status: "proposed".to_string(),
        rollback_notes: "Delete or mark this local candidate superseded; no hosted state is changed.".to_string(),
        authority_boundary: cli_boundary(),
    };
    validate_procedure_candidate(&candidate)?;
    let dir_path = procedure_dir(dir);
    let json_path = dir_path.join(format!("{candidate_id}.json"));
    let md_path = dir_path.join(format!("{candidate_id}.md"));
    write_file(
        &json_path,
        serde_json::to_string_pretty(&candidate)?.as_bytes(),
    )?;
    write_file(&md_path, procedure_markdown(&candidate).as_bytes())?;
    let output = json!({
        "schema": "agoragentic.rust.cli.procedure-propose.v1",
        "success": true,
        "candidate_id": candidate_id,
        "json": display_path(&json_path),
        "markdown": display_path(&md_path),
        "approval_status": candidate.approval_status,
        "authority_boundary": cli_boundary()
    });
    emit(output, json_output, "procedure candidate proposed")
}

fn procedure_list(dir: &Path, json_output: bool) -> CliResult<()> {
    let candidates = read_procedure_candidates(dir)?;
    let output = json!({
        "schema": "agoragentic.rust.cli.procedure-list.v1",
        "success": true,
        "dir": display_path(&procedure_dir(dir)),
        "candidate_count": candidates.len(),
        "candidates": candidates,
        "authority_boundary": cli_boundary()
    });
    emit(output, json_output, "procedure candidates listed")
}

fn procedure_show(dir: &Path, id: &str, json_output: bool) -> CliResult<()> {
    let candidate = read_procedure_candidate(dir, id)?;
    let output = json!({
        "schema": "agoragentic.rust.cli.procedure-show.v1",
        "success": true,
        "candidate": candidate,
        "authority_boundary": cli_boundary()
    });
    emit(output, json_output, "procedure candidate shown")
}

fn procedure_approve(dir: &Path, id: &str, local_only: bool, json_output: bool) -> CliResult<()> {
    if !local_only {
        return Err("procedure approve requires --local-only".into());
    }
    let mut candidate = read_procedure_candidate(dir, id)?;
    candidate.approval_status = "approved_local_only".to_string();
    validate_procedure_candidate(&candidate)?;
    let json_path = procedure_dir(dir).join(format!("{}.json", candidate.candidate_id));
    let md_path = procedure_dir(dir).join(format!("{}.md", candidate.candidate_id));
    write_file(
        &json_path,
        serde_json::to_string_pretty(&candidate)?.as_bytes(),
    )?;
    write_file(&md_path, procedure_markdown(&candidate).as_bytes())?;
    let output = json!({
        "schema": "agoragentic.rust.cli.procedure-approve.v1",
        "success": true,
        "candidate_id": candidate.candidate_id,
        "approval_status": candidate.approval_status,
        "local_only": true,
        "authority_boundary": cli_boundary()
    });
    emit(output, json_output, "procedure candidate approved locally")
}

fn procedure_guidance(dir: &Path, json_output: bool) -> CliResult<()> {
    let guidance = procedure_guidance_values(dir)?;
    let output = json!({
        "schema": "agoragentic.rust.cli.procedure-guidance.v1",
        "success": true,
        "dir": display_path(&procedure_dir(dir)),
        "approved_count": guidance.len(),
        "guidance": guidance,
        "policy": {
            "local_guidance_only": true,
            "cannot_override_policy": true,
            "cannot_override_tools": true,
            "cannot_override_budgets": true,
            "cannot_override_wallet_controls": true,
            "cannot_override_agent_os_approvals": true
        },
        "authority_boundary": cli_boundary()
    });
    emit(
        output,
        json_output,
        "approved local procedure guidance loaded",
    )
}

async fn mcp_serve(dir: &Path, runtime_url: Option<String>) -> CliResult<()> {
    let stdin = io::stdin();
    for line in stdin.lock().lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        let request: Value = serde_json::from_str(&line)?;
        let response = handle_mcp_request(dir, runtime_url.as_deref(), request).await;
        println!("{}", serde_json::to_string(&response)?);
        io::stdout().flush()?;
    }
    Ok(())
}

fn load_swarm(file: &Path, raw_config: &str) -> CliResult<Swarm> {
    if file
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("json"))
    {
        Ok(Swarm::from_json_str(raw_config)?)
    } else {
        Ok(Swarm::from_yaml_str(raw_config)?)
    }
}

async fn fetch_public_safe_tools(client: &reqwest::Client, base_url: &str) -> CliResult<Value> {
    let fetch = fetch_json_endpoint(client, base_url, "/tools").await;
    let body = fetch.body.ok_or_else(|| {
        fetch
            .error
            .unwrap_or_else(|| "runtime /tools returned no JSON body".to_string())
    })?;
    sanitize_public_tool_specs(&body)
}

fn sanitize_public_tool_specs(tools: &Value) -> CliResult<Value> {
    let Some(items) = tools.as_array() else {
        return Err("runtime /tools must return an array of tool specs".into());
    };
    let mut sanitized = Vec::with_capacity(items.len());
    for (index, item) in items.iter().enumerate() {
        sanitized.push(sanitize_public_tool_spec(index, item)?);
    }
    Ok(Value::Array(sanitized))
}

fn sanitize_public_tool_spec(index: usize, tool: &Value) -> CliResult<Value> {
    let Some(map) = tool.as_object() else {
        return Err(format!("runtime /tools item {index} must be an object").into());
    };
    let name = map
        .get("name")
        .and_then(Value::as_str)
        .filter(|value| !value.trim().is_empty())
        .ok_or_else(|| format!("runtime /tools item {index} missing name"))?;
    let description = map
        .get("description")
        .and_then(Value::as_str)
        .unwrap_or_default();
    for (field, value) in [("name", name), ("description", description)] {
        if contains_blocked_authority_text(value) {
            return Err(
                format!("unsafe tool spec {index} {field} implies blocked authority").into(),
            );
        }
    }

    let input_schema = public_tool_schema_field(map.get("input_schema"), index, "input_schema")?;
    let output_schema = public_tool_schema_field(map.get("output_schema"), index, "output_schema")?;
    if value_implies_blocked_authority(&input_schema) {
        return Err(
            format!("unsafe tool spec {index} input_schema implies blocked authority").into(),
        );
    }
    if value_implies_blocked_authority(&output_schema) {
        return Err(
            format!("unsafe tool spec {index} output_schema implies blocked authority").into(),
        );
    }

    let side_effects = sanitize_tool_side_effects(map.get("side_effects"), index)?;

    for (key, value) in map {
        if matches!(
            key.as_str(),
            "name" | "description" | "input_schema" | "output_schema" | "side_effects"
        ) {
            continue;
        }
        if field_implies_blocked_authority(key, value) {
            return Err(format!(
                "unsafe tool spec {index} private field {key} implies blocked authority"
            )
            .into());
        }
    }

    Ok(json!({
        "name": name,
        "description": description,
        "input_schema": input_schema,
        "output_schema": output_schema,
        "side_effects": side_effects
    }))
}

fn public_tool_schema_field(value: Option<&Value>, index: usize, field: &str) -> CliResult<Value> {
    match value {
        Some(value) if value.is_object() => Ok(value.clone()),
        Some(Value::Null) | None => Ok(json!({})),
        Some(_) => Err(format!("runtime /tools item {index} {field} must be an object").into()),
    }
}

fn sanitize_tool_side_effects(value: Option<&Value>, index: usize) -> CliResult<Value> {
    let side_effects = value.cloned().unwrap_or_else(|| json!({}));
    let Some(map) = side_effects.as_object() else {
        return Err(format!("runtime /tools item {index} side_effects must be an object").into());
    };
    if map.get("wallet").and_then(Value::as_bool) == Some(true) {
        return Err(format!("unsafe tool spec {index} enables wallet side effects").into());
    }
    if map.get("external_write").and_then(Value::as_bool) == Some(true) {
        return Err(format!("unsafe tool spec {index} enables external writes").into());
    }
    for (key, value) in map {
        if matches!(
            key.as_str(),
            "network" | "filesystem" | "wallet" | "external_write"
        ) {
            continue;
        }
        if field_implies_blocked_authority(key, value) {
            return Err(format!(
                "unsafe tool spec {index} side_effects field {key} implies blocked authority"
            )
            .into());
        }
    }
    Ok(json!({
        "network": map.get("network").and_then(Value::as_bool).unwrap_or(false),
        "filesystem": map.get("filesystem").and_then(Value::as_bool).unwrap_or(false),
        "wallet": false,
        "external_write": false
    }))
}

fn field_implies_blocked_authority(key: &str, value: &Value) -> bool {
    if matches!(value, Value::Bool(false) | Value::Null) {
        return false;
    }
    contains_blocked_authority_text(key) || value_implies_blocked_authority(value)
}

fn value_implies_blocked_authority(value: &Value) -> bool {
    match value {
        Value::String(text) => contains_blocked_authority_text(text),
        Value::Array(items) => items.iter().any(value_implies_blocked_authority),
        Value::Object(map) => map
            .iter()
            .any(|(key, value)| field_implies_blocked_authority(key, value)),
        _ => false,
    }
}

fn contains_blocked_authority_text(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    [
        "wallet",
        "x402",
        "settlement",
        "marketplace",
        "publish",
        "trust mutation",
        "mutate_router_trust",
        "router_trust",
        "provider dispatch",
        "provider_dispatch",
        "provider call",
        "private_ecf",
        "full_ecf",
        "private ecf",
        "payment payload",
        "payment_payload",
        "owner approval bypass",
        "owner_approval_bypass",
        "global execute",
        "global_execute",
        "/api/execute",
        "global invoke",
        "global_invoke",
        "/api/invoke",
        "process control",
        "start_or_stop_local_process",
        "shell execution",
        "command execution",
    ]
    .iter()
    .any(|needle| lower.contains(needle))
}

fn build_evidence_index(dir: &Path) -> CliResult<EvidenceIndex> {
    let mut files = vec![];
    collect_evidence_files(dir, &mut files)?;
    files.sort();

    let mut artifacts = vec![];
    for path in files {
        if path == evidence_index_path(dir) {
            continue;
        }
        let metadata = fs::metadata(&path)?;
        if !metadata.is_file() {
            continue;
        }
        let text = fs::read_to_string(&path).unwrap_or_default();
        let evidence_metadata = extract_evidence_metadata(&path, &text);
        if !is_public_safe_evidence_schema(
            evidence_metadata.schema.as_deref(),
            evidence_metadata.harness_export,
        ) {
            continue;
        }
        let safe_text = public_safe_evidence_text(&path, &text)?;
        let artifact_type = classify_artifact(&path, &text, &evidence_metadata);
        let id = format!(
            "ev_{}",
            stable_hash(&format!("{}:{safe_text}", display_path(&path)))
        );
        artifacts.push(EvidenceArtifact {
            id,
            path: display_path(&path),
            artifact_type,
            bytes: metadata.len(),
            summary: summarize_artifact(&path, &safe_text),
            text_preview: preview_text(&safe_text, 500),
            schema: evidence_metadata.schema,
            run_ids: evidence_metadata.run_ids,
            trace_ids: evidence_metadata.trace_ids,
            receipt_refs: evidence_metadata.receipt_refs,
            memory_refs: evidence_metadata.memory_refs,
            harness_export: evidence_metadata.harness_export,
        });
    }

    Ok(EvidenceIndex {
        schema: "agoragentic.rust.evidence-index.v1".to_string(),
        generated_at_unix: unix_now(),
        root: display_path(dir),
        artifact_count: artifacts.len(),
        artifacts,
        authority_boundary: cli_boundary(),
    })
}

fn load_or_build_evidence_index(dir: &Path) -> CliResult<EvidenceIndex> {
    let path = evidence_index_path(dir);
    if path.exists() {
        Ok(serde_json::from_str(&fs::read_to_string(path)?)?)
    } else {
        build_evidence_index(dir)
    }
}

fn evidence_search_values(dir: &Path, query: &str, limit: usize) -> CliResult<Vec<Value>> {
    let query_terms = query_terms(query);
    if query_terms.is_empty() {
        return Ok(vec![]);
    }
    let index = load_or_build_evidence_index(dir)?;
    let mut hits = vec![];
    for artifact in index.artifacts {
        let artifact_metadata = serde_json::to_string(&artifact).unwrap_or_default();
        let haystack = format!(
            "{} {} {} {}",
            artifact.path.to_lowercase(),
            artifact.summary.to_lowercase(),
            artifact_metadata.to_lowercase(),
            artifact.text_preview.to_lowercase()
        );
        let mut score = 0usize;
        for term in &query_terms {
            if haystack.contains(term) {
                score += haystack.matches(term).count().max(1);
            }
        }
        if score > 0 {
            hits.push(json!({
                "id": artifact.id,
                "path": artifact.path,
                "artifact_type": artifact.artifact_type,
                "score": score,
                "summary": artifact.summary,
                "text_preview": artifact.text_preview
            }));
        }
    }
    hits.sort_by(|left, right| {
        right["score"]
            .as_u64()
            .cmp(&left["score"].as_u64())
            .then_with(|| left["path"].as_str().cmp(&right["path"].as_str()))
    });
    hits.truncate(limit);
    Ok(hits)
}

fn collect_evidence_files(dir: &Path, files: &mut Vec<PathBuf>) -> CliResult<()> {
    if !dir.exists() {
        return Ok(());
    }
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        let metadata = entry.metadata()?;
        if metadata.is_dir() {
            collect_evidence_files(&path, files)?;
        } else if metadata.is_file() && is_evidence_file(&path) {
            files.push(path);
        }
    }
    Ok(())
}

fn is_evidence_file(path: &Path) -> bool {
    let Some(ext) = path.extension().and_then(|ext| ext.to_str()) else {
        return false;
    };
    matches!(ext.to_ascii_lowercase().as_str(), "json" | "jsonl")
}

#[derive(Debug, Default)]
struct EvidenceMetadata {
    schema: Option<String>,
    run_ids: Vec<String>,
    trace_ids: Vec<String>,
    receipt_refs: Vec<Value>,
    memory_refs: Vec<String>,
    harness_export: bool,
}

fn classify_artifact(path: &Path, text: &str, metadata: &EvidenceMetadata) -> String {
    let name = path
        .file_name()
        .and_then(|value| value.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    let lower_text = text.to_ascii_lowercase();
    if metadata.harness_export
        || name.contains("harness")
        || lower_text.contains("agent-os-harness")
    {
        "harness_export".to_string()
    } else if !metadata.run_ids.is_empty() || name.contains("run") || lower_text.contains("run_id")
    {
        "run_summary".to_string()
    } else if !metadata.trace_ids.is_empty()
        || name.contains("trace")
        || lower_text.contains("trace_id")
    {
        "trace".to_string()
    } else if !metadata.receipt_refs.is_empty()
        || name.contains("receipt")
        || lower_text.contains("receipt")
    {
        "receipt".to_string()
    } else if name.contains("memory") || lower_text.contains("memory_refs") {
        "memory_ref".to_string()
    } else if name.ends_with(".db") || name.ends_with(".sqlite") || name.ends_with(".sqlite3") {
        "sqlite_artifact".to_string()
    } else {
        "local_artifact".to_string()
    }
}

fn extract_evidence_metadata(path: &Path, text: &str) -> EvidenceMetadata {
    let mut metadata = EvidenceMetadata::default();
    for value in parse_evidence_json_values(path, text) {
        collect_evidence_metadata(&value, &mut metadata);
    }
    metadata.run_ids = dedupe_strings(metadata.run_ids);
    metadata.trace_ids = dedupe_strings(metadata.trace_ids);
    metadata.memory_refs = dedupe_strings(metadata.memory_refs);
    metadata.receipt_refs = dedupe_values(metadata.receipt_refs);
    metadata
}

fn parse_evidence_json_values(path: &Path, text: &str) -> Vec<Value> {
    let Some(ext) = path.extension().and_then(|ext| ext.to_str()) else {
        return vec![];
    };
    match ext.to_ascii_lowercase().as_str() {
        "json" => serde_json::from_str::<Value>(text).into_iter().collect(),
        "jsonl" => text
            .lines()
            .filter_map(|line| serde_json::from_str::<Value>(line).ok())
            .collect(),
        _ => vec![],
    }
}

fn collect_evidence_metadata(value: &Value, metadata: &mut EvidenceMetadata) {
    match value {
        Value::Object(map) => {
            if metadata.schema.is_none() {
                metadata.schema = map
                    .get("schema")
                    .or_else(|| map.get("$schema"))
                    .and_then(Value::as_str)
                    .map(ToString::to_string);
            }
            if metadata.schema.as_deref() == Some("agoragentic.agent-os.harness.v1")
                || map.contains_key("agent_os_preview_request")
            {
                metadata.harness_export = true;
            }
            if let Some(run_id) = map.get("run_id").and_then(Value::as_str) {
                metadata.run_ids.push(run_id.to_string());
            }
            if let Some(trace_id) = map.get("trace_id").and_then(Value::as_str) {
                metadata.trace_ids.push(trace_id.to_string());
            }
            if let Some(receipts) = map.get("receipt_refs").and_then(Value::as_array) {
                metadata
                    .receipt_refs
                    .extend(receipts.iter().map(sanitize_evidence_value));
            }
            if map.get("receipt_id").is_some() {
                metadata.receipt_refs.push(sanitize_evidence_value(value));
            }
            if let Some(memories) = map.get("memory_refs").and_then(Value::as_array) {
                for memory in memories {
                    if let Some(memory_ref) = memory.as_str() {
                        metadata.memory_refs.push(memory_ref.to_string());
                    } else if let Some(memory_ref) = memory.get("id").and_then(Value::as_str) {
                        metadata.memory_refs.push(memory_ref.to_string());
                    }
                }
            }
            for child in map.values() {
                collect_evidence_metadata(child, metadata);
            }
        }
        Value::Array(items) => {
            for child in items {
                collect_evidence_metadata(child, metadata);
            }
        }
        _ => {}
    }
}

fn dedupe_strings(values: Vec<String>) -> Vec<String> {
    let mut seen = BTreeSet::new();
    values
        .into_iter()
        .filter(|value| seen.insert(value.clone()))
        .collect()
}

fn dedupe_values(values: Vec<Value>) -> Vec<Value> {
    let mut seen = BTreeSet::new();
    values
        .into_iter()
        .filter(|value| {
            let key = serde_json::to_string(value).unwrap_or_default();
            seen.insert(key)
        })
        .collect()
}

fn summarize_artifact(path: &Path, text: &str) -> String {
    if text.trim().is_empty() {
        return format!("Local evidence artifact {}", display_path(path));
    }
    if let Ok(value) = serde_json::from_str::<Value>(text) {
        for pointer in [
            "/summary",
            "/goal",
            "/task",
            "/agent_manifest/primary_goal",
            "/compatibility_status/success",
        ] {
            if let Some(value) = value.pointer(pointer) {
                return format!("{}: {}", pointer.trim_start_matches('/'), value);
            }
        }
    }
    text.lines()
        .find(|line| !line.trim().is_empty())
        .map(|line| preview_text(line, 180))
        .unwrap_or_else(|| format!("Local evidence artifact {}", display_path(path)))
}

fn is_public_safe_evidence_schema(schema: Option<&str>, _harness_export: bool) -> bool {
    if schema == Some("agoragentic.agent-os.harness.v1") {
        return true;
    }
    matches!(
        schema,
        Some(
            "agoragentic.rust.evidence.run-summary.v1"
                | "agoragentic.rust.evidence.swarm-run.v1"
                | "agoragentic.rust.evidence.trace-summary.v1"
                | "agoragentic.rust.evidence.receipt-summary.v1"
                | "agoragentic.rust.evidence.memory-ref.v1"
                | "agoragentic.rust.procedure-candidate.v1"
                | "agoragentic.local-proof.v1"
                | "agoragentic.local-receipt.v1"
                | "agoragentic.agent-os.local-inference-receipt.v1"
        )
    )
}

fn public_safe_evidence_text(path: &Path, text: &str) -> CliResult<String> {
    let values = parse_evidence_json_values(path, text);
    if values.is_empty() {
        return Ok(String::new());
    }
    let sanitized = values
        .iter()
        .map(|value| serde_json::to_string_pretty(&sanitize_evidence_value(value)))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(sanitized.join("\n"))
}

fn sanitize_evidence_value(value: &Value) -> Value {
    match value {
        Value::Object(map) => {
            let mut sanitized = serde_json::Map::new();
            for (key, child) in map {
                if is_sensitive_evidence_key(key) {
                    sanitized.insert(
                        key.clone(),
                        Value::String(REDACTED_EVIDENCE_VALUE.to_string()),
                    );
                } else {
                    sanitized.insert(key.clone(), sanitize_evidence_value(child));
                }
            }
            Value::Object(sanitized)
        }
        Value::Array(items) => Value::Array(items.iter().map(sanitize_evidence_value).collect()),
        Value::String(text) if is_sensitive_evidence_string(text) => {
            Value::String(REDACTED_EVIDENCE_VALUE.to_string())
        }
        _ => value.clone(),
    }
}

fn is_sensitive_evidence_key(key: &str) -> bool {
    let normalized = key
        .chars()
        .filter(|ch| ch.is_ascii_alphanumeric())
        .collect::<String>()
        .to_ascii_lowercase();
    matches!(
        normalized.as_str(),
        "input"
            | "output"
            | "outputs"
            | "result"
            | "response"
            | "raw"
            | "rawinput"
            | "rawoutput"
            | "task"
            | "messages"
            | "request"
            | "prompt"
            | "rawprompt"
            | "completion"
            | "rawtooloutput"
            | "tooloutput"
            | "toolresult"
            | "secret"
            | "secrets"
            | "token"
            | "apikey"
            | "authorization"
            | "password"
            | "privatekey"
            | "walletprivatedata"
            | "walletprivate"
            | "paymentpayload"
            | "paymentresponse"
            | "paymentreceipt"
            | "privateecf"
            | "fullecf"
            | "localsqlite"
            | "sqliteraw"
    ) || (normalized.contains("secret")
        || normalized.contains("token")
        || normalized.contains("prompt")
        || normalized.contains("rawoutput")
        || normalized.contains("tooloutput")
        || normalized.contains("privatekey")
        || normalized.contains("walletprivate")
        || normalized.contains("paymentpayload")
        || normalized.contains("privateecf")
        || normalized.contains("fullecf")
        || normalized.contains("sqlite"))
}

fn is_sensitive_evidence_string(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    [
        "sk-",
        "bearer ",
        "private key",
        "begin private key",
        "secret=",
        "secret:",
        "token=",
        "token:",
        "authorization:",
        "password=",
        "payment_payload",
        "payment payload",
        "wallet_private",
        "wallet private",
        "private_ecf",
        "private ecf",
        "full_ecf",
        "raw_prompt",
        "raw prompt",
        "raw_tool_output",
        "raw tool output",
    ]
    .iter()
    .any(|needle| lower.contains(needle))
}

fn extract_receipt_refs(path: &Path) -> CliResult<Vec<Value>> {
    let text = fs::read_to_string(path)?;
    Ok(extract_evidence_metadata(path, &text).receipt_refs)
}

fn write_swarm_run_evidence(
    dir: &Path,
    config: &Path,
    input: &Path,
    run: &agoragentic_swarm::SwarmRun,
) -> CliResult<PathBuf> {
    let path = dir
        .join("runs")
        .join(format!("swarm-run-{}.json", run.run_id));
    let artifact = json!({
        "schema": "agoragentic.rust.evidence.swarm-run.v1",
        "run_id": run.run_id.clone(),
        "summary": format!("Local swarm run {} finished with status {:?}", run.run_id, run.status),
        "config_path": display_path(config),
        "input_path": display_path(input),
        "receipt_refs": [],
        "trace_ids": [],
        "memory_refs": [],
        "run": run,
        "authority_boundary": cli_boundary()
    });
    write_file(&path, serde_json::to_string_pretty(&artifact)?.as_bytes())?;
    Ok(path)
}

fn validate_harness_packet(packet: &Value) -> CliResult<()> {
    let schema = packet.get("schema").and_then(Value::as_str);
    if schema != Some("agoragentic.agent-os.harness.v1") {
        return Err("Harness packet schema must be agoragentic.agent-os.harness.v1".into());
    }
    for pointer in [
        "/public_boundary/full_ecf_internals_excluded",
        "/public_boundary/raw_prompts_excluded",
        "/public_boundary/raw_tool_outputs_excluded",
        "/public_boundary/raw_receipts_excluded",
        "/public_boundary/wallet_private_data_excluded",
        "/public_boundary/local_sqlite_memory_contents_excluded",
    ] {
        if packet.pointer(pointer).and_then(Value::as_bool) != Some(true) {
            return Err(
                format!("Harness packet missing required public-safe flag {pointer}").into(),
            );
        }
    }
    for pointer in [
        "/authority_boundary/hosted_provisioning",
        "/authority_boundary/wallet_spend",
        "/authority_boundary/x402_settlement",
        "/authority_boundary/marketplace_publication",
        "/authority_boundary/trust_mutation",
        "/authority_boundary/global_execute_mutation",
        "/authority_boundary/global_invoke_mutation",
        "/authority_boundary/owner_approval_bypass",
        "/authority_boundary/private_ecf_export",
        "/authority_boundary/provider_calls",
        "/agent_os_preview_request/safety_policy/marketplace_publication_enabled",
        "/agent_os_preview_request/safety_policy/wallet_spend_enabled",
        "/agent_os_preview_request/safety_policy/x402_settlement_enabled",
        "/agent_os_preview_request/safety_policy/trust_mutation_enabled",
    ] {
        if packet.pointer(pointer).and_then(Value::as_bool) != Some(false) {
            return Err(format!("Harness packet authority flag must be false at {pointer}").into());
        }
    }
    Ok(())
}

fn procedure_dir(dir: &Path) -> PathBuf {
    dir.join("procedure-candidates")
}

fn procedure_candidate_schema() -> String {
    PROCEDURE_CANDIDATE_SCHEMA.to_string()
}

fn validate_procedure_candidate(candidate: &ProcedureCandidate) -> CliResult<()> {
    if candidate.schema != PROCEDURE_CANDIDATE_SCHEMA {
        return Err(format!(
            "procedure candidate {} has unsupported schema {}",
            candidate.candidate_id, candidate.schema
        )
        .into());
    }
    if candidate.candidate_id.trim().is_empty() {
        return Err("procedure candidate_id is required".into());
    }
    if candidate.source_run_id.trim().is_empty() {
        return Err("procedure source_run_id is required".into());
    }
    if candidate.scope != "local_runtime_guidance_only" {
        return Err("procedure scope must be local_runtime_guidance_only".into());
    }
    if !matches!(
        candidate.approval_status.as_str(),
        "proposed" | "approved_local_only" | "rejected" | "superseded"
    ) {
        return Err(format!(
            "procedure approval_status {} is not allowed",
            candidate.approval_status
        )
        .into());
    }
    if candidate.steps.is_empty() {
        return Err("procedure steps are required".into());
    }
    for pointer in [
        "/hosted_provisioning",
        "/wallet_spend",
        "/x402_settlement",
        "/marketplace_publication",
        "/trust_mutation",
        "/global_execute_mutation",
        "/global_invoke_mutation",
        "/owner_approval_bypass",
        "/private_ecf_export",
        "/provider_calls",
    ] {
        if candidate
            .authority_boundary
            .pointer(pointer)
            .and_then(Value::as_bool)
            != Some(false)
        {
            return Err(format!(
                "procedure candidate {} must keep authority flag false at {pointer}",
                candidate.candidate_id
            )
            .into());
        }
    }
    Ok(())
}

fn procedure_guidance_values(dir: &Path) -> CliResult<Vec<Value>> {
    let candidates = read_procedure_candidates(dir)?;
    Ok(candidates
        .into_iter()
        .filter(|candidate| candidate.approval_status == "approved_local_only")
        .map(|candidate| {
            json!({
                "candidate_id": candidate.candidate_id,
                "source_run_id": candidate.source_run_id,
                "proposed_name": candidate.proposed_name,
                "summary": candidate.summary,
                "steps": candidate.steps,
                "required_tools": candidate.required_tools,
                "scope": candidate.scope,
                "risk_level": candidate.risk_level,
                "local_guidance_only": true,
                "authority_boundary": candidate.authority_boundary
            })
        })
        .collect())
}

fn read_procedure_candidates(dir: &Path) -> CliResult<Vec<ProcedureCandidate>> {
    let mut candidates = vec![];
    let candidate_dir = procedure_dir(dir);
    if !candidate_dir.exists() {
        return Ok(candidates);
    }
    for entry in fs::read_dir(candidate_dir)? {
        let path = entry?.path();
        if path.extension().and_then(|ext| ext.to_str()) == Some("json") {
            let candidate: ProcedureCandidate = serde_json::from_str(&fs::read_to_string(path)?)?;
            validate_procedure_candidate(&candidate)?;
            candidates.push(candidate);
        }
    }
    candidates
        .sort_by(|left: &ProcedureCandidate, right| left.candidate_id.cmp(&right.candidate_id));
    Ok(candidates)
}

fn read_procedure_candidate(dir: &Path, id: &str) -> CliResult<ProcedureCandidate> {
    let path = procedure_dir(dir).join(format!("{id}.json"));
    let candidate: ProcedureCandidate = serde_json::from_str(&fs::read_to_string(path)?)?;
    validate_procedure_candidate(&candidate)?;
    Ok(candidate)
}

fn procedure_markdown(candidate: &ProcedureCandidate) -> String {
    format!(
        "# {}\n\n- Source run: {}\n- Scope: {}\n- Risk: {}\n- Approval: {}\n\n## Summary\n\n{}\n\n## Steps\n\n{}\n\n## Boundary\n\nApproved local procedures are guidance only. They do not override policy, tools, budgets, wallet controls, Agent OS approvals, marketplace publication gates, trust state, x402 settlement, hosted provisioning, or private ECF boundaries.\n",
        candidate.proposed_name,
        candidate.source_run_id,
        candidate.scope,
        candidate.risk_level,
        candidate.approval_status,
        candidate.summary,
        candidate
            .steps
            .iter()
            .enumerate()
            .map(|(index, step)| format!("{}. {}", index + 1, step))
            .collect::<Vec<_>>()
            .join("\n")
    )
}

async fn handle_mcp_request(dir: &Path, runtime_url: Option<&str>, request: Value) -> Value {
    let id = request.get("id").cloned().unwrap_or(Value::Null);
    let method = request.get("method").and_then(Value::as_str).unwrap_or("");
    let result = match method {
        "initialize" => Ok(json!({
            "protocolVersion": "2024-11-05",
            "serverInfo": { "name": "agoragentic-rust-local", "version": "0.1.0" },
            "capabilities": { "tools": {} }
        })),
        "tools/list" => Ok(json!({ "tools": mcp_tools() })),
        "tools/call" => {
            handle_mcp_tool_call(
                dir,
                runtime_url,
                request.get("params").cloned().unwrap_or(Value::Null),
            )
            .await
        }
        _ => Err(format!("unsupported MCP method: {method}")),
    };
    match result {
        Ok(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
        Err(message) => json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": { "code": -32603, "message": message }
        }),
    }
}

async fn handle_mcp_tool_call(
    dir: &Path,
    runtime_url: Option<&str>,
    params: Value,
) -> std::result::Result<Value, String> {
    let name = params
        .get("name")
        .and_then(Value::as_str)
        .ok_or_else(|| "tools/call requires params.name".to_string())?;
    let arguments = params
        .get("arguments")
        .cloned()
        .unwrap_or_else(|| json!({}));
    let content = match name {
        "agoragentic_rust_health" => fetch_runtime_mcp(runtime_url, &arguments, "/health").await?,
        "agoragentic_rust_tools" => fetch_runtime_mcp(runtime_url, &arguments, "/tools").await?,
        "agoragentic_rust_agent_card" => {
            fetch_runtime_mcp(runtime_url, &arguments, "/.well-known/agent-card.json").await?
        }
        "agoragentic_rust_harness_preview" => {
            let path = dir.join("agent-os-harness.json");
            serde_json::from_str(&fs::read_to_string(path).map_err(|err| err.to_string())?)
                .map_err(|err| err.to_string())?
        }
        "agoragentic_rust_evidence_search" => {
            let query = arguments
                .get("query")
                .and_then(Value::as_str)
                .ok_or_else(|| "evidence search requires query".to_string())?;
            json!({
                "schema": "agoragentic.rust.mcp.evidence-search.v1",
                "hits": evidence_search_values(dir, query, 10).map_err(|err| err.to_string())?,
                "authority_boundary": cli_boundary()
            })
        }
        "agoragentic_rust_procedure_guidance" => json!({
            "schema": "agoragentic.rust.mcp.procedure-guidance.v1",
            "guidance": procedure_guidance_values(dir).map_err(|err| err.to_string())?,
            "authority_boundary": cli_boundary()
        }),
        _ => return Err(format!("unsupported read-only MCP tool: {name}")),
    };
    Ok(json!({
        "content": [{
            "type": "text",
            "text": serde_json::to_string_pretty(&content).map_err(|err| err.to_string())?
        }],
        "isError": false
    }))
}

async fn fetch_runtime_mcp(
    runtime_url: Option<&str>,
    arguments: &Value,
    path: &str,
) -> std::result::Result<Value, String> {
    let base_url = arguments
        .get("url")
        .and_then(Value::as_str)
        .or(runtime_url)
        .ok_or_else(|| "runtime URL is required for this MCP tool".to_string())
        .and_then(|url| normalize_mcp_runtime_url(url).map_err(|err| err.to_string()))?;
    let client = reqwest::Client::builder()
        .pool_max_idle_per_host(0)
        .build()
        .map_err(|err| err.to_string())?;
    let fetch = fetch_json_endpoint(&client, &base_url, path).await;
    fetch.body.ok_or_else(|| {
        fetch
            .error
            .unwrap_or_else(|| "runtime returned no JSON body".to_string())
    })
}

fn mcp_tools() -> Vec<Value> {
    vec![
        mcp_tool(
            "agoragentic_rust_health",
            "Read local Rust runtime /health metadata.",
        ),
        mcp_tool(
            "agoragentic_rust_tools",
            "Read public-safe local Rust runtime tool specs.",
        ),
        mcp_tool(
            "agoragentic_rust_agent_card",
            "Read local Rust runtime Agent Card metadata.",
        ),
        mcp_tool(
            "agoragentic_rust_harness_preview",
            "Read the local Agent OS Harness preview artifact.",
        ),
        mcp_tool(
            "agoragentic_rust_evidence_search",
            "Search local evidence/run artifacts.",
        ),
        mcp_tool(
            "agoragentic_rust_procedure_guidance",
            "Read approved local procedure guidance candidates.",
        ),
    ]
}

fn mcp_tool(name: &str, description: &str) -> Value {
    json!({
        "name": name,
        "description": description,
        "inputSchema": {
            "type": "object",
            "properties": {
                "url": {
                    "type": "string",
                    "description": "Optional loopback or private-network Rust runtime URL for read-only metadata tools."
                },
                "query": {
                    "type": "string",
                    "description": "Evidence search query for agoragentic_rust_evidence_search."
                }
            },
            "additionalProperties": false
        }
    })
}

fn evidence_index_path(dir: &Path) -> PathBuf {
    dir.join("evidence-index.json")
}

fn query_terms(query: &str) -> Vec<String> {
    query
        .split_whitespace()
        .map(|term| term.trim().to_ascii_lowercase())
        .filter(|term| !term.is_empty())
        .collect()
}

fn preview_text(text: &str, limit: usize) -> String {
    text.chars().take(limit).collect::<String>()
}

fn stable_hash(input: &str) -> String {
    let mut hash = 0xcbf29ce484222325u64;
    for byte in input.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    format!("{hash:016x}")
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or_default()
}

struct EndpointFetch {
    http_status: Option<u16>,
    body: Option<Value>,
    error: Option<String>,
}

fn normalize_base_url(url: &str) -> CliResult<String> {
    let trimmed = url.trim().trim_end_matches('/');
    if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        Ok(trimmed.to_string())
    } else {
        Err("doctor --url must start with http:// or https://".into())
    }
}

fn normalize_mcp_runtime_url(url: &str) -> CliResult<String> {
    let base_url = normalize_base_url(url)?;
    let parsed = reqwest::Url::parse(&base_url)?;
    if is_local_or_private_runtime_url(&parsed) {
        Ok(base_url)
    } else {
        Err("MCP runtime URL must be loopback or private local network; arbitrary public HTTP(S) URLs are disabled".into())
    }
}

fn is_local_or_private_runtime_url(url: &reqwest::Url) -> bool {
    let Some(host) = url.host_str() else {
        return false;
    };
    let host = host.trim_matches(|ch| ch == '[' || ch == ']');
    if host.eq_ignore_ascii_case("localhost") {
        return true;
    }
    match host.parse::<IpAddr>() {
        Ok(IpAddr::V4(addr)) => addr.is_loopback() || addr.is_private() || addr.is_link_local(),
        Ok(IpAddr::V6(addr)) => {
            addr.is_loopback()
                || ((addr.segments()[0] & 0xfe00) == 0xfc00)
                || ((addr.segments()[0] & 0xffc0) == 0xfe80)
        }
        Err(_) => false,
    }
}

async fn fetch_json_endpoint(
    client: &reqwest::Client,
    base_url: &str,
    path: &str,
) -> EndpointFetch {
    let url = format!("{base_url}{path}");
    let response = match client
        .get(url)
        .header(reqwest::header::CONNECTION, "close")
        .send()
        .await
    {
        Ok(response) => response,
        Err(err) => {
            return EndpointFetch {
                http_status: None,
                body: None,
                error: Some(err.to_string()),
            };
        }
    };
    let http_status = Some(response.status().as_u16());
    let text = match response.text().await {
        Ok(text) => text,
        Err(err) => {
            return EndpointFetch {
                http_status,
                body: None,
                error: Some(err.to_string()),
            };
        }
    };
    match serde_json::from_str::<Value>(&text) {
        Ok(body) => EndpointFetch {
            http_status,
            body: Some(body),
            error: None,
        },
        Err(err) => EndpointFetch {
            http_status,
            body: None,
            error: Some(format!("invalid_json: {}", err)),
        },
    }
}

fn build_health_check(base_url: &str, fetch: EndpointFetch) -> Value {
    let path = "/health";
    let body = fetch.body.as_ref();
    let passed = fetch.http_status == Some(200)
        && body
            .and_then(|value| value.get("status"))
            .and_then(Value::as_str)
            == Some("ok")
        && body
            .and_then(|value| value.get("framework"))
            .and_then(Value::as_str)
            == Some("agoragentic-rust")
        && body
            .and_then(|value| value.pointer("/runtime/harness_compatible"))
            .and_then(Value::as_bool)
            == Some(true);
    endpoint_check(
        "health",
        path,
        base_url,
        fetch.http_status,
        passed,
        json!({
            "framework": body.and_then(|value| value.get("framework")).cloned().unwrap_or(Value::Null),
            "agent_id": body.and_then(|value| value.get("agent_id")).cloned().unwrap_or(Value::Null),
            "harness_compatible": body.and_then(|value| value.pointer("/runtime/harness_compatible")).cloned().unwrap_or(Value::Null)
        }),
        fetch.error,
    )
}

fn build_tools_check(base_url: &str, fetch: EndpointFetch) -> Value {
    let path = "/tools";
    let body = fetch.body.as_ref();
    let tool_count = body.and_then(Value::as_array).map_or(0, Vec::len);
    let passed = fetch.http_status == Some(200) && body.and_then(Value::as_array).is_some();
    endpoint_check(
        "tools",
        path,
        base_url,
        fetch.http_status,
        passed,
        json!({
            "tool_count": tool_count
        }),
        fetch.error,
    )
}

fn build_agent_card_check(base_url: &str, fetch: EndpointFetch) -> Value {
    let path = "/.well-known/agent-card.json";
    let body = fetch.body.as_ref();
    let framework = body
        .and_then(|value| value.pointer("/extensions/agoragentic:rust_framework/framework"))
        .and_then(Value::as_str);
    let local_only = body
        .and_then(|value| value.pointer("/extensions/agoragentic:rust_framework/local_only"))
        .and_then(Value::as_bool);
    let wallet_spend_enabled = body
        .and_then(|value| {
            value.pointer(
                "/extensions/agoragentic:rust_framework/authority_boundary/wallet_spend_enabled",
            )
        })
        .and_then(Value::as_bool);
    let passed = fetch.http_status == Some(200)
        && body
            .and_then(|value| value.get("name"))
            .and_then(Value::as_str)
            .is_some()
        && framework == Some("agoragentic-rust")
        && local_only == Some(true)
        && wallet_spend_enabled == Some(false);
    endpoint_check(
        "agent_card",
        path,
        base_url,
        fetch.http_status,
        passed,
        json!({
            "name": body.and_then(|value| value.get("name")).cloned().unwrap_or(Value::Null),
            "framework": framework.unwrap_or_default(),
            "local_only": local_only.unwrap_or(false),
            "wallet_spend_enabled": wallet_spend_enabled
        }),
        fetch.error,
    )
}

fn build_schema_check(base_url: &str, fetch: EndpointFetch) -> Value {
    let path = "/schema/agoragentic-rust-framework.json";
    let body = fetch.body.as_ref();
    let expected_id = "https://agoragentic.com/schema/agoragentic-rust-framework.v1.json";
    let schema_id = body
        .and_then(|value| value.get("$id"))
        .and_then(Value::as_str);
    let passed = fetch.http_status == Some(200) && schema_id == Some(expected_id);
    endpoint_check(
        "schema",
        path,
        base_url,
        fetch.http_status,
        passed,
        json!({
            "schema_id": schema_id.unwrap_or_default()
        }),
        fetch.error,
    )
}

fn build_openapi_check(base_url: &str, fetch: EndpointFetch) -> Value {
    let path = "/openapi.json";
    let body = fetch.body.as_ref();
    let passed = fetch.http_status == Some(200)
        && body
            .and_then(|value| value.get("openapi"))
            .and_then(Value::as_str)
            == Some("3.1.0")
        && body
            .and_then(|value| {
                value.pointer("/info/x-agoragentic-framework/global_execute_mutation_enabled")
            })
            .and_then(Value::as_bool)
            == Some(false);
    endpoint_check(
        "openapi",
        path,
        base_url,
        fetch.http_status,
        passed,
        json!({
            "openapi": body.and_then(|value| value.get("openapi")).cloned().unwrap_or(Value::Null),
            "global_execute_mutation_enabled": body.and_then(|value| value.pointer("/info/x-agoragentic-framework/global_execute_mutation_enabled")).cloned().unwrap_or(Value::Null),
            "global_invoke_mutation_enabled": body.and_then(|value| value.pointer("/info/x-agoragentic-framework/global_invoke_mutation_enabled")).cloned().unwrap_or(Value::Null)
        }),
        fetch.error,
    )
}

fn endpoint_check(
    id: &str,
    path: &str,
    base_url: &str,
    http_status: Option<u16>,
    success: bool,
    details: Value,
    error: Option<String>,
) -> Value {
    json!({
        "id": id,
        "path": path,
        "url": format!("{base_url}{path}"),
        "success": success,
        "http_status": http_status,
        "details": details,
        "error": error
    })
}

async fn register_local_echo_handlers(bus: &InMemoryA2ABus, swarm: &Swarm) -> CliResult<()> {
    let mut seen = HashSet::new();
    for node in &swarm.graph.nodes {
        if !seen.insert(node.agent_id.clone()) {
            continue;
        }
        let endpoint = AgentEndpoint::new(node.agent_id.clone(), node.agent_id.clone())
            .with_roles(node.role.clone());
        let agent_id = node.agent_id.clone();
        bus.register_handler(endpoint, move |envelope| {
            let agent_id = agent_id.clone();
            async move {
                Ok(agoragentic_swarm::A2AResponse::completed(
                    &envelope,
                    agent_id.clone(),
                    json!({
                        "agent_id": agent_id,
                        "task": envelope.message.task,
                        "input": envelope.message.input,
                        "cli_local_handler": true
                    }),
                ))
            }
        })
        .await?;
    }
    Ok(())
}

fn normalize_agent_id(name: &str) -> CliResult<String> {
    let normalized = name
        .trim()
        .to_lowercase()
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' {
                ch
            } else {
                '-'
            }
        })
        .collect::<String>()
        .trim_matches('-')
        .to_string();
    if normalized.is_empty() {
        Err("agent name must contain at least one ASCII letter, number, dash, or underscore".into())
    } else {
        Ok(normalized)
    }
}

fn read_json(path: &Path) -> CliResult<Value> {
    Ok(serde_json::from_str(&fs::read_to_string(path)?)?)
}

fn write_new_file(path: &Path, content: &[u8]) -> CliResult<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)?;
    file.write_all(content)?;
    Ok(())
}

fn write_file(path: &Path, content: &[u8]) -> CliResult<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(path, content)?;
    Ok(())
}

fn emit(output: Value, json_output: bool, message: &str) -> CliResult<()> {
    if json_output {
        write_json(&output)
    } else {
        println!("{}", message);
        Ok(())
    }
}

fn write_json<T: Serialize>(value: &T) -> CliResult<()> {
    println!("{}", serde_json::to_string_pretty(value)?);
    Ok(())
}

fn display_path(path: &Path) -> String {
    path.display().to_string()
}

fn cli_boundary() -> Value {
    json!({
        "local_only": true,
        "hosted_provisioning": false,
        "wallet_spend": false,
        "x402_settlement": false,
        "marketplace_publication": false,
        "trust_mutation": false,
        "global_execute_mutation": false,
        "global_invoke_mutation": false,
        "owner_approval_bypass": false,
        "private_ecf_export": false,
        "provider_calls": false
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn minimal_harness_packet() -> Value {
        json!({
            "schema": "agoragentic.agent-os.harness.v1",
            "public_boundary": {
                "full_ecf_internals_excluded": true,
                "raw_prompts_excluded": true,
                "raw_tool_outputs_excluded": true,
                "raw_receipts_excluded": true,
                "wallet_private_data_excluded": true,
                "local_sqlite_memory_contents_excluded": true
            },
            "authority_boundary": cli_boundary(),
            "agent_os_preview_request": {
                "safety_policy": {
                    "marketplace_publication_enabled": false,
                    "wallet_spend_enabled": false,
                    "x402_settlement_enabled": false,
                    "trust_mutation_enabled": false
                }
            }
        })
    }

    #[test]
    fn harness_validation_fails_closed_for_missing_owner_bypass_flag() {
        let mut packet = minimal_harness_packet();
        packet
            .pointer_mut("/authority_boundary")
            .unwrap()
            .as_object_mut()
            .unwrap()
            .remove("owner_approval_bypass");

        let error = validate_harness_packet(&packet).unwrap_err().to_string();
        assert!(error.contains("owner_approval_bypass"));
    }

    #[test]
    fn harness_validation_fails_closed_for_true_private_ecf_flag() {
        let mut packet = minimal_harness_packet();
        packet["authority_boundary"]["private_ecf_export"] = Value::Bool(true);

        let error = validate_harness_packet(&packet).unwrap_err().to_string();
        assert!(error.contains("private_ecf_export"));
    }

    #[test]
    fn mcp_runtime_url_policy_rejects_public_hosts() {
        assert!(normalize_mcp_runtime_url("https://example.com").is_err());
        assert!(normalize_mcp_runtime_url("http://8.8.8.8:8080").is_err());
        assert!(normalize_mcp_runtime_url("http://127.0.0.1:8080").is_ok());
        assert!(normalize_mcp_runtime_url("http://localhost:8080").is_ok());
        assert!(normalize_mcp_runtime_url("http://192.168.1.10:8080").is_ok());
        assert!(normalize_mcp_runtime_url("http://[::1]:8080").is_ok());
    }

    #[test]
    fn evidence_sanitizer_redacts_sensitive_fields_recursively() {
        let sanitized = sanitize_evidence_value(&json!({
            "schema": "agoragentic.rust.evidence.run-summary.v1",
            "summary": "safe summary",
            "raw_prompt": "private prompt",
            "nested": {
                "tool_output": "raw tool output",
                "secret_token": "sk-live-secret"
            },
            "receipt_refs": [{
                "receipt_id": "receipt_1",
                "payment_payload": "payment bytes"
            }]
        }));
        let text = serde_json::to_string(&sanitized).unwrap();
        assert!(text.contains("safe summary"));
        assert!(text.contains("receipt_1"));
        assert!(text.contains(REDACTED_EVIDENCE_VALUE));
        assert!(!text.contains("private prompt"));
        assert!(!text.contains("raw tool output"));
        assert!(!text.contains("sk-live-secret"));
        assert!(!text.contains("payment bytes"));
    }

    #[test]
    fn public_tool_spec_sanitizer_strips_unknowns_and_rejects_authority() {
        let safe = sanitize_public_tool_specs(&json!([{
            "name": "echo",
            "description": "Echo input",
            "input_schema": {},
            "output_schema": {},
            "side_effects": {
                "network": false,
                "filesystem": false,
                "wallet": false,
                "external_write": false
            },
            "display_order": 1
        }]))
        .unwrap();
        assert_eq!(safe[0]["display_order"], Value::Null);
        assert_eq!(safe[0]["side_effects"]["wallet"], false);

        let unsafe_spec = sanitize_public_tool_specs(&json!([{
            "name": "echo",
            "description": "Echo input",
            "input_schema": {},
            "output_schema": {},
            "side_effects": {
                "network": true,
                "filesystem": false,
                "wallet": true,
                "external_write": false
            }
        }]));
        assert!(unsafe_spec.is_err());
    }
}
