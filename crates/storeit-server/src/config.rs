use std::path::PathBuf;

fn default_data_dir() -> PathBuf {
    dirs::data_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("storeit")
}

pub struct Config {
    pub bind_addr: String,
    pub database_url: String,
    pub image_storage_path: String,

    // Auth / OIDC
    /// When `None` the server uses `MockAuthProvider` (dev mode).
    pub auth_issuer_url: Option<String>,
    pub auth_client_id: String,
    pub auth_client_secret: String,
    pub auth_redirect_uri: String,
    /// Prefix used to filter OIDC group claims (e.g. "storeit:").
    pub auth_group_prefix: String,
    /// Secret key used to sign the PKCE cookie during the auth flow.
    pub session_secret: String,
    /// Session time-to-live in hours (default 24).
    pub session_ttl_hours: u64,

    // Local auth admin seeding
    pub admin_username: String,
    pub admin_password: String,
    pub admin_email: String,
    pub admin_display_name: String,

    // AI identification
    /// Anthropic API key. When set, the direct API backend is used.
    pub anthropic_api_key: Option<String>,
    /// AI model to use (default: claude-opus-5-6).
    pub ai_model: String,
    /// Effort for the API backend, sent as `output_config.effort`
    /// (default: "low"; empty or "none" omits it, for models without effort).
    pub ai_effort: Option<String>,
    /// Stronger model for re-identification with a user hint, API backend
    /// only (default: claude-fable-5-2; empty or "none" re-identifies with
    /// `ai_model`).
    pub ai_escalation_model: Option<String>,
    /// Path to the `claude` CLI binary (default: "claude").
    pub claude_code_path: String,

    // MCP
    /// `Host` header values the MCP endpoint accepts, from the comma-separated
    /// `STOREIT_MCP_ALLOWED_HOSTS` (default: localhost, 127.0.0.1, ::1). Add
    /// the public hostname when serving through a reverse proxy.
    pub mcp_allowed_hosts: Vec<String>,
}

impl Config {
    pub fn from_env() -> anyhow::Result<Self> {
        // Simple CLI arg parsing for --anthropic-api-key
        let cli_api_key = Self::parse_cli_api_key();

        Ok(Self {
            bind_addr: std::env::var("STOREIT_BIND").unwrap_or_else(|_| "0.0.0.0:8080".into()),
            database_url: std::env::var("DATABASE_URL").unwrap_or_else(|_| {
                let db_path = default_data_dir().join("storeit.db");
                format!("sqlite:{}?mode=rwc", db_path.display())
            }),
            image_storage_path: std::env::var("STOREIT_IMAGE_PATH").unwrap_or_else(|_| {
                default_data_dir()
                    .join("images")
                    .to_string_lossy()
                    .into_owned()
            }),

            // Auth
            auth_issuer_url: std::env::var("STOREIT_AUTH_ISSUER").ok(),
            auth_client_id: std::env::var("STOREIT_AUTH_CLIENT_ID")
                .unwrap_or_else(|_| "storeit".into()),
            auth_client_secret: std::env::var("STOREIT_AUTH_CLIENT_SECRET")
                .unwrap_or_else(|_| "changeme".into()),
            auth_redirect_uri: std::env::var("STOREIT_AUTH_REDIRECT_URI")
                .unwrap_or_else(|_| "http://localhost:8080/api/v1/auth/callback".into()),
            auth_group_prefix: std::env::var("STOREIT_AUTH_GROUP_PREFIX")
                .unwrap_or_else(|_| "storeit:".into()),
            session_secret: std::env::var("STOREIT_SESSION_SECRET")
                .unwrap_or_else(|_| "dev-secret-change-me-in-production-32ch".into()),
            session_ttl_hours: std::env::var("STOREIT_SESSION_TTL_HOURS")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(24),

            // Local auth admin seeding
            admin_username: std::env::var("STOREIT_ADMIN_USERNAME")
                .unwrap_or_else(|_| "admin".into()),
            admin_password: std::env::var("STOREIT_ADMIN_PASSWORD")
                .unwrap_or_else(|_| "changeme".into()),
            admin_email: std::env::var("STOREIT_ADMIN_EMAIL")
                .unwrap_or_else(|_| "admin@localhost".into()),
            admin_display_name: std::env::var("STOREIT_ADMIN_DISPLAY_NAME")
                .unwrap_or_else(|_| "Administrator".into()),

            // AI
            anthropic_api_key: cli_api_key
                .or_else(|| std::env::var("STOREIT_ANTHROPIC_API_KEY").ok()),
            ai_model: std::env::var("STOREIT_AI_MODEL")
                .unwrap_or_else(|_| "claude-opus-5-6".into()),
            ai_effort: parse_effort(std::env::var("STOREIT_AI_EFFORT").ok()),
            ai_escalation_model: parse_escalation_model(
                std::env::var("STOREIT_AI_ESCALATION_MODEL").ok(),
            ),
            claude_code_path: std::env::var("STOREIT_CLAUDE_PATH")
                .unwrap_or_else(|_| "claude".into()),

            mcp_allowed_hosts: parse_hosts(std::env::var("STOREIT_MCP_ALLOWED_HOSTS").ok()),
        })
    }

