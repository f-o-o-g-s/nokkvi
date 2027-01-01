//! A user's listens from ListenBrainz (`GET /1/user/{user}/listens`), newest
//! first, a page at a time, and the library songs they were of. Read-only:
//! nothing is ever submitted from here (that is
//! `services::radio_scrobble::listenbrainz`).
//!
//! What the API does (its docs, and checked against it on 2026-12-30):
//!
//! - `max_ts` and `min_ts` both leave out the second they name. `max_ts` gives
//!   the newest listens before it, `min_ts` the oldest after it, and either
//!   answer is newest first. The docs allow one of them to a request.
//! - Several listens can share a second, and `count` can cut between them. A
//!   page that `count` cut leaves out the second it was cut in, whole, so the
//!   next page brings all of it: nothing is skipped and nothing comes twice.
//! - A listen has no row id. ListenBrainz keeps one per second and message id,
//!   which is [`PlayId::Listen`].
//! - The docs ask for one request a second at most and for no walk through a
//!   whole history, so a caller loads what is on show. [`Pace`] keeps the
//!   second, and waits when the `X-RateLimit` headers say the window is spent.
//! - There is no count of listens per day for any given month.
//!   `/1/stats/user/{user}/listening-activity` has days for this month and the
//!   last one only, counted in UTC, hours to days old; a calendar loads the
//!   month's own listens instead ([`ListensClient::span`]).

use std::{
    collections::HashMap,
    sync::{Arc, LazyLock},
    time::Duration,
};

use parking_lot::Mutex;
use reqwest::{StatusCode, header::HeaderMap};
use serde::{Deserialize, Deserializer, de::DeserializeOwned};
use thiserror::Error;
use tokio::time::Instant;

use crate::{
    services::{
        api::songs::{SongsApiService, TextLists},
        radio_scrobble::listenbrainz::{DEFAULT_API_URL, auth_header},
    },
    types::{
        history::{HistorySong, ListenText, Play, PlayId, PlayTrack},
        history_match::SongIndex,
        smart_criteria::ServerCaps,
    },
};

/// The most listens ListenBrainz gives in one answer (about 1 MB, 2 to 3 s).
pub const MAX_LISTENS_PER_PAGE: u32 = 1000;

/// How much of an unexpected answer the error keeps for the log.
const ERROR_BODY_CHARS: usize = 300;

/// Why ListenBrainz gave no listens. Kept apart from `NokkviError` on purpose:
/// none of these says anything about the Navidrome session, and their words
/// avoid the ones `NokkviError::is_unauthorized_str` looks for.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum ListensError {
    /// No connection, or no answer in time.
    #[error("ListenBrainz can't be reached: {0}")]
    Offline(String),
    /// Too many requests, by this client or others with the token.
    #[error("ListenBrainz asks to wait {} s", retry_in.as_secs().max(1))]
    RateLimited { retry_in: Duration },
    /// Trouble of its own (HTTP 5xx): worth another try later.
    #[error("ListenBrainz is having trouble (HTTP {0})")]
    ServerDown(u16),
    /// Rare: these reads are public, and a wrong token is mostly ignored. It
    /// is `validate-token` that tells.
    #[error("ListenBrainz did not accept the token")]
    TokenRefused,
    #[error("ListenBrainz has no such user")]
    UnknownUser,
    /// Any other status.
    #[error("ListenBrainz answered HTTP {status}: {body}")]
    Refused { status: u16, body: String },
    #[error("ListenBrainz sent an answer nokkvi can't read: {0}")]
    Unreadable(String),
}

/// One page of listens, newest first.
#[derive(Debug, Clone, Default)]
pub struct ListensPage {
    /// Every play is `PlayTrack::Unmatched`: [`ListenMatcher`] finds the
    /// library songs.
    pub plays: Vec<Play>,
    /// There is nothing further in the direction asked: nothing older for
    /// [`ListensClient::before`], nothing newer for [`ListensClient::after`].
    pub reached_end: bool,
    /// When the oldest and the newest of all the user's listens were, on this
    /// page or not.
    pub whole: Option<(i64, i64)>,
}

/// Reads one user's listens.
#[derive(Clone)]
pub struct ListensClient {
    http: Arc<reqwest::Client>,
    api_url: String,
    token: String,
    user: String,
    pace: Arc<Pace>,
}

impl ListensClient {
    /// The reader of the listens of whoever `token` belongs to, which
    /// ListenBrainz is asked for.
    pub async fn for_token(
        http: Arc<reqwest::Client>,
        token: impl Into<String>,
    ) -> Result<Self, ListensError> {
        Self::new(http, token, "").owned().await
    }

    async fn owned(mut self) -> Result<Self, ListensError> {
        let owner: Owner = self.fetch(self.address(&["validate-token"], &[])?).await?;
        if !owner.valid {
            return Err(ListensError::TokenRefused);
        }
        self.user = (owner.user_name)
            .filter(|name| !name.is_empty())
            .ok_or(ListensError::UnknownUser)?;
        Ok(self)
    }

    /// Whether it reads with `token`: another one can be another user's.
    pub fn uses(&self, token: &str) -> bool {
        self.token == token
    }

    /// Every client shares one [`Pace`], as the limit is ListenBrainz's for
    /// all of them.
    pub fn new(
        http: Arc<reqwest::Client>,
        token: impl Into<String>,
        user: impl Into<String>,
    ) -> Self {
        static PACE: LazyLock<Arc<Pace>> =
            LazyLock::new(|| Arc::new(Pace::new(Duration::from_secs(1))));
        Self {
            http,
            api_url: DEFAULT_API_URL.to_owned(),
            token: token.into(),
            user: user.into(),
            pace: PACE.clone(),
        }
    }

    /// The newest listens older than the second `max_ts`, or the newest of
    /// all. For the page after this one pass the time of its last play.
    ///
    /// Asks for `count` (at most [`MAX_LISTENS_PER_PAGE`]) and gives a few
    /// less when there are more: see the module docs on shared seconds.
    pub async fn before(
        &self,
        max_ts: Option<i64>,
        count: u32,
    ) -> Result<ListensPage, ListensError> {
        self.page(Way::Older, max_ts, count).await
    }

    /// The listens next after the second `min_ts`, newest first: upwards from
    /// a day that was jumped to. For the page above this one pass the time of
    /// its first play.
    pub async fn after(&self, min_ts: i64, count: u32) -> Result<ListensPage, ListensError> {
        self.page(Way::Newer, Some(min_ts), count).await
    }

    /// The listens from the second `from` up to, and not with, `to`, newest
    /// first: a calendar's month. One request, a thousand at the most; with them
    /// the `to` to go on with where there are more.
    pub async fn span(&self, from: i64, to: i64) -> Result<(Vec<Play>, Option<i64>), ListensError> {
        let page = self.before(Some(to), MAX_LISTENS_PER_PAGE).await?;
        let oldest = page.plays.last().map(|play| play.at);
        let rest = oldest.filter(|at| *at >= from && !page.reached_end);
        let mut plays = page.plays;
        plays.retain(|play| play.at >= from);
        Ok((plays, rest))
    }

    /// A client of a scripted server, without a pace.
    #[cfg(test)]
    pub(super) fn of_test_server(base_url: &str) -> Self {
        Self {
            http: Arc::new(crate::utils::http::test_client()),
            api_url: base_url.to_owned(),
            token: "made-up-token".to_owned(),
            user: "some one/else".to_owned(),
            pace: Arc::new(Pace::new(Duration::ZERO)),
        }
    }

