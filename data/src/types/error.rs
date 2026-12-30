use thiserror::Error;

/// Errors emitted by the data layer at the boundary between
/// `crate::services::api` and consumers.
///
/// Three variants — every other API failure path uses `anyhow::Result`. The
/// 401 case is broken out so the UI can downcast and drop to the login
/// screen instead of merely surfacing a toast; the 403 case is broken out so
/// permission failures (artwork upload disabled server-side, playlist not
/// owned) can map to a friendly toast instead of a raw status string; the 404
/// case is broken out so a caller can tell a row that is gone from any other
/// failure (the API key player, `services::api_key`).
#[derive(Debug, Error)]
pub enum NokkviError {
    #[error("Unauthorized: Session has expired or credentials are invalid")]
    Unauthorized,
    /// HTTP 403 from the Navidrome native API. Carries the same
    /// `"{ctx} failed with status …: {body}"` detail string the generic arm
    /// would have produced, so logs stay as informative as before the split.
    #[error("Forbidden: {0}")]
    Forbidden(String),
    /// HTTP 404 from the Navidrome native API. Displays exactly the
    /// `"{ctx} failed with status 404 Not Found: {body}"` text the generic arm
    /// produced before it was split out, so a check on `"status 404"` in the
    /// flattened text still matches.
    #[error("{0}")]
    NotFound(String),
}

/// HTTP 5xx from the Navidrome native API: the server answered, so the request
/// reached it. A plain failure to everyone else, hence no [`NokkviError`], whose
/// variants the UI acts on; its text is the generic arm's.
#[derive(Debug, Error)]
#[error("{0}")]
pub struct ServerTrouble(pub String);

impl ServerTrouble {
    /// Whether it is the typed cause of an `anyhow` chain.
    pub fn is(e: &anyhow::Error) -> bool {
        e.downcast_ref::<Self>().is_some()
    }
}

impl NokkviError {
    /// Whether an `anyhow` chain is a rejected session: its typed cause is
    /// [`NokkviError::Unauthorized`] (set at the client.rs / subsonic.rs
    /// boundary, possibly wrapped in context). The downcast that the UI's
    /// `session_expired_message` and the batch / Trawl resolvers share.
    pub fn is_unauthorized(e: &anyhow::Error) -> bool {
        matches!(e.downcast_ref::<Self>(), Some(Self::Unauthorized))
    }

    /// Whether an `anyhow` chain's typed cause is [`NokkviError::NotFound`]
    /// (a native-API 404, possibly wrapped in context).
    pub fn is_not_found(e: &anyhow::Error) -> bool {
        matches!(e.downcast_ref::<Self>(), Some(Self::NotFound(_)))
    }

    /// Returns true when a stringified error chain carries the
    /// [`NokkviError::Unauthorized`] Display marker. Used by the 5 loader
    /// handlers whose results are flattened to `Result<_, String>` at the
    /// (Clone-able) `Message` boundary, where the typed
    /// `session_expired_message` downcast is unreachable. The marker is THIS
    /// crate's own `#[error("Unauthorized: ...")]` text (set at the
    /// client.rs / subsonic.rs 401->typed-error boundary), not the Navidrome
    /// wire body -- so only rewording that attribute breaks the match.
    pub fn is_unauthorized_str(s: &str) -> bool {
        s.contains("Unauthorized")
    }

    /// Returns true when a stringified error chain carries the
    /// [`NokkviError::Forbidden`] Display marker. Same flatten-to-`String`
    /// rationale as [`Self::is_unauthorized_str`]: upload/reset completion
    /// results cross the (Clone-able) `Message` boundary as strings, where a
    /// typed downcast is unreachable. The marker is this crate's own
    /// `#[error("Forbidden: ...")]` prefix, stamped at the client.rs
    /// 403→typed-error boundary — the only native-API path that can emit it.
    pub fn is_forbidden_str(s: &str) -> bool {
        s.contains("Forbidden")
    }
}

#[cfg(test)]
mod tests {
    use super::NokkviError;

    #[test]
    fn is_unauthorized_str_matches_display_marker() {
        // The bare Display text of the typed variant carries the marker.
        assert!(NokkviError::is_unauthorized_str(
            &NokkviError::Unauthorized.to_string()
        ));
        // A `{:#}`-wrapped / prefixed form (as flattened into the loader
        // `Result<_, String>` boundary, mirroring general.rs:635) still matches.
        assert!(NokkviError::is_unauthorized_str(
            "Failed to fetch albums: Unauthorized: Session expired"
        ));
        // An unrelated error chain does not match.
        assert!(!NokkviError::is_unauthorized_str(
            "API request failed with status 500: boom"
        ));
    }

    #[test]
    fn is_forbidden_str_matches_display_marker() {
        // The bare Display text of the typed variant carries the marker.
        assert!(NokkviError::is_forbidden_str(
            &NokkviError::Forbidden("API POST /api/radio/1/image failed with status 403".into())
                .to_string()
        ));
        // A `{:#}`-wrapped / prefixed chain form still matches.
        assert!(NokkviError::is_forbidden_str(
            "upload failed: Forbidden: API POST /api/playlist/1/image failed with status 403"
        ));
        // Unrelated errors do not match; the Unauthorized marker stays disjoint.
        assert!(!NokkviError::is_forbidden_str(
            "API request failed with status 500: boom"
        ));
        assert!(!NokkviError::is_unauthorized_str(
            &NokkviError::Forbidden("x".into()).to_string()
        ));
        assert!(!NokkviError::is_forbidden_str(
            &NokkviError::Unauthorized.to_string()
        ));
    }
}
