use crate::conversation::{Message, MessageRole};
use agoragentic_core::{AgentError, Result};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, JsonSchema)]
pub struct ContextWindowPolicy {
    pub max_tokens: usize,
    pub preserve_last_turns: usize,
    pub summarize_older: bool,
}

impl Default for ContextWindowPolicy {
    fn default() -> Self {
        Self {
            max_tokens: 4000,
            preserve_last_turns: 4,
            summarize_older: false,
        }
    }
}

pub trait TokenEstimator: Send + Sync {
    fn estimate_text_tokens(&self, text: &str) -> usize;

    fn estimate_message_tokens(&self, message: &Message) -> usize {
        self.estimate_text_tokens(&message.content)
            .saturating_add(4)
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct ApproxTokenEstimator;

impl TokenEstimator for ApproxTokenEstimator {
    fn estimate_text_tokens(&self, text: &str) -> usize {
        let char_count = text.chars().count();
        if char_count == 0 {
            0
        } else {
            char_count.div_ceil(4).max(1)
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, JsonSchema)]
pub struct ContextBuilder {
    pub policy: ContextWindowPolicy,
}

impl ContextBuilder {
    pub fn new(policy: ContextWindowPolicy) -> Self {
        Self { policy }
    }

    pub fn build(
        &self,
        messages: &[Message],
        estimator: &dyn TokenEstimator,
    ) -> Result<Vec<Message>> {
        if messages.is_empty() {
            return Ok(Vec::new());
        }

        if self.policy.summarize_older {
            return Err(AgentError::PolicyBlocked(
                "conversation summarization requested but no summarizer is configured".to_string(),
            ));
        }

        if self.policy.max_tokens == 0 {
            return Err(AgentError::PolicyBlocked(
                "context window token budget must be greater than zero".to_string(),
            ));
        }

        let mut selected = BTreeSet::new();
        let mut used_tokens = 0_usize;

        for (index, message) in messages.iter().enumerate() {
            if message.role == MessageRole::System {
                let token_count = estimator.estimate_message_tokens(message);
                if used_tokens.saturating_add(token_count) > self.policy.max_tokens {
                    return Err(AgentError::PolicyBlocked(
                        "system message cannot fit within the context window budget".to_string(),
                    ));
                }
                selected.insert(index);
                used_tokens += token_count;
            }
        }

        let protected_start = self.last_turn_start(messages);
        if let Some(start) = protected_start {
            for index in (start..messages.len()).rev() {
                if selected.contains(&index) || messages[index].role == MessageRole::System {
                    continue;
                }
                let token_count = estimator.estimate_message_tokens(&messages[index]);
                if used_tokens.saturating_add(token_count) <= self.policy.max_tokens {
                    selected.insert(index);
                    used_tokens += token_count;
                }
            }
        }

        let fill_before = protected_start.unwrap_or(messages.len());
        for index in (0..fill_before).rev() {
            if selected.contains(&index) || messages[index].role == MessageRole::System {
                continue;
            }
            let token_count = estimator.estimate_message_tokens(&messages[index]);
            if used_tokens.saturating_add(token_count) <= self.policy.max_tokens {
                selected.insert(index);
                used_tokens += token_count;
            }
        }

        Ok(selected
            .into_iter()
            .map(|index| messages[index].clone())
            .collect())
    }

    fn last_turn_start(&self, messages: &[Message]) -> Option<usize> {
        if self.policy.preserve_last_turns == 0 {
            return None;
        }

        let mut turns_seen = 0_usize;
        for (index, message) in messages.iter().enumerate().rev() {
            if message.role == MessageRole::User {
                turns_seen += 1;
                if turns_seen == self.policy.preserve_last_turns {
                    return Some(index);
                }
            }
        }

        if turns_seen > 0 {
            messages
                .iter()
                .position(|message| message.role != MessageRole::System)
        } else {
            messages
                .iter()
                .enumerate()
                .rev()
                .filter(|(_, message)| message.role != MessageRole::System)
                .nth(self.policy.preserve_last_turns.saturating_sub(1))
                .map(|(index, _)| index)
                .or_else(|| {
                    messages
                        .iter()
                        .position(|message| message.role != MessageRole::System)
                })
        }
    }
}
