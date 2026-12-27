//! Iced subscription for Navidrome SSE (/api/events)
//!
//! Connects to Navidrome's server-sent events stream to receive real-time updates.
//! When a `refreshResource` event is received, emits `SseEvent::LibraryChanged`
//! to trigger a transparent background UI refresh.

use std::{
    collections::HashSet,
    sync::{
        OnceLock,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

use futures::StreamExt;
use iced::task::{Never, Sipper, sipper};
use nokkvi_data::{
    backend::auth::AuthGateway,
    services::navidrome_events::{NavidromeEvent, parse_sse_event},
};
use parking_lot::Mutex as ParkingMutex;
use tracing::{debug, error, info, trace, warn};

/// Connection parameters for the SSE stream
#[derive(Clone)]
pub(crate) struct SseConnectionInfo {
    pub server_url: String,
    pub auth_gateway: AuthGateway,
}

/// Connection slot for the SSE event loop. A synchronous `parking_lot::Mutex`
/// (mirroring `subscription_slot.rs`) so `register` / `clear` always succeed —
/// the previous `OnceLock<tokio::Mutex>` + `try_lock` shape could silently drop
/// a mutation under contention with `run()`'s blocking lock, leaving stale
/// `auth_gateway` + `server_url` in the slot after a logout (audit Finding 13).
static SSE_CONNECTION_INFO: ParkingMutex<Option<SseConnectionInfo>> = ParkingMutex::new(None);

/// Counts every change of the connection slot ([`register`], [`clear`]). The
/// event loop notes it when it connects and gives the stream up once it has
/// moved: the slot then names another session (an account switch, a login
/// after a logout) or none.
///
/// The read loop used to end only when the stream itself died, so the
/// session before kept its stream for as long as its server kept it alive
/// (a keepAlive every 15 s: indefinitely). Its events reloaded the next
/// session's lists with another server's ids, and the next session's own
/// stream was never opened.
static SSE_SLOT_GENERATION: AtomicU64 = AtomicU64::new(0);

/// How often an open stream looks at [`SSE_SLOT_GENERATION`] while the server
/// is silent, so a session's stream ends within this of the session.
const SSE_SLOT_POLL: Duration = Duration::from_secs(1);

/// The slot's generation now.
pub(crate) fn slot_generation() -> u64 {
    SSE_SLOT_GENERATION.load(Ordering::Acquire)
}

/// Whether a stream connected under `generation` still belongs to the
/// session the slot names.
pub(crate) fn stream_is_current(generation: u64) -> bool {
    slot_generation() == generation
}

/// Tracks SSE event names already logged at debug for this session. Navidrome emits
/// recurring unknown events (e.g. `nowPlayingCount`); gating prevents log spam while
/// still surfacing the first occurrence of any new event type as a useful diagnostic.
static SEEN_UNKNOWN_SSE_EVENTS: OnceLock<ParkingMutex<HashSet<String>>> = OnceLock::new();

/// Register connection details. Called once from handle_login_result. A
/// stream still open for another session ends ([`SSE_SLOT_GENERATION`]).
pub(crate) fn register(info: SseConnectionInfo) {
    #[cfg(test)]
    if !TEST_OWNS_SLOT.get() {
        return;
    }
    {
        let mut slot = SSE_CONNECTION_INFO.lock();
        *slot = Some(info);
        // Under the lock, so the loop reads a slot and its generation together.
        SSE_SLOT_GENERATION.fetch_add(1, Ordering::AcqRel);
    }
    debug!(" [SSE] Connection info registered");
}

/// Drop registered connection info, which also ends the session's open
/// stream ([`SSE_SLOT_GENERATION`]). Called from `reset_session_state` on
/// logout, session expiry and an account switch. Without this, the SSE event
/// loop keeps reusing
/// the stale `auth_gateway` + `server_url` and retries forever against the
/// old server (401 against a re-pointed server, indefinite reconnect against
/// an unreachable one) until the next successful `register()` overwrites
/// the slot.
pub(crate) fn clear() {
    #[cfg(test)]
    if !TEST_OWNS_SLOT.get() {
        return;
    }
    {
        let mut slot = SSE_CONNECTION_INFO.lock();
        *slot = None;
        SSE_SLOT_GENERATION.fetch_add(1, Ordering::AcqRel);
    }
    debug!(" [SSE] Connection info cleared");
}

#[cfg(test)]
static SLOT_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(test)]
thread_local! {
    /// Whether this thread's test owns the connection slot ([`own_slot_for_test`]).
    static TEST_OWNS_SLOT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// A test's hold on the process-global connection slot ([`own_slot_for_test`]).
#[cfg(test)]
pub(crate) struct SlotTestGuard {
    _serial: std::sync::MutexGuard<'static, ()>,
}

#[cfg(test)]
impl Drop for SlotTestGuard {
    fn drop(&mut self) {
        TEST_OWNS_SLOT.set(false);
    }
}

/// Test-only: take the connection slot for the calling test. Tests run in
/// parallel threads of one process and the slot is a process global, so a
/// test that reads it back (`slot_is_set`) owns it for as long as the guard
/// lives: owners run one at a time, and in a test build `register` and
/// `clear` touch the slot only on the owning test's thread. Every other
/// test's logout, session expiry or login leaves it alone, so no test has to
/// remember a lock just because its handler happens to reset the session
/// (forgetting one made `navidrome_sse_register_never_silently_drops_under_contention`
/// fail about one run in three). A poisoned lock is recovered, so one
/// failing test doesn't take the others with it.
///
/// A test that also holds config.toml takes the slot first. Two tests that take
/// the two in opposite orders wait for each other forever, and a run that hangs
/// names no test: the wrong order fails here instead.
#[cfg(test)]
pub(crate) fn own_slot_for_test() -> SlotTestGuard {
    assert!(
        !crate::test_helpers::ConfigFile::is_held(),
        "this test holds config.toml already (ConfigFile::hold, or an app with a real backend): \
         take the SSE slot before it, on the test's first line"
    );
    let serial = SLOT_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    TEST_OWNS_SLOT.set(true);
    SlotTestGuard { _serial: serial }
}

/// Test-only helper: reports whether the SSE connection slot currently holds
/// connection info. Mirrors `subscription_slot.rs::slot_is_set`; used by the
/// regression tests that pin the logout-clears-the-slot contract.
#[cfg(test)]
pub(crate) fn slot_is_set() -> bool {
    SSE_CONNECTION_INFO.lock().is_some()
}

/// Test-only helper: grab the connection-slot lock, say so on `held`, and hold
/// it for `dur`, then release. The static is module-private, so the contention regression
/// test in `update::tests::session` drives the lock through this rather than
/// reaching into the static directly. Under the old `try_lock` shape a
/// `register` racing this hold would have silently dropped; the blocking
/// `parking_lot::Mutex` makes the register wait and complete.
#[cfg(test)]
pub(crate) fn hold_slot_lock_blocking(held: &std::sync::mpsc::Sender<()>, dur: Duration) {
    let _guard = SSE_CONNECTION_INFO.lock();
    held.send(()).expect("the test waits for it");
    std::thread::sleep(dur);
}

/// Structured payload carrying the resource kinds Navidrome reports as changed.
///
/// Built by the SSE consumer from `NavidromeEvent::RefreshResource`'s raw
/// `HashMap<String, Vec<String>>` so the update layer can branch on which
/// entity caches actually need a reload. Navidrome currently emits `album`,
/// `artist`, `song`, `library`, `user`, and `plugin` resource kinds; the
/// `playlist` and `genre` fields are populated forward-compat if/when the
/// server starts emitting those keys (the parser already extracts them).
///
/// `is_wildcard = true` corresponds to the `{"*": "*"}` payload (full scan).
/// In that case every kind is considered changed and all id vectors are empty.
/// Per gotchas/artwork.md "SSE refreshes covers only through the reload", no event
/// evicts artwork itself: the reload's viewport prefetch refetches only
/// covers whose version changed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LibraryChange {
    pub album_ids: Vec<String>,
    pub artist_ids: Vec<String>,
    pub song_ids: Vec<String>,
    pub playlist_ids: Vec<String>,
    pub genre_ids: Vec<String>,
    /// Libraries created, updated, deleted or newly granted: Navidrome
    /// broadcasts `{"library":[id]}` for them (`core/library.go`), with the
    /// user for an access change.
    pub library_ids: Vec<String>,
    pub is_wildcard: bool,
}

impl LibraryChange {
    /// Whether the event calls for refetching the library list: a full scan,
    /// or a `library` refresh. A picker that refetched only on the wildcard
    /// never showed a library added or granted while nokkvi ran.
    pub(crate) fn refreshes_libraries(&self) -> bool {
        self.is_wildcard || !self.library_ids.is_empty()
    }

    /// The `refreshResource` Navidrome sends for a star or setRating on `id`:
    /// one id under the entity's own kind (`server/subsonic/media_annotation.go`).
    ///
    /// nokkvi's own writes carry its client unique id, so that event skips
    /// nokkvi's stream; the UI replays it locally once the write is
    /// confirmed, which keeps a Favorited or Rating sort current.
    pub(crate) fn for_annotation(kind: nokkvi_data::types::ItemKind, id: String) -> Self {
        use nokkvi_data::types::ItemKind;
        let mut change = Self::default();
        match kind {
            ItemKind::Album => change.album_ids.push(id),
            ItemKind::Artist => change.artist_ids.push(id),
            ItemKind::Song => change.song_ids.push(id),
            ItemKind::Playlist => change.playlist_ids.push(id),
        }
        change
    }
}

/// Events yielded to the iced runloop
#[derive(Debug, Clone)]
pub(crate) enum SseEvent {
    /// Library scan emitted a refreshResource event.
    ///
    /// The payload enumerates which resource kinds the server reports as
    /// changed; `handle_library_changed` branches on each `*_ids` / `is_wildcard`
    /// to reload only the caches that received SSE notifications. Wildcard
    /// (full-scan) payloads still reload slot lists but skip per-album
    /// artwork eviction — see `LibraryChange` docs.
    LibraryChanged(LibraryChange),
}

/// Append a raw SSE byte chunk to `byte_buffer`, decoding as much of the
/// accumulated bytes as possible into `text_buffer` and carrying forward any
/// trailing partial UTF-8 codepoint.
///
/// SSE chunks arriving from the HTTP stream can split a multi-byte UTF-8
/// codepoint at the chunk boundary (e.g. `é` = `0xC3 0xA9`, where `0xC3`
/// arrives in one chunk and `0xA9` in the next). The naive
/// `std::str::from_utf8(&bytes)` decode then returns `Err` and the entire
/// chunk is silently dropped, taking the rest of that SSE event with it.
///
/// This helper appends the chunk to `byte_buffer`, then uses
/// `std::str::Utf8Error::valid_up_to()` to find the largest valid UTF-8
/// prefix and pushes that prefix into `text_buffer`. Trailing bytes that
/// form a partial codepoint stay in `byte_buffer` for the next call.
/// Genuinely invalid byte sequences (signaled by `error_len() = Some(n)`)
/// are dropped with a `warn!` so the stream can resynchronize.
///
/// Returns the number of bytes that were drained from `byte_buffer` on this
/// call (valid prefix length + any dropped invalid bytes) — useful in tests.
fn append_chunk_decoded(
    byte_buffer: &mut Vec<u8>,
    text_buffer: &mut String,
    chunk: &[u8],
) -> usize {
    byte_buffer.extend_from_slice(chunk);

    let (valid_len, invalid_len_opt) = match std::str::from_utf8(byte_buffer) {
        Ok(s) => (s.len(), None),
        Err(e) => (e.valid_up_to(), e.error_len()),
    };

    if valid_len > 0 {
        let valid_slice = std::str::from_utf8(&byte_buffer[..valid_len])
            .expect("valid_up_to() guarantees this prefix is valid UTF-8");
        text_buffer.push_str(valid_slice);
    }

    let drain_end = match invalid_len_opt {
        Some(invalid_len) => {
            warn!(
                " [SSE] dropping {invalid_len} invalid UTF-8 byte(s) at offset {valid_len} to resync stream"
            );
            valid_len + invalid_len
        }
        None => valid_len,
    };

    byte_buffer.drain(..drain_end);
    drain_end
}

/// Reconnect backoff floor: a fresh attempt waits at least this long.
const SSE_BACKOFF_FLOOR: Duration = Duration::from_secs(2);
/// Reconnect backoff ceiling: escalation saturates here.
const SSE_BACKOFF_CAP: Duration = Duration::from_secs(30);
/// A connection that stayed up at least this long is considered healthy, so
/// its disconnect resets the backoff floor (and incurs no reconnect sleep).
const SSE_HEALTHY_UPTIME: Duration = Duration::from_secs(60);

/// Decide the reconnect backoff after a stream-died disconnect.
///
/// Pure and clock-free (the caller reads `Instant::now()` / `elapsed()` and
/// passes the uptime in), so the escalate / cap / reset policy is unit-testable
/// without I/O.
///
/// - A connection that stayed up `>= SSE_HEALTHY_UPTIME` is healthy: returns
///   `(None, SSE_BACKOFF_FLOOR)` — no sleep, floor reset. This preserves the
///   original "reset backoff on a good connection" intent while defeating the
///   flap-resets-backoff defect (a 200 → EOF → 200 flap never stayed up long
///   enough to count as healthy, so it now escalates).
/// - A short-lived connection (flap) returns `(Some(prev), min(prev*2, CAP))`:
///   sleep `prev`, then escalate `2 → 4 → 8 → 16 → 30`, saturating at 30s.
fn next_backoff(prev: Duration, connection_uptime: Duration) -> (Option<Duration>, Duration) {
    if connection_uptime >= SSE_HEALTHY_UPTIME {
        (None, SSE_BACKOFF_FLOOR)
    } else {
        (Some(prev), escalate_backoff(prev))
    }
}

/// Double the reconnect backoff, saturating at `SSE_BACKOFF_CAP`.
///
/// The single escalation policy shared by all three reconnect paths: the
/// non-2xx response path, the request-error path, and the `next_backoff`
/// flap arm.
fn escalate_backoff(prev: Duration) -> Duration {
    std::cmp::min(prev * 2, SSE_BACKOFF_CAP)
}

/// Start the SSE subscription loop
pub(crate) fn run() -> impl Sipper<Never, SseEvent> {
    sipper(async |mut output| {
        let client = nokkvi_data::utils::http::client_base()
            .timeout(Duration::from_secs(60 * 60 * 24)) // 24 hour total connection timeout
            // The JWT rides in a header reqwest keeps across hosts.
            .redirect(nokkvi_data::utils::redirects::server_only())
            .build()
            // `unwrap_or_default` would fall back to reqwest's default redirect
            // policy, and `Client::default()` panics on the same failure anyway.
            .expect("Failed to build the event-stream HTTP client");

        let mut backoff = SSE_BACKOFF_FLOOR;

        loop {
            // 1. Get connection info. The synchronous parking_lot guard is
            //    dropped at the end of this statement — never held across an
            //    `.await`. `.cloned()` (not `.take()`): the loop re-reads the
            //    slot every iteration to pick up JWT refreshes across
            //    reconnects, so the slot must retain the info.
            //    The generation is read under the same guard: the stream
            //    opened below belongs to exactly this slot.
            let (info, generation) = {
                let slot = SSE_CONNECTION_INFO.lock();
                (slot.as_ref().cloned(), slot_generation())
            };
            let Some(info) = info else {
                tokio::time::sleep(Duration::from_millis(100)).await;
                continue;
            };

            // 2. The session's live JWT: the client rotates it with every
            //    response, and a reconnect with the login-time token 401s
            //    once that one has expired (48 h by default).
            let token = info.auth_gateway.get_token().await;
            if token.is_empty() {
                tokio::time::sleep(Duration::from_secs(5)).await;
                continue;
            }

            // 3. Connect to /api/events
            let url = format!("{}/api/events", info.server_url.trim_end_matches('/'));
            debug!(" [SSE] Connecting to {}", url);

            // Same unique id as the API requests: Navidrome skips echoing our
            // own mutations back over this stream.
            match nokkvi_data::services::api::client::with_client_unique_id(
                client
                    .get(&url)
                    .header("Accept", "text/event-stream")
                    .header("X-ND-Authorization", format!("Bearer {token}")),
            )
            .send()
            .await
            {
                Ok(response) => {
                    let status = response.status();
                    if !status.is_success() {
                        warn!(
                            " [SSE] Connection failed with status {}: {:?}",
                            status,
                            response.text().await.unwrap_or_default()
                        );
                        tokio::time::sleep(backoff).await;
                        backoff = escalate_backoff(backoff);
                        continue;
                    }

                    // Navidrome refreshes the JWT on this answer like on every
                    // native one; a session with no native traffic (playing
                    // from the Queue all day) would otherwise reconnect with
                    // an ageing token and 401 at its 48 h expiry.
                    if let Some(refreshed) = response
                        .headers()
                        .get("x-nd-authorization")
                        .and_then(|v| v.to_str().ok())
                    {
                        info.auth_gateway.apply_refreshed_token(refreshed).await;
                    }

                    info!(" [SSE] Connected to Navidrome event stream");
                    // Record connection start so the post-disconnect backoff
                    // (`next_backoff`) can tell a healthy connection (reset the
                    // floor, no sleep) from a flap (escalate). The backoff is
                    // NOT reset here unconditionally — a 200 → EOF → 200 flap
                    // would otherwise reset the floor on every short-lived 200.
                    let connected_at = std::time::Instant::now();

                    let mut stream = response.bytes_stream();
                    let mut buffer = String::new();
                    let mut byte_buffer: Vec<u8> = Vec::new();
                    let mut event_type = String::new();
                    let mut data = String::new();

                    // Navidrome sends keepAlive every 15s. If we don't hear from the server for 45s,
                    // consider the connection dead.
                    let read_timeout = Duration::from_secs(45);
                    let mut silent_for = Duration::ZERO;
                    // The session this stream was opened for has ended (or
                    // another took its place): drop the stream and go round
                    // again at once, with no backoff.
                    let mut session_changed = false;

                    loop {
                        if !stream_is_current(generation) {
                            debug!(" [SSE] The session changed: closing its event stream");
                            session_changed = true;
                            break;
                        }
                        // Wake at least every SSE_SLOT_POLL to look at the
                        // slot again. `next()` keeps nothing of its own, so
                        // dropping it at a timeout loses no bytes.
                        let chunk_future = stream.next();
                        let result = match tokio::time::timeout(SSE_SLOT_POLL, chunk_future).await {
                            Ok(chunk) => {
                                silent_for = Duration::ZERO;
                                Ok(chunk)
                            }
                            Err(_) => {
                                silent_for += SSE_SLOT_POLL;
                                if silent_for < read_timeout {
                                    continue;
                                }
                                Err(())
                            }
                        };

                        match result {
                            Ok(Some(Ok(bytes))) => {
                                // Buffered UTF-8 decode handles codepoints
                                // split across HTTP chunks (e.g. `é` =
                                // 0xC3 0xA9 arriving as two chunks).
                                append_chunk_decoded(&mut byte_buffer, &mut buffer, &bytes);

                                // Process complete lines
                                while let Some(pos) = buffer.find('\n') {
                                    let mut line = buffer[..pos].to_string();
                                    buffer.drain(..=pos); // remove line + \n
                                    if line.ends_with('\r') {
                                        line.pop();
                                    }

                                    if let Some(stripped) = line.strip_prefix("event: ") {
                                        event_type = stripped.to_string();
                                    } else if let Some(stripped) = line.strip_prefix("data: ") {
                                        data = stripped.to_string();
                                    } else if line.is_empty() {
                                        // Empty line marks end of frame
                                        if !event_type.is_empty() {
                                            match parse_sse_event(&event_type, &data) {
                                                NavidromeEvent::RefreshResource {
                                                    mut resources,
                                                    is_wildcard,
                                                } => {
                                                    let take = |resources: &mut std::collections::HashMap<String, Vec<String>>, key: &str| {
                                                        resources.remove(key).unwrap_or_default()
                                                    };
                                                    let change = LibraryChange {
                                                        album_ids: take(&mut resources, "album"),
                                                        artist_ids: take(&mut resources, "artist"),
                                                        song_ids: take(&mut resources, "song"),
                                                        playlist_ids: take(
                                                            &mut resources,
                                                            "playlist",
                                                        ),
                                                        genre_ids: take(&mut resources, "genre"),
                                                        library_ids: take(
                                                            &mut resources,
                                                            "library",
                                                        ),
                                                        is_wildcard,
                                                    };
                                                    debug!(
                                                        " [SSE] refreshResource — wildcard={is_wildcard}, albums={}, artists={}, songs={}, playlists={}, genres={}, libraries={}",
                                                        change.album_ids.len(),
                                                        change.artist_ids.len(),
                                                        change.song_ids.len(),
                                                        change.playlist_ids.len(),
                                                        change.genre_ids.len(),
                                                        change.library_ids.len(),
                                                    );
                                                    // Never hand the next
                                                    // session an event of
                                                    // the one before.
                                                    if stream_is_current(generation) {
                                                        output
                                                            .send(SseEvent::LibraryChanged(change))
                                                            .await;
                                                    }
                                                }
                                                NavidromeEvent::ScanStatus { scanning, count } => {
                                                    debug!(
                                                        " [SSE] ScanStatus: scanning={}, count={}",
                                                        scanning, count
                                                    );
                                                }
                                                NavidromeEvent::KeepAlive => {
                                                    // Heartbeat, just keeps loop active
                                                }
                                                NavidromeEvent::ServerStart => {
                                                    info!(" [SSE] Server restarted");
                                                }
                                                NavidromeEvent::Unknown(t) => {
                                                    let seen =
                                                        SEEN_UNKNOWN_SSE_EVENTS.get_or_init(|| {
                                                            ParkingMutex::new(HashSet::new())
                                                        });
                                                    let first_time = seen.lock().insert(t.clone());
                                                    if first_time {
                                                        debug!(
                                                            " [SSE] Unknown event (first occurrence): {}",
                                                            t
                                                        );
                                                    } else {
                                                        trace!(" [SSE] Unknown event: {}", t);
                                                    }
                                                }
                                            }
                                        }
                                        event_type.clear();
                                        data.clear();
                                    }
                                }
                            }
                            Ok(Some(Err(e))) => {
                                error!(" [SSE] Stream read error: {}", e);
                                break;
                            }
                            Ok(None) => {
                                warn!(" [SSE] Stream ended by server");
                                break;
                            }
                            Err(()) => {
                                warn!(
                                    " [SSE] Read timeout (no keepAlive for {}s), reconnecting...",
                                    read_timeout.as_secs()
                                );
                                break;
                            }
                        }
                    }

                    // Past a session change, the inner read loop only `break`s
                    // on a stream-died path (read error / server-ended / read
                    // timeout). Throttle the
                    // reconnect: a healthy connection resets the floor and
                    // reconnects immediately; a flap escalates 2 → 4 → … → 30s
                    // so a proxy idle-timeout / restart loop can't spin.
                    if session_changed {
                        backoff = SSE_BACKOFF_FLOOR;
                        continue;
                    }
                    let (sleep, new_backoff) = next_backoff(backoff, connected_at.elapsed());
                    backoff = new_backoff;
                    if let Some(d) = sleep {
                        tokio::time::sleep(d).await;
                    }
                }
                Err(e) => {
                    error!(" [SSE] Request failed: {}", e);
                    tokio::time::sleep(backoff).await;
                    backoff = escalate_backoff(backoff);
                }
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Pure-ASCII chunks decode wholesale in one call and leave the byte
    /// buffer empty. This is the trivial path that exercises the
    /// "all valid" branch of `from_utf8`.
    #[test]
    fn append_chunk_decoded_pure_ascii_drains_completely() {
        let mut byte_buffer: Vec<u8> = Vec::new();
        let mut text_buffer = String::new();

        let drained = append_chunk_decoded(&mut byte_buffer, &mut text_buffer, b"hello world\n");

        assert_eq!(drained, 12);
        assert_eq!(text_buffer, "hello world\n");
        assert!(
            byte_buffer.is_empty(),
            "byte_buffer should be empty after fully-valid input, got {byte_buffer:?}"
        );
    }

    /// `é` is `0xC3 0xA9`. Splitting the codepoint between two chunks must
    /// NOT drop the surrounding text: the first chunk's valid prefix is
    /// flushed, the trailing `0xC3` is carried forward, and the next chunk's
    /// `0xA9` completes the codepoint. The current buggy implementation
    /// drops the entire first chunk (because the chunk ends mid-codepoint),
    /// then drops the second chunk (continuation bytes without a leader),
    /// so both `assert_eq!`s below should fail in the Red phase.
    #[test]
    fn append_chunk_decoded_carries_partial_codepoint_across_chunks() {
        let mut byte_buffer: Vec<u8> = Vec::new();
        let mut text_buffer = String::new();

        // First chunk: `b"h"` + leading byte of `é`.
        append_chunk_decoded(&mut byte_buffer, &mut text_buffer, b"h\xC3");
        assert_eq!(
            text_buffer, "h",
            "valid ASCII prefix must be flushed before the partial codepoint"
        );
        assert_eq!(
            byte_buffer,
            vec![0xC3],
            "trailing partial-codepoint byte must be carried forward"
        );

        // Second chunk: continuation byte + rest of word.
        append_chunk_decoded(&mut byte_buffer, &mut text_buffer, b"\xA9llo");
        assert_eq!(text_buffer, "héllo");
        assert!(byte_buffer.is_empty());
    }

    /// 3-byte codepoint `日` = `0xE6 0x97 0xA5`. Feeding it one byte at a
    /// time exercises two consecutive carry-forwards: after byte 1 we hold
    /// 1 byte; after byte 2 we hold 2 bytes; only after byte 3 does the
    /// character materialize in the text buffer.
    #[test]
    fn append_chunk_decoded_three_byte_codepoint_one_byte_at_a_time() {
        let mut byte_buffer: Vec<u8> = Vec::new();
        let mut text_buffer = String::new();

        append_chunk_decoded(&mut byte_buffer, &mut text_buffer, &[0xE6]);
        assert_eq!(text_buffer, "");
        assert_eq!(byte_buffer, vec![0xE6]);

        append_chunk_decoded(&mut byte_buffer, &mut text_buffer, &[0x97]);
        assert_eq!(text_buffer, "");
        assert_eq!(byte_buffer, vec![0xE6, 0x97]);

        append_chunk_decoded(&mut byte_buffer, &mut text_buffer, &[0xA5]);
        assert_eq!(text_buffer, "日");
        assert!(byte_buffer.is_empty());
    }

    /// A genuinely invalid byte (stray `0xFF`) inside otherwise-valid text
    /// must be dropped so the stream can resync. Without this, the buffer
    /// would never advance and subsequent valid bytes would pile up behind
    /// the bad byte forever. The valid surrounding text is still preserved.
    #[test]
    fn append_chunk_decoded_drops_invalid_byte_and_advances() {
        let mut byte_buffer: Vec<u8> = Vec::new();
        let mut text_buffer = String::new();

        // `a` (valid) | `0xFF` (invalid) | `b` (valid, follows the bad byte).
        append_chunk_decoded(&mut byte_buffer, &mut text_buffer, b"a\xFFb");

        // First call flushes "a" and drops 0xFF; the trailing "b" then
        // sits in byte_buffer awaiting more bytes — UNLESS the helper
        // re-runs after the drain. We accept either: at minimum, the
        // leading "a" must have been flushed and the 0xFF dropped.
        assert!(
            text_buffer.starts_with("a"),
            "valid prefix before invalid byte must be flushed, got {text_buffer:?}"
        );
        assert!(
            !byte_buffer.contains(&0xFF),
            "0xFF must be dropped, byte_buffer = {byte_buffer:?}"
        );

        // Feed an empty chunk to let the helper keep decoding the leftover
        // valid bytes (covers the case where the drained range left valid
        // bytes still in the buffer).
        append_chunk_decoded(&mut byte_buffer, &mut text_buffer, b"");
        assert_eq!(text_buffer, "ab");
        assert!(byte_buffer.is_empty());
    }

    // ── next_backoff (I17) ──────────────────────────────────────────────
    //
    // A connection that drops immediately (uptime ~0) is a flap: backoff must
    // escalate so a proxy idle-timeout / server-restart loop does not produce a
    // tight reconnect spin. A connection that stayed up past the healthy
    // threshold resets the floor and incurs no reconnect sleep.

    /// An immediate flap (zero uptime) escalates: sleep the previous backoff,
    /// double it for next time.
    #[test]
    fn next_backoff_escalates_on_immediate_flap() {
        assert_eq!(
            next_backoff(Duration::from_secs(2), Duration::from_secs(0)),
            (Some(Duration::from_secs(2)), Duration::from_secs(4)),
        );
    }

    /// Escalation saturates at the 30s cap and stays there.
    #[test]
    fn next_backoff_caps_at_30s() {
        assert_eq!(
            next_backoff(Duration::from_secs(16), Duration::from_secs(0)).1,
            Duration::from_secs(30),
        );
        assert_eq!(
            next_backoff(Duration::from_secs(30), Duration::from_secs(0)).1,
            Duration::from_secs(30),
        );
    }

    /// A healthy connection (uptime past the threshold) resets the floor and
    /// does NOT sleep before reconnecting.
    #[test]
    fn next_backoff_resets_on_healthy_uptime() {
        assert_eq!(
            next_backoff(Duration::from_secs(16), Duration::from_secs(120)),
            (None, Duration::from_secs(2)),
        );
    }

    /// The shared escalation helper doubles the backoff and saturates at the
    /// cap — guards every reconnect path against a half-applied const edit.
    #[test]
    fn escalate_backoff_doubles_then_saturates_at_cap() {
        assert_eq!(escalate_backoff(SSE_BACKOFF_FLOOR), Duration::from_secs(4));
        assert_eq!(escalate_backoff(Duration::from_secs(16)), SSE_BACKOFF_CAP);
        assert_eq!(escalate_backoff(SSE_BACKOFF_CAP), SSE_BACKOFF_CAP);
    }

    /// The live link end to end: it signs in with the session's token, and
    /// what another client did on the server comes out as a change.
    #[test]
    fn a_change_on_the_server_comes_in_over_the_live_link() {
        use std::io::{Read, Write};

        let _slot = own_slot_for_test();
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        let server_url = format!("http://{}", listener.local_addr().expect("addr"));
        let server = std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().expect("the link connects");
            let mut request = [0u8; 4096];
            let len = socket.read(&mut request).expect("a request");
            let events = "event: serverStart\ndata: {}\n\n\
                          event: refreshResource\ndata: {\"album\":[\"al1\"]}\n\n";
            socket
                .write_all(
                    format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\
                         Connection: close\r\n\r\n{events}"
                    )
                    .as_bytes(),
                )
                .expect("answered");
            String::from_utf8_lossy(&request[..len]).into_owned()
        });

        let runtime = tokio::runtime::Runtime::new().expect("runtime");
        let event = runtime.block_on(async {
            let auth_gateway = AuthGateway::new().expect("gateway");
            auth_gateway
                .resume_session(
                    server_url.clone(),
                    "alice".into(),
                    "live-token".into(),
                    "u=alice&t=x&s=y".into(),
                )
                .await
                .expect("resume");
            register(SseConnectionInfo {
                server_url,
                auth_gateway,
            });
            let mut link = std::pin::pin!(run());
            tokio::time::timeout(Duration::from_secs(10), link.next()).await
        });
        clear();

        let Ok(Some(SseEvent::LibraryChanged(change))) = event else {
            panic!("no change came in: {event:?}");
        };
        assert_eq!(change.album_ids, ["al1"]);
        assert!(!change.is_wildcard);
        let request = server.join().expect("the server ran").to_lowercase();
        assert!(request.starts_with("get /api/events "), "{request}");
        assert!(
            request.contains("x-nd-authorization: bearer live-token"),
            "{request}"
        );
    }

    /// Navidrome renews the session's token on every answer, and on a day of
    /// playing from the Queue this one can be the only answer there is. The
    /// next request goes out with it; without it the link would come back
    /// with the token of the login and be turned away once that one ran out
    /// (48 hours by default).
    #[test]
    fn the_token_renewed_on_the_live_link_is_the_sessions_from_then_on() {
        use nokkvi_data::services::api::{players::PlayersApiService, test_server::ScriptedServer};

        let _slot = own_slot_for_test();
        let runtime = tokio::runtime::Runtime::new().expect("runtime");
        runtime.block_on(async {
            let renewed = ("X-ND-Authorization".to_owned(), "renewed-token".to_owned());
            let server = ScriptedServer::start_with_headers(vec![renewed], |request| {
                let answer = match request.path.as_str() {
                    "/api/events" => "event: refreshResource\ndata: {\"album\":[\"al1\"]}\n\n",
                    _ => "[]",
                };
                (200, answer.to_owned())
            })
            .await;
            let auth_gateway = AuthGateway::new().expect("gateway");
            auth_gateway
                .resume_session(
                    server.base_url.clone(),
                    "alice".into(),
                    "live-token".into(),
                    "u=alice&t=x&s=y".into(),
                )
                .await
                .expect("resume");
            register(SseConnectionInfo {
                server_url: server.base_url.clone(),
                auth_gateway: auth_gateway.clone(),
            });
            let mut link = std::pin::pin!(run());
            let event = tokio::time::timeout(Duration::from_secs(10), link.next()).await;
            clear();
            event.expect("a change comes in");

            let players = auth_gateway.build_native_api(PlayersApiService::new).await;
            let _ = players.expect("signed in").list().await;

            let sent = server.requests();
            let sent: Vec<_> = sent
                .iter()
                .map(|request| (&*request.path, request.header("X-ND-Authorization")))
                .collect();
            assert_eq!(
                sent,
                [
                    ("/api/events", Some("Bearer live-token")),
                    ("/api/player", Some("Bearer renewed-token")),
                ]
            );
        });
    }
}
