use crate::embedding::cosine_similarity;
use crate::store::{
    MemoryDelete, MemoryDeleteResult, MemoryQuery, MemoryRecord, MemoryRecordRef, MemorySearch,
    MemorySearchResult, MemoryStore,
};
use agoragentic_core::{AgentError, Result};
use async_trait::async_trait;
use rusqlite::MappedRows;
use rusqlite::{params, Connection, OptionalExtension, Row};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};
use time::{format_description::well_known::Rfc3339, OffsetDateTime};

const INIT_MIGRATION: &str = include_str!("../migrations/0001_init.sql");

#[derive(Clone)]
pub struct SqliteMemory {
    connection: Arc<Mutex<Connection>>,
}

impl SqliteMemory {
    pub async fn open(path: impl AsRef<Path>) -> Result<Self> {
        let connection = Connection::open(path).map_err(sqlite_error("open SQLite memory"))?;
        let memory = Self {
            connection: Arc::new(Mutex::new(connection)),
        };
        memory.apply_migrations().await?;
        Ok(memory)
    }

    pub async fn open_in_memory() -> Result<Self> {
        let connection =
            Connection::open_in_memory().map_err(sqlite_error("open in-memory SQLite memory"))?;
        let memory = Self {
            connection: Arc::new(Mutex::new(connection)),
        };
        memory.apply_migrations().await?;
        Ok(memory)
    }

    pub async fn apply_migrations(&self) -> Result<()> {
        let connection = self.connection()?;
        connection
            .execute_batch(INIT_MIGRATION)
            .map_err(sqlite_error("apply SQLite memory migrations"))?;
        Ok(())
    }

