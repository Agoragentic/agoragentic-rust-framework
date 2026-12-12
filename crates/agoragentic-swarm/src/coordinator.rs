use crate::bus::A2ABus;
use crate::events::SwarmEvent;
use crate::graph::{Swarm, SwarmNode, SwarmRun, SwarmRunStatus, SwarmState};
use crate::message::{A2AEnvelope, A2AError, A2AMessage, A2AResponse, A2AResponseStatus};
use crate::retry::RetryPolicy;
use agoragentic_core::{AgentError, Result};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::Notify;
use tokio::task::JoinSet;
use uuid::Uuid;

#[derive(Clone)]
pub struct SwarmCancelToken {
    inner: Arc<SwarmCancelInner>,
}

struct SwarmCancelInner {
    cancelled: AtomicBool,
    notify: Notify,
}

impl fmt::Debug for SwarmCancelToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SwarmCancelToken")
            .field("cancelled", &self.is_cancelled())
            .finish()
    }
}

impl Default for SwarmCancelToken {
    fn default() -> Self {
        Self::new()
    }
}

impl SwarmCancelToken {
    pub fn new() -> Self {
        Self {
            inner: Arc::new(SwarmCancelInner {
                cancelled: AtomicBool::new(false),
                notify: Notify::new(),
            }),
        }
    }

    pub fn cancel(&self) {
        self.inner.cancelled.store(true, Ordering::SeqCst);
        self.inner.notify.notify_waiters();
    }

    pub fn is_cancelled(&self) -> bool {
        self.inner.cancelled.load(Ordering::SeqCst)
    }

    async fn cancelled(&self) {
        if self.is_cancelled() {
            return;
        }
        self.inner.notify.notified().await;
    }
}

#[derive(Debug, Clone)]
pub struct SwarmRunOptions {
    pub input: Value,
    pub caller_agent_id: String,
    pub cancel_token: SwarmCancelToken,
}

impl SwarmRunOptions {
    pub fn new(input: Value) -> Self {
        Self {
            input,
            caller_agent_id: "swarm-coordinator".to_string(),
            cancel_token: SwarmCancelToken::new(),
        }
    }

    pub fn with_caller_agent_id(mut self, caller_agent_id: impl Into<String>) -> Self {
        self.caller_agent_id = caller_agent_id.into();
        self
    }

    pub fn with_cancel_token(mut self, cancel_token: SwarmCancelToken) -> Self {
        self.cancel_token = cancel_token;
        self
    }
}

pub struct SwarmCoordinator<B> {
    bus: B,
}

impl<B> SwarmCoordinator<B>
where
    B: A2ABus,
{
    pub fn new(bus: B) -> Self {
        Self { bus }
    }

    pub fn bus(&self) -> &B {
        &self.bus
    }

    pub async fn invoke_agent(
        &self,
        envelope: A2AEnvelope,
        timeout: Duration,
    ) -> Result<A2AResponse> {
        self.bus.invoke(envelope, timeout).await
    }
}

