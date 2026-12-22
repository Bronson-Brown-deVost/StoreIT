//! Item identification through the Claude API (`POST /v1/messages`).
//!
//! Rust has no official Anthropic SDK, so this talks to the API over HTTP with
//! reqwest. It does what an SDK would otherwise do for us: retries on 429 /
//! 5xx / 529, a request timeout, and reading only the `text` blocks of the
//! response (current models also return `thinking` blocks, and `fallback`
//! blocks when a refusal fallback ran).

use std::time::Duration;

use async_trait::async_trait;
use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use serde::{Deserialize, Serialize};
use storeit_domain::entities::IdentificationResult;
use storeit_domain::errors::{DomainError, Result};
use storeit_domain::storage::ItemIdentifier;

use crate::parse::parse_identification_json;
use crate::prompt;

const API_VERSION: &str = "2026-10-21";
/// Beta that enables `fallbacks: "default"`: if a safety classifier declines
/// the request, the API re-runs it on a fallback model inside the same call.
const FALLBACK_BETA: &str = "server-side-fallback-2026-07-01";
/// Models that accept `fallbacks: "default"`. Others (e.g. Haiku) get none.
const FALLBACK_MODELS: &[&str] = &[
    "claude-opus-5-6",
    "claude-sonnet-5-6",
    "claude-opus-5-5",
    "claude-opus-5",
    "claude-sonnet-5-5",
    "claude-fable-5-2",
    "claude-fable-5-1",
];
/// Thinking counts against `max_tokens`, so leave plenty of room; a typical
/// identification uses a few hundred output tokens.
const MAX_TOKENS: u32 = 16_000;
const MAX_RETRIES: u32 = 2;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(120);

pub struct AnthropicApiIdentifier {
    api_key: String,
    model: String,
    /// Model for re-identification with a user hint (the "Re-identify"
    /// button): a first answer was not good enough, so try a stronger model.
    /// `None` re-identifies with `model`.
    escalation_model: Option<String>,
    effort: Option<String>,
    client: reqwest::Client,
    base_url: String,
}

impl AnthropicApiIdentifier {
    /// `effort` is sent as `output_config.effort` (`low` … `max`); `None` omits
    /// it, for models that don't accept it (e.g. Claude Haiku 4.5).
    pub fn new(api_key: String, model: String, effort: Option<String>) -> Self {
        Self::with_base_url(api_key, model, effort, "https://api.anthropic.com".into())
    }

    fn with_base_url(
        api_key: String,
        model: String,
        effort: Option<String>,
        base_url: String,
    ) -> Self {
        let client = reqwest::Client::builder()
            .timeout(REQUEST_TIMEOUT)
            .build()
            .unwrap_or_default();
        Self {
            api_key,
            model,
            escalation_model: None,
            effort,
            client,
            base_url,
        }
    }

    /// Use `model` instead of the main model for corrections (re-identify).
    pub fn with_escalation_model(mut self, model: Option<String>) -> Self {
        self.escalation_model = model;
        self
    }

    async fn call_api(
        &self,
        model: &str,
        image_data: &[u8],
        mime_type: &str,
        prompt_text: &str,
    ) -> Result<String> {
        // Large phone photos exceed the per-image limits; shrink them first
        // (this also cuts input tokens).
        let (image_data, mime_type) = {
            let data = image_data.to_vec();
            let mime = mime_type.to_string();
            tokio::task::spawn_blocking(move || {
                crate::image_prep::downscale_for_model(&data, &mime)
            })
            .await
            .map_err(|e| DomainError::Internal(format!("image preprocessing failed: {e}")))?
        };
        let b64 = BASE64.encode(&image_data);
        let fallbacks = FALLBACK_MODELS.contains(&model);

        let body = ApiRequest {
            model,
            max_tokens: MAX_TOKENS,
            messages: vec![ApiMessage {
                role: "user",
                content: vec![
                    ContentBlock::Image {
                        r#type: "image",
                        source: ImageSource {
                            r#type: "base64",
                            media_type: &mime_type,
                            data: &b64,
                        },
                    },
                    ContentBlock::Text {
                        r#type: "text",
                        text: prompt_text,
                    },
                ],
            }],
            output_config: self.effort.as_deref().map(|effort| OutputConfig { effort }),
            fallbacks: fallbacks.then_some("default"),
        };

        let api_resp = self.send_with_retries(&body, fallbacks).await?;
        extract_text(api_resp)
    }