    fn connection(&self) -> Result<MutexGuard<'_, Connection>> {
        self.connection
            .lock()
            .map_err(|_| AgentError::Runtime("SQLite memory connection lock poisoned".to_string()))
    }

    fn remember_sync(&self, record: MemoryRecord) -> Result<MemoryRecordRef> {
        validate_record(&record)?;

        let id = stable_record_id(&record)?;
        let metadata_json =
            serde_json::to_string(&record.metadata).map_err(serialization_error("metadata"))?;
        let tags_json = serde_json::to_string(&record.tags).map_err(serialization_error("tags"))?;
        let embedding_json = record
            .embedding
            .as_ref()
            .map(serde_json::to_string)
            .transpose()
            .map_err(serialization_error("embedding"))?;
        let now = utc_timestamp();

        let connection = self.connection()?;
        connection
            .execute(
                "INSERT INTO agoragentic_memory
                    (id, namespace, key, content, metadata_json, tags_json, embedding_json, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?8)
                 ON CONFLICT(id) DO UPDATE SET
                    namespace = excluded.namespace,
                    key = excluded.key,
                    content = excluded.content,
                    metadata_json = excluded.metadata_json,
                    tags_json = excluded.tags_json,
                    embedding_json = excluded.embedding_json,
                    updated_at = excluded.updated_at",
                params![
                    id,
                    record.namespace,
                    record.key,
                    record.content,
                    metadata_json,
                    tags_json,
                    embedding_json,
                    now
                ],
            )
            .map_err(sqlite_error("upsert SQLite memory record"))?;

        let mut statement = connection
            .prepare(
                "SELECT id, namespace, key, created_at, updated_at
                 FROM agoragentic_memory WHERE id = ?1",
            )
            .map_err(sqlite_error("prepare SQLite memory ref lookup"))?;
        statement
            .query_row(params![id], row_to_ref)
            .map_err(sqlite_error("read SQLite memory ref"))
    }

    fn get_sync(&self, query: MemoryQuery) -> Result<Option<MemorySearchResult>> {
        let connection = self.connection()?;
        if let Some(id) = query.id {
            let mut statement = connection
                .prepare(
                    "SELECT id, namespace, key, content, metadata_json, tags_json, embedding_json, created_at, updated_at
                     FROM agoragentic_memory WHERE id = ?1",
                )
                .map_err(sqlite_error("prepare SQLite memory id lookup"))?;
            return statement
                .query_row(params![id], row_to_search_result)
                .optional()
                .map_err(sqlite_error("read SQLite memory by id"));
        }

        let namespace = query.namespace.ok_or_else(|| {
            AgentError::InvalidRequest("memory query requires id or namespace/key".to_string())
        })?;
        let key = query.key.ok_or_else(|| {
            AgentError::InvalidRequest("memory query requires id or namespace/key".to_string())
        })?;

        let mut statement = connection
            .prepare(
                "SELECT id, namespace, key, content, metadata_json, tags_json, embedding_json, created_at, updated_at
                 FROM agoragentic_memory
                 WHERE namespace = ?1 AND key = ?2
                 ORDER BY updated_at DESC, id ASC
                 LIMIT 1",
            )
            .map_err(sqlite_error("prepare SQLite memory key lookup"))?;
        statement
            .query_row(params![namespace, key], row_to_search_result)
            .optional()
            .map_err(sqlite_error("read SQLite memory by key"))
    }

    fn search_sync(&self, search: MemorySearch) -> Result<Vec<MemorySearchResult>> {
        if search.limit == 0 {
            return Ok(Vec::new());
        }

        let connection = self.connection()?;
        let mut rows = match (&search.namespace, &search.query) {
            (Some(namespace), Some(query)) => {
                let like_query = like_query(query);
                let mut statement = connection
                    .prepare(
                        "SELECT id, namespace, key, content, metadata_json, tags_json, embedding_json, created_at, updated_at
                         FROM agoragentic_memory
                         WHERE namespace = ?1 AND content LIKE ?2 COLLATE NOCASE
                         ORDER BY created_at DESC, id ASC",
                    )
                    .map_err(sqlite_error("prepare SQLite memory namespace text search"))?;
                collect_rows(
                    statement.query_map(params![namespace, like_query], row_to_search_result),
                )
            }
            (Some(namespace), None) => {
                let mut statement = connection
                    .prepare(
                        "SELECT id, namespace, key, content, metadata_json, tags_json, embedding_json, created_at, updated_at
                         FROM agoragentic_memory
                         WHERE namespace = ?1
                         ORDER BY created_at DESC, id ASC",
                    )
                    .map_err(sqlite_error("prepare SQLite memory namespace search"))?;
                collect_rows(statement.query_map(params![namespace], row_to_search_result))
            }
            (None, Some(query)) => {
                let like_query = like_query(query);
                let mut statement = connection
                    .prepare(
                        "SELECT id, namespace, key, content, metadata_json, tags_json, embedding_json, created_at, updated_at
                         FROM agoragentic_memory
                         WHERE content LIKE ?1 COLLATE NOCASE
                         ORDER BY created_at DESC, id ASC",
                    )
                    .map_err(sqlite_error("prepare SQLite memory text search"))?;
                collect_rows(statement.query_map(params![like_query], row_to_search_result))
            }
            (None, None) => {
                let mut statement = connection
                    .prepare(
                        "SELECT id, namespace, key, content, metadata_json, tags_json, embedding_json, created_at, updated_at
                         FROM agoragentic_memory
                         ORDER BY created_at DESC, id ASC",
                    )
                    .map_err(sqlite_error("prepare SQLite memory search"))?;
                collect_rows(statement.query_map([], row_to_search_result))
            }
        }?;

        rows.retain(|result| {
            search
                .tags
                .iter()
                .all(|tag| result.record.tags.iter().any(|stored| stored == tag))
        });

        if let Some(query_embedding) = &search.embedding {
            rows.retain(|result| result.record.embedding.is_some());
            for result in &mut rows {
                let stored = result.record.embedding.as_deref().unwrap_or_default();
                result.score = Some(cosine_similarity(query_embedding, stored));
            }
            rows.sort_by(|left, right| {
                right
                    .score
                    .partial_cmp(&left.score)
                    .unwrap_or(std::cmp::Ordering::Equal)
                    .then_with(|| left.reference.id.cmp(&right.reference.id))
            });
        } else if let Some(query) = &search.query {
            for result in &mut rows {
                result.score = Some(text_score(query, &result.record.content));
            }
            rows.sort_by(|left, right| {
                right
                    .score
                    .partial_cmp(&left.score)
                    .unwrap_or(std::cmp::Ordering::Equal)
                    .then_with(|| right.reference.updated_at.cmp(&left.reference.updated_at))
                    .then_with(|| left.reference.id.cmp(&right.reference.id))
            });
        }

        rows.truncate(search.limit);
        Ok(rows)
    }

    fn delete_sync(&self, delete: MemoryDelete) -> Result<MemoryDeleteResult> {
        let connection = self.connection()?;
        let candidates = if let Some(id) = delete.id {
            let mut statement = connection
                .prepare("SELECT id FROM agoragentic_memory WHERE id = ?1 ORDER BY id ASC")
                .map_err(sqlite_error("prepare SQLite memory delete id lookup"))?;
            collect_ids(statement.query_map(params![id], |row| row.get::<_, String>(0)))?
        } else {
            let namespace = delete.namespace.ok_or_else(|| {
                AgentError::InvalidRequest(
                    "memory delete requires id, namespace, or namespace/key".to_string(),
                )
            })?;
            if let Some(key) = delete.key {
                let mut statement = connection
                    .prepare(
                        "SELECT id FROM agoragentic_memory
                         WHERE namespace = ?1 AND key = ?2
                         ORDER BY id ASC",
                    )
                    .map_err(sqlite_error("prepare SQLite memory delete key lookup"))?;
                collect_ids(
                    statement.query_map(params![namespace, key], |row| row.get::<_, String>(0)),
                )?
            } else {
                let mut statement = connection
                    .prepare(
                        "SELECT id FROM agoragentic_memory
                         WHERE namespace = ?1
                         ORDER BY id ASC",
                    )
                    .map_err(sqlite_error(
                        "prepare SQLite memory delete namespace lookup",
                    ))?;
                collect_ids(statement.query_map(params![namespace], |row| row.get::<_, String>(0)))?
            }
        };

        for id in &candidates {
            connection
                .execute("DELETE FROM agoragentic_memory WHERE id = ?1", params![id])
                .map_err(sqlite_error("delete SQLite memory record"))?;
        }

        Ok(MemoryDeleteResult {
            deleted_count: candidates.len(),
            deleted_ids: candidates,
        })
    }
}