impl<B> SwarmCoordinator<B>
where
    B: A2ABus + Clone + Send + Sync + 'static,
{
    pub async fn run_swarm(&self, swarm: Swarm, input: Value) -> Result<SwarmRun> {
        self.run_swarm_with_options(swarm, SwarmRunOptions::new(input))
            .await
    }

    pub async fn run_swarm_with_options(
        &self,
        swarm: Swarm,
        options: SwarmRunOptions,
    ) -> Result<SwarmRun> {
        swarm.validate()?;

        let mut run = SwarmRun {
            run_id: Uuid::new_v4().to_string(),
            status: SwarmRunStatus::Running,
            graph: swarm.graph.clone(),
            state: SwarmState::default(),
            events: vec![SwarmEvent::RunStarted {
                run_id: String::new(),
                swarm_name: swarm.config.name.clone(),
            }],
        };
        if let Some(SwarmEvent::RunStarted { run_id, .. }) = run.events.first_mut() {
            *run_id = run.run_id.clone();
        }

        let mut execution = ExecutionState::new(&swarm);
        execution.schedule_initial(&swarm.graph.start);

        while !execution.ready.is_empty() {
            if options.cancel_token.is_cancelled() {
                cancel_run(&mut run, "cancelled before scheduling next swarm wave");
                return Ok(run);
            }

            let wave = execution.take_ready_wave(swarm.config.max_concurrency);
            if wave.is_empty() {
                break;
            }

            let mut join_set = JoinSet::new();
            for node_id in wave {
                let Some(node) = swarm.graph.node(&node_id).cloned() else {
                    return Err(AgentError::InvalidRequest(format!(
                        "swarm node '{}' is not declared",
                        node_id
                    )));
                };
                let bus = self.bus.clone();
                let run_id = run.run_id.clone();
                let node_input = build_node_input(&run_id, &node, &options.input, &run.state);
                let caller_agent_id = options.caller_agent_id.clone();
                let cancel_token = options.cancel_token.clone();
                let retry_policy = node
                    .retry_policy
                    .clone()
                    .unwrap_or_else(|| swarm.config.retry_policy.clone());
                let timeout = Duration::from_millis(swarm.config.timeout_ms);
                join_set.spawn(async move {
                    execute_node(NodeExecutionRequest {
                        run_id,
                        node,
                        input: node_input,
                        caller_agent_id,
                        timeout,
                        retry_policy,
                        cancel_token,
                        bus,
                    })
                    .await
                });
            }

            while let Some(joined) = join_set.join_next().await {
                let execution_result = match joined {
                    Ok(result) => result,
                    Err(err) => NodeExecutionResult {
                        node_id: "unknown".to_string(),
                        response: A2AResponse {
                            task_id: Uuid::new_v4().to_string(),
                            agent_id: "unknown".to_string(),
                            status: A2AResponseStatus::Failed,
                            output: None,
                            error: Some(A2AError::new("swarm_join_error", err.to_string())),
                            trace: agoragentic_core::TraceContext::new(),
                            duration_ms: None,
                            metadata: json!({}),
                        },
                        events: vec![],
                    },
                };

                run.events.extend(execution_result.events);
                execution.record_visit(&execution_result.node_id);

                match execution_result.response.status {
                    A2AResponseStatus::Completed => {
                        let output = execution_result
                            .response
                            .output
                            .clone()
                            .unwrap_or(Value::Null);
                        push_unique(&mut run.state.completed_nodes, &execution_result.node_id);
                        run.state
                            .node_outputs
                            .insert(execution_result.node_id.clone(), output.clone());
                        run.events.push(SwarmEvent::NodeCompleted {
                            run_id: run.run_id.clone(),
                            node_id: execution_result.node_id.clone(),
                            output: output.clone(),
                        });

                        for edge in swarm.graph.outgoing_edges(&execution_result.node_id) {
                            let condition_matches = evaluate_edge_condition(
                                edge.condition.as_deref(),
                                &output,
                                &run.state,
                            )?;
                            execution.record_edge_decision(&edge.from, &edge.to, condition_matches);
                        }
                    }
                    A2AResponseStatus::TimedOut | A2AResponseStatus::Failed => {
                        if execution_result
                            .response
                            .error
                            .as_ref()
                            .is_some_and(|err| err.code == "swarm_cancelled")
                        {
                            cancel_run(&mut run, "swarm run was cancelled during node execution");
                            return Ok(run);
                        }
                        let message = execution_result
                            .response
                            .error
                            .as_ref()
                            .map(|err| format!("{}: {}", err.code, err.message))
                            .unwrap_or_else(|| {
                                "swarm node failed without error details".to_string()
                            });
                        push_unique(&mut run.state.failed_nodes, &execution_result.node_id);
                        run.events.push(SwarmEvent::NodeFailed {
                            run_id: run.run_id.clone(),
                            node_id: execution_result.node_id.clone(),
                            error: message.clone(),
                        });
                        run.events.push(SwarmEvent::RunFailed {
                            run_id: run.run_id.clone(),
                            error: message,
                        });
                        run.status = SwarmRunStatus::Failed;
                        return Ok(run);
                    }
                }
            }

            reconcile_ready_and_skipped(&swarm, &mut execution, &mut run);
        }

        if options.cancel_token.is_cancelled() {
            cancel_run(&mut run, "cancelled after swarm wave completed");
            return Ok(run);
        }

        if execution.has_unfinished_reachable_nodes(&swarm) {
            let message = "swarm graph ended with reachable nodes that never became runnable";
            run.events.push(SwarmEvent::RunFailed {
                run_id: run.run_id.clone(),
                error: message.to_string(),
            });
            run.status = SwarmRunStatus::Failed;
            return Ok(run);
        }

        run.status = SwarmRunStatus::Completed;
        run.events.push(SwarmEvent::RunCompleted {
            run_id: run.run_id.clone(),
        });
        Ok(run)
    }
}