    async fn send_with_retries(
        &self,
        body: &ApiRequest<'_>,
        fallbacks: bool,
    ) -> Result<ApiResponse> {
        let url = format!("{}/v1/messages", self.base_url);
        let mut attempt = 0;
        loop {
            let mut req = self
                .client
                .post(&url)
                .header("x-api-key", &self.api_key)
                .header("anthropic-version", API_VERSION)
                .json(body);
            if fallbacks {
                req = req.header("anthropic-beta", FALLBACK_BETA);
            }

            let resp = match req.send().await {
                Ok(resp) => resp,
                Err(e) if attempt < MAX_RETRIES && (e.is_timeout() || e.is_connect()) => {
                    attempt += 1;
                    tokio::time::sleep(backoff(attempt, None)).await;
                    continue;
                }
                Err(e) => {
                    return Err(DomainError::Internal(format!(
                        "Anthropic API request failed: {e}"
                    )));
                }
            };

            let status = resp.status();
            if status.is_success() {
                return resp.json().await.map_err(|e| {
                    DomainError::Internal(format!("failed to parse Anthropic response: {e}"))
                });
            }

            let retryable = matches!(status.as_u16(), 429 | 500 | 502 | 503 | 504 | 529);
            if retryable && attempt < MAX_RETRIES {
                let retry_after = resp
                    .headers()
                    .get("retry-after")
                    .and_then(|v| v.to_str().ok())
                    .and_then(|v| v.trim().parse::<u64>().ok());
                attempt += 1;
                tokio::time::sleep(backoff(attempt, retry_after)).await;
                continue;
            }

            let text = resp.text().await.unwrap_or_default();
            return Err(DomainError::Internal(format!(
                "Anthropic API returned {status}: {text}"
            )));
        }
    }
}

/// Delay before retry `attempt` (1-based): the server's `retry-after` if it
/// sent one, otherwise 1s, 2s, … capped at 10s.
fn backoff(attempt: u32, retry_after_secs: Option<u64>) -> Duration {
    match retry_after_secs {
        Some(secs) => Duration::from_secs(secs.min(30)),
        None => Duration::from_secs((1u64 << (attempt - 1)).min(10)),
    }
}

/// Check why generation stopped, then join the `text` blocks.
fn extract_text(resp: ApiResponse) -> Result<String> {
    match resp.stop_reason.as_deref() {
        Some("refusal") => {
            let category = resp
                .stop_details
                .as_ref()
                .and_then(|d| d.get("category"))
                .and_then(|c| c.as_str())
                .unwrap_or("unspecified");
            return Err(DomainError::Internal(format!(
                "Claude declined to identify this image (refusal category: {category})"
            )));
        }
        Some("max_tokens") => {
            return Err(DomainError::Internal(
                "Claude's response was cut off at max_tokens".into(),
            ));
        }
        _ => {}
    }

    let text: String = resp
        .content
        .into_iter()
        .filter(|block| block.r#type == "text")
        .filter_map(|block| block.text)
        .collect();
    if text.trim().is_empty() {
        return Err(DomainError::Internal(
            "no text block in Anthropic response".into(),
        ));
    }
    Ok(text)
}

#[async_trait]
impl ItemIdentifier for AnthropicApiIdentifier {
    async fn identify(&self, image_data: &[u8], mime_type: &str) -> Result<IdentificationResult> {
        let prompt_text = prompt::build_identify_prompt();
        let raw = self
            .call_api(&self.model, image_data, mime_type, &prompt_text)
            .await?;
        tracing::debug!(raw_response = %raw, "anthropic api identify response");
        parse_identification_json(&raw)
    }

    async fn identify_with_correction(
        &self,
        image_data: &[u8],
        mime_type: &str,
        correction: &str,
    ) -> Result<IdentificationResult> {
        let prompt_text = prompt::build_correction_prompt(correction);
        let model = self.escalation_model.as_deref().unwrap_or(&self.model);
        let raw = self
            .call_api(model, image_data, mime_type, &prompt_text)
            .await?;
        tracing::debug!(model, raw_response = %raw, "anthropic api identify_with_correction response");
        parse_identification_json(&raw)
    }
}

// -- API types (private) --

#[derive(Serialize)]
struct ApiRequest<'a> {
    model: &'a str,
    max_tokens: u32,
    messages: Vec<ApiMessage<'a>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    output_config: Option<OutputConfig<'a>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    fallbacks: Option<&'a str>,
}