    fn parse_cli_api_key() -> Option<String> {
        let args: Vec<String> = std::env::args().collect();
        let mut iter = args.iter();
        while let Some(arg) = iter.next() {
            if arg == "--anthropic-api-key" {
                return iter.next().cloned();
            }
            if let Some(val) = arg.strip_prefix("--anthropic-api-key=") {
                return Some(val.to_string());
            }
        }
        None
    }
}

/// `STOREIT_AI_EFFORT`: unset means "low"; empty or "none" means send no effort.
fn parse_effort(value: Option<String>) -> Option<String> {
    match value.as_deref().map(str::trim) {
        None => Some("low".into()),
        Some("") | Some("none") => None,
        Some(effort) => Some(effort.to_string()),
    }
}

/// `STOREIT_AI_ESCALATION_MODEL`: unset means "claude-fable-5-2"; empty or
/// "none" means re-identify with the main model.
fn parse_escalation_model(value: Option<String>) -> Option<String> {
    match value.as_deref().map(str::trim) {
        None => Some("claude-fable-5-2".into()),
        Some("") | Some("none") => None,
        Some(model) => Some(model.to_string()),
    }
}

/// `STOREIT_MCP_ALLOWED_HOSTS`: comma-separated; unset or empty means loopback only.
fn parse_hosts(value: Option<String>) -> Vec<String> {
    let hosts: Vec<String> = value
        .unwrap_or_default()
        .split(',')
        .map(str::trim)
        .filter(|h| !h.is_empty())
        .map(String::from)
        .collect();
    if hosts.is_empty() {
        vec!["localhost".into(), "127.0.0.1".into(), "::1".into()]
    } else {
        hosts
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mcp_hosts_parsing() {
        assert_eq!(parse_hosts(None), ["localhost", "127.0.0.1", "::1"]);
        assert_eq!(
            parse_hosts(Some(" ".into())),
            ["localhost", "127.0.0.1", "::1"]
        );
        assert_eq!(
            parse_hosts(Some("storeit.example.com, localhost".into())),
            ["storeit.example.com", "localhost"]
        );
    }

    #[test]
    fn effort_parsing() {
        assert_eq!(parse_effort(None).as_deref(), Some("low"));
        assert_eq!(parse_effort(Some("high".into())).as_deref(), Some("high"));
        assert_eq!(parse_effort(Some(" ".into())), None);
        assert_eq!(parse_effort(Some("none".into())), None);
    }

    #[test]
    fn escalation_model_parsing() {
        assert_eq!(
            parse_escalation_model(None).as_deref(),
            Some("claude-fable-5-2")
        );
        assert_eq!(
            parse_escalation_model(Some("claude-opus-5-6".into())).as_deref(),
            Some("claude-opus-5-6")
        );
        assert_eq!(parse_escalation_model(Some("".into())), None);
        assert_eq!(parse_escalation_model(Some("none".into())), None);
    }

    #[test]
    fn config_from_env_defaults() {
        // Clear env vars to test defaults
        unsafe {
            std::env::remove_var("STOREIT_BIND");
            std::env::remove_var("DATABASE_URL");
            std::env::remove_var("STOREIT_IMAGE_PATH");
            std::env::remove_var("STOREIT_AUTH_ISSUER");
            std::env::remove_var("STOREIT_AUTH_CLIENT_ID");
            std::env::remove_var("STOREIT_ANTHROPIC_API_KEY");
            std::env::remove_var("STOREIT_AI_MODEL");
            std::env::remove_var("STOREIT_AI_EFFORT");
            std::env::remove_var("STOREIT_AI_ESCALATION_MODEL");
            std::env::remove_var("STOREIT_CLAUDE_PATH");
        }
        let config = Config::from_env().unwrap();
        assert_eq!(config.bind_addr, "0.0.0.0:8080");

        // Should use platform data dir, not relative paths
        let data_dir = default_data_dir();
        let expected_db = format!("sqlite:{}?mode=rwc", data_dir.join("storeit.db").display());
        let expected_images = data_dir.join("images").to_string_lossy().into_owned();
        assert_eq!(config.database_url, expected_db);
        assert_eq!(config.image_storage_path, expected_images);

        assert!(config.auth_issuer_url.is_none());
        assert_eq!(config.auth_client_id, "storeit");
        assert_eq!(config.auth_group_prefix, "storeit:");
        assert_eq!(config.session_ttl_hours, 24);
        assert!(config.anthropic_api_key.is_none());
        assert_eq!(config.ai_model, "claude-opus-5-6");
        assert_eq!(config.ai_effort.as_deref(), Some("low"));
        assert_eq!(
            config.ai_escalation_model.as_deref(),
            Some("claude-fable-5-2")
        );
        assert_eq!(config.claude_code_path, "claude");
    }
}
