//! Centralized redb storage-key constants.
//!
//! All keys used against `StateStorage` (the redb facade) live here so the
//! on-disk schema is enumerable in one place. Keys are referenced from
//! `credentials.rs`, `services/queue/`, and `services/settings.rs` via
//! re-exports or direct imports.
//!
//! # On-disk-compat invariant
//!
//! **The string values below must not change.** They are the literal keys
//! written into `app.redb` on every user's machine. Renaming a constant is
//! safe; mutating its string value silently orphans existing user data
//! (settings reset to defaults, queue lost, session forced to re-login).
//! The `storage_keys_string_values_are_pinned` test below enforces this.
//!
//! Add a new key by appending a `pub(crate) const`, then wiring it through
//! the call site; the test asserts the byte-identical value to prevent
//! drift.

pub(crate) const USER_SETTINGS: &str = "user_settings";
/// The last `USER_SETTINGS` blob with something in it nokkvi couldn't read,
/// byte for byte. See `services::unreadable`.
pub(crate) const USER_SETTINGS_UNREADABLE: &str = "user_settings_unreadable";
/// What the user is still to be told about unreadable saved state: a JSON
/// list of sentences. See `services::unreadable`.
pub(crate) const UNREADABLE_NOTICES: &str = "unreadable_notices";
pub(crate) const JWT_TOKEN: &str = "jwt_token";
pub(crate) const SUBSONIC_CREDENTIAL: &str = "subsonic_credential";
/// Who the stored session (`JWT_TOKEN` + `SUBSONIC_CREDENTIAL`) belongs to:
/// a JSON `credentials::SessionOwner` (resolved server URL + username).
/// Absent on a session saved before owners were stored.
pub(crate) const SESSION_OWNER: &str = "session_owner";
/// Every account nokkvi has logged in as, in the order they were added: a
/// JSON list of `{ server_url, username }`. See `crate::accounts`.
pub(crate) const SAVED_ACCOUNTS: &str = "saved_accounts";
/// Prefix of the saved sessions of the accounts that are not the live one:
/// `account_session` + separator + owner key (`QueueOwner`), each a JSON
/// `{ jwt_token, subsonic_credential }`. See `crate::accounts`.
pub(crate) const ACCOUNT_SESSION_PREFIX: &str = "account_session";
/// nokkvi's API-key player on each server, per user: a JSON map of session
/// owner key (`QueueOwner`) to player id. See `services::api_key`.
pub(crate) const API_KEY_PLAYERS: &str = "api_key_players";
pub(crate) const QUEUE_ORDER: &str = "queue_order";
pub(crate) const QUEUE_SONGS: &str = "queue_songs";
/// Who the live queue (`QUEUE_ORDER` + `QUEUE_SONGS`) and the stored
/// "Playing From" playlist belong to: a `QueueOwner` key (server URL + user).
/// Absent on a queue saved before per-session queues existed. See
/// `services::queue::slots`.
pub(crate) const QUEUE_OWNER: &str = "queue_owner";
/// Prefix of the parked queues of other sessions: `queue_slot` + separator +
/// owner key + separator + part (`order`, `songs`, `playlist`). See
/// `services::queue::slots`.
pub(crate) const QUEUE_SLOT_PREFIX: &str = "queue_slot";
/// Prefix of the last queue of each session that couldn't be read, byte for
/// byte: `queue_unreadable` + separator + owner key + separator + part
/// (`order`, `songs`). See `services::queue::slots`.
pub(crate) const QUEUE_UNREADABLE_PREFIX: &str = "queue_unreadable";
/// The user's multi-library (music folder) selection: a bincode
/// `HashSet<i32>`. An empty set is "no filter", the same shape a fresh
/// state reports.
pub(crate) const ACTIVE_LIBRARY_IDS: &str = "active_library_ids";
/// Bincode blob of remembered radio now-playing (ICY) artwork, keyed by
/// station id and namespaced by server URL. Written/read by
/// [`crate::services::radio_art_store::RadioArtStore`].
///
/// `_v2`: a short-lived earlier build wrote a pre-`_v2` `radio_art_index` blob.
/// `RadioArtStore::load_migrating` merges that forward into this key once (then
/// deletes it), so remembered art survives the rename. The rename existed to
/// escape a stale-ICY-on-switch bug that could persist a previous station's art
/// under a new station's id; with that bug fixed in code, migrating is safe and
/// any leftover wrong entry can be cleared per-station via "Refresh artwork".
pub(crate) const RADIO_ART_INDEX: &str = "radio_art_index_v2";
/// The pre-`_v2` key, read once and deleted by `RadioArtStore::load_migrating`.
pub(crate) const RADIO_ART_INDEX_LEGACY: &str = "radio_art_index";
/// ListenBrainz user submission token for direct **radio** scrobbling. The
/// `radio_` prefix is deliberate: library scrobbling rides Navidrome's own
/// server-side keys, so these keys must read as radio-only and never be
/// mistaken for a library setting. This is the redb (GUI-entered) layer; the
/// effective value also honors a `[radio_scrobble]` config.toml entry and the
/// `NOKKVI_RADIO_*` env vars (see `radio_scrobble::source`). Empty = not set.
pub(crate) const LISTENBRAINZ_TOKEN: &str = "radio_listenbrainz_token";
/// Last.fm radio-scrobble credentials (redb layer — see [`LISTENBRAINZ_TOKEN`]
/// for the prefix rationale and the config.toml/env override layers). The app
/// key/secret are user-supplied (also config.toml/env-settable); the session
/// key + username come from the in-app browser auth flow and stay redb-only.
/// Empty = not set.
pub(crate) const LASTFM_API_KEY: &str = "radio_lastfm_api_key";
pub(crate) const LASTFM_API_SECRET: &str = "radio_lastfm_api_secret";
pub(crate) const LASTFM_SESSION_KEY: &str = "radio_lastfm_session_key";
pub(crate) const LASTFM_USERNAME: &str = "radio_lastfm_username";