#[derive(Debug, Clone)]
struct NodeExecutionResult {
    node_id: String,
    response: A2AResponse,
    events: Vec<SwarmEvent>,
}

struct NodeExecutionRequest<B> {
    bus: B,
    run_id: String,
    node: SwarmNode,
    input: Value,
    caller_agent_id: String,
    timeout: Duration,
    retry_policy: RetryPolicy,
    cancel_token: SwarmCancelToken,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct EdgeKey {
    from: String,
    to: String,
}

#[derive(Debug)]
struct ExecutionState {
    ready: Vec<String>,
    queued: HashSet<String>,
    skipped: HashSet<String>,
    visits: HashMap<String, usize>,
    edge_fires: HashMap<EdgeKey, usize>,
    consumed_edge_fires: HashMap<EdgeKey, usize>,
    reachable: HashSet<String>,
    max_node_visits: usize,
}

impl ExecutionState {
    fn new(swarm: &Swarm) -> Self {
        Self {
            ready: vec![],
            queued: HashSet::new(),
            skipped: HashSet::new(),
            visits: HashMap::new(),
            edge_fires: HashMap::new(),
            consumed_edge_fires: HashMap::new(),
            reachable: swarm.graph.reachable_node_ids(),
            max_node_visits: swarm.config.max_node_visits,
        }
    }

    fn schedule_initial(&mut self, node_id: &str) {
        self.schedule(node_id);
    }

    fn schedule(&mut self, node_id: &str) {
        if self.queued.insert(node_id.to_string()) {
            self.ready.push(node_id.to_string());
        }
    }

    fn take_ready_wave(&mut self, max_concurrency: usize) -> Vec<String> {
        let limit = max_concurrency.max(1);
        let mut wave = vec![];
        while wave.len() < limit && !self.ready.is_empty() {
            let node_id = self.ready.remove(0);
            self.queued.remove(&node_id);
            if self.visit_count(&node_id) < self.max_node_visits {
                wave.push(node_id);
            }
        }
        wave
    }

    fn record_visit(&mut self, node_id: &str) {
        *self.visits.entry(node_id.to_string()).or_default() += 1;
    }

    fn visit_count(&self, node_id: &str) -> usize {
        *self.visits.get(node_id).unwrap_or(&0)
    }

    fn record_edge_decision(&mut self, from: &str, to: &str, matched: bool) {
        let key = EdgeKey {
            from: from.to_string(),
            to: to.to_string(),
        };
        if matched {
            *self.edge_fires.entry(key).or_default() += 1;
        }
    }

    fn mark_consumed(&mut self, incoming_edges: &[EdgeKey]) {
        for key in incoming_edges {
            let fires = *self.edge_fires.get(key).unwrap_or(&0);
            self.consumed_edge_fires.insert(key.clone(), fires);
        }
    }

