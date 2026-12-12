use agoragentic_core::{AgentError, Result};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::HashMap;
use url::Url;

fn default_metadata() -> Value {
    Value::Object(Map::new())
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AgentCapability {
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub tags: Vec<String>,
}

impl AgentCapability {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            description: String::new(),
            tags: vec![],
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AgentEndpoint {
    pub agent_id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub roles: Vec<String>,
    #[serde(default)]
    pub capabilities: Vec<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub a2a_url: Option<String>,
    #[serde(default = "default_metadata")]
    pub metadata: Value,
}

impl AgentEndpoint {
    pub fn new(agent_id: impl Into<String>, name: impl Into<String>) -> Self {
        Self {
            agent_id: agent_id.into(),
            name: name.into(),
            description: String::new(),
            roles: vec![],
            capabilities: vec![],
            tags: vec![],
            a2a_url: None,
            metadata: default_metadata(),
        }
    }

    pub fn with_a2a_url(mut self, a2a_url: impl Into<String>) -> Self {
        self.a2a_url = Some(a2a_url.into());
        self
    }

    pub fn with_roles<I, S>(mut self, roles: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.roles = roles.into_iter().map(Into::into).collect();
        self
    }

    pub fn with_capabilities<I, S>(mut self, capabilities: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.capabilities = capabilities.into_iter().map(Into::into).collect();
        self
    }

    pub fn with_tags<I, S>(mut self, tags: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.tags = tags.into_iter().map(Into::into).collect();
        self
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AgentDiscoveryQuery {
    #[serde(default)]
    pub agent_id: Option<String>,
    #[serde(default)]
    pub role: Option<String>,
    #[serde(default)]
    pub capability: Option<String>,
    #[serde(default)]
    pub tag: Option<String>,
}

impl AgentDiscoveryQuery {
    pub fn by_agent_id(agent_id: impl Into<String>) -> Self {
        Self {
            agent_id: Some(agent_id.into()),
            ..Self::default()
        }
    }

    pub fn by_role(role: impl Into<String>) -> Self {
        Self {
            role: Some(role.into()),
            ..Self::default()
        }
    }

    pub fn by_capability(capability: impl Into<String>) -> Self {
        Self {
            capability: Some(capability.into()),
            ..Self::default()
        }
    }

    pub fn by_tag(tag: impl Into<String>) -> Self {
        Self {
            tag: Some(tag.into()),
            ..Self::default()
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct AgentDirectory {
    #[serde(default)]
    agents: HashMap<String, AgentEndpoint>,
}

impl AgentDirectory {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register(&mut self, endpoint: AgentEndpoint) -> Result<AgentEndpoint> {
        validate_endpoint(&endpoint)?;
        self.agents
            .insert(endpoint.agent_id.clone(), endpoint.clone());
        Ok(endpoint)
    }

    pub fn get(&self, agent_id: &str) -> Option<&AgentEndpoint> {
        self.agents.get(agent_id)
    }

    pub fn remove(&mut self, agent_id: &str) -> Option<AgentEndpoint> {
        self.agents.remove(agent_id)
    }

    pub fn list(&self) -> Vec<AgentEndpoint> {
        let mut endpoints: Vec<_> = self.agents.values().cloned().collect();
        endpoints.sort_by(|a, b| a.agent_id.cmp(&b.agent_id));
        endpoints
    }

    pub fn discover(&self, query: &AgentDiscoveryQuery) -> Vec<AgentEndpoint> {
        self.list()
            .into_iter()
            .filter(|endpoint| matches_query(endpoint, query))
            .collect()
    }
}

fn validate_endpoint(endpoint: &AgentEndpoint) -> Result<()> {
    if endpoint.agent_id.trim().is_empty() {
        return Err(AgentError::InvalidRequest(
            "agent_id is required for local A2A registration".to_string(),
        ));
    }
    if endpoint.name.trim().is_empty() {
        return Err(AgentError::InvalidRequest(
            "name is required for local A2A registration".to_string(),
        ));
    }
    if let Some(a2a_url) = endpoint.a2a_url.as_deref() {
        validate_a2a_url(&endpoint.agent_id, a2a_url)?;
    }
    Ok(())
}

fn validate_a2a_url(agent_id: &str, raw_url: &str) -> Result<()> {
    let parsed = Url::parse(raw_url).map_err(|error| {
        AgentError::InvalidRequest(format!(
            "a2a_url for agent '{}' is not a valid URL: {}",
            agent_id, error
        ))
    })?;
    if parsed.scheme() != "http" && parsed.scheme() != "https" {
        return Err(AgentError::InvalidRequest(format!(
            "a2a_url for agent '{}' must use http or https",
            agent_id
        )));
    }
    if parsed.fragment().is_some() {
        return Err(AgentError::InvalidRequest(format!(
            "a2a_url for agent '{}' must not include a URL fragment",
            agent_id
        )));
    }
    if (parsed.path().is_empty() || parsed.path() == "/") && parsed.query().is_some() {
        return Err(AgentError::InvalidRequest(format!(
            "base a2a_url for agent '{}' must not include a query string",
            agent_id
        )));
    }
    Ok(())
}

fn matches_query(endpoint: &AgentEndpoint, query: &AgentDiscoveryQuery) -> bool {
    if let Some(agent_id) = query.agent_id.as_deref() {
        if endpoint.agent_id != agent_id {
            return false;
        }
    }
    if let Some(role) = query.role.as_deref() {
        if !contains_value(&endpoint.roles, role) {
            return false;
        }
    }
    if let Some(capability) = query.capability.as_deref() {
        if !contains_value(&endpoint.capabilities, capability) {
            return false;
        }
    }
    if let Some(tag) = query.tag.as_deref() {
        if !contains_value(&endpoint.tags, tag) {
            return false;
        }
    }
    true
}

fn contains_value(values: &[String], value: &str) -> bool {
    values.iter().any(|item| item == value)
}
