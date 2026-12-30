//! A user's listens from ListenBrainz (`GET /1/user/{user}/listens`), newest
//! first, a page at a time. Read-only: nothing is ever submitted from here
//! (that is `services::radio_scrobble::listenbrainz`).

use std::sync::Arc;

use anyhow::{Result, bail};

use crate::{services::radio_scrobble::listenbrainz::DEFAULT_API_URL, types::history::Play};

/// One page of listens, newest first.
#[derive(Debug, Clone, Default)]
pub struct ListensPage {
    /// Every play is `PlayTrack::Unmatched`: matching is
    /// `types::history_match`.
    pub plays: Vec<Play>,
    /// There is nothing older.
    pub reached_end: bool,
}

/// Reads one user's listens.
#[derive(Clone)]
pub struct ListensClient {
    http: Arc<reqwest::Client>,
    api_url: String,
    token: String,
    user: String,
}

impl ListensClient {
    pub fn new(
        http: Arc<reqwest::Client>,
        token: impl Into<String>,
        user: impl Into<String>,
    ) -> Self {
        Self {
            http,
            api_url: DEFAULT_API_URL.to_owned(),
            token: token.into(),
            user: user.into(),
        }
    }

    /// Up to `count` listens older than `max_ts` (unix seconds), or the newest
    /// ones.
    #[expect(clippy::unused_async, reason = "filled in by the ListenBrainz block")]
    pub async fn before(&self, _max_ts: Option<i64>, _count: u32) -> Result<ListensPage> {
        let _unused_until_then = (&self.http, &self.api_url, &self.token, &self.user);
        bail!("ListenBrainz history is not written yet")
    }

    /// How many listens the user has.
    #[expect(clippy::unused_async, reason = "filled in by the ListenBrainz block")]
    pub async fn total(&self) -> Result<u64> {
        bail!("ListenBrainz history is not written yet")
    }
}
