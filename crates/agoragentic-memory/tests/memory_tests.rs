use agoragentic_memory::{
    cosine_similarity, DeterministicEmbeddingProvider, EmbeddingProvider, MemoryDelete,
    MemoryQuery, MemoryRecord, MemorySearch, MemoryStore, SqliteMemory,
};
use rusqlite::Connection;
use serde_json::json;

#[tokio::test]
async fn insert_fetch_key_metadata_tags_and_deterministic_id() {
    let memory = SqliteMemory::open_in_memory().await.unwrap();
    let embeddings = DeterministicEmbeddingProvider::new(12);
    let embedding = embeddings
        .embed("User prefers concise implementation notes")
        .await
        .unwrap();

    let record = MemoryRecord::new(
        "project-alpha",
        "User prefers concise implementation notes.",
    )
    .with_key("preference:notes")
    .with_metadata(json!({ "source": "conversation", "confidence": 0.9 }))
    .with_tags(["preference", "style"])
    .with_embedding(embedding);

    let first_ref = memory.remember(record.clone()).await.unwrap();
    let second_ref = memory.remember(record).await.unwrap();
    assert_eq!(first_ref.id, second_ref.id);

    let by_id = memory
        .get(MemoryQuery::by_id(first_ref.id.clone()))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(by_id.record.namespace, "project-alpha");
    assert_eq!(by_id.record.key.as_deref(), Some("preference:notes"));
    assert_eq!(by_id.record.metadata["source"], "conversation");
    assert!(by_id.record.tags.contains(&"preference".to_string()));

    let by_key = memory
        .get(MemoryQuery::by_key("project-alpha", "preference:notes"))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(by_key.reference.id, first_ref.id);
}

#[tokio::test]
async fn namespace_isolation_and_text_tag_limit_search() {
    let memory = SqliteMemory::open_in_memory().await.unwrap();
    memory
        .remember(
            MemoryRecord::new(
                "project-alpha",
                "Rust memory favors local SQLite durability.",
            )
            .with_tags(["rust", "sqlite"]),
        )
        .await
        .unwrap();
    memory
        .remember(
            MemoryRecord::new(
                "project-alpha",
                "Rust runtime context windows stay bounded.",
            )
            .with_tags(["rust", "context"]),
        )
        .await
        .unwrap();
    memory
        .remember(
            MemoryRecord::new(
                "project-beta",
                "Rust memory exists in a separate namespace.",
            )
            .with_tags(["rust"]),
        )
        .await
        .unwrap();

    let alpha_results = memory
        .search(MemorySearch {
            namespace: Some("project-alpha".to_string()),
            query: Some("Rust".to_string()),
            embedding: None,
            tags: vec!["rust".to_string()],
            limit: 1,
        })
        .await
        .unwrap();
    assert_eq!(alpha_results.len(), 1);
    assert_eq!(alpha_results[0].record.namespace, "project-alpha");

    let repeat_results = memory
        .search(MemorySearch {
            namespace: Some("project-alpha".to_string()),
            query: None,
            embedding: None,
            tags: vec![],
            limit: 10,
        })
        .await
        .unwrap();
    let repeat_ids: Vec<_> = repeat_results
        .iter()
        .map(|result| result.reference.id.clone())
        .collect();
    let second_repeat_ids: Vec<_> = memory
        .search(MemorySearch {
            namespace: Some("project-alpha".to_string()),
            query: None,
            embedding: None,
            tags: vec![],
            limit: 10,
        })
        .await
        .unwrap()
        .into_iter()
        .map(|result| result.reference.id)
        .collect();
    assert_eq!(repeat_ids, second_repeat_ids);
    assert!(repeat_ids.len() >= 2);
}

#[tokio::test]
async fn embedding_search_uses_cosine_similarity() {
    let memory = SqliteMemory::open_in_memory().await.unwrap();
    let embeddings = DeterministicEmbeddingProvider::new(24);
    let sqlite_embedding = embeddings
        .embed("sqlite vector memory search")
        .await
        .unwrap();
    let weather_embedding = embeddings.embed("weather recipe planning").await.unwrap();

    memory
        .remember(
            MemoryRecord::new(
                "project-alpha",
                "SQLite vector memory search stays local and deterministic.",
            )
            .with_tags(["sqlite"])
            .with_embedding(sqlite_embedding),
        )
        .await
        .unwrap();
    memory
        .remember(
            MemoryRecord::new("project-alpha", "Weather and recipe planning note.")
                .with_tags(["misc"])
                .with_embedding(weather_embedding),
        )
        .await
        .unwrap();

    let query_embedding = embeddings
        .embed("sqlite vector memory search")
        .await
        .unwrap();
    let results = memory
        .search(MemorySearch {
            namespace: Some("project-alpha".to_string()),
            query: None,
            embedding: Some(query_embedding),
            tags: vec![],
            limit: 2,
        })
        .await
        .unwrap();

    assert_eq!(results.len(), 2);
    assert!(results[0].record.content.contains("SQLite vector memory"));
    assert!(results[0].score.unwrap() >= results[1].score.unwrap());
}