    /// How many listens the user has.
    pub async fn total(&self) -> Result<u64, ListensError> {
        let answer: Answer<CountPayload> = self.get("listen-count", &[]).await?;
        Ok(answer.payload.count)
    }

    async fn page(
        &self,
        way: Way,
        bound: Option<i64>,
        count: u32,
    ) -> Result<ListensPage, ListensError> {
        let mut count = count.clamp(1, MAX_LISTENS_PER_PAGE);
        loop {
            let mut query = vec![("count", count.to_string())];
            query.extend(bound.map(|at| (way.param(), at.to_string())));
            let answer: Answer<ListensPayload> = self.get("listens", &query).await?;
            let payload = answer.payload;
            let whole = payload.oldest_listen_ts.zip(payload.latest_listen_ts);
            let cut = payload.listens.len() >= count as usize;
            let mut plays: Vec<Play> = payload.listens.into_iter().map(Listen::play).collect();
            // Listens of one second come in no fixed order.
            plays.sort_unstable_by(|a, b| b.at.cmp(&a.at).then_with(|| a.id.cmp(&b.id)));
            plays.dedup_by(|a, b| a.id == b.id);
            if !cut {
                let last = match way {
                    Way::Older => plays.last(),
                    Way::Newer => plays.first(),
                };
                let reached_end = last.is_none_or(|last| match way {
                    Way::Older => payload.oldest_listen_ts.is_none_or(|end| last.at <= end),
                    Way::Newer => payload.latest_listen_ts.is_none_or(|end| last.at >= end),
                });
                return Ok(ListensPage {
                    plays,
                    reached_end,
                    whole,
                });
            }
            if way.leave_out_cut_second(&mut plays) {
                return Ok(ListensPage {
                    plays,
                    reached_end: false,
                    whole,
                });
            }
            // One second fills the page: ask for all of it.
            if count == MAX_LISTENS_PER_PAGE {
                tracing::warn!("Over {count} listens in one second: showing some of them");
                return Ok(ListensPage {
                    plays,
                    reached_end: false,
                    whole,
                });
            }
            count = MAX_LISTENS_PER_PAGE;
        }
    }

    /// `GET /1/user/{user}/{what}`.
    async fn get<T: DeserializeOwned>(
        &self,
        what: &str,
        query: &[(&str, String)],
    ) -> Result<T, ListensError> {
        self.fetch(self.address(&["user", &self.user, what], query)?)
            .await
    }

    /// `GET /1/stats/user/{user}/{path}`; `None` where there are no such
    /// numbers.
    pub(super) async fn stats<T: DeserializeOwned>(
        &self,
        path: &[&str],
        query: &[(&str, String)],
    ) -> Result<Option<T>, ListensError> {
        let path = [&["stats", "user", self.user.as_str()], path].concat();
        self.fetch_any(self.address(&path, query)?).await
    }

    /// A 429 is waited out and asked once more when the wait is short. So is an
    /// answer that can't be read, two turns later: every 25th or so is a page of
    /// the gateway's instead of listens (2026-12-30), and the next is fine.
    async fn fetch<T: DeserializeOwned>(&self, url: reqwest::Url) -> Result<T, ListensError> {
        (self.fetch_any(url).await?)
            .ok_or_else(|| ListensError::Unreadable("an empty answer".to_owned()))
    }

    /// [`Self::fetch`]; `None` when ListenBrainz says it has nothing (HTTP 204).
    async fn fetch_any<T: DeserializeOwned>(
        &self,
        url: reqwest::Url,
    ) -> Result<Option<T>, ListensError> {
        let mut asked_again = false;
        let mut garbled = false;
        loop {
            let turn = self.pace.turn().await?;
            let response = self
                .http
                .get(url.clone())
                .header(reqwest::header::AUTHORIZATION, auth_header(&self.token))
                .send()
                .await
                .map_err(offline)?;
            let status = response.status();
            let limited = status == StatusCode::TOO_MANY_REQUESTS;
            let wait = turn.answered(response.headers(), limited);
            if limited {
                if asked_again {
                    return Err(ListensError::RateLimited { retry_in: wait });
                }
                asked_again = true;
                continue;
            }
            // Not `unwrap_or_default`: half a page must not read as none.
            let body = response.text().await.map_err(offline)?;
            return match status {
                StatusCode::NO_CONTENT => Ok(None),
                status if status.is_success() => match serde_json::from_str(&body) {
                    Err(_) if !garbled => {
                        garbled = true;
                        tracing::debug!("ListenBrainz sent an answer nokkvi can't read: once more");
                        tokio::time::sleep(self.pace.gap * 2).await;
                        continue;
                    }
                    read => read.map(Some).map_err(|e| unreadable(&e, &body)),
                },
                StatusCode::UNAUTHORIZED => Err(ListensError::TokenRefused),
                StatusCode::NOT_FOUND => Err(ListensError::UnknownUser),
                status if status.is_server_error() => {
                    Err(ListensError::ServerDown(status.as_u16()))
                }
                status => Err(ListensError::Refused {
                    status: status.as_u16(),
                    body: body.chars().take(ERROR_BODY_CHARS).collect(),
                }),
            };
        }
    }

    /// `/1/{path}` with `query`.
    fn address(
        &self,
        path: &[&str],
        query: &[(&str, String)],
    ) -> Result<reqwest::Url, ListensError> {
        let mut url = reqwest::Url::parse(&self.api_url)
            .map_err(|e| ListensError::Unreadable(e.to_string()))?;
        // Segment by segment, so any user name stays one segment.
        if let Ok(mut segments) = url.path_segments_mut() {
            segments.pop_if_empty().push("1").extend(path);
        }
        if !query.is_empty() {
            url.query_pairs_mut().extend_pairs(query);
        }
        Ok(url)
    }
}

/// The words of a failed request, without its URL: that has the user's name.
fn offline(error: reqwest::Error) -> ListensError {
    let error = error.without_url();
    ListensError::Offline(format!("{:#}", anyhow::Error::new(error)))
}

/// An answer that is not the JSON asked for. ListenBrainz's gateway now and
/// then sends a page of its own instead; its start says what it was. JSON is the
/// user's listens: only what is wrong and where, since the reader's own words
/// quote the value it stumbled over.
fn unreadable(error: &serde_json::Error, body: &str) -> ListensError {
    let start: String = body.trim_start().chars().take(ERROR_BODY_CHARS).collect();
    let is_json = error.is_data() || start.starts_with(['{', '[', '"']);
    ListensError::Unreadable(if is_json {
        let wrong = match error.classify() {
            serde_json::error::Category::Data => "a value that doesn't belong there",
            serde_json::error::Category::Eof => "it ends too early",
            serde_json::error::Category::Syntax | serde_json::error::Category::Io => {
                "it is no whole JSON"
            }
        };
        format!(
            "{wrong}, at line {} column {}",
            error.line(),
            error.column()
        )
    } else {
        format!("{error}: {start}")
    })
}

/// Which way a page goes from its bound.
#[derive(Debug, Clone, Copy)]
enum Way {
    Older,
    Newer,
}

