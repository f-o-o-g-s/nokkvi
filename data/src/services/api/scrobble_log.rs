//! Navidrome's play log: `GET /api/scrobble`, one row per counted play of the
//! signed-in user (0.64 and newer). Writing plays is `services::api::scrobble`.

use anyhow::{Context, Result};
use serde::{Deserialize, Deserializer};

use super::client::ApiClient;

/// One row of the server's play log.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, bincode_next::Encode, bincode_next::Decode)]
#[serde(rename_all = "camelCase")]
pub struct Scrobble {
    pub id: i64,
    pub media_file_id: String,
    /// When it was played, in unix seconds.
    #[serde(deserialize_with = "unix_seconds")]
    pub submission_time: i64,
}

/// Navidrome's native API writes a time as RFC 3339; a bare number is taken as
/// unix seconds.
fn unix_seconds<'de, D: Deserializer<'de>>(deserializer: D) -> Result<i64, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Time {
        Seconds(i64),
        Text(String),
    }
    match Time::deserialize(deserializer)? {
        Time::Seconds(at) => Ok(at),
        Time::Text(text) => chrono::DateTime::parse_from_rfc3339(&text)
            .map(|t| t.timestamp())
            .map_err(serde::de::Error::custom),
    }
}

#[derive(Clone)]
pub struct ScrobbleLogApi {
    client: ApiClient,
}

impl ScrobbleLogApi {
    pub fn new(client: ApiClient) -> Self {
        Self { client }
    }

    /// Rows `start..end` of the log, highest id first, and how many rows the
    /// log holds. The order is asked for: the endpoint has none of its own.
    pub async fn page(&self, start: u32, end: u32) -> Result<(Vec<Scrobble>, usize)> {
        let (start, end) = (start.to_string(), end.to_string());
        let params = [
            ("_sort", "id"),
            ("_order", "DESC"),
            ("_start", start.as_str()),
            ("_end", end.as_str()),
        ];
        let (body, total) = self
            .client
            .get_with_headers("/api/scrobble", &params)
            .await
            .context("Failed to fetch the play log")?;
        let rows: Vec<Scrobble> =
            serde_json::from_str(&body).context("Failed to parse the play log")?;
        let total = total.map_or(rows.len(), |t| t as usize);
        Ok((rows, total))
    }
}
