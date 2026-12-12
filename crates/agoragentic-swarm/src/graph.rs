use crate::retry::RetryPolicy;
use agoragentic_core::{AgentError, Result};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::{HashMap, HashSet, VecDeque};
use uuid::Uuid;

fn default_state_data() -> Value {
    Value::Object(Map::new())
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SwarmConfig {
    pub name: String,
    #[serde(default = "default_max_concurrency")]
    pub max_concurrency: usize,
    #[serde(default = "default_timeout_ms")]
    pub timeout_ms: u64,
    #[serde(default = "default_max_node_visits")]
    pub max_node_visits: usize,
    #[serde(default)]
    pub retry_policy: RetryPolicy,
}

impl SwarmConfig {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            max_concurrency: default_max_concurrency(),
            timeout_ms: default_timeout_ms(),
            max_node_visits: default_max_node_visits(),
            retry_policy: RetryPolicy::default(),
        }
    }
}

fn default_max_concurrency() -> usize {
    1
}

fn default_timeout_ms() -> u64 {
    30_000
}

fn default_max_node_visits() -> usize {
    1
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SwarmNode {
    pub node_id: String,
    pub agent_id: String,
    #[serde(default)]
    pub role: Option<String>,
    #[serde(default)]
    pub retry_policy: Option<RetryPolicy>,
    #[serde(default = "default_state_data")]
    pub metadata: Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SwarmEdge {
    pub from: String,
    pub to: String,
    #[serde(default)]
    pub condition: Option<String>,
    #[serde(default = "default_state_data")]
    pub metadata: Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SwarmGraph {
    pub start: String,
    #[serde(default)]
    pub nodes: Vec<SwarmNode>,
    #[serde(default)]
    pub edges: Vec<SwarmEdge>,
}

impl SwarmGraph {
    pub fn validate(&self) -> Result<()> {
        if self.start.trim().is_empty() {
            return Err(AgentError::InvalidRequest(
                "swarm graph start node is required".to_string(),
            ));
        }

        let mut node_ids = HashSet::new();
        for node in &self.nodes {
            if node.node_id.trim().is_empty() {
                return Err(AgentError::InvalidRequest(
                    "swarm graph node_id is required".to_string(),
                ));
            }
            if !node_ids.insert(node.node_id.clone()) {
                return Err(AgentError::InvalidRequest(format!(
                    "duplicate swarm graph node_id: {}",
                    node.node_id
                )));
            }
        }

        if !node_ids.contains(&self.start) {
            return Err(AgentError::InvalidRequest(format!(
                "swarm graph start node '{}' is not declared",
                self.start
            )));
        }

        for edge in &self.edges {
            if !node_ids.contains(&edge.from) || !node_ids.contains(&edge.to) {
                return Err(AgentError::InvalidRequest(format!(
                    "swarm edge {} -> {} references an unknown node",
                    edge.from, edge.to
                )));
            }
        }

        let reachable = self.reachable_node_ids();
        let unreachable: Vec<_> = node_ids.difference(&reachable).cloned().collect();
        if !unreachable.is_empty() {
            return Err(AgentError::InvalidRequest(format!(
                "swarm graph nodes are not reachable from start '{}': {}",
                self.start,
                unreachable.join(", ")
            )));
        }

        Ok(())
    }

    pub fn node(&self, node_id: &str) -> Option<&SwarmNode> {
        self.nodes.iter().find(|node| node.node_id == node_id)
    }

    pub fn incoming_edges(&self, node_id: &str) -> Vec<&SwarmEdge> {
        self.edges
            .iter()
            .filter(|edge| edge.to == node_id)
            .collect()
    }

    pub fn outgoing_edges(&self, node_id: &str) -> Vec<&SwarmEdge> {
        self.edges
            .iter()
            .filter(|edge| edge.from == node_id)
            .collect()
    }

    pub fn reachable_node_ids(&self) -> HashSet<String> {
        let mut reachable = HashSet::new();
        let mut queue = VecDeque::from([self.start.clone()]);
        while let Some(node_id) = queue.pop_front() {
            if !reachable.insert(node_id.clone()) {
                continue;
            }
            for edge in self.outgoing_edges(&node_id) {
                queue.push_back(edge.to.clone());
            }
        }
        reachable
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SwarmState {
    #[serde(default = "default_state_data")]
    pub data: Value,
    #[serde(default)]
    pub completed_nodes: Vec<String>,
    #[serde(default)]
    pub failed_nodes: Vec<String>,
    #[serde(default)]
    pub skipped_nodes: Vec<String>,
    #[serde(default)]
    pub node_outputs: HashMap<String, Value>,
}

impl Default for SwarmState {
    fn default() -> Self {
        Self {
            data: default_state_data(),
            completed_nodes: vec![],
            failed_nodes: vec![],
            skipped_nodes: vec![],
            node_outputs: HashMap::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SwarmRunStatus {
    Pending,
    Running,
    Completed,
    Failed,
    Cancelled,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SwarmRun {
    pub run_id: String,
    pub status: SwarmRunStatus,
    pub graph: SwarmGraph,
    #[serde(default)]
    pub state: SwarmState,
    #[serde(default)]
    pub events: Vec<crate::events::SwarmEvent>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Swarm {
    pub config: SwarmConfig,
    pub graph: SwarmGraph,
}

impl Swarm {
    pub fn new(config: SwarmConfig, graph: SwarmGraph) -> Result<Self> {
        graph.validate()?;
        Ok(Self { config, graph })
    }

    pub fn from_json_str(raw: &str) -> Result<Self> {
        let swarm: Self = serde_json::from_str(raw)
            .map_err(|err| AgentError::Serialization(format!("invalid swarm JSON: {}", err)))?;
        swarm.validate()?;
        Ok(swarm)
    }

    pub fn from_yaml_str(raw: &str) -> Result<Self> {
        let swarm: Self = serde_yaml_ng::from_str(raw)
            .map_err(|err| AgentError::Serialization(format!("invalid swarm YAML: {}", err)))?;
        swarm.validate()?;
        Ok(swarm)
    }

    pub fn validate(&self) -> Result<()> {
        if self.config.name.trim().is_empty() {
            return Err(AgentError::InvalidRequest(
                "swarm config name is required".to_string(),
            ));
        }
        if self.config.max_concurrency == 0 {
            return Err(AgentError::InvalidRequest(
                "swarm max_concurrency must be at least 1".to_string(),
            ));
        }
        if self.config.max_node_visits == 0 {
            return Err(AgentError::InvalidRequest(
                "swarm max_node_visits must be at least 1".to_string(),
            ));
        }
        self.graph.validate()
    }

    pub fn new_run(&self, status: SwarmRunStatus, state: SwarmState) -> SwarmRun {
        SwarmRun {
            run_id: Uuid::new_v4().to_string(),
            status,
            graph: self.graph.clone(),
            state,
            events: vec![],
        }
    }
}