#[cfg(test)]
mod tests {
    use super::*;

    /// Pins the redb key string values to prevent silent on-disk-compat
    /// breakage. A typo in any const value would orphan existing user data;
    /// this test catches it before merge.
    #[test]
    fn storage_keys_string_values_are_pinned() {
        assert_eq!(USER_SETTINGS, "user_settings");
        assert_eq!(USER_SETTINGS_UNREADABLE, "user_settings_unreadable");
        assert_eq!(UNREADABLE_NOTICES, "unreadable_notices");
        assert_eq!(JWT_TOKEN, "jwt_token");
        assert_eq!(SUBSONIC_CREDENTIAL, "subsonic_credential");
        assert_eq!(SESSION_OWNER, "session_owner");
        assert_eq!(SAVED_ACCOUNTS, "saved_accounts");
        assert_eq!(ACCOUNT_SESSION_PREFIX, "account_session");
        assert_eq!(API_KEY_PLAYERS, "api_key_players");
        assert_eq!(QUEUE_ORDER, "queue_order");
        assert_eq!(QUEUE_SONGS, "queue_songs");
        assert_eq!(QUEUE_OWNER, "queue_owner");
        assert_eq!(QUEUE_SLOT_PREFIX, "queue_slot");
        assert_eq!(QUEUE_UNREADABLE_PREFIX, "queue_unreadable");
        assert_eq!(ACTIVE_LIBRARY_IDS, "active_library_ids");
        assert_eq!(RADIO_ART_INDEX, "radio_art_index_v2");
        assert_eq!(RADIO_ART_INDEX_LEGACY, "radio_art_index");
        assert_eq!(LISTENBRAINZ_TOKEN, "radio_listenbrainz_token");
        assert_eq!(LASTFM_API_KEY, "radio_lastfm_api_key");
        assert_eq!(LASTFM_API_SECRET, "radio_lastfm_api_secret");
        assert_eq!(LASTFM_SESSION_KEY, "radio_lastfm_session_key");
        assert_eq!(LASTFM_USERNAME, "radio_lastfm_username");
    }