#[derive(Serialize)]
struct OutputConfig<'a> {
    effort: &'a str,
}

#[derive(Serialize)]
struct ApiMessage<'a> {
    role: &'a str,
    content: Vec<ContentBlock<'a>>,
}

#[derive(Serialize)]
#[serde(untagged)]
enum ContentBlock<'a> {
    Image {
        r#type: &'a str,
        source: ImageSource<'a>,
    },
    Text {
        r#type: &'a str,
        text: &'a str,
    },
}

#[derive(Serialize)]
struct ImageSource<'a> {
    r#type: &'a str,
    media_type: &'a str,
    data: &'a str,
}

#[derive(Deserialize)]
struct ApiResponse {
    content: Vec<ResponseContentBlock>,
    #[serde(default)]
    stop_reason: Option<String>,
    #[serde(default)]
    stop_details: Option<serde_json::Value>,
}

/// Any content block. Only `text` blocks carry `text`; `thinking`, `fallback`
/// and other block types are skipped.
#[derive(Deserialize)]
struct ResponseContentBlock {
    r#type: String,
    #[serde(default)]
    text: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;
    use tokio::sync::mpsc;

    const VALID_ID_JSON: &str = r#"{"name":"Blue Mug","category":"kitchen","description":"A ceramic mug","aliases":["mug","cup"],"keywords":["kitchen","drink"],"color":"blue","material":"ceramic","condition_notes":"good"}"#;

    /// HTTP mock that answers one connection per entry in `responses`, in
    /// order, and sends each raw request (headers + body) to the receiver.
    async fn mock_server(
        responses: Vec<(u16, String)>,
    ) -> (String, mpsc::UnboundedReceiver<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let (tx, rx) = mpsc::unbounded_channel();

        tokio::spawn(async move {
            for (status, body) in responses {
                let (mut stream, _) = listener.accept().await.unwrap();
                let request = read_request(&mut stream).await;
                let _ = tx.send(request);
                let response = format!(
                    "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nretry-after: 0\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}",
                    body.len()
                );
                stream.write_all(response.as_bytes()).await.unwrap();
                stream.shutdown().await.unwrap();
            }
        });

        (format!("http://{addr}"), rx)
    }

    async fn read_request(stream: &mut tokio::net::TcpStream) -> String {
        let mut data = Vec::new();
        let mut buf = vec![0u8; 64 * 1024];
        loop {
            let n = stream.read(&mut buf).await.unwrap();
            if n == 0 {
                break;
            }
            data.extend_from_slice(&buf[..n]);
            if let Some(header_end) = find_header_end(&data) {
                let headers = String::from_utf8_lossy(&data[..header_end]).to_string();
                if data.len() - header_end >= parse_content_length(&headers) {
                    break;
                }
            }
        }
        String::from_utf8_lossy(&data).to_string()
    }

    fn find_header_end(data: &[u8]) -> Option<usize> {
        data.windows(4)
            .position(|w| w == b"\r\n\r\n")
            .map(|pos| pos + 4)
    }

    fn parse_content_length(headers: &str) -> usize {
        headers
            .lines()
            .find_map(|line| {
                let (name, value) = line.split_once(':')?;
                name.eq_ignore_ascii_case("content-length")
                    .then(|| value.trim().parse().unwrap_or(0))
            })
            .unwrap_or(0)
    }

    /// A realistic success body: an (empty) thinking block, then the text.
    fn api_success_body(identification_json: &str) -> String {
        serde_json::json!({
            "content": [
                {"type": "thinking", "thinking": "", "signature": "sig"},
                {"type": "text", "text": identification_json}
            ],
            "stop_reason": "end_turn"
        })
        .to_string()
    }

    fn identifier(base_url: String, model: &str, effort: Option<&str>) -> AnthropicApiIdentifier {
        AnthropicApiIdentifier::with_base_url(
            "test-key".into(),
            model.into(),
            effort.map(String::from),
            base_url,
        )
    }

