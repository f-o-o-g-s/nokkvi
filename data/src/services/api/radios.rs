//! Internet Radio Stations API Service
//!
//! Wraps the Subsonic `getInternetRadioStations.view` endpoint.
//! Radio stations are simple objects: id, name, streamUrl, homePageUrl.
//!
//! NOTE from Claude: Built this ahead of Gemini's Phase 4 to unblock
//! the data crate work. Follows the exact GenresApiService pattern.

use anyhow::Result;
use tracing::debug;

use crate::{services::api::client::ApiClient, types::radio_station::RadioStation};

/// Inner payload of the Subsonic `getInternetRadioStations` envelope
/// ([`crate::services::api::subsonic::SubsonicEnvelope`]).
#[derive(Debug, serde::Deserialize)]
struct RadiosInner {
    #[serde(rename = "internetRadioStations")]
    internet_radio_stations: Option<SubsonicRadioStations>,
}

#[derive(Debug, serde::Deserialize)]
struct SubsonicRadioStations {
    /// Subsonic XML→JSON can return a single object or an array.
    /// Using `serde_json::Value` + manual parsing handles both cases
    /// (same pattern as genres.rs).
    #[serde(rename = "internetRadioStation")]
    internet_radio_station: Option<serde_json::Value>,
}

#[derive(Clone)]
pub struct RadiosApiService {
    client: ApiClient,
    server_url: String,
    subsonic_credential: String,
}

impl RadiosApiService {
    /// Create with a pre-authenticated ApiClient.
    pub fn new(client: ApiClient, server_url: String, subsonic_credential: String) -> Self {
        Self {
            client,
            server_url,
            subsonic_credential,
        }
    }

    /// Fetch all internet radio stations from the Subsonic API.
    ///
    /// Returns a flat list — the Subsonic API has no pagination for radio stations.
    /// Status-checked: a failed answer is an error, never "no stations".
    pub async fn load_radio_stations(&self) -> Result<Vec<RadioStation>> {
        let inner: RadiosInner = crate::services::api::subsonic::subsonic_get_envelope_checked(
            &self.client.http_client(),
            &self.server_url,
            "getInternetRadioStations",
            &self.subsonic_credential,
            &[],
            "radio stations",
        )
        .await?;

        let mut stations = Vec::new();

        if let Some(radio_obj) = inner.internet_radio_stations
            && let Some(station_value) = radio_obj.internet_radio_station
        {
            // Subsonic can return a single object or an array (JSON quirk);
            // `deserialize_one_or_many` absorbs that.
            stations = crate::services::api::subsonic::deserialize_one_or_many(station_value)?;
        }

        debug!(
            " RadiosApiService: Loaded {} radio stations",
            stations.len()
        );

        Ok(stations)
    }

    /// Create a new internet radio station
    pub async fn create_radio_station(
        &self,
        name: &str,
        stream_url: &str,
        homepage_url: Option<&str>,
    ) -> Result<()> {
        let mut params = vec![("name", name), ("streamUrl", stream_url)];
        if let Some(url) = homepage_url {
            params.push(("homepageUrl", url));
        }

        crate::services::api::subsonic::subsonic_post_ok(
            &self.client.http_client(),
            &self.server_url,
            "createInternetRadioStation",
            &self.subsonic_credential,
            &params,
            "Failed to create internet radio station",
        )
        .await
    }

    /// Delete an internet radio station
    pub async fn delete_radio_station(&self, id: &str) -> Result<()> {
        crate::services::api::subsonic::subsonic_post_ok(
            &self.client.http_client(),
            &self.server_url,
            "deleteInternetRadioStation",
            &self.subsonic_credential,
            &[("id", id)],
            "Failed to delete internet radio station",
        )
        .await
    }

    /// Upload a custom logo image for a radio station. Navidrome stores it
    /// server-side; the next `getInternetRadioStations` response then carries
    /// a `coverArt` token (`ra-<id>_<ts>`) for the station, which nokkvi's
    /// existing logo pipeline renders. Requires `EnableArtworkUpload`
    /// (default true) or admin — a refusal surfaces as
    /// [`NokkviError::Forbidden`].
    ///
    /// Uses Navidrome native API: POST /api/radio/:id/image
    /// (`multipart/form-data`, one part named `image`).
    ///
    /// [`NokkviError::Forbidden`]: crate::types::error::NokkviError::Forbidden
    pub async fn upload_image(
        &self,
        station_id: &str,
        bytes: Vec<u8>,
        filename: &str,
    ) -> Result<()> {
        self.client
            .post_multipart(
                &format!("/api/radio/{station_id}/image"),
                "image",
                bytes,
                filename,
            )
            .await?;
        Ok(())
    }

    /// Delete a radio station's custom logo, reverting to the automatic
    /// artwork (ICY now-playing capture / tower glyph client-side).
    ///
    /// Uses Navidrome native API: DELETE /api/radio/:id/image
    pub async fn delete_image(&self, station_id: &str) -> Result<()> {
        self.client
            .delete(&format!("/api/radio/{station_id}/image"))
            .await
    }

