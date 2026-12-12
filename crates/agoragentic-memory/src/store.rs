use agoragentic_core::Result;
use async_trait::async_trait;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, JsonSchema)]
pub struct MemoryRecord {
    pub namespace: String,
    pub key: Option<String>,
    pub content: String,
    pub metadata: Value,
    pub tags: Vec<String>,
    pub embedding: Option<Vec<f32>>,
}

impl MemoryRecord {
    pub fn new(namespace: impl Into<String>, content: impl Into<String>) -> Self {
        Self {
            namespace: namespace.into(),
            key: None,
            content: content.into(),
            metadata: Value::Object(Map::new()),
            tags: Vec::new(),
            embedding: None,
        }
    }

    pub fn with_key(mut self, key: impl Into<String>) -> Self {
        self.key = Some(key.into());
        self
    }

    pub fn with_metadata(mut self, metadata: Value) -> Self {
        self.metadata = metadata;
        self
    }

    pub fn with_tags(mut self, tags: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.tags = tags.into_iter().map(Into::into).collect();
        self
    }

    pub fn with_embedding(mut self, embedding: Vec<f32>) -> Self {
        self.embedding = Some(embedding);
        self
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, JsonSchema)]
pub struct MemoryRecordRef {
    pub id: String,
    pub namespace: String,
    pub key: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq, JsonSchema)]
pub struct MemoryQuery {
    pub id: Option<String>,
    pub namespace: Option<String>,
    pub key: Option<String>,
}

impl MemoryQuery {
    pub fn by_id(id: impl Into<String>) -> Self {
        Self {
            id: Some(id.into()),
            namespace: None,
            key: None,
        }
    }

    pub fn by_key(namespace: impl Into<String>, key: impl Into<String>) -> Self {
        Self {
            id: None,
            namespace: Some(namespace.into()),
            key: Some(key.into()),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, JsonSchema)]
pub struct MemorySearch {
    pub namespace: Option<String>,
    pub query: Option<String>,
    pub embedding: Option<Vec<f32>>,
    pub tags: Vec<String>,
    pub limit: usize,
}

impl Default for MemorySearch {
    fn default() -> Self {
        Self {
            namespace: None,
            query: None,
            embedding: None,
            tags: Vec::new(),
            limit: 10,
        }
    }
}

impl MemorySearch {
    pub fn in_namespace(namespace: impl Into<String>) -> Self {
        Self {
            namespace: Some(namespace.into()),
            ..Self::default()
        }
    }

    pub fn text(namespace: impl Into<String>, query: impl Into<String>, limit: usize) -> Self {
        Self {
            namespace: Some(namespace.into()),
            query: Some(query.into()),
            embedding: None,
            tags: Vec::new(),
            limit,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, JsonSchema)]
pub struct MemorySearchResult {
    pub reference: MemoryRecordRef,
    pub record: MemoryRecord,
    pub score: Option<f32>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq, JsonSchema)]
pub struct MemoryDelete {
    pub id: Option<String>,
    pub namespace: Option<String>,
    pub key: Option<String>,
}

impl MemoryDelete {
    pub fn by_id(id: impl Into<String>) -> Self {
        Self {
            id: Some(id.into()),
            namespace: None,
            key: None,
        }
    }

    pub fn by_key(namespace: impl Into<String>, key: impl Into<String>) -> Self {
        Self {
            id: None,
            namespace: Some(namespace.into()),
            key: Some(key.into()),
        }
    }

    pub fn namespace(namespace: impl Into<String>) -> Self {
        Self {
            id: None,
            namespace: Some(namespace.into()),
            key: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, JsonSchema)]
pub struct MemoryDeleteResult {
    pub deleted_count: usize,
    pub deleted_ids: Vec<String>,
}

#[async_trait]
pub trait MemoryStore: Send + Sync {
    async fn remember(&self, record: MemoryRecord) -> Result<MemoryRecordRef>;
    async fn get(&self, query: MemoryQuery) -> Result<Option<MemorySearchResult>>;
    async fn search(&self, search: MemorySearch) -> Result<Vec<MemorySearchResult>>;
    async fn delete(&self, delete: MemoryDelete) -> Result<MemoryDeleteResult>;
}