    fn request_body(raw: &str) -> serde_json::Value {
        let body = &raw[find_header_end(raw.as_bytes()).unwrap()..];
        serde_json::from_str(body).unwrap()
    }

    #[tokio::test]
    async fn identify_success_skips_thinking_blocks() {
        let (base_url, _rx) = mock_server(vec![(200, api_success_body(VALID_ID_JSON))]).await;
        let result = identifier(base_url, "claude-opus-5-5", Some("low"))
            .identify(b"fake-image", "image/jpeg")
            .await
            .unwrap();
        assert_eq!(result.name, "Blue Mug");
        assert_eq!(result.category.as_deref(), Some("kitchen"));
    }

    #[tokio::test]
    async fn request_has_version_effort_and_fallbacks() {
        let (base_url, mut rx) = mock_server(vec![(200, api_success_body(VALID_ID_JSON))]).await;
        identifier(base_url, "claude-opus-5-5", Some("low"))
            .identify(b"fake-image", "image/jpeg")
            .await
            .unwrap();

        let raw = rx.recv().await.unwrap();
        let headers = raw.to_ascii_lowercase();
        assert!(headers.contains("anthropic-version: 2026-10-21"), "{raw}");
        assert!(headers.contains("anthropic-beta: server-side-fallback-2026-07-01"));
        assert!(headers.contains("x-api-key: test-key"));

        let body = request_body(&raw);
        assert_eq!(body["model"], "claude-opus-5-5");
        assert_eq!(body["max_tokens"], MAX_TOKENS);
        assert_eq!(body["output_config"]["effort"], "low");
        assert_eq!(body["fallbacks"], "default");
        assert!(body.get("temperature").is_none());
        assert_eq!(body["messages"][0]["content"][0]["type"], "image");
        assert_eq!(body["messages"][0]["content"][1]["type"], "text");
    }

    #[tokio::test]
    async fn no_fallbacks_or_effort_when_not_supported() {
        let (base_url, mut rx) = mock_server(vec![(200, api_success_body(VALID_ID_JSON))]).await;
        identifier(base_url, "claude-haiku-4-5", None)
            .identify(b"fake-image", "image/jpeg")
            .await
            .unwrap();

        let raw = rx.recv().await.unwrap();
        assert!(!raw.to_ascii_lowercase().contains("anthropic-beta"));
        let body = request_body(&raw);
        assert!(body.get("fallbacks").is_none());
        assert!(body.get("output_config").is_none());
    }

    #[tokio::test]
    async fn identify_with_correction_success() {
        let (base_url, _rx) = mock_server(vec![(200, api_success_body(VALID_ID_JSON))]).await;
        let result = identifier(base_url, "claude-opus-5-5", Some("low"))
            .identify_with_correction(b"fake-image", "image/jpeg", "it's a mug")
            .await
            .unwrap();
        assert_eq!(result.name, "Blue Mug");
    }

    #[tokio::test]
    async fn correction_uses_escalation_model_and_identify_does_not() {
        let (base_url, mut rx) = mock_server(vec![
            (200, api_success_body(VALID_ID_JSON)),
            (200, api_success_body(VALID_ID_JSON)),
        ])
        .await;
        let id = identifier(base_url, "claude-opus-5-6", Some("low"))
            .with_escalation_model(Some("claude-fable-5-2".into()));

        id.identify(b"fake-image", "image/jpeg").await.unwrap();
        let first = request_body(&rx.recv().await.unwrap());
        assert_eq!(first["model"], "claude-opus-5-6");

        id.identify_with_correction(b"fake-image", "image/jpeg", "it's a mug")
            .await
            .unwrap();
        let second = request_body(&rx.recv().await.unwrap());
        assert_eq!(second["model"], "claude-fable-5-2");
        assert_eq!(second["fallbacks"], "default");
    }

    #[tokio::test]
    async fn correction_without_escalation_model_uses_main_model() {
        let (base_url, mut rx) = mock_server(vec![(200, api_success_body(VALID_ID_JSON))]).await;
        identifier(base_url, "claude-opus-5-6", Some("low"))
            .with_escalation_model(None)
            .identify_with_correction(b"fake-image", "image/jpeg", "it's a mug")
            .await
            .unwrap();
        let body = request_body(&rx.recv().await.unwrap());
        assert_eq!(body["model"], "claude-opus-5-6");
    }

