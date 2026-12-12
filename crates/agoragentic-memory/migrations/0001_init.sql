CREATE TABLE IF NOT EXISTS agoragentic_memory (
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

CREATE INDEX IF NOT EXISTS idx_agoragentic_memory_namespace
    ON agoragentic_memory(namespace);

CREATE INDEX IF NOT EXISTS idx_agoragentic_memory_namespace_key
    ON agoragentic_memory(namespace, key);

CREATE INDEX IF NOT EXISTS idx_agoragentic_memory_created_at
    ON agoragentic_memory(created_at);