impl Way {
    fn param(self) -> &'static str {
        match self {
            Self::Older => "max_ts",
            Self::Newer => "min_ts",
        }
    }

    /// Take the second at the cut end off `plays`: more of it may be missing.
    /// False, and nothing taken, when that second is all there is.
    fn leave_out_cut_second(self, plays: &mut Vec<Play>) -> bool {
        let (Some(newest), Some(oldest)) = (
            plays.first().map(|play| play.at),
            plays.last().map(|play| play.at),
        ) else {
            return false;
        };
        if newest == oldest {
            return false;
        }
        match self {
            Self::Older => plays.retain(|play| play.at != oldest),
            Self::Newer => plays.retain(|play| play.at != newest),
        }
        true
    }
}

/// Put a fresh page from the top ([`ListensClient::before`] with `None`) over
/// the listens `held`, newest first. Where the page reaches it is the truth:
/// new listens, ones submitted late into that stretch, and deleted ones all
/// show. Below it `held` stays as it was, so a listen submitted late to an
/// older day shows once that day is loaded again.
///
/// False when the page does not reach down to `held` (more new listens than a
/// page holds): `held` is then the page alone, and older pages load as after a
/// first page.
pub fn splice_newest(held: &mut Vec<Play>, page: ListensPage) -> bool {
    let ListensPage {
        plays, reached_end, ..
    } = page;
    let oldest = plays.last().map(|play| play.at);
    let newest_held = held.first().map(|play| play.at);
    match (oldest, newest_held) {
        (Some(oldest), Some(newest_held)) if !reached_end && newest_held >= oldest => {
            // The page has the whole of its oldest second.
            let covered = held.partition_point(|play| play.at >= oldest);
            held.splice(..covered, plays);
            true
        }
        (_, None) => {
            *held = plays;
            true
        }
        (_, Some(_)) => {
            *held = plays;
            reached_end
        }
    }
}

// ── Pace ────────────────────────────────────────────────────────────────────

/// Spaces requests out: one at a time, a fixed gap between their starts, and
/// none before ListenBrainz's window opens again once it is spent.
#[derive(Debug)]
struct Pace {
    gap: Duration,
    /// When the next request may start.
    next: tokio::sync::Mutex<Instant>,
}

/// Longest a request waits for its turn before it gives up with
/// [`ListensError::RateLimited`]. ListenBrainz's window is 10 s.
const LONGEST_WAIT: Duration = Duration::from_secs(15);

/// The wait after a 429 that doesn't name one.
const WINDOW: Duration = Duration::from_secs(10);

/// The longest wait that is believed: an absurd one is past what a clock holds.
const LONGEST_WINDOW: Duration = Duration::from_secs(24 * 60 * 60);

/// One request's turn; the next waits until it is dropped.
struct Turn<'a> {
    next: tokio::sync::MutexGuard<'a, Instant>,
}

impl Pace {
    fn new(gap: Duration) -> Self {
        Self {
            gap,
            next: tokio::sync::Mutex::new(Instant::now()),
        }
    }

    async fn turn(&self) -> Result<Turn<'_>, ListensError> {
        let mut next = self.next.lock().await;
        let wait = next.saturating_duration_since(Instant::now());
        if wait > LONGEST_WAIT {
            return Err(ListensError::RateLimited { retry_in: wait });
        }
        tokio::time::sleep(wait).await;
        *next = Instant::now() + self.gap;
        Ok(Turn { next })
    }
}

impl Turn<'_> {
    /// Read the limit off an answer. Returns how long the next request waits.
    fn answered(mut self, headers: &HeaderMap, limited: bool) -> Duration {
        let number = |name| {
            headers
                .get(name)
                .and_then(|value| value.to_str().ok())
                .and_then(|value| value.trim().parse::<u64>().ok())
        };
        let spent = limited || number("x-ratelimit-remaining") == Some(0);
        if spent {
            let window = number("x-ratelimit-reset-in")
                .or_else(|| number("retry-after"))
                .map_or(WINDOW, Duration::from_secs);
            // Whole seconds, rounded down: "0" is still up to a second away.
            let opens = Instant::now() + window.clamp(Duration::from_secs(1), LONGEST_WINDOW);
            *self.next = opens.max(*self.next);
        }
        self.next.saturating_duration_since(Instant::now())
    }
}

// ── The answers ─────────────────────────────────────────────────────────────

#[derive(Deserialize)]
struct Answer<T> {
    payload: T,
}

/// What `validate-token` says of a token.
#[derive(Deserialize)]
struct Owner {
    valid: bool,
    #[serde(default)]
    user_name: Option<String>,
}

#[derive(Deserialize)]
struct CountPayload {
    count: u64,
}

#[derive(Deserialize)]
struct ListensPayload {
    listens: Vec<Listen>,
    /// The ends of the user's whole history.
    #[serde(default)]
    latest_listen_ts: Option<i64>,
    #[serde(default)]
    oldest_listen_ts: Option<i64>,
}

#[derive(Deserialize)]
struct Listen {
    listened_at: i64,
    #[serde(default, deserialize_with = "text")]
    recording_msid: Option<String>,
    track_metadata: TrackMetadata,
}

#[derive(Deserialize)]
struct TrackMetadata {
    #[serde(default, deserialize_with = "text")]
    artist_name: Option<String>,
    #[serde(default, deserialize_with = "text")]
    track_name: Option<String>,
    #[serde(default, deserialize_with = "text")]
    release_name: Option<String>,
    /// What the client that submitted the listen said about it.
    #[serde(default)]
    additional_info: Option<Additional>,
    /// What ListenBrainz took the listen for; absent when for nothing.
    #[serde(default)]
    mbid_mapping: Option<Recording>,
}

#[derive(Default, Deserialize)]
struct Additional {
    #[serde(default, deserialize_with = "text")]
    recording_mbid: Option<String>,
    #[serde(default, deserialize_with = "text")]
    media_player: Option<String>,
    #[serde(default, deserialize_with = "text")]
    submission_client: Option<String>,
    #[serde(default, deserialize_with = "number")]
    duration_ms: Option<u64>,
    /// Seconds, for clients that send no milliseconds.
    #[serde(default, deserialize_with = "number")]
    duration: Option<u64>,
}

impl Additional {
    /// Whether a player sent this, with the ids of the file it played. A listen
    /// imported from Last.fm names neither player nor client, and its id is
    /// what Last.fm took it for.
    fn is_from_player(&self) -> bool {
        self.media_player.is_some()
            || (self.submission_client.as_deref())
                .is_some_and(|client| !client.to_lowercase().contains("import"))
    }

    fn length(&self) -> Option<u32> {
        let seconds = match self.duration_ms {
            Some(ms) => ms.saturating_add(500) / 1000,
            None => self.duration?,
        };
        u32::try_from(seconds).ok().filter(|seconds| *seconds > 0)
    }
}

#[derive(Default, Deserialize)]
struct Recording {
    #[serde(default, deserialize_with = "text")]
    recording_mbid: Option<String>,
}

/// Text, or `None` for anything else: clients submit what they like, and one
/// odd listen must not lose the page.
pub(super) fn text<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<String>, D::Error> {
    Ok(match serde_json::Value::deserialize(deserializer)? {
        serde_json::Value::String(text) if !text.trim().is_empty() => Some(text),
        _ => None,
    })
}

