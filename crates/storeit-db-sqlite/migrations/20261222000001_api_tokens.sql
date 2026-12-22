-- Personal access tokens for read-only machine access (the MCP endpoint).
-- Only the SHA-256 hash of each secret is stored.
CREATE TABLE api_tokens (
    id TEXT PRIMARY KEY NOT NULL,
    user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    group_id TEXT NOT NULL REFERENCES groups(id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    token_hash TEXT NOT NULL UNIQUE,
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%f', 'now')),
    expires_at TEXT,
    last_used_at TEXT
);

CREATE INDEX idx_api_tokens_user ON api_tokens(user_id);

UPDATE _meta SET value = '3' WHERE key = 'schema_version';
