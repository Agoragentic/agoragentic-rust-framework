use crate::directory::AgentEndpoint;
use crate::errors::A2AResult;
use agoragentic_core::AgentError;
use url::Url;

pub const DEFAULT_A2A_INVOKE_PATH: &str = "/a2a/invoke";

pub fn resolve_a2a_invoke_url(endpoint: &AgentEndpoint) -> A2AResult<String> {
    let Some(raw_url) = endpoint.a2a_url.as_deref() else {
        return Err(AgentError::InvalidRequest(
            "Agent endpoint does not declare an A2A HTTP URL".to_string(),
        ));
    };

    let mut parsed = Url::parse(raw_url).map_err(|error| {
        AgentError::InvalidRequest(format!(
            "a2a_url for agent '{}' is not a valid URL: {}",
            endpoint.agent_id, error
        ))
    })?;

    if parsed.scheme() != "http" && parsed.scheme() != "https" {
        return Err(AgentError::InvalidRequest(format!(
            "a2a_url for agent '{}' must use http or https",
            endpoint.agent_id
        )));
    }

    if parsed.fragment().is_some() {
        return Err(AgentError::InvalidRequest(format!(
            "a2a_url for agent '{}' must not include a URL fragment",
            endpoint.agent_id
        )));
    }

    if parsed.path().is_empty() || parsed.path() == "/" {
        if parsed.query().is_some() {
            return Err(AgentError::InvalidRequest(format!(
                "base a2a_url for agent '{}' must not include a query string",
                endpoint.agent_id
            )));
        }
        parsed.set_path(DEFAULT_A2A_INVOKE_PATH);
    }

    Ok(parsed.to_string())
}