#[async_trait]
impl MemoryStore for SqliteMemory {
    async fn remember(&self, record: MemoryRecord) -> Result<MemoryRecordRef> {
        self.remember_sync(record)
    }

    async fn get(&self, query: MemoryQuery) -> Result<Option<MemorySearchResult>> {
        self.get_sync(query)
    }

    async fn search(&self, search: MemorySearch) -> Result<Vec<MemorySearchResult>> {
        self.search_sync(search)
    }

    async fn delete(&self, delete: MemoryDelete) -> Result<MemoryDeleteResult> {
        self.delete_sync(delete)
    }
}

fn row_to_ref(row: &Row<'_>) -> rusqlite::Result<MemoryRecordRef> {
    Ok(MemoryRecordRef {
        id: row.get(0)?,
        namespace: row.get(1)?,
        key: row.get(2)?,
        created_at: row.get(3)?,
        updated_at: row.get(4)?,
    })
}

fn row_to_search_result(row: &Row<'_>) -> rusqlite::Result<MemorySearchResult> {
    let reference = MemoryRecordRef {
        id: row.get(0)?,
        namespace: row.get(1)?,
        key: row.get(2)?,
        created_at: row.get(7)?,
        updated_at: row.get(8)?,
    };
    let metadata_json: String = row.get(4)?;
    let tags_json: String = row.get(5)?;
    let embedding_json: Option<String> = row.get(6)?;

    let metadata = serde_json::from_str(&metadata_json).unwrap_or_else(|_| json!({}));
    let tags = serde_json::from_str(&tags_json).unwrap_or_default();
    let embedding = embedding_json.and_then(|value| serde_json::from_str::<Vec<f32>>(&value).ok());

    let record = MemoryRecord {
        namespace: reference.namespace.clone(),
        key: reference.key.clone(),
        content: row.get(3)?,
        metadata,
        tags,
        embedding,
    };

    Ok(MemorySearchResult {
        reference,
        record,
        score: None,
    })
}

