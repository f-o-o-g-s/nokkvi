//! Shared star/unstar functionality for any item type (song, album, artist)
//!
//! The Subsonic API uses the same endpoints for all item types - the `id` parameter
//! identifies the item uniquely regardless of type.

use std::sync::Arc;

use anyhow::Result;

use crate::services::api::subsonic;

/// Star an item (mark as favorite)
///
/// Works for any item type: song, album, artist, etc.
/// The Subsonic API's star endpoint is generic.
pub async fn star_item(
    http_client: &Arc<reqwest::Client>,
    server_url: &str,
    subsonic_credential: &str,
    item_id: &str,
    item_type: &str, // "song", "album", "artist" - for error messages
) -> Result<()> {
    subsonic::subsonic_post_ok(
        http_client,
        server_url,
        "star",
        subsonic_credential,
        &[("id", item_id)],
        &format!("Failed to star {item_type}"),
    )
    .await
}

/// Unstar an item (remove from favorites)
///
/// Works for any item type: song, album, artist, etc.
/// The Subsonic API's unstar endpoint is generic.
pub async fn unstar_item(
    http_client: &Arc<reqwest::Client>,
    server_url: &str,
    subsonic_credential: &str,
    item_id: &str,
    item_type: &str, // "song", "album", "artist" - for error messages
) -> Result<()> {
    subsonic::subsonic_post_ok(
        http_client,
        server_url,
        "unstar",
        subsonic_credential,
        &[("id", item_id)],
        &format!("Failed to unstar {item_type}"),
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::api::test_server::{ScriptedServer, subsonic_failed, subsonic_ok};

    /// Loving asks for `star` and taking the heart off for `unstar`. Swapped,
    /// the screen still shows what the user picked until the next reload.
    #[tokio::test]
    async fn loving_asks_for_star_and_unloving_for_unstar() {
        let server = ScriptedServer::start(|_| (200, subsonic_ok(""))).await;
        let http = Arc::new(crate::utils::http::test_client());

        star_item(&http, &server.base_url, "u=x", "s1", "song")
            .await
            .expect("starred");
        unstar_item(&http, &server.base_url, "u=x", "s2", "song")
            .await
            .expect("unstarred");

        let sent = server.requests();
        assert_eq!(sent.len(), 2);
        assert!(sent[0].is("POST", "/rest/star"), "{:?}", sent[0]);
        assert_eq!(sent[0].form("id").as_deref(), Some("s1"));
        assert!(sent[1].is("POST", "/rest/unstar"), "{:?}", sent[1]);
        assert_eq!(sent[1].form("id").as_deref(), Some("s2"));
    }

    /// A refusal arrives as HTTP 200, and the heart has to go back.
    #[tokio::test]
    async fn a_refused_star_is_an_error() {
        let server = ScriptedServer::start(|_| (200, subsonic_failed(70, "Song not found"))).await;
        let http = Arc::new(crate::utils::http::test_client());

        for answer in [
            star_item(&http, &server.base_url, "u=x", "s1", "song").await,
            unstar_item(&http, &server.base_url, "u=x", "s1", "song").await,
        ] {
            let err = answer.expect_err("a failed envelope must be an error");
            assert!(format!("{err:#}").contains("Song not found"), "{err:#}");
        }
    }
}
