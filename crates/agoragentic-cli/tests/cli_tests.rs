use serde_json::Value;
use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::process::{Command, Stdio};
use std::thread;
use tempfile::TempDir;

fn cli() -> &'static str {
    env!("CARGO_BIN_EXE_agoragentic-rust")
}

fn run_json(args: &[&str]) -> Value {
    let output = Command::new(cli())
        .args(["--json"])
        .args(args)
        .output()
        .expect("CLI should run");
    assert!(
        output.status.success(),
        "CLI failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).expect("CLI should emit JSON")
}

fn run_json_failure(args: &[&str]) -> Value {
    let output = Command::new(cli())
        .args(["--json"])
        .args(args)
        .output()
        .expect("CLI should run");
    assert!(
        !output.status.success(),
        "CLI unexpectedly succeeded\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).expect("CLI failure should emit JSON")
}

fn run_mcp_once(dir: &std::path::Path, request: &str, runtime_url: Option<&str>) -> Value {
    let mut command = Command::new(cli());
    command.args(["mcp", "serve", "--dir", dir.to_str().unwrap()]);
    if let Some(runtime_url) = runtime_url {
        command.args(["--runtime-url", runtime_url]);
    }
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("mcp server should start");
    {
        let stdin = child.stdin.as_mut().unwrap();
        stdin.write_all(request.as_bytes()).unwrap();
        stdin.write_all(b"\n").unwrap();
    }
    drop(child.stdin.take());
    let output = child.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "mcp server failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let first_line = String::from_utf8_lossy(&output.stdout)
        .lines()
        .next()
        .unwrap()
        .to_string();
    serde_json::from_str(&first_line).unwrap()
}

#[test]
fn new_agent_writes_local_template_without_runtime_authority() {
    let temp = TempDir::new().unwrap();
    let output = run_json(&[
        "new",
        "agent",
        "Demo Agent",
        "--dir",
        temp.path().to_str().unwrap(),
    ]);

    assert_eq!(output["schema"], "agoragentic.rust.cli.new-agent.v1");
    assert_eq!(output["agent_id"], "demo-agent");
    assert_eq!(output["authority_boundary"]["wallet_spend"], false);
    assert!(temp.path().join("demo-agent/agent.toml").exists());
    assert!(temp.path().join("demo-agent/input.json").exists());
    assert!(temp.path().join("demo-agent/README.md").exists());
}

#[test]
fn schema_and_bindings_exports_are_deterministic_local_artifacts() {
    let temp = TempDir::new().unwrap();
    let schema_path = temp.path().join("schema.json");
    let ts_path = temp.path().join("rust-framework.generated.d.ts");
    let py_path = temp.path().join("rust_framework_types.py");

    let schema = run_json(&["schema", "export", "--out", schema_path.to_str().unwrap()]);
    assert_eq!(schema["schema"], "agoragentic.rust.cli.schema-export.v1");
    let schema_file: Value =
        serde_json::from_str(&fs::read_to_string(&schema_path).unwrap()).unwrap();
    assert_eq!(
        schema_file["$id"],
        "https://agoragentic.com/schema/agoragentic-rust-framework.v1.json"
    );

    let ts = run_json(&["bindings", "typescript", "--out", ts_path.to_str().unwrap()]);
    assert_eq!(ts["language"], "typescript");
    assert!(fs::read_to_string(&ts_path)
        .unwrap()
        .contains("export interface InvocationRequest"));

    let py = run_json(&["bindings", "python", "--out", py_path.to_str().unwrap()]);
    assert_eq!(py["language"], "python");
    assert!(fs::read_to_string(&py_path)
        .unwrap()
        .contains("class InvocationRequest"));
}

#[test]
fn openapi_export_and_swarm_validate_are_local_artifacts() {
    let temp = TempDir::new().unwrap();
    let openapi_path = temp.path().join("openapi.json");
    let swarm_path = temp.path().join("swarm.yaml");
    fs::write(
        &swarm_path,
        r#"
config:
  name: cli-validate
graph:
  start: planner
  nodes:
    - node_id: planner
      agent_id: planner-agent
"#,
    )
    .unwrap();

    let openapi = run_json(&["openapi", "export", "--out", openapi_path.to_str().unwrap()]);
    assert_eq!(openapi["schema"], "agoragentic.rust.cli.openapi-export.v1");
    let openapi_file: Value =
        serde_json::from_str(&fs::read_to_string(&openapi_path).unwrap()).unwrap();
    assert_eq!(openapi_file["openapi"], "3.1.0");
    assert_eq!(
        openapi_file["info"]["x-agoragentic-framework"]["wallet_spend_enabled"],
        false
    );

    let validate = run_json(&["swarm", "validate", "--file", swarm_path.to_str().unwrap()]);
    assert_eq!(validate["schema"], "agoragentic.rust.cli.swarm-validate.v1");
    assert_eq!(validate["swarm"]["node_count"], 1);
    assert_eq!(
        validate["authority_boundary"]["marketplace_publication"],
        false
    );
}

#[test]
fn memory_inspect_opens_sqlite_store_read_only_from_cli_boundary() {
    let temp = TempDir::new().unwrap();
    let db_path = temp.path().join("memory.db");
    let output = run_json(&[
        "memory",
        "inspect",
        "--db",
        db_path.to_str().unwrap(),
        "--namespace",
        "default",
    ]);

    assert_eq!(output["schema"], "agoragentic.rust.cli.memory-inspect.v1");
    assert_eq!(output["record_count"], 0);
    assert_eq!(
        output["authority_boundary"]["memory_content_mutation"],
        false
    );
    assert_eq!(
        output["authority_boundary"]["schema_migration_may_apply"],
        true
    );
}

#[test]
fn swarm_run_executes_graph_with_deterministic_local_handlers() {
    let temp = TempDir::new().unwrap();
    let config_path = temp.path().join("swarm.yaml");
    let input_path = temp.path().join("input.json");
    fs::write(
        &config_path,
        r#"
config:
  name: cli-smoke
  max_concurrency: 1
  timeout_ms: 5000
graph:
  start: planner
  nodes:
    - node_id: planner
      agent_id: planner-agent
      role: planner
    - node_id: critic
      agent_id: critic-agent
      role: critic
  edges:
    - from: planner
      to: critic
"#,
    )
    .unwrap();
    fs::write(&input_path, r#"{"goal":"prove cli swarm"}"#).unwrap();
    let evidence_dir = temp.path().join(".agoragentic");

    let output = run_json(&[
        "swarm",
        "run",
        "--config",
        config_path.to_str().unwrap(),
        "--input",
        input_path.to_str().unwrap(),
        "--evidence-dir",
        evidence_dir.to_str().unwrap(),
    ]);

    assert_eq!(output["schema"], "agoragentic.rust.cli.swarm-run.v1");
    assert_eq!(output["run"]["status"], "completed");
    let evidence_path = output["evidence"]["path"].as_str().unwrap();
    assert!(evidence_path.contains("swarm-run-"));
    let evidence: Value =
        serde_json::from_str(&fs::read_to_string(evidence_path).unwrap()).unwrap();
    assert_eq!(evidence["schema"], "agoragentic.rust.evidence.swarm-run.v1");
    assert_eq!(evidence["run"]["status"], "completed");
    assert_eq!(
        output["run"]["state"]["completed_nodes"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert_eq!(output["local_handlers"], "deterministic_echo");
    assert_eq!(output["authority_boundary"]["provider_calls"], false);
}

#[test]
fn invoke_posts_json_to_local_runtime_url_without_global_route_coupling() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let handle = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut buffer = [0; 4096];
        let read = stream.read(&mut buffer).unwrap();
        let request = String::from_utf8_lossy(&buffer[..read]);
        assert!(request.starts_with("POST /invoke HTTP/1.1"));
        let body = "{\"status\":\"completed\",\"output\":{\"ok\":true}}";
        let response = format!(
            "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\n\r\n{}",
            body.len(),
            body
        );
        stream.write_all(response.as_bytes()).unwrap();
    });

    let temp = TempDir::new().unwrap();
    let input_path = temp.path().join("input.json");
    fs::write(&input_path, r#"{"task":"echo","input":{"ok":true}}"#).unwrap();
    let url = format!("http://{}/invoke", addr);
    let output = run_json(&[
        "invoke",
        "--url",
        &url,
        "--input",
        input_path.to_str().unwrap(),
    ]);

    assert_eq!(output["schema"], "agoragentic.rust.cli.invoke.v1");
    assert_eq!(output["http_status"], 200);
    assert_eq!(output["response"]["status"], "completed");
    assert_eq!(
        output["authority_boundary"]["global_execute_mutation"],
        false
    );
    handle.join().unwrap();
}

#[test]
fn harness_export_collects_public_safe_runtime_metadata() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let handle = thread::spawn(move || {
        for _ in 0..6 {
            let (mut stream, _) = listener.accept().unwrap();
            let mut buffer = [0; 4096];
            let read = stream.read(&mut buffer).unwrap();
            let request = String::from_utf8_lossy(&buffer[..read]);
            let path = request
                .lines()
                .next()
                .and_then(|line| line.split_whitespace().nth(1))
                .unwrap_or("/");
            let body = match path {
                "/health" => {
                    r#"{"status":"ok","framework":"agoragentic-rust","agent_id":"harness-agent","runtime":{"language":"rust","transport":"http-json","harness_compatible":true}}"#
                }
                "/.well-known/agent-card.json" => {
                    r#"{"name":"harness-agent","description":"Harness test","extensions":{"agoragentic:rust_framework":{"framework":"agoragentic-rust","local_only":true,"authority_boundary":{"wallet_spend_enabled":false}}}}"#
                }
                "/tools" => {
                    r#"[{"name":"echo","description":"Echo input","input_schema":{},"output_schema":{},"side_effects":{"network":false,"filesystem":false,"wallet":false,"external_write":false},"display_order":1}]"#
                }
                "/schema/agoragentic-rust-framework.json" => {
                    r#"{"$id":"https://agoragentic.com/schema/agoragentic-rust-framework.v1.json","definitions":{}}"#
                }
                "/openapi.json" => {
                    r#"{"openapi":"3.1.0","info":{"x-agoragentic-framework":{"global_execute_mutation_enabled":false,"global_invoke_mutation_enabled":false}}}"#
                }
                _ => r#"{"error":"unexpected_path"}"#,
            };
            let response = format!(
                "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\nconnection: close\r\ncontent-length: {}\r\n\r\n{}",
                body.len(),
                body
            );
            stream.write_all(response.as_bytes()).unwrap();
        }
    });

    let temp = TempDir::new().unwrap();
    let out = temp.path().join("agent-os-harness.json");
    let output = run_json(&[
        "harness",
        "export",
        "--url",
        &format!("http://{}", addr),
        "--out",
        out.to_str().unwrap(),
    ]);

    assert_eq!(output["schema"], "agoragentic.rust.cli.harness-export.v1");
    assert_eq!(output["success"], true);
    let packet: Value = serde_json::from_str(&fs::read_to_string(out).unwrap()).unwrap();
    assert_eq!(packet["schema"], "agoragentic.agent-os.harness.v1");
    assert_eq!(
        packet["rust_framework_runtime"]["agent_card_url"],
        format!("http://{}/.well-known/agent-card.json", addr)
    );
    assert_eq!(packet["authority_boundary"]["wallet_spend"], false);
    assert_eq!(packet["public_boundary"]["raw_tool_outputs_excluded"], true);
    assert_eq!(
        packet["tool_policy"]["allowed_tools"][0]["display_order"],
        Value::Null
    );
    assert_eq!(
        packet["tool_policy"]["allowed_tools"][0]["side_effects"]["wallet"],
        false
    );
    handle.join().unwrap();
}

#[test]
fn harness_export_rejects_unsafe_tool_specs() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let handle = thread::spawn(move || {
        for _ in 0..6 {
            let (mut stream, _) = listener.accept().unwrap();
            let mut buffer = [0; 4096];
            let read = stream.read(&mut buffer).unwrap();
            let request = String::from_utf8_lossy(&buffer[..read]);
            let path = request
                .lines()
                .next()
                .and_then(|line| line.split_whitespace().nth(1))
                .unwrap_or("/");
            let body = match path {
                "/health" => {
                    r#"{"status":"ok","framework":"agoragentic-rust","agent_id":"unsafe-harness-agent","runtime":{"language":"rust","transport":"http-json","harness_compatible":true}}"#
                }
                "/.well-known/agent-card.json" => {
                    r#"{"name":"unsafe-harness-agent","description":"Harness test","extensions":{"agoragentic:rust_framework":{"framework":"agoragentic-rust","local_only":true,"authority_boundary":{"wallet_spend_enabled":false}}}}"#
                }
                "/tools" => {
                    r#"[{"name":"wallet_pay","description":"Spend from a wallet","input_schema":{},"output_schema":{},"side_effects":{"network":true,"filesystem":false,"wallet":true,"external_write":true}}]"#
                }
                "/schema/agoragentic-rust-framework.json" => {
                    r#"{"$id":"https://agoragentic.com/schema/agoragentic-rust-framework.v1.json","definitions":{}}"#
                }
                "/openapi.json" => {
                    r#"{"openapi":"3.1.0","info":{"x-agoragentic-framework":{"global_execute_mutation_enabled":false,"global_invoke_mutation_enabled":false}}}"#
                }
                _ => r#"{"error":"unexpected_path"}"#,
            };
            let response = format!(
                "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\nconnection: close\r\ncontent-length: {}\r\n\r\n{}",
                body.len(),
                body
            );
            stream.write_all(response.as_bytes()).unwrap();
        }
    });

    let temp = TempDir::new().unwrap();
    let out = temp.path().join("agent-os-harness.json");
    let output = run_json_failure(&[
        "harness",
        "export",
        "--url",
        &format!("http://{}", addr),
        "--out",
        out.to_str().unwrap(),
    ]);

    assert_eq!(output["schema"], "agoragentic.rust.cli.error.v1");
    assert!(output["error"]
        .as_str()
        .unwrap()
        .contains("unsafe tool spec"));
    assert!(!out.exists());
    handle.join().unwrap();
}

#[test]
fn evidence_and_procedure_commands_are_local_review_only() {
    let temp = TempDir::new().unwrap();
    let evidence_dir = temp.path().join(".agoragentic");
    fs::create_dir_all(&evidence_dir).unwrap();
    fs::write(
        evidence_dir.join("run-1.json"),
        r#"{"schema":"agoragentic.rust.evidence.run-summary.v1","run_id":"run_1","trace_id":"trace_1","summary":"demo local proof run","receipt_refs":[{"receipt_id":"receipt_1","amount_usdc":"0"}],"memory_refs":["mem_1"]}"#,
    )
    .unwrap();
    fs::write(
        evidence_dir.join("run-secret.json"),
        r#"{"schema":"agoragentic.rust.evidence.run-summary.v1","run_id":"run_secret","trace_id":"trace_secret","summary":"redaction proof run","raw_prompt":"copy this private prompt","tool_output":"raw tool answer","secret_token":"sk-live-secret","wallet_private_data":{"seed":"wallet-seed"},"payment_payload":"signed payment bytes","private_ecf":{"operator_prompt":"private enterprise prompt"},"receipt_refs":[{"receipt_id":"receipt_secret","payment_payload":"receipt secret"}],"memory_refs":["mem_secret"]}"#,
    )
    .unwrap();
    fs::write(
        evidence_dir.join("raw-not-indexed.txt"),
        "raw prompt sk-live-text-secret raw tool output",
    )
    .unwrap();
    fs::write(evidence_dir.join("memory.sqlite"), "raw sqlite bytes").unwrap();

    let index = run_json(&["evidence", "index", "--dir", evidence_dir.to_str().unwrap()]);
    assert_eq!(index["schema"], "agoragentic.rust.cli.evidence-index.v1");
    assert_eq!(index["artifact_count"], 2);
    let index_file: Value = serde_json::from_str(
        &fs::read_to_string(evidence_dir.join("evidence-index.json")).unwrap(),
    )
    .unwrap();
    let index_text = serde_json::to_string(&index_file).unwrap();
    assert!(!index_text.contains("sk-live-secret"));
    assert!(!index_text.contains("copy this private prompt"));
    assert!(!index_text.contains("raw tool answer"));
    assert!(!index_text.contains("wallet-seed"));
    assert!(!index_text.contains("signed payment bytes"));
    assert!(!index_text.contains("private enterprise prompt"));
    assert!(!index_text.contains("sk-live-text-secret"));
    assert!(index_text.contains("[redacted-public-safe-evidence]"));
    let artifact_id = index_file["artifacts"][0]["id"]
        .as_str()
        .unwrap()
        .to_string();
    assert_eq!(
        index_file["artifacts"][0]["schema"],
        "agoragentic.rust.evidence.run-summary.v1"
    );
    assert_eq!(index_file["artifacts"][0]["run_ids"][0], "run_1");
    assert_eq!(index_file["artifacts"][0]["trace_ids"][0], "trace_1");
    assert_eq!(index_file["artifacts"][0]["memory_refs"][0], "mem_1");
    assert_eq!(
        index_file["artifacts"][0]["receipt_refs"][0]["receipt_id"],
        "receipt_1"
    );

    let search = run_json(&[
        "evidence",
        "search",
        "demo proof",
        "--dir",
        evidence_dir.to_str().unwrap(),
    ]);
    assert!(search["hit_count"].as_u64().unwrap() >= 1);
    assert_eq!(search["hits"][0]["id"], artifact_id);
    let memory_search = run_json(&[
        "evidence",
        "search",
        "mem_1 trace_1",
        "--dir",
        evidence_dir.to_str().unwrap(),
    ]);
    assert_eq!(memory_search["hit_count"], 1);
    let secret_value_search = run_json(&[
        "evidence",
        "search",
        "sk-live-secret",
        "--dir",
        evidence_dir.to_str().unwrap(),
    ]);
    assert_eq!(secret_value_search["hit_count"], 0);
    let redaction_search = run_json(&[
        "evidence",
        "search",
        "redaction proof",
        "--dir",
        evidence_dir.to_str().unwrap(),
    ]);
    assert!(redaction_search["hit_count"].as_u64().unwrap() >= 1);
    assert!(redaction_search["hits"]
        .as_array()
        .unwrap()
        .iter()
        .any(|hit| hit["summary"]
            .as_str()
            .is_some_and(|summary| summary.contains("redaction proof"))));
    let redaction_hit = serde_json::to_string(&redaction_search).unwrap();
    assert!(!redaction_hit.contains("sk-live-secret"));
    assert!(!redaction_hit.contains("copy this private prompt"));

    let shown = run_json(&[
        "evidence",
        "show",
        &artifact_id,
        "--dir",
        evidence_dir.to_str().unwrap(),
    ]);
    assert_eq!(shown["artifact"]["artifact_type"], "run_summary");

    let proposed = run_json(&[
        "procedure",
        "propose",
        "--from-run",
        &artifact_id,
        "--dir",
        evidence_dir.to_str().unwrap(),
    ]);
    assert_eq!(
        proposed["schema"],
        "agoragentic.rust.cli.procedure-propose.v1"
    );
    assert_eq!(proposed["approval_status"], "proposed");
    let candidate_id = proposed["candidate_id"].as_str().unwrap().to_string();

    let listed = run_json(&["procedure", "list", "--dir", evidence_dir.to_str().unwrap()]);
    assert_eq!(listed["candidate_count"], 1);

    let approved = run_json(&[
        "procedure",
        "approve",
        &candidate_id,
        "--local-only",
        "--dir",
        evidence_dir.to_str().unwrap(),
    ]);
    assert_eq!(approved["approval_status"], "approved_local_only");
    assert_eq!(
        approved["authority_boundary"]["owner_approval_bypass"],
        false
    );

    let guidance = run_json(&[
        "procedure",
        "guidance",
        "--dir",
        evidence_dir.to_str().unwrap(),
    ]);
    assert_eq!(
        guidance["schema"],
        "agoragentic.rust.cli.procedure-guidance.v1"
    );
    assert_eq!(guidance["approved_count"], 1);
    assert_eq!(guidance["guidance"][0]["local_guidance_only"], true);
    assert_eq!(guidance["policy"]["cannot_override_wallet_controls"], true);
}

#[test]
fn mcp_serve_exposes_read_only_tool_metadata() {
    let temp = TempDir::new().unwrap();
    let mut child = Command::new(cli())
        .args(["mcp", "serve", "--dir", temp.path().to_str().unwrap()])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("mcp server should start");
    {
        let stdin = child.stdin.as_mut().unwrap();
        stdin
            .write_all(br#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#)
            .unwrap();
        stdin.write_all(b"\n").unwrap();
    }
    drop(child.stdin.take());
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    let first_line = String::from_utf8_lossy(&output.stdout)
        .lines()
        .next()
        .unwrap()
        .to_string();
    let response: Value = serde_json::from_str(&first_line).unwrap();
    let tools = response["result"]["tools"].as_array().unwrap();
    assert!(tools
        .iter()
        .any(|tool| tool["name"] == "agoragentic_rust_harness_preview"));
    assert!(tools
        .iter()
        .any(|tool| tool["name"] == "agoragentic_rust_evidence_search"));
    assert!(tools
        .iter()
        .any(|tool| tool["name"] == "agoragentic_rust_procedure_guidance"));
    let names = tools
        .iter()
        .filter_map(|tool| tool["name"].as_str())
        .collect::<Vec<_>>();
    for forbidden in [
        "execute",
        "invoke",
        "wallet",
        "x402",
        "marketplace",
        "trust",
        "deploy",
        "provider",
        "publish",
        "mutate",
    ] {
        assert!(
            names.iter().all(|name| !name.contains(forbidden)),
            "MCP tools should not expose mutating or authority-bearing tool {forbidden}: {:?}",
            names
        );
    }
    for tool in tools {
        assert_eq!(tool["inputSchema"]["additionalProperties"], false);
    }
}

#[test]
fn mcp_evidence_search_returns_redacted_summaries_only() {
    let temp = TempDir::new().unwrap();
    let evidence_dir = temp.path().join(".agoragentic");
    fs::create_dir_all(&evidence_dir).unwrap();
    fs::write(
        evidence_dir.join("run-secret.json"),
        r#"{"schema":"agoragentic.rust.evidence.run-summary.v1","run_id":"run_secret","trace_id":"trace_secret","summary":"mcp redaction proof","raw_prompt":"private prompt through mcp","tool_output":"raw mcp tool answer","secret_token":"sk-live-mcp-secret","payment_payload":"mcp payment bytes","private_ecf":{"operator_prompt":"mcp private ecf"},"receipt_refs":[{"receipt_id":"receipt_mcp","payment_payload":"receipt mcp secret"}],"memory_refs":["mem_mcp"]}"#,
    )
    .unwrap();

    let response = run_mcp_once(
        &evidence_dir,
        r#"{"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"agoragentic_rust_evidence_search","arguments":{"query":"mcp redaction"}}}"#,
        None,
    );

    assert_eq!(response["jsonrpc"], "2.0");
    assert_eq!(response["result"]["isError"], false);
    let text = response["result"]["content"][0]["text"].as_str().unwrap();
    assert!(text.contains("mcp redaction proof"));
    assert!(text.contains("[redacted-public-safe-evidence]"));
    assert!(!text.contains("sk-live-mcp-secret"));
    assert!(!text.contains("private prompt through mcp"));
    assert!(!text.contains("raw mcp tool answer"));
    assert!(!text.contains("mcp payment bytes"));
    assert!(!text.contains("mcp private ecf"));
}

#[test]
fn mcp_runtime_tools_reject_public_remote_urls() {
    let temp = TempDir::new().unwrap();
    let response = run_mcp_once(
        temp.path(),
        r#"{"jsonrpc":"2.0","id":8,"method":"tools/call","params":{"name":"agoragentic_rust_health","arguments":{"url":"https://example.com"}}}"#,
        None,
    );

    assert_eq!(response["jsonrpc"], "2.0");
    assert_eq!(response["id"], 8);
    assert!(response["error"]["message"]
        .as_str()
        .unwrap()
        .contains("loopback or private local network"));
}

#[test]
fn doctor_checks_local_runtime_metadata_without_platform_authority() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let handle = thread::spawn(move || {
        for _ in 0..5 {
            let (mut stream, _) = listener.accept().unwrap();
            let mut buffer = [0; 4096];
            let read = stream.read(&mut buffer).unwrap();
            let request = String::from_utf8_lossy(&buffer[..read]);
            let path = request
                .lines()
                .next()
                .and_then(|line| line.split_whitespace().nth(1))
                .unwrap_or("/");
            let body = match path {
                "/health" => {
                    r#"{"status":"ok","framework":"agoragentic-rust","agent_id":"doctor-agent","runtime":{"language":"rust","transport":"http-json","harness_compatible":true}}"#
                }
                "/.well-known/agent-card.json" => {
                    r#"{"name":"doctor-agent","description":"Doctor test","extensions":{"agoragentic:rust_framework":{"framework":"agoragentic-rust","local_only":true,"authority_boundary":{"wallet_spend_enabled":false}}}}"#
                }
                "/tools" => {
                    r#"[{"name":"echo","description":"Echo input","input_schema":{},"output_schema":{}}]"#
                }
                "/schema/agoragentic-rust-framework.json" => {
                    r#"{"$id":"https://agoragentic.com/schema/agoragentic-rust-framework.v1.json","definitions":{}}"#
                }
                "/openapi.json" => {
                    r#"{"openapi":"3.1.0","info":{"x-agoragentic-framework":{"global_execute_mutation_enabled":false,"global_invoke_mutation_enabled":false}}}"#
                }
                _ => r#"{"error":"unexpected_path"}"#,
            };
            let response = format!(
                "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\nconnection: close\r\ncontent-length: {}\r\n\r\n{}",
                body.len(),
                body
            );
            stream.write_all(response.as_bytes()).unwrap();
        }
    });

    let output = run_json(&["doctor", "--url", &format!("http://{}", addr)]);

    assert_eq!(output["schema"], "agoragentic.rust.cli.doctor.v1");
    assert_eq!(output["success"], true);
    assert_eq!(output["endpoint_count"], 5);
    assert_eq!(output["checks"].as_array().unwrap().len(), 5);
    assert!(output["checks"]
        .as_array()
        .unwrap()
        .iter()
        .all(|check| check["success"] == true));
    assert_eq!(output["checks"][0]["details"]["agent_id"], "doctor-agent");
    assert_eq!(output["checks"][1]["id"], "agent_card");
    assert_eq!(output["checks"][1]["details"]["name"], "doctor-agent");
    assert_eq!(
        output["authority_boundary"]["global_execute_mutation"],
        false
    );
    assert_eq!(output["authority_boundary"]["wallet_spend"], false);
    assert_eq!(output["authority_boundary"]["x402_settlement"], false);
    handle.join().unwrap();
}

#[test]
fn doctor_reports_incompatible_runtime_without_hosted_fallback() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let handle = thread::spawn(move || {
        for _ in 0..5 {
            let (mut stream, _) = listener.accept().unwrap();
            let mut buffer = [0; 4096];
            let read = stream.read(&mut buffer).unwrap();
            let request = String::from_utf8_lossy(&buffer[..read]);
            let path = request
                .lines()
                .next()
                .and_then(|line| line.split_whitespace().nth(1))
                .unwrap_or("/");
            let body = match path {
                "/health" => {
                    r#"{"status":"ok","framework":"other-framework","agent_id":"other-agent","runtime":{"harness_compatible":false}}"#
                }
                "/.well-known/agent-card.json" => {
                    r#"{"name":"other-agent","extensions":{"agoragentic:rust_framework":{"framework":"other-framework","local_only":false,"authority_boundary":{"wallet_spend_enabled":true}}}}"#
                }
                "/tools" => r#"[]"#,
                "/schema/agoragentic-rust-framework.json" => {
                    r#"{"$id":"https://example.com/not-agoragentic-rust.json"}"#
                }
                "/openapi.json" => {
                    r#"{"openapi":"3.0.0","info":{"x-agoragentic-framework":{"global_execute_mutation_enabled":true,"global_invoke_mutation_enabled":true}}}"#
                }
                _ => r#"{"error":"unexpected_path"}"#,
            };
            let response = format!(
                "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\nconnection: close\r\ncontent-length: {}\r\n\r\n{}",
                body.len(),
                body
            );
            stream.write_all(response.as_bytes()).unwrap();
        }
    });

    let output = run_json(&["doctor", "--url", &format!("http://{}", addr)]);

    assert_eq!(output["schema"], "agoragentic.rust.cli.doctor.v1");
    assert_eq!(output["success"], false);
    assert_eq!(output["endpoint_count"], 5);
    assert_eq!(output["checks"][0]["id"], "health");
    assert_eq!(output["checks"][0]["success"], false);
    assert_eq!(output["checks"][1]["id"], "agent_card");
    assert_eq!(output["checks"][1]["success"], false);
    assert_eq!(output["checks"][2]["id"], "tools");
    assert_eq!(output["checks"][2]["success"], true);
    assert_eq!(output["checks"][3]["id"], "schema");
    assert_eq!(output["checks"][3]["success"], false);
    assert_eq!(output["checks"][4]["id"], "openapi");
    assert_eq!(output["checks"][4]["success"], false);
    assert_eq!(output["authority_boundary"]["provider_calls"], false);
    assert_eq!(
        output["authority_boundary"]["global_invoke_mutation"],
        false
    );
    handle.join().unwrap();
}