fn collect_rows<F>(rows: rusqlite::Result<MappedRows<'_, F>>) -> Result<Vec<MemorySearchResult>>
where
    F: FnMut(&Row<'_>) -> rusqlite::Result<MemorySearchResult>,
{
    rows.map_err(sqlite_error("query SQLite memory records"))?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(sqlite_error("collect SQLite memory records"))
}

fn collect_ids<F>(rows: rusqlite::Result<MappedRows<'_, F>>) -> Result<Vec<String>>
where
    F: FnMut(&Row<'_>) -> rusqlite::Result<String>,
{
    rows.map_err(sqlite_error("query SQLite memory ids"))?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(sqlite_error("collect SQLite memory ids"))
}

fn validate_record(record: &MemoryRecord) -> Result<()> {
    if record.namespace.trim().is_empty() {
        return Err(AgentError::InvalidRequest(
            "memory namespace must not be empty".to_string(),
        ));
    }
    if record.content.trim().is_empty() {
        return Err(AgentError::InvalidRequest(
            "memory content must not be empty".to_string(),
        ));
    }
    Ok(())
}

fn stable_record_id(record: &MemoryRecord) -> Result<String> {
    let mut hasher = Sha256::new();
    if let Some(key) = &record.key {
        hasher.update(b"agoragentic-memory-key-v1");
        hasher.update(record.namespace.as_bytes());
        hasher.update([0]);
        hasher.update(key.as_bytes());
    } else {
        let canonical = json!({
            "namespace": &record.namespace,
            "content": &record.content,
            "metadata": &record.metadata,
            "tags": sorted_tags(&record.tags),
            "embedding": &record.embedding,
        });
        let serialized =
            serde_json::to_vec(&canonical).map_err(serialization_error("memory record id"))?;
        hasher.update(b"agoragentic-memory-record-v1");
        hasher.update(serialized);
    }
    Ok(format!("mem_{}", hex::encode(hasher.finalize())))
}

fn sorted_tags(tags: &[String]) -> Vec<String> {
    let mut sorted = tags.to_vec();
    sorted.sort();
    sorted
}

fn like_query(query: &str) -> String {
    format!("%{}%", query)
}

fn text_score(query: &str, content: &str) -> f32 {
    let query = query.to_lowercase();
    let content = content.to_lowercase();
    let mut score = 0.0_f32;
    for term in query.split_whitespace() {
        if content.contains(term) {
            score += 1.0;
        }
    }
    score.max(if content.contains(&query) { 1.0 } else { 0.0 })
}

fn utc_timestamp() -> String {
    OffsetDateTime::now_utc()
        .format(&Rfc3339)
        .unwrap_or_else(|_| "1970-01-01T00:00:00Z".to_string())
}

fn sqlite_error(context: &'static str) -> impl Fn(rusqlite::Error) -> AgentError {
    move |error| AgentError::Runtime(format!("{}: {}", context, error))
}

fn serialization_error(context: &'static str) -> impl Fn(serde_json::Error) -> AgentError {
    move |error| AgentError::Serialization(format!("failed to serialize {}: {}", context, error))
}