    /// Save `station`'s name, stream and home page under its id. Navidrome
    /// writes all three on every update and empties one left out, so this
    /// takes the whole station.
    pub async fn update_radio_station(&self, station: &RadioStation) -> Result<()> {
        let mut params = vec![
            ("id", station.id.as_str()),
            ("name", &station.name),
            ("streamUrl", &station.stream_url),
        ];
        if let Some(url) = &station.home_page_url {
            params.push(("homepageUrl", url));
        }

        crate::services::api::subsonic::subsonic_post_ok(
            &self.client.http_client(),
            &self.server_url,
            "updateInternetRadioStation",
            &self.subsonic_credential,
            &params,
            "Failed to update internet radio station",
        )
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        services::api::{
            subsonic::tests::{FAILED_ENVELOPE, NOT_FOUND_ENVELOPE, one_shot_server},
            test_server::{ScriptedServer, subsonic_ok},
        },
        types::error::NokkviError,
    };

    async fn load_from(base_url: String) -> Result<Vec<RadioStation>> {
        let url = url::Url::parse(&base_url).expect("one-shot server url");
        RadiosApiService::new(ApiClient::new(url, String::new()), base_url, "u=x".into())
            .load_radio_stations()
            .await
    }

    /// A failed envelope must be an error: as an empty list the Radios view
    /// says the server has no stations. A server with none still answers ok.
    #[tokio::test]
    async fn a_failed_envelope_is_an_error_not_an_empty_list() {
        let err = load_from(one_shot_server("200 OK", NOT_FOUND_ENVELOPE).await)
            .await
            .expect_err("a failed envelope must be an error");
        assert!(
            format!("{err:#}").contains("data not found"),
            "got: {err:#}"
        );

        let err = load_from(one_shot_server("200 OK", FAILED_ENVELOPE).await)
            .await
            .expect_err("a rejected token must be an error");
        assert!(
            matches!(
                err.downcast_ref::<NokkviError>(),
                Some(NokkviError::Unauthorized)
            ),
            "got: {err:#}"
        );

        const NO_STATIONS: &str = r#"{"subsonic-response":{"status":"ok","version":"1.16.1","internetRadioStations":{}}}"#;
        let stations = load_from(one_shot_server("200 OK", NO_STATIONS).await)
            .await
            .expect("an ok envelope with no stations is not an error");
        assert!(stations.is_empty());
    }

    /// Navidrome's `UpdateInternetRadio` writes the home page on every update,
    /// an empty one when the request has none, so an edit of the name sends
    /// the station's own back.
    #[tokio::test]
    async fn a_station_update_carries_its_home_page() {
        for home_page_url in [Some("https://station.invalid".to_string()), None] {
            let server = ScriptedServer::start(|_| (200, subsonic_ok(""))).await;
            let url = url::Url::parse(&server.base_url).expect("server url");
            RadiosApiService::new(
                ApiClient::new(url, String::new()),
                server.base_url.clone(),
                "u=x".into(),
            )
            .update_radio_station(&RadioStation {
                id: "r1".into(),
                name: "New name".into(),
                stream_url: "http://station.invalid/stream".into(),
                home_page_url: home_page_url.clone(),
                cover_art: None,
            })
            .await
            .expect("an ok envelope");

            let requests = server.requests();
            assert_eq!(requests.len(), 1);
            let sent = &requests[0];
            assert!(sent.is("POST", "/rest/updateInternetRadioStation"));
            assert_eq!(sent.form("id").as_deref(), Some("r1"));
            assert_eq!(sent.form("name").as_deref(), Some("New name"));
            assert_eq!(
                sent.form("streamUrl").as_deref(),
                Some("http://station.invalid/stream")
            );
            assert_eq!(sent.form("homepageUrl"), home_page_url);
        }
    }

    /// A new station goes out with each field under its own name, and a
    /// delete names the station. An edit is
    /// [`a_station_update_carries_its_home_page`].
    #[tokio::test]
    async fn adding_and_deleting_a_station_send_its_fields() {
        let server = ScriptedServer::start(|_| (200, subsonic_ok(""))).await;
        let url = url::Url::parse(&server.base_url).expect("server url");
        let api = RadiosApiService::new(
            ApiClient::new(url, String::new()),
            server.base_url.clone(),
            "u=x".into(),
        );
        let (stream, home) = ("http://a.invalid/stream", "http://a.invalid/");

        api.create_radio_station("Groove", stream, Some(home))
            .await
            .expect("created");
        api.delete_radio_station("r1").await.expect("deleted");

        let sent = server.requests();
        assert_eq!(sent.len(), 2);
        assert!(sent[0].is("POST", "/rest/createInternetRadioStation"));
        assert_eq!(sent[0].form("name").as_deref(), Some("Groove"));
        assert_eq!(sent[0].form("streamUrl").as_deref(), Some(stream));
        assert_eq!(sent[0].form("homepageUrl").as_deref(), Some(home));
        assert!(sent[1].is("POST", "/rest/deleteInternetRadioStation"));
        assert_eq!(sent[1].form("id").as_deref(), Some("r1"));
    }
}
