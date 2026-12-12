use crate::context_window::{ContextBuilder, ContextWindowPolicy, TokenEstimator};
use agoragentic_core::Result;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum MessageRole {
    System,
    User,
    Assistant,
    Tool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, JsonSchema)]
pub struct Message {
    pub role: MessageRole,
    pub content: String,
    pub metadata: Value,
}

impl Message {
    pub fn new(role: MessageRole, content: impl Into<String>) -> Self {
        Self {
            role,
            content: content.into(),
            metadata: Value::Object(Map::new()),
        }
    }

    pub fn system(content: impl Into<String>) -> Self {
        Self::new(MessageRole::System, content)
    }

    pub fn user(content: impl Into<String>) -> Self {
        Self::new(MessageRole::User, content)
    }

    pub fn assistant(content: impl Into<String>) -> Self {
        Self::new(MessageRole::Assistant, content)
    }

    pub fn tool(content: impl Into<String>) -> Self {
        Self::new(MessageRole::Tool, content)
    }

    pub fn with_metadata(mut self, metadata: Value) -> Self {
        self.metadata = metadata;
        self
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, JsonSchema)]
pub struct ConversationMemory {
    messages: Vec<Message>,
    policy: ContextWindowPolicy,
}

impl ConversationMemory {
    pub fn new(policy: ContextWindowPolicy) -> Self {
        Self {
            messages: Vec::new(),
            policy,
        }
    }

    pub fn with_default_policy() -> Self {
        Self::new(ContextWindowPolicy::default())
    }

    pub fn add_message(&mut self, message: Message) {
        self.messages.push(message);
    }

    pub fn push(&mut self, role: MessageRole, content: impl Into<String>) {
        self.add_message(Message::new(role, content));
    }

    pub fn messages(&self) -> &[Message] {
        &self.messages
    }

    pub fn policy(&self) -> &ContextWindowPolicy {
        &self.policy
    }

    pub fn build_context(&self, estimator: &dyn TokenEstimator) -> Result<Vec<Message>> {
        ContextBuilder::new(self.policy.clone()).build(&self.messages, estimator)
    }
}
