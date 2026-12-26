//! UTF-8-safe JSON parse helper with response preview for diagnostics.
//!
//! Centralizes the per-module `serde_json::from_str` + `with_context` pattern.
//! The previous byte-slice preview (`&body[..body.len().min(200)]`) panicked
//! on multibyte boundaries; this helper uses `chars().take(N)`.

use anyhow::{Context, Result};
use serde::de::DeserializeOwned;
use tracing::warn;

/// Maximum characters included in a parse-error preview.
pub(crate) const PARSE_PREVIEW_LIMIT: usize = 500;

/// Parse a JSON body into `T`, attaching a UTF-8-safe preview of the first
/// `PARSE_PREVIEW_LIMIT` characters on failure for diagnostic logging.
///
/// `label` is a short noun phrase describing the response (e.g. "albums JSON",
/// "radio stations JSON"); it appears in the error message as
/// `"Failed to parse <label>: <preview>"`.
pub(crate) fn parse_json_with_preview<T>(body: &str, label: &str) -> Result<T>
where
    T: DeserializeOwned,
{
    serde_json::from_str::<T>(body)
        .with_context(|| format!("Failed to parse {label}: {}", preview(body)))
}

/// Build a UTF-8-safe preview of the first `PARSE_PREVIEW_LIMIT` characters
/// of a response body. Use when the parse itself isn't direct (e.g. tries
/// multiple shapes) but you still want a consistent preview.
pub(crate) fn preview(body: &str) -> String {
    body.chars().take(PARSE_PREVIEW_LIMIT).collect()
}

/// Parse a JSON body into `T`, logging a `warn!` with the UTF-8-safe preview
/// and returning `T::default()` on failure.
///
/// For graceful-degradation reads (the collage artwork lists, the orphan
/// sweep's raw playlist list) where an empty result is preferable to a hard
/// error — but the malformed response must never be silent. Every list a
/// view shows uses [`parse_json_with_preview`]; this is the deliberate
/// lenient variant.
pub(crate) fn parse_json_or_default<T>(body: &str, label: &str) -> T
where
    T: DeserializeOwned + Default,
{
    parse_json_with_preview(body, label).unwrap_or_else(|e| {
        warn!("{e:#}");
        T::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A body longer than the limit whose byte at the limit is inside a
    /// character: cutting by bytes panics there.
    fn body_split_inside_a_character() -> String {
        let body = format!("{}🎶 and more", "a".repeat(PARSE_PREVIEW_LIMIT - 1));
        assert!(!body.is_char_boundary(PARSE_PREVIEW_LIMIT));
        body
    }

    #[test]
    fn preview_handles_multibyte_utf8_at_boundary() {
        let p = preview(&body_split_inside_a_character());
        assert_eq!(p.chars().count(), PARSE_PREVIEW_LIMIT);
        assert!(p.ends_with("a🎶"), "the last character is whole: {p}");
    }

    #[test]
    fn preview_caps_at_parse_preview_limit() {
        let body = "x".repeat(PARSE_PREVIEW_LIMIT + 50);
        let p = preview(&body);
        assert_eq!(p.chars().count(), PARSE_PREVIEW_LIMIT);
    }

    #[test]
    fn parse_json_with_preview_succeeds_on_valid_json() {
        let v: serde_json::Value = parse_json_with_preview(r#"{"k": 1}"#, "test JSON").unwrap();
        assert_eq!(v["k"], 1);
    }

    #[test]
    fn parse_json_with_preview_includes_label_and_preview_on_failure() {
        let err = parse_json_with_preview::<serde_json::Value>("not json", "demo").unwrap_err();
        let msg = format!("{err}");
        assert!(msg.contains("demo"), "label missing: {msg}");
        assert!(msg.contains("not json"), "preview missing: {msg}");
    }

    #[test]
    fn parse_json_with_preview_does_not_panic_on_multibyte_body() {
        let body = body_split_inside_a_character();
        let err = parse_json_with_preview::<serde_json::Value>(&body, "demo").unwrap_err();
        assert!(format!("{err}").ends_with("a🎶"), "got: {err}");
    }

    #[test]
    fn parse_json_or_default_returns_parsed_value_on_valid_json() {
        let v: Vec<u32> = parse_json_or_default("[1, 2, 3]", "test list");
        assert_eq!(v, vec![1, 2, 3]);
    }

    #[test]
    fn parse_json_or_default_degrades_to_default_on_malformed_body() {
        // A proxy HTML error page instead of the expected JSON array —
        // the graceful-degradation contract is an empty Vec, never a panic
        // or propagated error. The warn! side effect is the loggable trace.
        let v: Vec<u32> = parse_json_or_default("<html>502 Bad Gateway</html>", "test list");
        assert!(v.is_empty());
    }
}
