use async_trait::async_trait;
use chrono::{DateTime, Utc};
use sqlx::sqlite::SqliteRow;
use sqlx::{Row, SqlitePool};
use storeit_domain::entities::ApiToken;
use storeit_domain::errors::{DomainError, Result};
use storeit_domain::repositories::ApiTokenRepository;
use uuid::Uuid;

pub struct SqliteApiTokenRepository {
    pool: SqlitePool,
}

impl SqliteApiTokenRepository {
    pub fn new(pool: SqlitePool) -> Self {
        Self { pool }
    }
}

const TS_FORMAT: &str = "%Y-%m-%dT%H:%M:%S%.3f";

fn fmt_ts(t: DateTime<Utc>) -> String {
    t.format(TS_FORMAT).to_string()
}

fn parse_ts(s: &str) -> Result<DateTime<Utc>> {
    let s = if s.ends_with('Z') || s.contains('+') {
        s.to_string()
    } else {
        format!("{s}Z")
    };
    s.parse()
        .map_err(|e: chrono::ParseError| DomainError::Internal(e.to_string()))
}

fn parse_uuid(s: &str) -> Result<Uuid> {
    s.parse()
        .map_err(|e: uuid::Error| DomainError::Internal(e.to_string()))
}

fn db_err(e: sqlx::Error) -> DomainError {
    DomainError::Database(e.to_string())
}

fn from_row(row: &SqliteRow) -> Result<ApiToken> {
    Ok(ApiToken {
        id: parse_uuid(row.get("id"))?,
        user_id: parse_uuid(row.get("user_id"))?,
        group_id: parse_uuid(row.get("group_id"))?,
        name: row.get("name"),
        created_at: parse_ts(row.get("created_at"))?,
        expires_at: row
            .get::<Option<String>, _>("expires_at")
            .as_deref()
            .map(parse_ts)
            .transpose()?,
        last_used_at: row
            .get::<Option<String>, _>("last_used_at")
            .as_deref()
            .map(parse_ts)
            .transpose()?,
    })
}

#[async_trait]
impl ApiTokenRepository for SqliteApiTokenRepository {
    async fn create(&self, token: ApiToken, token_hash: &str) -> Result<ApiToken> {
        sqlx::query(
            "INSERT INTO api_tokens (id, user_id, group_id, name, token_hash, created_at, expires_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        )
        .bind(token.id.to_string())
        .bind(token.user_id.to_string())
        .bind(token.group_id.to_string())
        .bind(&token.name)
        .bind(token_hash)
        .bind(fmt_ts(token.created_at))
        .bind(token.expires_at.map(fmt_ts))
        .execute(&self.pool)
        .await
        .map_err(db_err)?;

        let row = sqlx::query(
            "SELECT t.id, t.user_id, t.group_id, t.name, t.created_at, t.expires_at, t.last_used_at
             FROM api_tokens t WHERE t.id = ?1",
        )
        .bind(token.id.to_string())
        .fetch_one(&self.pool)
        .await
        .map_err(db_err)?;
        from_row(&row)
    }

    async fn list_by_user(&self, user_id: Uuid) -> Result<Vec<ApiToken>> {
        let rows = sqlx::query(
            "SELECT t.id, t.user_id, t.group_id, t.name, t.created_at, t.expires_at, t.last_used_at
             FROM api_tokens t WHERE t.user_id = ?1 ORDER BY t.created_at",
        )
        .bind(user_id.to_string())
        .fetch_all(&self.pool)
        .await
        .map_err(db_err)?;
        rows.iter().map(from_row).collect()
    }

    async fn delete(&self, id: Uuid, user_id: Uuid) -> Result<bool> {
        let result = sqlx::query("DELETE FROM api_tokens WHERE id = ?1 AND user_id = ?2")
            .bind(id.to_string())
            .bind(user_id.to_string())
            .execute(&self.pool)
            .await
            .map_err(db_err)?;
        Ok(result.rows_affected() > 0)
    }

    async fn find_valid_by_hash(&self, token_hash: &str) -> Result<Option<ApiToken>> {
        let row = sqlx::query(
            "SELECT t.id, t.user_id, t.group_id, t.name, t.created_at, t.expires_at, t.last_used_at
             FROM api_tokens t
             JOIN user_groups ug ON ug.user_id = t.user_id AND ug.group_id = t.group_id
             WHERE t.token_hash = ?1 AND (t.expires_at IS NULL OR t.expires_at > ?2)",
        )
        .bind(token_hash)
        .bind(fmt_ts(Utc::now()))
        .fetch_optional(&self.pool)
        .await
        .map_err(db_err)?;
        row.as_ref().map(from_row).transpose()
    }

    async fn touch(&self, id: Uuid) -> Result<()> {
        sqlx::query("UPDATE api_tokens SET last_used_at = ?1 WHERE id = ?2")
            .bind(fmt_ts(Utc::now()))
            .bind(id.to_string())
            .execute(&self.pool)
            .await
            .map_err(db_err)?;
        Ok(())
    }

    async fn delete_all(&self) -> Result<()> {
        sqlx::query("DELETE FROM api_tokens")
            .execute(&self.pool)
            .await
            .map_err(db_err)?;
        Ok(())
    }
}