/// A number, also one sent as text, or `None` for anything else.
fn number<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<u64>, D::Error> {
    Ok(match serde_json::Value::deserialize(deserializer)? {
        serde_json::Value::String(text) => text.trim().parse().ok(),
        value => value.as_u64(),
    })
}

impl Listen {
    fn play(self) -> Play {
        let meta = self.track_metadata;
        let info = meta.additional_info.unwrap_or_default();
        let length = info.length();
        let mapped = meta.mbid_mapping.and_then(|mapping| mapping.recording_mbid);
        let (sent, guessed) = if info.is_from_player() {
            (info.recording_mbid, mapped)
        } else {
            (None, info.recording_mbid.or(mapped))
        };
        Play {
            id: PlayId::Listen {
                at: self.listened_at,
                msid: self.recording_msid.unwrap_or_default(),
            },
            at: self.listened_at,
            track: PlayTrack::Unmatched(ListenText {
                title: meta.track_name.unwrap_or_default(),
                artist: meta.artist_name.unwrap_or_default(),
                album: meta.release_name,
                recording_mbid: sent,
                guessed_mbid: guessed,
                length,
            }),
        }
    }
}

// ── Matching ────────────────────────────────────────────────────────────────

/// Finds the library songs of listens, and keeps them. It asks the server
/// only for what no song at hand answers, never for the whole library: about
/// eight requests by recording id and fifteen by name for a thousand listens. One
/// per Navidrome session, as its songs are one server's; clones share it.
#[derive(Debug, Clone, Default)]
pub struct ListenMatcher {
    index: Arc<Mutex<SongIndex>>,
    /// Every song in the index, by id, as it was last seen.
    songs: Arc<Mutex<HashMap<String, Arc<HistorySong>>>>,
    text_lists: TextLists,
}

/// What [`ListenMatcher::resolve`] made of some listens.
#[derive(Debug, Default)]
pub struct Matched {
    /// The plays asked about, in their order: a library song where one was
    /// found, else the listen's own words.
    pub plays: Vec<Play>,
    /// The songs the server gave for them just now, by id. A play can name
    /// one that was at hand instead: [`ListenMatcher::songs_of`] has them all.
    pub songs: HashMap<String, Arc<HistorySong>>,
    /// Navidrome didn't answer a lookup, so some plays keep their own words
    /// that have a song; asking again tries again. Check it for a rejected
    /// session (`NokkviError::is_unauthorized`).
    pub failed: Option<anyhow::Error>,
}

impl ListenMatcher {
    /// Songs at hand, such as the server log's: matched without a request.
    pub fn learn(&self, songs: &[Arc<HistorySong>]) {
        // Before the index can name them.
        let by_id = songs.iter().map(|song| (song.song.id.clone(), song));
        (self.songs.lock()).extend(by_id.map(|(id, song)| (id, Arc::clone(song))));
        self.index.lock().extend(songs.iter().map(Arc::as_ref));
    }

    /// The server's version, where the app knows it: one that takes no list of
    /// names is never sent one. Else the first it refuses tells.
    pub fn server_is(&self, version: &str) {
        let caps = ServerCaps::from_version_str(version);
        if caps.version.is_some() && !caps.title_lists {
            self.text_lists.refuse();
        }
    }

    /// Whether names are searched for one at a time.
    pub fn asks_one_by_one(&self) -> bool {
        self.text_lists.are_refused()
    }

    /// Every song at hand.
    pub fn held(&self) -> Vec<Arc<HistorySong>> {
        self.songs.lock().values().cloned().collect()
    }

    /// Ask again for what the library lacked: call it when the library changed
    /// or the user refreshes.
    pub fn forget_misses(&self) {
        self.index.lock().forget_misses();
    }

    /// Match what is at hand, asking nobody.
    pub fn match_known(&self, plays: &mut [Play]) {
        let index = self.index.lock();
        for play in plays {
            if let PlayTrack::Unmatched(listen) = &play.track
                && let Some(id) = index.find(listen)
            {
                play.track = PlayTrack::Library(id.to_owned());
            }
        }
    }

    /// The library song of each of `plays`, whichever lookup brought it, and
    /// what [`Matched::failed`] says. Without a server, from what is at hand.
    pub async fn songs_of(
        &self,
        server: Option<&SongsApiService>,
        mut plays: Vec<Play>,
    ) -> (Vec<Option<Arc<HistorySong>>>, Option<anyhow::Error>) {
        let mut failed = None;
        match server {
            Some(server) => {
                let matched = self.resolve(server, plays).await;
                (plays, failed) = (matched.plays, matched.failed);
            }
            None => self.match_known(&mut plays),
        }
        let songs = self.songs.lock();
        let songs = (plays.iter())
            .map(|play| songs.get(play.track.song_id()?).cloned())
            .collect();
        (songs, failed)
    }

    /// Match `plays` to library songs, looking up on the server what no song
    /// at hand answers.
    pub async fn resolve(&self, songs: &SongsApiService, mut plays: Vec<Play>) -> Matched {
        let mut found = HashMap::new();
        let failed = self.look_up(songs, &plays, &mut found).await.err();
        self.match_known(&mut plays);
        Matched {
            plays,
            songs: found,
            failed,
        }
    }

    async fn look_up(
        &self,
        songs: &SongsApiService,
        plays: &[Play],
        found: &mut HashMap<String, Arc<HistorySong>>,
    ) -> anyhow::Result<()> {
        let recordings = self.index.lock().wanted_recordings(listens(plays));
        let answer = shared(songs.load_songs_by_recording(&recordings).await?);
        self.learn(&answer);
        self.index.lock().asked_recordings(recordings);
        found.extend(by_id(answer));

        let (texts, more) = {
            let index = self.index.lock();
            (
                index.wanted_texts(listens(plays)),
                index.wanted_more(listens(plays)),
            )
        };
        let (answer, failed) = self.search(songs, &texts, &more).await;
        found.extend(by_id(answer));
        failed.map_or(Ok(()), Err)
    }

    /// The songs the server has for `texts` it was not asked for yet, and why
    /// some have no answer.
    pub async fn songs_by_texts(
        &self,
        server: &SongsApiService,
        mut texts: Vec<String>,
    ) -> (Vec<Arc<HistorySong>>, Option<anyhow::Error>) {
        self.index.lock().retain_unasked(&mut texts);
        self.search(server, &texts, &[]).await
    }

    async fn search(
        &self,
        server: &SongsApiService,
        texts: &[String],
        more: &[String],
    ) -> (Vec<Arc<HistorySong>>, Option<anyhow::Error>) {
        let search = (server.search_songs_by_texts(texts, more, &self.text_lists)).await;
        let songs = shared(search.songs);
        self.learn(&songs);
        self.index.lock().asked_texts(search.asked);
        (songs, search.failed)
    }
}

fn listens(plays: &[Play]) -> impl Iterator<Item = &ListenText> {
    plays.iter().filter_map(|play| match &play.track {
        PlayTrack::Unmatched(listen) => Some(listen),
        PlayTrack::Library(_) => None,
    })
}

fn shared(songs: Vec<HistorySong>) -> Vec<Arc<HistorySong>> {
    songs.into_iter().map(Arc::new).collect()
}

