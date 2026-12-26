//! Shared rating functionality for any item type (song, album)
//!
//! The Subsonic API `setRating` endpoint is generic — the `id` parameter
//! identifies the item uniquely regardless of type.

use std::sync::Arc;

use anyhow::Result;

use crate::services::api::subsonic;

/// Set the rating for an item (song, album, etc.)
///
/// Rating values: 0 = unrated, 1-5 = star rating.
/// The Subsonic API's `setRating` endpoint requires both `id` and `rating` params.
pub async fn set_rating(
    http_client: &Arc<reqwest::Client>,
    server_url: &str,
    subsonic_credential: &str,
    item_id: &str,
    rating: u32,
) -> Result<()> {
    let rating_str = rating.to_string();
    subsonic::subsonic_post_ok(
        http_client,
        server_url,
        "setRating",
        subsonic_credential,
        &[("id", item_id), ("rating", &rating_str)],
        // No id here: the text reaches a toast, and the caller logs the id.
        "Failed to set rating",
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::api::test_server::{ScriptedServer, subsonic_ok};

    /// The stars reach the server as picked, 0 (rating cleared) included.
    #[tokio::test]
    async fn a_rating_is_sent_with_its_item() {
        let server = ScriptedServer::start(|_| (200, subsonic_ok(""))).await;
        let http = Arc::new(crate::utils::http::test_client());

        for rating in [4, 0] {
            set_rating(&http, &server.base_url, "u=x", "s1", rating)
                .await
                .expect("rated");
        }

        let sent = server.requests();
        assert_eq!(sent.len(), 2);
        for (request, rating) in sent.iter().zip(["4", "0"]) {
            assert!(request.is("POST", "/rest/setRating"), "{request:?}");
            assert_eq!(request.form("id").as_deref(), Some("s1"));
            assert_eq!(request.form("rating").as_deref(), Some(rating));
        }
    }
}
