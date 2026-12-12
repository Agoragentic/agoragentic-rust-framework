use agoragentic_memory::{
    ApproxTokenEstimator, ContextWindowPolicy, ConversationMemory, DeterministicEmbeddingProvider,
    EmbeddingProvider, MemoryRecord, MemorySearch, MemoryStore, Message, SqliteMemory,
};
use serde_json::json;
use std::fs;
use std::path::PathBuf;

#[tokio::main]
async fn main() -> agoragentic_core::Result<()> {
    let db_path = local_db_path()?;
    let memory = SqliteMemory::open(&db_path).await?;
    let embeddings = DeterministicEmbeddingProvider::new(16);

    let concise_pref = MemoryRecord::new(
        "example-agent",
        "User prefers concise implementation notes with explicit safety boundaries.",
    )
    .with_key("preference:style")
    .with_metadata(json!({ "source": "example", "kind": "preference" }))
    .with_tags(["preference", "style"]);

    let rust_note_embedding = embeddings
        .embed("SQLite memory supports deterministic local embedding search")
        .await?;
    let rust_note = MemoryRecord::new(
        "example-agent",
        "SQLite memory supports deterministic local embedding search for Rust agents.",
    )
    .with_key("note:sqlite")
    .with_metadata(json!({ "source": "example", "kind": "technical_note" }))
    .with_tags(["rust", "sqlite"])
    .with_embedding(rust_note_embedding);

    let pref_ref = memory.remember(concise_pref).await?;
    let note_ref = memory.remember(rust_note).await?;

    let text_results = memory
        .search(MemorySearch {
            namespace: Some("example-agent".to_string()),
            query: Some("concise".to_string()),
            embedding: None,
            tags: vec!["preference".to_string()],
            limit: 5,
        })
        .await?;

    let query_embedding = embeddings
        .embed("local SQLite deterministic vector search")
        .await?;
    let embedding_results = memory
        .search(MemorySearch {
            namespace: Some("example-agent".to_string()),
            query: None,
            embedding: Some(query_embedding),
            tags: vec!["sqlite".to_string()],
            limit: 5,
        })
        .await?;

    let mut conversation = ConversationMemory::new(ContextWindowPolicy {
        max_tokens: 34,
        preserve_last_turns: 1,
        summarize_older: false,
    });
    conversation.add_message(Message::system(
        "Keep responses local-only and preserve safety boundaries.",
    ));
    conversation.add_message(Message::user("Summarize the memory plan."));
    conversation.add_message(Message::assistant(
        "Use SQLite for local cognitive memory and keep Agent OS governed memory separate.",
    ));
    conversation.add_message(Message::user("What should the next context include?"));
    conversation.add_message(Message::assistant(
        "The newest user turn, safety boundary, and relevant retrieved memory references.",
    ));

    let context = conversation.build_context(&ApproxTokenEstimator)?;

    println!(
        "{}",
        serde_json::to_string_pretty(&json!({
            "database": db_path,
            "remembered": [pref_ref, note_ref],
            "text_results": text_results,
            "embedding_results": embedding_results,
            "context": context,
            "safety_boundary": {
                "local_sqlite_only": true,
                "http_memory_api_exposed": false,
                "wallet_or_x402_enabled": false,
                "marketplace_publication_enabled": false
            }
        }))
        .map_err(|error| agoragentic_core::AgentError::Serialization(error.to_string()))?
    );

    Ok(())
}

fn local_db_path() -> agoragentic_core::Result<PathBuf> {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(".local");
    fs::create_dir_all(&dir).map_err(|error| {
        agoragentic_core::AgentError::Runtime(format!(
            "failed to create example local directory: {}",
            error
        ))
    })?;
    Ok(dir.join("agent-memory.db"))
}