    fn has_unfinished_reachable_nodes(&self, swarm: &Swarm) -> bool {
        swarm.graph.nodes.iter().any(|node| {
            self.reachable.contains(&node.node_id)
                && self.visit_count(&node.node_id) == 0
                && !self.skipped.contains(&node.node_id)
        })
    }
}

async fn execute_node<B>(request: NodeExecutionRequest<B>) -> NodeExecutionResult
where
    B: A2ABus,
{
    let NodeExecutionRequest {
        bus,
        run_id,
        node,
        input,
        caller_agent_id,
        timeout,
        retry_policy,
        cancel_token,
    } = request;
    let attempts = retry_policy.max_attempts.max(1);
    let mut events = vec![];
    let mut last_response = None;

    for attempt in 1..=attempts {
        if cancel_token.is_cancelled() {
            let envelope = A2AEnvelope::new(
                caller_agent_id.clone(),
                node.agent_id.clone(),
                A2AMessage::task(node_task(&node), input.clone()),
            );
            return NodeExecutionResult {
                node_id: node.node_id,
                response: A2AResponse::failed(
                    &envelope,
                    "swarm-coordinator",
                    A2AError::new("swarm_cancelled", "swarm run was cancelled"),
                ),
                events,
            };
        }

        let envelope = A2AEnvelope::new(
            caller_agent_id.clone(),
            node.agent_id.clone(),
            A2AMessage::task(node_task(&node), input.clone()),
        );
        events.push(SwarmEvent::NodeStarted {
            run_id: run_id.clone(),
            node_id: node.node_id.clone(),
        });
        events.push(SwarmEvent::MessageSent {
            envelope: envelope.clone(),
        });

        let response = tokio::select! {
            response = bus.invoke(envelope.clone(), timeout) => match response {
                Ok(response) => response,
                Err(err) => A2AResponse::failed(
                    &envelope,
                    node.agent_id.clone(),
                    A2AError::new(err.code(), err.to_string()).retryable(true),
                ),
            },
            _ = cancel_token.cancelled() => A2AResponse::failed(
                &envelope,
                node.agent_id.clone(),
                A2AError::new("swarm_cancelled", "swarm run was cancelled"),
            ),
        };
        events.push(SwarmEvent::MessageCompleted {
            response: response.clone(),
        });

        if response.status == A2AResponseStatus::Completed {
            return NodeExecutionResult {
                node_id: node.node_id,
                response,
                events,
            };
        }

        let should_retry = attempt < attempts && response_is_retryable(&response);
        if should_retry {
            let error = response
                .error
                .as_ref()
                .map(|err| format!("{}: {}", err.code, err.message))
                .unwrap_or_else(|| "node failed without structured error".to_string());
            events.push(SwarmEvent::NodeRetryScheduled {
                run_id: run_id.clone(),
                node_id: node.node_id.clone(),
                attempt: attempt + 1,
                error,
            });
            sleep_before_retry(&retry_policy, attempt, &cancel_token).await;
        }
        last_response = Some(response);
    }

    NodeExecutionResult {
        node_id: node.node_id,
        response: last_response.expect("at least one node attempt is always executed"),
        events,
    }
}

fn reconcile_ready_and_skipped(swarm: &Swarm, execution: &mut ExecutionState, run: &mut SwarmRun) {
    loop {
        let mut changed = false;
        for node in &swarm.graph.nodes {
            if execution.queued.contains(&node.node_id)
                || execution.skipped.contains(&node.node_id)
                || execution.visit_count(&node.node_id) >= execution.max_node_visits
            {
                continue;
            }

            let incoming = swarm.graph.incoming_edges(&node.node_id);
            if incoming.is_empty() {
                continue;
            }
            let edge_keys: Vec<_> = incoming
                .iter()
                .map(|edge| EdgeKey {
                    from: edge.from.clone(),
                    to: edge.to.clone(),
                })
                .collect();

            if edge_keys.iter().all(|key| {
                let fired = *execution.edge_fires.get(key).unwrap_or(&0);
                let consumed = *execution.consumed_edge_fires.get(key).unwrap_or(&0);
                fired > consumed
            }) {
                execution.mark_consumed(&edge_keys);
                execution.schedule(&node.node_id);
                changed = true;
                continue;
            }

            let all_sources_exhausted = incoming.iter().all(|edge| {
                execution.visit_count(&edge.from) >= execution.max_node_visits
                    || execution.skipped.contains(&edge.from)
            });
            if all_sources_exhausted {
                execution.skipped.insert(node.node_id.clone());
                push_unique(&mut run.state.skipped_nodes, &node.node_id);
                run.events.push(SwarmEvent::NodeSkipped {
                    run_id: run.run_id.clone(),
                    node_id: node.node_id.clone(),
                    reason: "incoming edge conditions were not satisfied".to_string(),
                });
                for edge in swarm.graph.outgoing_edges(&node.node_id) {
                    execution.record_edge_decision(&edge.from, &edge.to, false);
                }
                changed = true;
            }
        }

        if !changed {
            break;
        }
    }
}

fn evaluate_edge_condition(
    condition: Option<&str>,
    output: &Value,
    state: &SwarmState,
) -> Result<bool> {
    let Some(raw_condition) = condition else {
        return Ok(true);
    };
    let condition = raw_condition.trim();
    if condition.is_empty()
        || condition.eq_ignore_ascii_case("always")
        || condition.eq_ignore_ascii_case("success")
        || condition.eq_ignore_ascii_case("completed")
    {
        return Ok(true);
    }
    if condition.eq_ignore_ascii_case("never") {
        return Ok(false);
    }

    for op in ["==", "!="] {
        if let Some((left, right)) = condition.split_once(op) {
            let actual = condition_value(left.trim(), output, state)?;
            let expected = parse_condition_literal(right.trim());
            return Ok(if op == "==" {
                actual == expected
            } else {
                actual != expected
            });
        }
    }

    Ok(is_truthy(&condition_value(condition, output, state)?))
}

fn condition_value(path: &str, output: &Value, state: &SwarmState) -> Result<Value> {
    if path == "output" {
        return Ok(output.clone());
    }
    if let Some(rest) = path.strip_prefix("output.") {
        return Ok(dot_path(output, rest).cloned().unwrap_or(Value::Null));
    }
    if path == "state" {
        return Ok(state.data.clone());
    }
    if let Some(rest) = path.strip_prefix("state.") {
        return Ok(dot_path(&state.data, rest).cloned().unwrap_or(Value::Null));
    }
    if let Some(rest) = path.strip_prefix("node_outputs.") {
        let mut parts = rest.splitn(2, '.');
        let Some(node_id) = parts.next() else {
            return Ok(Value::Null);
        };
        let Some(node_output) = state.node_outputs.get(node_id) else {
            return Ok(Value::Null);
        };
        if let Some(path) = parts.next() {
            return Ok(dot_path(node_output, path).cloned().unwrap_or(Value::Null));
        }
        return Ok(node_output.clone());
    }

    Err(AgentError::InvalidRequest(format!(
        "unsupported swarm edge condition '{}'",
        path
    )))
}

fn dot_path<'a>(value: &'a Value, path: &str) -> Option<&'a Value> {
    let mut current = value;
    for part in path.split('.') {
        if part.is_empty() {
            return None;
        }
        current = current.get(part)?;
    }
    Some(current)
}