    /// The keys built from a prefix, an owner and a part, whole: the parts
    /// and the separator between them are as much a name on disk as the
    /// constants are.
    #[test]
    fn the_keys_of_each_accounts_saved_queue_are_pinned() {
        use crate::services::queue::slots::{QueueOwner, stored_keys_for_test};

        let owner = QueueOwner::new("https://Music.example/", "Ann");
        assert_eq!(owner.key(), "https://music.example\u{1f}ann");
        assert_eq!(
            stored_keys_for_test(&owner),
            [
                "queue_slot\u{1f}https://music.example\u{1f}ann\u{1f}order",
                "queue_slot\u{1f}https://music.example\u{1f}ann\u{1f}songs",
                "queue_slot\u{1f}https://music.example\u{1f}ann\u{1f}playlist",
                "queue_slot\u{1f}https://music.example\u{1f}ann\u{1f}libraries",
                "queue_unreadable\u{1f}https://music.example\u{1f}ann\u{1f}order",
                "queue_unreadable\u{1f}https://music.example\u{1f}ann\u{1f}songs",
            ]
        );
    }

    /// The small JSON records beside the queue and the settings, byte for
    /// byte as released versions wrote them: who is logged in, every saved
    /// account and its session, the API-key player and a parked queue's
    /// playlist. A field renamed in one reads as "none", which signs the
    /// user out or forgets an account without an error.
    #[test]
    fn the_saved_account_records_of_an_older_app_redb_still_read() {
        use crate::{
            accounts, credentials,
            services::{
                api_key,
                queue::slots::{LegacyVerdict, QueueClaim, QueueOwner, claim},
                state_storage::StateStorage,
            },
        };

        let dir = tempfile::tempdir().expect("tempdir");
        let storage = StateStorage::new(dir.path().join("app.redb")).expect("storage");
        let written: [(&str, &[u8]); 8] = [
            ("jwt_token", br#""live-jwt""#),
            ("subsonic_credential", br#""u=ann&s=1&t=2""#),
            (
                "session_owner",
                br#"{"server_url":"http://a.example","username":"ann"}"#,
            ),
            (
                "saved_accounts",
                br#"[{"server_url":"http://c.example","username":"cid"},{"server_url":"http://a.example","username":"ann"},{"server_url":"http://b.example","username":"bob"}]"#,
            ),
            (
                "account_session\u{1f}http://b.example\u{1f}bob",
                br#"{"jwt_token":"parked-jwt","subsonic_credential":"apiKey=k"}"#,
            ),
            (
                "api_key_players",
                b"{\"http://b.example\\u001fbob\":{\"player_id\":\"p1\",\"user_id\":\"u1\"}}",
            ),
            ("queue_owner", br#""http://a.example\u001fann""#),
            (
                "queue_slot\u{1f}http://b.example\u{1f}bob\u{1f}playlist",
                br#"{"id":"pl1","name":"Mix","comment":"c","duration_secs":61.5,"updated":"2026-01-02","public":true,"song_count":3}"#,
            ),
        ];
        storage.write_batch(&written, &[]).expect("seed");

        let live = credentials::load_session_from(&storage).expect("the live session");
        let ann = live.owner.expect("its owner");
        assert_eq!(ann.server_url, "http://a.example");
        assert_eq!(ann.username, "ann");
        assert_eq!(live.jwt_token, "live-jwt");

        let accounts = accounts::load(&storage).expect("the saved accounts");
        let names: Vec<&str> = accounts.iter().map(|a| a.username.as_str()).collect();
        assert_eq!(names, ["cid", "ann", "bob"], "each, in the order added");

        let bob = accounts::saved_session(&storage, &accounts[2].owner())
            .expect("read")
            .expect("bob's parked session");
        assert_eq!(bob.jwt_token, "parked-jwt");
        assert_eq!(bob.subsonic_credential, "apiKey=k");

        let bob = QueueOwner::new("http://b.example", "bob");
        // The player is his alone: a record whose user reads as unknown serves
        // whoever has the name now.
        let player = |user_id| api_key::recorded_player_id(&storage, &bob, user_id).expect("read");
        assert_eq!(player("u1"), Some("p1".to_owned()));
        assert_eq!(player("u2"), None);
        let QueueClaim::Replaced { playlist, .. } =
            claim(&storage, &bob, None, LegacyVerdict::Unknown).expect("claim")
        else {
            panic!("another owner's queue comes in");
        };
        let playlist = playlist.expect("the parked queue's playlist");
        assert_eq!((playlist.id.as_str(), playlist.song_count), ("pl1", 3));
        assert_eq!((playlist.duration_secs, playlist.public), (61.5, true));
    }
}
