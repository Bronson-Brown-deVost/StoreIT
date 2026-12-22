//! Personal access tokens for the read-only MCP endpoint (`/mcp`).
//!
//! Managed with a normal browser session; the token itself is accepted only
//! by `/mcp`, never by the REST API.

use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use chrono::{DateTime, Utc};
use rand::RngCore;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use storeit_domain::entities::ApiToken;
use storeit_domain::errors::DomainError;
use utoipa::ToSchema;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;
use uuid::Uuid;

use crate::app_state::AppState;
use crate::dto::ErrorResponse;
use crate::error::AppError;
use crate::extractors::AuthContext;

/// Prefix of every token secret, so a leaked one is recognisable.
pub const TOKEN_PREFIX: &str = "sit_";
const DEFAULT_EXPIRY_DAYS: u32 = 365;
const MAX_EXPIRY_DAYS: u32 = 3650;
const MAX_NAME_LEN: usize = 100;

pub fn router() -> OpenApiRouter<Arc<AppState>> {
    OpenApiRouter::new()
        .routes(routes!(list_tokens, create_token))
        .routes(routes!(delete_token))
}

/// SHA-256 hex of a token secret; only this is stored.
pub fn hash_token(secret: &str) -> String {
    hex::encode(Sha256::digest(secret.as_bytes()))
}

fn generate_secret() -> String {
    let mut bytes = [0u8; 32];
    rand::rngs::OsRng.fill_bytes(&mut bytes);
    format!("{TOKEN_PREFIX}{}", hex::encode(bytes))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CreateTokenRequest {
    /// A label for where the token is used, e.g. "MacBook Claude Code".
    pub name: String,
    /// Days until the token expires (default 365, at most 3650).
    pub expires_in_days: Option<u32>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct TokenResponse {
    pub id: Uuid,
    pub name: String,
    pub created_at: DateTime<Utc>,
    pub expires_at: Option<DateTime<Utc>>,
    pub last_used_at: Option<DateTime<Utc>>,
}

impl From<ApiToken> for TokenResponse {
    fn from(t: ApiToken) -> Self {
        Self {
            id: t.id,
            name: t.name,
            created_at: t.created_at,
            expires_at: t.expires_at,
            last_used_at: t.last_used_at,
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct CreatedTokenResponse {
    #[serde(flatten)]
    pub info: TokenResponse,
    /// The secret. Shown only in this response; store it now.
    pub token: String,
}

#[utoipa::path(
    get,
    path = "/",
    tag = "tokens",
    description = "List your access tokens (without their secrets).",
    responses(
        (status = 200, body = Vec<TokenResponse>),
        (status = 401, body = ErrorResponse),
    ),
)]
pub async fn list_tokens(
    State(state): State<Arc<AppState>>,
    auth: AuthContext,
) -> Result<Json<Vec<TokenResponse>>, AppError> {
    let tokens = state.api_token_repo.list_by_user(auth.user_id).await?;
    Ok(Json(tokens.into_iter().map(Into::into).collect()))
}

#[utoipa::path(
    post,
    path = "/",
    tag = "tokens",
    description = "Create a read-only access token for the MCP endpoint, scoped to your active group. The secret is returned once.",
    request_body = CreateTokenRequest,
    responses(
        (status = 201, body = CreatedTokenResponse),
        (status = 400, body = ErrorResponse),
        (status = 401, body = ErrorResponse),
    ),
)]
pub async fn create_token(
    State(state): State<Arc<AppState>>,
    auth: AuthContext,
    Json(req): Json<CreateTokenRequest>,
) -> Result<(StatusCode, Json<CreatedTokenResponse>), AppError> {
    let name = req.name.trim();
    if name.is_empty() || name.chars().count() > MAX_NAME_LEN {
        return Err(AppError(DomainError::Validation(format!(
            "name must be 1 to {MAX_NAME_LEN} characters"
        ))));
    }
    let days = req.expires_in_days.unwrap_or(DEFAULT_EXPIRY_DAYS);
    if days == 0 || days > MAX_EXPIRY_DAYS {
        return Err(AppError(DomainError::Validation(format!(
            "expires_in_days must be 1 to {MAX_EXPIRY_DAYS}"
        ))));
    }

    let now = Utc::now();
    let secret = generate_secret();
    let token = state
        .api_token_repo
        .create(
            ApiToken {
                id: Uuid::new_v4(),
                user_id: auth.user_id,
                group_id: auth.group_id,
                name: name.to_string(),
                created_at: now,
                expires_at: Some(now + chrono::Duration::days(days.into())),
                last_used_at: None,
            },
            &hash_token(&secret),
        )
        .await?;

    Ok((
        StatusCode::CREATED,
        Json(CreatedTokenResponse {
            info: token.into(),
            token: secret,
        }),
    ))
}

#[utoipa::path(
    delete,
    path = "/{id}",
    tag = "tokens",
    description = "Revoke one of your access tokens.",
    params(("id" = Uuid, Path, description = "Token ID")),
    responses(
        (status = 204, description = "Revoked"),
        (status = 404, body = ErrorResponse),
    ),
)]
pub async fn delete_token(
    State(state): State<Arc<AppState>>,
    auth: AuthContext,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, AppError> {
    if state.api_token_repo.delete(id, auth.user_id).await? {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(AppError(DomainError::NotFound {
            entity_type: "token".into(),
            id,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secrets_are_prefixed_random_and_hash_stably() {
        let a = generate_secret();
        let b = generate_secret();
        assert!(a.starts_with(TOKEN_PREFIX));
        assert_eq!(a.len(), TOKEN_PREFIX.len() + 64);
        assert_ne!(a, b);
        assert_eq!(hash_token(&a), hash_token(&a));
        assert_ne!(hash_token(&a), hash_token(&b));
        assert_eq!(hash_token(&a).len(), 64);
    }
}