fn parse_condition_literal(raw: &str) -> Value {
    serde_json::from_str(raw).unwrap_or_else(|_| Value::String(raw.trim_matches('"').to_string()))
}

fn is_truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(value) => *value,
        Value::Number(value) => value.as_f64().is_some_and(|number| number != 0.0),
        Value::String(value) => !value.is_empty(),
        Value::Array(value) => !value.is_empty(),
        Value::Object(value) => !value.is_empty(),
    }
}

fn build_node_input(run_id: &str, node: &SwarmNode, input: &Value, state: &SwarmState) -> Value {
    json!({
        "input": input,
        "swarm": {
            "run_id": run_id,
            "node_id": node.node_id,
            "agent_id": node.agent_id,
            "role": node.role,
            "metadata": node.metadata
        },
        "state": state.data,
        "node_outputs": state.node_outputs,
        "completed_nodes": state.completed_nodes,
        "failed_nodes": state.failed_nodes,
        "skipped_nodes": state.skipped_nodes
    })
}

fn node_task(node: &SwarmNode) -> String {
    node.role.clone().unwrap_or_else(|| node.node_id.clone())
}

fn response_is_retryable(response: &A2AResponse) -> bool {
    response.status == A2AResponseStatus::TimedOut
        || response.error.as_ref().is_some_and(|error| error.retryable)
}

async fn sleep_before_retry(policy: &RetryPolicy, attempt: u32, cancel_token: &SwarmCancelToken) {
    let base = policy.initial_backoff_ms;
    if base == 0 {
        return;
    }
    let multiplier = 2_u64.saturating_pow(attempt.saturating_sub(1));
    let delay_ms = base.saturating_mul(multiplier).min(policy.max_backoff_ms);
    if delay_ms == 0 {
        return;
    }
    tokio::select! {
        _ = tokio::time::sleep(Duration::from_millis(delay_ms)) => {}
        _ = cancel_token.cancelled() => {}
    }
}

fn push_unique(values: &mut Vec<String>, value: &str) {
    if !values.iter().any(|existing| existing == value) {
        values.push(value.to_string());
    }
}

fn cancel_run(run: &mut SwarmRun, reason: &str) {
    run.status = SwarmRunStatus::Cancelled;
    run.events.push(SwarmEvent::RunCancelled {
        run_id: run.run_id.clone(),
        reason: reason.to_string(),
    });
}