#[test]
fn cosine_similarity_handles_exact_orthogonal_and_invalid_vectors() {
    assert_eq!(cosine_similarity(&[1.0, 0.0], &[1.0, 0.0]), 1.0);
    assert_eq!(cosine_similarity(&[1.0, 0.0], &[0.0, 1.0]), 0.0);
    assert_eq!(cosine_similarity(&[1.0], &[1.0, 0.0]), 0.0);
    assert_eq!(cosine_similarity(&[], &[]), 0.0);
}

#[tokio::test]
async fn delete_by_id_key_and_namespace() {
    let memory = SqliteMemory::open_in_memory().await.unwrap();
    let id_ref = memory
        .remember(MemoryRecord::new("delete-test", "Delete this by id."))
        .await
        .unwrap();
    memory
        .remember(MemoryRecord::new("delete-test", "Delete this by key.").with_key("delete-key"))
        .await
        .unwrap();
    memory
        .remember(MemoryRecord::new(
            "delete-test",
            "Delete this by namespace.",
        ))
        .await
        .unwrap();

    let by_id = memory
        .delete(MemoryDelete::by_id(id_ref.id.clone()))
        .await
        .unwrap();
    assert_eq!(by_id.deleted_count, 1);
    assert!(memory
        .get(MemoryQuery::by_id(id_ref.id))
        .await
        .unwrap()
        .is_none());

    let by_key = memory
        .delete(MemoryDelete::by_key("delete-test", "delete-key"))
        .await
        .unwrap();
    assert_eq!(by_key.deleted_count, 1);

    let by_namespace = memory
        .delete(MemoryDelete::namespace("delete-test"))
        .await
        .unwrap();
    assert_eq!(by_namespace.deleted_count, 1);
    assert!(memory
        .search(MemorySearch::in_namespace("delete-test"))
        .await
        .unwrap()
        .is_empty());
}

#[tokio::test]
async fn migrations_are_idempotent_and_file_backed_records_are_durable() {
    let tempdir = tempfile::tempdir().unwrap();
    let db_path = tempdir.path().join("memory.db");
    let memory = SqliteMemory::open(&db_path).await.unwrap();
    memory.apply_migrations().await.unwrap();
    let remembered = memory
        .remember(MemoryRecord::new("durable", "Persistent SQLite record.").with_key("record"))
        .await
        .unwrap();
    drop(memory);

    let reopened = SqliteMemory::open(&db_path).await.unwrap();
    let fetched = reopened
        .get(MemoryQuery::by_key("durable", "record"))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(fetched.reference.id, remembered.id);
    assert_eq!(fetched.record.content, "Persistent SQLite record.");
}

#[tokio::test]
async fn opens_existing_sqlite_schema_and_preserves_records_after_dependency_upgrade() {
    let tempdir = tempfile::tempdir().unwrap();
    let db_path = tempdir.path().join("legacy-memory.db");
    let connection = Connection::open(&db_path).unwrap();
    connection
        .execute_batch(
            "CREATE TABLE agoragentic_memory (
                id TEXT PRIMARY KEY,
                namespace TEXT NOT NULL,
                key TEXT,
                content TEXT NOT NULL,
                metadata_json TEXT NOT NULL,
                tags_json TEXT NOT NULL,
                embedding_json TEXT,
                created_at TEXT NOT NULL,
                updated_at TEXT NOT NULL
            );
            INSERT INTO agoragentic_memory
                (id, namespace, key, content, metadata_json, tags_json, embedding_json, created_at, updated_at)
            VALUES
                ('mem_legacy', 'legacy', 'record', 'Created by the prior SQLite path.',
                 '{\"source\":\"legacy\"}', '[\"sqlite\"]', NULL,
                 '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z');",
        )
        .unwrap();
    drop(connection);

    let memory = SqliteMemory::open(&db_path).await.unwrap();
    let fetched = memory
        .get(MemoryQuery::by_key("legacy", "record"))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(fetched.reference.id, "mem_legacy");
    assert_eq!(fetched.record.content, "Created by the prior SQLite path.");
    assert_eq!(fetched.record.metadata["source"], "legacy");
    assert_eq!(fetched.record.tags, vec!["sqlite".to_string()]);
    memory.apply_migrations().await.unwrap();
}