    #[test]
    fn new_5_6_models_use_fallbacks() {
        for model in ["claude-opus-5-6", "claude-sonnet-5-6"] {
            assert!(FALLBACK_MODELS.contains(&model), "{model}");
        }
        assert!(!FALLBACK_MODELS.contains(&"claude-haiku-5-5"));
    }

    #[tokio::test]
    async fn retries_overloaded_then_succeeds() {
        let overloaded =
            r#"{"type":"error","error":{"type":"overloaded_error","message":"Overloaded"}}"#;
        let (base_url, mut rx) = mock_server(vec![
            (529, overloaded.into()),
            (200, api_success_body(VALID_ID_JSON)),
        ])
        .await;
        let result = identifier(base_url, "claude-opus-5-5", Some("low"))
            .identify(b"fake-image", "image/jpeg")
            .await
            .unwrap();
        assert_eq!(result.name, "Blue Mug");
        assert!(rx.recv().await.is_some());
        assert!(rx.recv().await.is_some());
    }

    #[tokio::test]
    async fn identify_api_error_returns_error() {
        let (base_url, _rx) = mock_server(vec![(
            401,
            r#"{"type":"error","error":{"type":"authentication_error","message":"invalid x-api-key"}}"#.into(),
        )])
        .await;
        let err = identifier(base_url, "claude-opus-5-5", Some("low"))
            .identify(b"fake-image", "image/jpeg")
            .await
            .unwrap_err();
        assert!(
            err.to_string().contains("Anthropic API returned 401"),
            "got: {err}"
        );
    }

    #[tokio::test]
    async fn refusal_returns_error_with_category() {
        let body = serde_json::json!({
            "content": [],
            "stop_reason": "refusal",
            "stop_details": {"type": "refusal", "category": "cyber", "explanation": null}
        })
        .to_string();
        let (base_url, _rx) = mock_server(vec![(200, body)]).await;
        let err = identifier(base_url, "claude-opus-5-5", Some("low"))
            .identify(b"fake-image", "image/jpeg")
            .await
            .unwrap_err();
        assert!(err.to_string().contains("declined"), "got: {err}");
        assert!(err.to_string().contains("cyber"), "got: {err}");
    }

    #[tokio::test]
    async fn max_tokens_returns_error() {
        let body = serde_json::json!({
            "content": [{"type": "text", "text": "{\"name\": \"Blue"}],
            "stop_reason": "max_tokens"
        })
        .to_string();
        let (base_url, _rx) = mock_server(vec![(200, body)]).await;
        let err = identifier(base_url, "claude-opus-5-5", Some("low"))
            .identify(b"fake-image", "image/jpeg")
            .await
            .unwrap_err();
        assert!(err.to_string().contains("max_tokens"), "got: {err}");
    }

    #[tokio::test]
    async fn identify_no_text_block_returns_error() {
        let body = r#"{"content":[{"type":"thinking","thinking":"","signature":"s"}],"stop_reason":"end_turn"}"#;
        let (base_url, _rx) = mock_server(vec![(200, body.into())]).await;
        let err = identifier(base_url, "claude-opus-5-5", Some("low"))
            .identify(b"fake-image", "image/jpeg")
            .await
            .unwrap_err();
        assert!(err.to_string().contains("no text block"), "got: {err}");
    }

    #[tokio::test]
    async fn identify_connection_refused_returns_error() {
        // Nothing listens on port 1; the connect error is retried, then reported.
        let err = identifier("http://127.0.0.1:1".into(), "claude-opus-5-5", Some("low"))
            .identify(b"fake-image", "image/jpeg")
            .await
            .unwrap_err();
        assert!(
            err.to_string().contains("Anthropic API request failed"),
            "got: {err}"
        );
    }

    #[test]
    fn new_sets_production_base_url() {
        let identifier = AnthropicApiIdentifier::new("key".into(), "model".into(), None);
        assert_eq!(identifier.base_url, "https://api.anthropic.com");
    }

    #[test]
    fn backoff_prefers_retry_after() {
        assert_eq!(backoff(1, Some(3)), Duration::from_secs(3));
        assert_eq!(backoff(1, None), Duration::from_secs(1));
        assert_eq!(backoff(2, None), Duration::from_secs(2));
        assert_eq!(backoff(10, None), Duration::from_secs(10));
    }
}
