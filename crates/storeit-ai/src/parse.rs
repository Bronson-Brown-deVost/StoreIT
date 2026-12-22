use storeit_domain::entities::IdentificationResult;
use storeit_domain::errors::{DomainError, Result};

/// Parse an `IdentificationResult` from raw LLM output.
///
/// Handles raw JSON, JSON wrapped in markdown fences (```json ... ```), and
/// objects containing duplicate keys. Some models occasionally emit the same
/// field twice (e.g. two `category` entries); deserializing straight into the
/// struct rejects that with a "duplicate field" error, so we parse through
/// `serde_json::Value` first, which collapses duplicates (last value wins).
pub fn parse_identification_json(raw: &str) -> Result<IdentificationResult> {
    let trimmed = raw.trim();

    // Try direct parse first (lenient: tolerates duplicate keys)
    if let Some(result) = parse_lenient(trimmed) {
        return Ok(result);
    }

    // Try extracting JSON from markdown fences
    if let Some(json_str) = extract_fenced_json(trimmed)
        && let Some(result) = parse_lenient(json_str)
    {
        return Ok(result);
    }

    Err(DomainError::Internal(format!(
        "failed to parse identification JSON from AI response: {trimmed}"
    )))
}

/// Deserialize an `IdentificationResult`, tolerating objects with duplicate
/// keys by first parsing into a `serde_json::Value` (which keeps the last value
/// for any repeated key) and then converting into the typed struct. Returns
/// `None` if the input is not valid JSON or does not match the expected shape.
fn parse_lenient(s: &str) -> Option<IdentificationResult> {
    let value = serde_json::from_str::<serde_json::Value>(s).ok()?;
    serde_json::from_value(value).ok()
}

fn extract_fenced_json(s: &str) -> Option<&str> {
    // Match ```json\n...\n``` or ```\n...\n```
    let start = if let Some(pos) = s.find("```json") {
        pos + "```json".len()
    } else if let Some(pos) = s.find("```") {
        pos + "```".len()
    } else {
        return None;
    };

    let rest = &s[start..];
    let end = rest.find("```")?;
    Some(rest[..end].trim())
}

#[cfg(test)]
mod tests {
    use super::*;

    const VALID_JSON: &str = r#"{
        "name": "Red Stapler",
        "category": "office supplies",
        "description": "A classic red Swingline stapler",
        "aliases": ["stapler", "Swingline"],
        "keywords": ["office", "stapler", "red", "desk"],
        "color": "red",
        "material": "plastic and metal",
        "condition_notes": "good condition"
    }"#;

    #[test]
    fn parse_raw_json() {
        let result = parse_identification_json(VALID_JSON).unwrap();
        assert_eq!(result.name, "Red Stapler");
        assert_eq!(result.category.as_deref(), Some("office supplies"));
        assert_eq!(result.color.as_deref(), Some("red"));
        assert_eq!(result.aliases, vec!["stapler", "Swingline"]);
    }

    #[test]
    fn parse_fenced_json() {
        let input = format!("Here is the result:\n```json\n{VALID_JSON}\n```\n");
        let result = parse_identification_json(&input).unwrap();
        assert_eq!(result.name, "Red Stapler");
    }

    #[test]
    fn parse_fenced_no_language_tag() {
        let input = format!("```\n{VALID_JSON}\n```");
        let result = parse_identification_json(&input).unwrap();
        assert_eq!(result.name, "Red Stapler");
    }

    #[test]
    fn parse_invalid_json_returns_error() {
        let result = parse_identification_json("not json at all");
        assert!(result.is_err());
    }

    #[test]
    fn parse_with_whitespace() {
        let input = format!("  \n  {VALID_JSON}  \n  ");
        let result = parse_identification_json(&input).unwrap();
        assert_eq!(result.name, "Red Stapler");
    }

    #[test]
    fn parse_minimal_json() {
        let input = r#"{"name": "Mug", "aliases": [], "keywords": []}"#;
        let result = parse_identification_json(input).unwrap();
        assert_eq!(result.name, "Mug");
        assert!(result.category.is_none());
    }

    #[test]
    fn parse_duplicate_key_json() {
        // Regression: some models emit the same field twice. This previously
        // failed with a serde "duplicate field `category`" error and returned a
        // 500. The last value should win rather than the whole response being
        // rejected. (Observed in production on 2026-03-22.)
        let input = r#"{
            "name": "Outdoor Junction Box",
            "category": "electrical",
            "description": "Two plastic junction box back plates",
            "aliases": ["junction box"],
            "category": "hardware",
            "keywords": ["electrical", "box"],
            "color": "gray",
            "material": "plastic",
            "condition_notes": "used"
        }"#;
        let result = parse_identification_json(input).unwrap();
        assert_eq!(result.name, "Outdoor Junction Box");
        assert_eq!(result.category.as_deref(), Some("hardware"));
    }

    #[test]
    fn parse_duplicate_key_fenced_json() {
        // The same tolerance must apply to fenced output.
        let input = "```json\n{\"name\":\"Widget\",\"aliases\":[],\"keywords\":[],\"category\":\"a\",\"category\":\"b\"}\n```";
        let result = parse_identification_json(input).unwrap();
        assert_eq!(result.category.as_deref(), Some("b"));
    }
}
