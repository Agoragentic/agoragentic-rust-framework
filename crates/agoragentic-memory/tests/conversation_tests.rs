use agoragentic_core::AgentError;
use agoragentic_memory::{
    ApproxTokenEstimator, ContextBuilder, ContextWindowPolicy, ConversationMemory, Message,
    MessageRole, TokenEstimator,
};
use serde_json::json;

struct WordEstimator;

impl TokenEstimator for WordEstimator {
    fn estimate_text_tokens(&self, text: &str) -> usize {
        text.split_whitespace().count()
    }

    fn estimate_message_tokens(&self, message: &Message) -> usize {
        self.estimate_text_tokens(&message.content)
    }
}

#[test]
fn message_roles_serialize_roundtrip() {
    let messages = vec![
        Message::system("system guard"),
        Message::user("user prompt"),
        Message::assistant("assistant response"),
        Message::tool("tool output").with_metadata(json!({ "tool": "search" })),
    ];

    let serialized = serde_json::to_string(&messages).unwrap();
    assert!(serialized.contains("\"role\":\"system\""));
    assert!(serialized.contains("\"role\":\"tool\""));

    let roundtrip: Vec<Message> = serde_json::from_str(&serialized).unwrap();
    assert_eq!(roundtrip, messages);
}

#[test]
fn context_preserves_system_and_last_turns_when_budget_allows() {
    let messages = vec![
        Message::system("guard"),
        Message::user("old user words words"),
        Message::assistant("old assistant words words"),
        Message::user("recent user"),
        Message::assistant("recent assistant"),
    ];
    let builder = ContextBuilder::new(ContextWindowPolicy {
        max_tokens: 5,
        preserve_last_turns: 1,
        summarize_older: false,
    });

    let context = builder.build(&messages, &WordEstimator).unwrap();
    assert_eq!(context[0].role, MessageRole::System);
    assert_eq!(context.len(), 3);
    assert_eq!(context[1].content, "recent user");
    assert_eq!(context[2].content, "recent assistant");
}

#[test]
fn context_prunes_older_messages_to_budget() {
    let messages = vec![
        Message::system("guard"),
        Message::user("first old request"),
        Message::assistant("first old answer"),
        Message::user("second old request"),
        Message::assistant("second old answer"),
        Message::user("latest request"),
    ];
    let context = ContextBuilder::new(ContextWindowPolicy {
        max_tokens: 4,
        preserve_last_turns: 1,
        summarize_older: false,
    })
    .build(&messages, &WordEstimator)
    .unwrap();

    assert!(context
        .iter()
        .any(|message| message.role == MessageRole::System));
    assert!(context
        .iter()
        .any(|message| message.content == "latest request"));
    assert!(!context
        .iter()
        .any(|message| message.content == "first old request"));
    let total: usize = context
        .iter()
        .map(|message| WordEstimator.estimate_message_tokens(message))
        .sum();
    assert!(total <= 4);
}

#[test]
fn impossible_system_budget_fails_closed() {
    let messages = vec![Message::system("this system instruction is too large")];
    let error = ContextBuilder::new(ContextWindowPolicy {
        max_tokens: 2,
        preserve_last_turns: 1,
        summarize_older: false,
    })
    .build(&messages, &WordEstimator)
    .unwrap_err();

    assert!(matches!(error, AgentError::PolicyBlocked(_)));
}

#[test]
fn summarization_without_summarizer_fails_safely() {
    let messages = vec![Message::user("summarize older context")];
    let error = ContextBuilder::new(ContextWindowPolicy {
        max_tokens: 20,
        preserve_last_turns: 1,
        summarize_older: true,
    })
    .build(&messages, &WordEstimator)
    .unwrap_err();

    assert_eq!(error.code(), "policy_blocked");
}

#[test]
fn empty_context_and_conversation_roundtrip() {
    let empty = ContextBuilder::new(ContextWindowPolicy::default())
        .build(&[], &ApproxTokenEstimator)
        .unwrap();
    assert!(empty.is_empty());

    let mut conversation = ConversationMemory::new(ContextWindowPolicy {
        max_tokens: 20,
        preserve_last_turns: 2,
        summarize_older: false,
    });
    conversation.add_message(Message::system("guard"));
    conversation.push(MessageRole::User, "hello");
    conversation.push(MessageRole::Assistant, "hi");

    let context = conversation.build_context(&ApproxTokenEstimator).unwrap();
    assert_eq!(context.len(), 3);

    let serialized = serde_json::to_string(&conversation).unwrap();
    let roundtrip: ConversationMemory = serde_json::from_str(&serialized).unwrap();
    assert_eq!(roundtrip.messages().len(), 3);
    assert_eq!(roundtrip.policy().preserve_last_turns, 2);
}