fn by_id(songs: Vec<Arc<HistorySong>>) -> impl Iterator<Item = (String, Arc<HistorySong>)> {
    songs.into_iter().map(|kept| (kept.song.id.clone(), kept))
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;
    use crate::{
        services::api::test_server::{Recorded, ScriptedServer, songs_api_of},
        types::error::NokkviError,
    };

    fn client(server: &ScriptedServer) -> ListensClient {
        ListensClient::of_test_server(&server.base_url)
    }

    fn listen(at: i64, msid: &str) -> Value {
        json!({
            "listened_at": at,
            "recording_msid": msid,
            "track_metadata": {"artist_name": "The Examples", "track_name": format!("Song {msid}")},
        })
    }

    /// Answers as ListenBrainz does for a user with these listens, `max_count`
    /// at most to a page.
    fn listens_api(all: Vec<(i64, &'static str)>, request: &Recorded) -> (u16, String) {
        let number = |name| request.param(name).and_then(|v| v.parse::<i64>().ok());
        let count = number("count").expect("a count") as usize;
        let mut rows = all.clone();
        rows.sort_by_key(|(at, _)| std::cmp::Reverse(*at));
        if let Some(max) = number("max_ts") {
            rows.retain(|(at, _)| *at < max);
            rows.truncate(count);
        } else if let Some(min) = number("min_ts") {
            rows.retain(|(at, _)| *at > min);
            rows.drain(..rows.len().saturating_sub(count));
        } else {
            rows.truncate(count);
        }
        let listens: Vec<_> = rows.iter().map(|(at, msid)| listen(*at, msid)).collect();
        let ends = |pick: fn(std::slice::Iter<'_, (i64, &str)>) -> Option<i64>| pick(all.iter());
        let body = json!({"payload": {
            "count": listens.len(),
            "listens": listens,
            "latest_listen_ts": ends(|i| i.map(|(at, _)| *at).max()),
            "oldest_listen_ts": ends(|i| i.map(|(at, _)| *at).min()),
        }});
        (200, body.to_string())
    }

    fn names(plays: &[Play]) -> Vec<String> {
        plays
            .iter()
            .map(|play| match &play.id {
                PlayId::Listen { msid, .. } => msid.clone(),
                PlayId::Server(id) => id.to_string(),
            })
            .collect()
    }

    const WITH_TIES: [(i64, &str); 9] = [
        (100, "a"),
        (200, "b"),
        (200, "c"),
        (200, "d"),
        (300, "e"),
        (400, "f"),
        (400, "g"),
        (500, "h"),
        (600, "i"),
    ];

    #[tokio::test]
    async fn pages_down_and_up_bring_every_listen_once_whatever_the_page_cuts() {
        let server = ScriptedServer::start(|r| listens_api(WITH_TIES.to_vec(), r)).await;
        let client = client(&server);
        for count in 1..=10 {
            let (mut down, mut before) = (Vec::new(), None);
            loop {
                let page = client.before(before, count).await.expect("a page");
                before = page.plays.last().map(|play| play.at);
                down.extend(names(&page.plays));
                if page.reached_end {
                    break;
                }
            }
            assert_eq!(down.join(""), "ihfgebcda", "count {count}");

            let (mut up, mut after) = (Vec::new(), 0);
            loop {
                let page = client.after(after, count).await.expect("a page");
                after = page.plays.first().map_or(after, |play| play.at);
                up.splice(..0, names(&page.plays));
                if page.reached_end {
                    break;
                }
            }
            assert_eq!(up.join(""), "ihfgebcda", "count {count}");
        }
    }

    #[tokio::test]
    async fn a_request_names_the_user_the_token_and_the_page() {
        let server = ScriptedServer::start(|r| listens_api(WITH_TIES.to_vec(), r)).await;
        let client = client(&server);
        client.before(Some(500), 5000).await.expect("a page");
        client.before(None, 20).await.expect("a page");
        client.after(300, 7).await.expect("a page");
        let requests = server.requests();
        assert!(
            requests
                .iter()
                .all(|r| r.method == "GET" && r.path == "/1/user/some%20one%2Felse/listens")
        );
        assert_eq!(
            requests[0].header("authorization"),
            Some("Token made-up-token")
        );
        let queries: Vec<_> = requests.iter().map(|r| r.query.as_str()).collect();
        assert_eq!(
            queries,
            ["count=1000&max_ts=500", "count=20", "count=7&min_ts=300"]
        );
    }

    /// The token names the user; one ListenBrainz doesn't know is answered with
    /// HTTP 200 all the same.
    #[tokio::test]
    async fn a_tokens_owner_is_whose_listens_are_read() {
        for (says, reads) in [
            (
                json!({"valid": true, "user_name": "made up"}),
                Ok("made up"),
            ),
            (
                json!({"valid": false, "message": "Token invalid."}),
                Err(ListensError::TokenRefused),
            ),
            (
                json!({"valid": true, "user_name": ""}),
                Err(ListensError::UnknownUser),
            ),
        ] {
            let server = ScriptedServer::start(move |_| (200, says.to_string())).await;
            let owned = client(&server).owned().await;
            assert_eq!(owned.map(|c| c.user), reads.map(str::to_owned));
            assert_eq!(server.requests()[0].path, "/1/validate-token");
        }
    }

    #[tokio::test]
    async fn a_page_names_both_ends_of_the_whole_history() {
        let server = ScriptedServer::start(|r| listens_api(WITH_TIES.to_vec(), r)).await;
        for page in [
            client(&server).before(Some(500), 2).await,
            client(&server).after(100, 50).await,
        ] {
            assert_eq!(page.expect("a page").whole, Some((100, 600)));
        }
    }

    #[tokio::test]
    async fn a_span_has_its_first_second_and_not_its_last() {
        let server = ScriptedServer::start(|r| listens_api(WITH_TIES.to_vec(), r)).await;
        let (plays, rest) = client(&server).span(200, 500).await.expect("a span");
        assert_eq!((names(&plays).join("").as_str(), rest), ("fgebcd", None));
        assert_eq!(server.requests().len(), 1);
    }

    /// 1,500 listens a second apart: two pages, and the second in which the
    /// first one is cut comes once.
    #[tokio::test]
    async fn a_span_goes_on_past_a_page() {
        let server =
            ScriptedServer::start(|r| listens_api((1..=1500).map(|at| (at, "x")).collect(), r))
                .await;
        let client = client(&server);
        let (mut plays, rest) = client.span(100, 2000).await.expect("a span");
        assert_eq!(server.requests().len(), 1, "a part at a time");
        let rest = rest.expect("more to come");
        let (more, end) = client.span(100, rest).await.expect("the rest");
        plays.extend(more);
        let times: Vec<_> = plays.iter().map(|play| play.at).collect();
        assert_eq!(times, (100..=1500).rev().collect::<Vec<_>>());
        assert_eq!((server.requests().len(), end), (2, None));
    }

    #[tokio::test]
    async fn a_user_without_listens_is_an_empty_last_page() {
        let server = ScriptedServer::start(|r| listens_api(Vec::new(), r)).await;
        let page = client(&server).before(None, 50).await.expect("a page");
        assert!(page.plays.is_empty() && page.reached_end);
    }

    /// What clients submit varies: a missing album, an empty id, a list or a
    /// null where text belongs, a length in one unit or the other.
    #[tokio::test]
    async fn a_listen_is_read_with_whatever_it_lacks() {
        let server = ScriptedServer::start(|_| {
            let rows = json!([
                {"listened_at": 9, "recording_msid": "m1", "inserted_at": 10, "track_metadata": {
                    "artist_name": "A", "track_name": "T", "release_name": "R",
                    "additional_info": {"recording_mbid": "sent", "tracknumber": 3,
                        "submission_client": "a player", "duration_ms": 99_600},
                    "mbid_mapping": {"recording_mbid": "mapped", "artists": []}}},
                {"listened_at": 8, "recording_msid": "m2", "track_metadata": {
                    "artist_name": "B", "track_name": "U", "release_name": "",
                    "additional_info": {"recording_mbid": "", "media_player": "a player",
                        "duration": "185"},
                    "mbid_mapping": {"recording_mbid": "mapped"}}},
                {"listened_at": 7, "recording_msid": "m3", "track_metadata": {
                    "artist_name": "C", "track_name": "V", "release_name": null,
                    "additional_info": {"recording_mbid": ["one", "two"], "duration_ms": 0,
                        "duration": -4.5},
                    "mbid_mapping": null}},
                {"listened_at": 6, "recording_msid": "m4", "track_metadata": {
                    "artist_name": "D", "track_name": 1999}},
            ]);
            (200, json!({"payload": {"listens": rows}}).to_string())
        })
        .await;
        let page = client(&server).before(None, 50).await.expect("a page");
        assert!(
            page.reached_end,
            "a short page with no named end is the last"
        );
        let text = |artist: &str, title: &str| ListenText {
            title: title.to_owned(),
            artist: artist.to_owned(),
            ..ListenText::default()
        };
        assert_eq!(
            listens(&page.plays).cloned().collect::<Vec<_>>(),
            [
                ListenText {
                    album: Some("R".to_owned()),
                    recording_mbid: Some("sent".to_owned()),
                    guessed_mbid: Some("mapped".to_owned()),
                    length: Some(100),
                    ..text("A", "T")
                },
                ListenText {
                    guessed_mbid: Some("mapped".to_owned()),
                    length: Some(185),
                    ..text("B", "U")
                },
                text("C", "V"),
                text("D", ""),
            ]
        );
    }

    /// Last.fm's ids are its own guesses, and a listen imported from there has
    /// no word of a player.
    #[tokio::test]
    async fn an_imported_listens_id_is_a_guess() {
        let server = ScriptedServer::start(|_| {
            let row = |at: i64, info: Value| {
                json!({"listened_at": at, "track_metadata": {"artist_name": "A",
                    "track_name": "T", "additional_info": info,
                    "mbid_mapping": {"recording_mbid": "mapped"}}})
            };
            let rows = [
                row(9, json!({"recording_mbid": "lastfm"})),
                row(
                    8,
                    json!({"recording_mbid": "lastfm", "submission_client": "Some Importer"}),
                ),
            ];
            (200, json!({"payload": {"listens": rows}}).to_string())
        })
        .await;
        let page = client(&server).before(None, 50).await.expect("a page");
        let ids: Vec<_> = listens(&page.plays)
            .map(|l| (l.recording_mbid.as_deref(), l.guessed_mbid.as_deref()))
            .collect();
        assert_eq!(ids, [(None, Some("lastfm")); 2]);
    }

    #[tokio::test]
    async fn the_number_of_listens_is_read() {
        let server =
            ScriptedServer::start(|_| (200, json!({"payload": {"count": 1234}}).to_string())).await;
        assert_eq!(client(&server).total().await, Ok(1234));
        assert_eq!(
            server.requests()[0].path,
            "/1/user/some%20one%2Felse/listen-count"
        );
    }

    #[tokio::test]
    async fn each_failure_is_told_apart() {
        for (status, expected) in [
            (401, ListensError::TokenRefused),
            (404, ListensError::UnknownUser),
            (500, ListensError::ServerDown(500)),
            (503, ListensError::ServerDown(503)),
            (
                400,
                ListensError::Refused {
                    status: 400,
                    body: "what it said".to_owned(),
                },
            ),
        ] {
            let server = ScriptedServer::start(move |_| (status, "what it said".to_owned())).await;
            assert_eq!(client(&server).total().await, Err(expected));
            assert_eq!(server.requests().len(), 1, "HTTP {status} is asked once");
        }

        let server = ScriptedServer::start(|_| (200, "<html>Back soon".to_owned())).await;
        let error = client(&server).total().await.expect_err("not JSON");
        assert!(
            matches!(&error, ListensError::Unreadable(why) if why.contains("Back soon")),
            "{error:?}"
        );
        assert_eq!(server.requests().len(), 2, "asked once more");

        let mut gone = client(&server);
        // Nothing listens on the discard port of this machine.
        gone.api_url = "http://127.0.0.1:9".to_owned();
        let error = gone.total().await.expect_err("nobody there");
        assert!(matches!(error, ListensError::Offline(_)), "{error:?}");
        assert!(!error.to_string().contains("some"), "{error}");
    }

    /// A page of the gateway's in the place of the listens is gone with the next
    /// request.
    #[tokio::test]
    async fn a_garbled_answer_is_asked_for_once_more() {
        let asked = std::sync::atomic::AtomicUsize::new(0);
        let server = ScriptedServer::start(move |r| {
            match asked.fetch_add(1, std::sync::atomic::Ordering::SeqCst) {
                0 => (200, "<html>Back soon".to_owned()),
                _ => listens_api(WITH_TIES.to_vec(), r),
            }
        })
        .await;
        let page = client(&server).before(None, 50).await.expect("a page");
        assert_eq!(page.plays.len(), WITH_TIES.len());
        assert_eq!(server.requests().len(), 2);
    }

    /// The UI looks for these words in an error that crossed a `Message` as
    /// text, and signs the user out of Navidrome when it finds them.
    #[test]
    fn a_refused_token_does_not_read_as_an_ended_navidrome_session() {
        for error in [
            ListensError::TokenRefused,
            ListensError::UnknownUser,
            ListensError::ServerDown(500),
            ListensError::Offline("no route".to_owned()),
            ListensError::RateLimited {
                retry_in: Duration::from_secs(3),
            },
        ] {
            assert!(!NokkviError::is_unauthorized_str(&error.to_string()));
            assert!(!NokkviError::is_forbidden_str(&error.to_string()));
            assert!(!NokkviError::is_unauthorized(&error.into()));
        }
    }

    /// The first 429 is waited out, the second one is the answer. Real
    /// sockets, so the real clock and the shortest wait there is.
    #[tokio::test]
    async fn too_many_requests_is_waited_out_once() {
        let headers = vec![("X-RateLimit-Reset-In".to_owned(), "0".to_owned())];
        let turns = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let server = ScriptedServer::start_with_headers(headers.clone(), move |r| {
            match turns.fetch_add(1, std::sync::atomic::Ordering::SeqCst) {
                0 => (429, String::new()),
                _ => listens_api(WITH_TIES.to_vec(), r),
            }
        })
        .await;
        let started = std::time::Instant::now();
        let page = client(&server).before(None, 50).await.expect("a page");
        assert_eq!(page.plays.len(), WITH_TIES.len());
        assert!(started.elapsed() >= Duration::from_secs(1));

        let server = ScriptedServer::start_with_headers(headers, |_| (429, String::new())).await;
        let error = client(&server).total().await.expect_err("still limited");
        assert!(matches!(error, ListensError::RateLimited { .. }));
        assert_eq!(server.requests().len(), 2);
    }

    fn headers(remaining: &str, reset_in: &str) -> HeaderMap {
        let mut headers = HeaderMap::new();
        headers.insert("x-ratelimit-remaining", remaining.parse().unwrap());
        headers.insert("x-ratelimit-reset-in", reset_in.parse().unwrap());
        headers
    }

    #[tokio::test(start_paused = true)]
    async fn requests_keep_a_second_apart_and_wait_for_a_spent_window() {
        let pace = Pace::new(Duration::from_secs(1));
        let start = Instant::now();
        pace.turn()
            .await
            .unwrap()
            .answered(&headers("5", "9"), false);
        assert_eq!(start.elapsed(), Duration::ZERO);
        pace.turn()
            .await
            .unwrap()
            .answered(&headers("0", "7"), false);
        assert_eq!(start.elapsed(), Duration::from_secs(1));
        // A request given up on while it waited leaves the wait in place.
        assert!(
            tokio::time::timeout(Duration::from_secs(2), pace.turn())
                .await
                .is_err()
        );
        drop(pace.turn().await.unwrap());
        assert_eq!(start.elapsed(), Duration::from_secs(8));
        drop(pace.turn().await.unwrap());
        assert_eq!(start.elapsed(), Duration::from_secs(9));
    }

    #[tokio::test(start_paused = true)]
    async fn a_long_wait_is_told_instead_of_waited_out() {
        let pace = Pace::new(Duration::from_secs(1));
        let start = Instant::now();
        pace.turn()
            .await
            .unwrap()
            .answered(&headers("0", "60"), true);
        let told = pace.turn().await.err();
        assert_eq!(
            told,
            Some(ListensError::RateLimited {
                retry_in: Duration::from_secs(60)
            })
        );
        assert_eq!(start.elapsed(), Duration::ZERO);
        // A 429 that names no wait gets the length of a window.
        let pace = Pace::new(Duration::from_secs(1));
        let wait = pace.turn().await.unwrap().answered(&HeaderMap::new(), true);
        assert_eq!(wait, WINDOW);
    }

    /// Added to the clock as it is, such a number panics, and the read never
    /// answers.
    #[tokio::test]
    async fn an_absurd_wait_is_an_error_like_any_other() {
        for header in ["X-RateLimit-Reset-In", "Retry-After"] {
            let server = ScriptedServer::start_with_headers(
                vec![(header.to_owned(), u64::MAX.to_string())],
                |_| (429, String::new()),
            )
            .await;
            let client = client(&server);
            let told = tokio::spawn(async move { client.total().await }).await;
            let told = told.expect("no panic");
            assert!(
                matches!(told, Err(ListensError::RateLimited { .. })),
                "{told:?}"
            );
        }
    }

    fn plays(listens: &[(i64, &str)]) -> Vec<Play> {
        listens
            .iter()
            .map(|(at, msid)| Play {
                id: PlayId::Listen {
                    at: *at,
                    msid: (*msid).to_owned(),
                },
                at: *at,
                track: PlayTrack::Unmatched(ListenText::default()),
            })
            .collect()
    }

    #[test]
    fn a_fresh_top_page_replaces_the_stretch_it_covers() {
        let held = || plays(&[(400, "d"), (300, "c"), (200, "b"), (200, "a"), (100, "z")]);
        let page = |listens: &[(i64, &str)], reached_end| ListensPage {
            plays: plays(listens),
            reached_end,
            whole: None,
        };

        // One new, one late in the middle, "d" deleted, the tie at 200 whole.
        let mut list = held();
        assert!(splice_newest(
            &mut list,
            page(
                &[
                    (500, "e"),
                    (350, "late"),
                    (300, "c"),
                    (200, "b"),
                    (200, "a")
                ],
                false
            )
        ));
        assert_eq!(names(&list).join(" "), "e late c b a z");

        // More new ones than a page holds.
        let mut list = held();
        assert!(!splice_newest(
            &mut list,
            page(&[(900, "y"), (800, "x")], false)
        ));
        assert_eq!(names(&list).join(" "), "y x");

        // The whole history in one page.
        let mut list = held();
        assert!(splice_newest(&mut list, page(&[(400, "d")], true)));
        assert_eq!(names(&list).join(" "), "d");

        let mut list = Vec::new();
        assert!(splice_newest(&mut list, page(&[(400, "d")], false)));
        assert_eq!(names(&list).join(" "), "d");
    }

    fn said(artist: &str, title: &str, mbid: Option<&str>) -> Play {
        Play {
            id: PlayId::Listen {
                at: 1,
                msid: title.to_owned(),
            },
            at: 1,
            track: PlayTrack::Unmatched(ListenText {
                title: title.to_owned(),
                artist: artist.to_owned(),
                album: None,
                recording_mbid: mbid.map(str::to_owned),
                ..ListenText::default()
            }),
        }
    }

    fn library(request: &Recorded) -> (u16, String) {
        let row = |id: &str, artist: &str, title: &str, mbid: &str| json!({"id": id, "artist": artist, "title": title, "mbzRecordingID": mbid});
        let rows = match (
            request.param("mbz_recording_id").as_deref(),
            request.param("title").as_deref(),
        ) {
            (Some("rec-1"), _) => vec![row("s1", "A", "By Id", "rec-1")],
            // The search also finds a cover, which is another artist's.
            (_, Some("by name b")) => vec![
                row("cover", "Not B", "By Name", ""),
                row("s2", "B", "By Name", ""),
            ],
            _ => Vec::new(),
        };
        (200, Value::Array(rows).to_string())
    }

    #[tokio::test]
    async fn listens_become_library_songs_and_what_is_missing_is_asked_for_once() {
        let server = ScriptedServer::start(library).await;
        let api = songs_api_of(&server);
        let matcher = ListenMatcher::default();
        let listens = vec![
            said("a", "Some Other Name", Some("rec-1")),
            said("B", "By Name", None),
            said("C", "Nowhere", None),
        ];
        let matched = matcher.resolve(&api, listens.clone()).await;
        assert!(matched.failed.is_none());
        let ids = |plays: &[Play]| -> Vec<Option<String>> {
            plays
                .iter()
                .map(|play| play.track.song_id().map(str::to_owned))
                .collect()
        };
        let expected = [Some("s1".to_owned()), Some("s2".to_owned()), None];
        assert_eq!(ids(&matched.plays), expected);
        assert_eq!(matched.plays[2], listens[2], "keeps its own words");
        assert_eq!(matched.songs["s2"].song.artist, "B");
        let asked = server.requests().len();
        assert_eq!(asked, 2, "one by id, one by name");

        let again = matcher.resolve(&api, listens.clone()).await;
        assert_eq!(ids(&again.plays), expected);
        assert_eq!(server.requests().len(), asked, "all known by now");

        matcher.forget_misses();
        matcher.resolve(&api, listens).await;
        assert_eq!(server.requests().len(), asked + 1, "only the one it lacks");
    }

    /// The library writes the title another way, so only whose mix it is finds
    /// it, in the same request as the listen's own words.
    #[tokio::test]
    async fn a_song_written_another_way_is_found_without_a_request_more() {
        let server = ScriptedServer::start(|r| {
            let rows = if r.query.contains("harbour+a") || r.query.contains("harbour%20a") {
                json!([{"id": "mix", "artist": "A", "title": "Day Night (Harbour mix)", "duration": 100}])
            } else {
                json!([])
            };
            (200, rows.to_string())
        })
        .await;
        let mut play = said("A", "Day/Night Song (Harbour Mix)", None);
        if let PlayTrack::Unmatched(listen) = &mut play.track {
            listen.length = Some(100);
        }
        let matcher = ListenMatcher::default();
        let matched = matcher.resolve(&songs_api_of(&server), vec![play]).await;
        assert_eq!(matched.plays[0].track.song_id(), Some("mix"));
        assert_eq!(server.requests().len(), 1);
    }

    fn texts_of(request: &Recorded) -> Vec<String> {
        url::form_urlencoded::parse(request.query.as_bytes())
            .filter_map(|(key, value)| (key == "title").then(|| value.into_owned()))
            .collect()
    }

    /// A server before 0.66: it takes one text at a time, and can't search for
    /// `broken`.
    async fn older_server(broken: &'static str) -> ScriptedServer {
        ScriptedServer::start(move |request| {
            let texts = texts_of(request);
            if texts.len() > 1 || texts.iter().any(|text| text.contains(broken)) {
                return (500, String::new());
            }
            let rows: Vec<_> = (texts.iter())
                .filter_map(|text| text.strip_suffix(" band"))
                .filter(|title| title.starts_with("song"))
                .map(|title| json!({"id": title, "title": title, "artist": "Band"}))
                .collect();
            (200, Value::Array(rows).to_string())
        })
        .await
    }

    fn songs_named(kind: &str, numbers: std::ops::Range<usize>) -> Vec<Play> {
        numbers
            .map(|n| said("Band", &format!("{kind} {n}"), None))
            .collect()
    }

    fn lists_in(server: &ScriptedServer) -> usize {
        let requests = server.requests();
        requests.iter().filter(|r| texts_of(r).len() > 1).count()
    }

    /// Every list is a crash report in an older server's log.
    #[tokio::test]
    async fn an_older_server_refuses_one_list_a_session() {
        let server = older_server("nothing").await;
        let api = songs_api_of(&server);
        let matcher = ListenMatcher::default();
        for page in 0..3 {
            let plays = songs_named("song", page * 10..page * 10 + 10);
            let matched = matcher.clone().resolve(&api, plays).await;
            assert!(matched.failed.is_none());
            assert!(matched.plays.iter().all(|it| it.track.song_id().is_some()));
        }
        assert_eq!(lists_in(&server), 1);
        assert_eq!(server.requests().len(), 31);

        // Not even that one where its version is known.
        for (version, lists) in [("0.65.2 (abc)", 0), ("0.66.0", 1), ("dev", 1)] {
            let server = older_server("nothing").await;
            let matcher = ListenMatcher::default();
            matcher.server_is(version);
            let plays = songs_named("song", 0..10);
            let matched = matcher.resolve(&songs_api_of(&server), plays).await;
            assert!(matched.failed.is_none(), "{version}");
            assert_eq!(lists_in(&server), lists, "{version}");
        }
    }

    /// Trouble that had nothing to do with the list teaches nothing.
    #[tokio::test]
    async fn a_server_in_trouble_is_not_taken_for_an_older_one() {
        let up = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let answers = up.clone();
        let server = ScriptedServer::start(move |_| {
            let up = answers.load(std::sync::atomic::Ordering::SeqCst);
            (if up { 200 } else { 502 }, "[]".to_owned())
        })
        .await;
        let api = songs_api_of(&server);
        let matcher = ListenMatcher::default();
        let failed = matcher.resolve(&api, songs_named("song", 0..50)).await;
        assert!(failed.failed.is_some());
        let asked = server.requests().len();
        assert!(asked < 12, "{asked} requests to a server that is down");
        let lists = lists_in(&server);
        up.store(true, std::sync::atomic::Ordering::SeqCst);
        let matched = matcher.resolve(&api, failed.plays).await;
        assert!(matched.failed.is_none());
        assert_eq!(lists_in(&server), lists + 2, "asked by lists again");
    }

    /// One text the server can't search for takes no other's answer away, and
    /// none of those is asked for again.
    #[tokio::test]
    async fn a_failed_search_keeps_the_others() {
        let server = older_server("song 50").await;
        let api = songs_api_of(&server);
        let matcher = ListenMatcher::default();
        let plays = [songs_named("song", 0..100), songs_named("other", 0..10)].concat();
        let matched = matcher.resolve(&api, plays).await;
        let found = |plays: &[Play]| {
            (plays.iter())
                .filter(|it| it.track.song_id().is_some())
                .count()
        };
        assert!(matched.failed.is_some());
        assert_eq!(found(&matched.plays), 99);
        let asked = server.requests().len();
        assert_eq!(asked, 111);
        let again = matcher.resolve(&api, matched.plays).await;
        assert_eq!(found(&again.plays), 99);
        assert_eq!(
            server.requests().len(),
            asked + 1,
            "only the one that failed"
        );
    }

    /// 25 texts share 2,000 rows, and one short name can fill them.
    #[tokio::test]
    async fn an_answer_cut_short_is_no_answer_for_the_others() {
        let server = ScriptedServer::start(|request| {
            let texts = texts_of(request);
            let rows: Vec<_> = if texts.iter().any(|text| text == "you band") {
                (0..2000)
                    .map(|n| json!({"id": format!("y{n}"), "title": format!("You {n}"), "artist": "Band"}))
                    .collect()
            } else {
                (texts.iter())
                    .map(|text| json!({"id": text, "title": text.trim_end_matches(" band"), "artist": "Band"}))
                    .collect()
            };
            (200, Value::Array(rows).to_string())
        })
        .await;
        let api = songs_api_of(&server);
        let matcher = ListenMatcher::default();
        let plays = [vec![said("Band", "You", None)], songs_named("song", 0..3)].concat();
        let matched = matcher.resolve(&api, plays).await;
        let found = matched.plays.iter().map(|it| it.track.song_id().is_some());
        assert_eq!(found.collect::<Vec<_>>(), [false, true, true, true]);
        let asked = server.requests().len();
        assert_eq!(asked, 5, "the list, then one by one");
        matcher.resolve(&api, matched.plays).await;
        assert_eq!(server.requests().len(), asked, "and never again");
    }

    /// The listens still show, and the next ask tries again.
    #[tokio::test]
    async fn a_failed_lookup_keeps_what_was_found_and_is_not_a_miss() {
        let up = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let answers = up.clone();
        let server = ScriptedServer::start(move |r| {
            if r.param("title").is_some() && !answers.load(std::sync::atomic::Ordering::SeqCst) {
                return (401, String::new());
            }
            library(r)
        })
        .await;
        let api = songs_api_of(&server);
        let matcher = ListenMatcher::default();
        let listens = vec![
            said("A", "By Id", Some("rec-1")),
            said("B", "By Name", None),
        ];
        let matched = matcher.resolve(&api, listens).await;
        assert!(NokkviError::is_unauthorized(
            &matched.failed.expect("a failed lookup")
        ));
        assert_eq!(matched.plays[0].track.song_id(), Some("s1"));
        assert_eq!(matched.plays[1].track.song_id(), None);
        assert!(matched.songs.contains_key("s1"));

        up.store(true, std::sync::atomic::Ordering::SeqCst);
        let matched = matcher.resolve(&api, matched.plays).await;
        assert!(matched.failed.is_none());
        assert_eq!(matched.plays[1].track.song_id(), Some("s2"));
    }
}
