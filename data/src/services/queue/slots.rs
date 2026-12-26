//! Per-session queues: the live queue belongs to one server and user.
//!
//! The queue is two redb blobs under fixed keys (`queue_order`,
//! `queue_songs`) and the "Playing From" playlist sits in the user settings,
//! so before this module a login to another server restored the previous
//! server's queue: rows whose songs, covers and playlist do not exist there,
//! and the new server's queue overwrote the old one's only copy.
//!
//! The live keys now carry an owner stamp (`queue_owner`, a [`QueueOwner`]
//! key). [`claim`] runs after every login, before anything reads the queue:
//! the same owner keeps the live queue; another owner parks it under its own
//! slot keys and moves the incoming owner's slot (or an empty queue) in, all
//! in one redb write. A queue saved before the stamp existed has no owner;
//! [`legacy_sample`] names a few of its song ids so the caller can ask the
//! server whether they exist there ([`LegacyVerdict`]).

use anyhow::Result;
use tracing::warn;

use super::{KEY_QUEUE_ORDER, KEY_QUEUE_SONGS};
use crate::{
    services::{
        state_storage::{StateStorage, StorageTxn},
        storage_keys::{
            ACTIVE_LIBRARY_IDS, QUEUE_OWNER, QUEUE_SLOT_PREFIX, QUEUE_UNREADABLE_PREFIX,
        },
    },
    types::{active_playlist::ActivePlaylistRecord, queue::Queue},
};

/// Separates the parts of an owner key and of a slot key. A unit separator
/// never appears in a URL or a Navidrome username, so `server + user` pairs
/// cannot collide the way a `/` join of `http://x/a` + `b` and `http://x` +
/// `a/b` would.
pub(crate) const SEP: char = '\u{1f}';

/// The form of a server URL that keys per-server storage: the session's queue
/// owner and the waveform cache directory. Scheme and host are lowercased by
/// the URL parser and a trailing `/` is dropped, so a re-typed URL keeps the
/// user's queue and cached envelopes; input the parser rejects is kept as
/// typed, trimmed. Changing it orphans every key built before.
pub(crate) fn server_key(server_url: &str) -> String {
    let trimmed = server_url.trim();
    let normalized =
        url::Url::parse(trimmed).map_or_else(|_| trimmed.to_owned(), |u| u.as_str().to_owned());
    normalized.trim_end_matches('/').to_owned()
}

/// The session a queue belongs to: the server it was built from and the user
/// logged into it. The same identity keys the stored session's owner check
/// (`credentials::SessionOwner`) and nokkvi's API-key player on each server
/// (`services::api_key`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueueOwner {
    key: String,
    label: String,
}

impl QueueOwner {
    /// `server_url` is the resolved URL the session connected to, keyed by
    /// [`server_key`] so a re-typed URL maps to the same owner. Navidrome
    /// usernames are case-insensitive, so the username is lowercased.
    pub fn new(server_url: &str, username: &str) -> Self {
        let server = server_key(server_url);
        let user = crate::services::auth::user_key(username.trim());
        Self {
            key: format!("{server}{SEP}{user}"),
            label: format!("{user}@{server}"),
        }
    }

    /// `user@server`, for logs.
    pub fn label(&self) -> &str {
        &self.label
    }

    /// The normalized `server + user` key, for maps stored per session owner.
    pub(crate) fn key(&self) -> &str {
        &self.key
    }
}

/// One stored part of a parked queue.
#[derive(Debug, Clone, Copy)]
enum SlotPart {
    Order,
    Songs,
    Playlist,
    /// The multi-library selection (`ACTIVE_LIBRARY_IDS`): it scopes every
    /// list, so it belongs to the session like the queue. One global copy
    /// scoped the next server to a library id both happened to have, or was
    /// pruned away by it.
    Libraries,
}

impl SlotPart {
    const fn name(self) -> &'static str {
        match self {
            Self::Order => "order",
            Self::Songs => "songs",
            Self::Playlist => "playlist",
            Self::Libraries => "libraries",
        }
    }
}

fn slot_key(owner_key: &str, part: SlotPart) -> String {
    format!("{QUEUE_SLOT_PREFIX}{SEP}{owner_key}{SEP}{}", part.name())
}

/// Where an unreadable `part` of `owner_key`'s queue is kept. Per owner: what
/// made one session's queue unreadable (an older nokkvi reading a newer one's)
/// does the same to every parked one, and each is found by its own login.
fn unreadable_key(owner_key: &str, part: SlotPart) -> String {
    format!(
        "{QUEUE_UNREADABLE_PREFIX}{SEP}{owner_key}{SEP}{}",
        part.name()
    )
}

/// Every key one owner's queue can be stored under, for the test that pins
/// the names on disk.
#[cfg(test)]
pub(crate) fn stored_keys_for_test(owner: &QueueOwner) -> Vec<String> {
    let parked = [
        SlotPart::Order,
        SlotPart::Songs,
        SlotPart::Playlist,
        SlotPart::Libraries,
    ];
    parked
        .map(|part| slot_key(owner.key(), part))
        .into_iter()
        .chain([SlotPart::Order, SlotPart::Songs].map(|part| unreadable_key(owner.key(), part)))
        .collect()
}

/// Copy the live queue's blobs, one of which couldn't be read, to keys of
/// their own ([`unreadable`](crate::services::unreadable)) before the queue
/// that starts empty in their place is saved over them.
pub(super) fn set_aside_unreadable(storage: &StateStorage) -> Result<()> {
    let owner = live_owner(storage)?.unwrap_or_default();
    let whose = owner
        .split_once(SEP)
        .map_or_else(String::new, |(server, user)| {
            format!(" of {user}@{}", crate::accounts::display_host(server))
        });
    crate::services::unreadable::set_aside(
        storage,
        &[
            (KEY_QUEUE_ORDER, &unreadable_key(&owner, SlotPart::Order)),
            (KEY_QUEUE_SONGS, &unreadable_key(&owner, SlotPart::Songs)),
        ],
        Some(format!(
            "Couldn't read the saved queue{whose}, so it starts empty. The old data is kept in app.redb."
        )),
    )
}

/// Whether an unowned (pre-stamp) live queue belongs to the session claiming
/// it, as the caller found out from the server.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LegacyVerdict {
    /// Its songs exist on this server: keep it and stamp this owner.
    Belongs,
    /// None of the sampled songs exist here: another server's queue.
    Foreign,
    /// The server could not be asked. Change nothing and stamp nothing, so
    /// the next login asks again.
    Unknown,
}

/// What [`claim`] did to the live queue.
#[derive(Debug, Clone, PartialEq)]
pub enum QueueClaim {
    /// The live queue (and the stored "Playing From" playlist) stay as they
    /// are.
    Kept,
    /// The live keys now hold another queue and library selection: reload
    /// both from storage and store `playlist` as the "Playing From" context.
    /// `restored` is whether a parked queue came back (`false`: started
    /// empty).
    Replaced {
        playlist: Option<ActivePlaylistRecord>,
        restored: bool,
    },
}

/// What [`legacy_sample`] found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LegacySample {
    /// The live queue has an owner stamp: [`claim`] needs no verdict.
    Owned,
    /// No stamp and no rows: nothing to ask about.
    Empty,
    /// No stamp: ask the server whether any of these song ids exist (the
    /// playing row first, then the first row).
    Ask(Vec<String>),
}

/// The song ids to check before claiming an unowned live queue.
pub fn legacy_sample(storage: &StateStorage) -> Result<LegacySample> {
    if live_owner(storage)?.is_some() {
        return Ok(LegacySample::Owned);
    }
    // An undecodable order blob is a queue `QueueManager::new` would start
    // empty anyway.
    let queue = match storage.load_binary::<Queue>(KEY_QUEUE_ORDER) {
        Ok(Some(queue)) => queue,
        Ok(None) => return Ok(LegacySample::Empty),
        Err(e) => {
            warn!(" [QUEUE] Unreadable queue order while sampling it: {e}");
            return Ok(LegacySample::Empty);
        }
    };
    let playing = queue
        .current_index()
        .and_then(|idx| queue.rows.get(idx))
        .map(|row| row.song_id.clone());
    let first = queue.rows.first().map(|row| row.song_id.clone());
    let mut ids: Vec<String> = playing.into_iter().collect();
    if let Some(first) = first
        && !ids.contains(&first)
    {
        ids.push(first);
    }
    Ok(if ids.is_empty() {
        LegacySample::Empty
    } else {
        LegacySample::Ask(ids)
    })
}

/// Claim the live queue for `owner` (see the module docs). `current_playlist`
/// is the "Playing From" context stored now, parked with the queue it belongs
/// to; `legacy` is only read for an unowned live queue.
pub fn claim(
    storage: &StateStorage,
    owner: &QueueOwner,
    current_playlist: Option<ActivePlaylistRecord>,
    legacy: LegacyVerdict,
) -> Result<QueueClaim> {
    let mut puts: Vec<(String, Vec<u8>)> = Vec::new();
    let mut removes: Vec<String> = Vec::new();

    match live_owner(storage)? {
        Some(live) if live == owner.key => return Ok(QueueClaim::Kept),
        // Another session's queue: park it, with the playlist it plays from.
        Some(live) => {
            for (live_key, part) in [
                (KEY_QUEUE_ORDER, SlotPart::Order),
                (KEY_QUEUE_SONGS, SlotPart::Songs),
                (ACTIVE_LIBRARY_IDS, SlotPart::Libraries),
            ] {
                match storage.load_raw(live_key)? {
                    Some(bytes) => puts.push((slot_key(&live, part), bytes)),
                    None => removes.push(slot_key(&live, part)),
                }
            }
            match &current_playlist {
                Some(record) => {
                    puts.push((
                        slot_key(&live, SlotPart::Playlist),
                        serde_json::to_vec(record)?,
                    ));
                }
                None => removes.push(slot_key(&live, SlotPart::Playlist)),
            }
        }
        None => match legacy {
            LegacyVerdict::Belongs => {
                storage.save(QUEUE_OWNER, &owner.key)?;
                return Ok(QueueClaim::Kept);
            }
            LegacyVerdict::Unknown => return Ok(QueueClaim::Kept),
            // Another server's queue, and nothing says which: drop it below.
            LegacyVerdict::Foreign => {}
        },
    }

    // Move this owner's parked queue and library selection into the live
    // keys, or start empty and unfiltered.
    let mut restored = false;
    for (live_key, part) in [
        (KEY_QUEUE_ORDER, SlotPart::Order),
        (KEY_QUEUE_SONGS, SlotPart::Songs),
        (ACTIVE_LIBRARY_IDS, SlotPart::Libraries),
    ] {
        let key = slot_key(&owner.key, part);
        match storage.load_raw(&key)? {
            Some(bytes) => {
                restored |= matches!(part, SlotPart::Order);
                puts.push((live_key.to_owned(), bytes));
            }
            None => removes.push(live_key.to_owned()),
        }
        removes.push(key);
    }
    let playlist_key = slot_key(&owner.key, SlotPart::Playlist);
    let playlist = match storage.load_raw(&playlist_key)? {
        Some(bytes) => match serde_json::from_slice(&bytes) {
            Ok(record) => Some(record),
            Err(e) => {
                warn!(" [QUEUE] Unreadable parked playlist context, dropping it: {e}");
                None
            }
        },
        None => None,
    };
    removes.push(playlist_key);
    puts.push((QUEUE_OWNER.to_owned(), serde_json::to_vec(&owner.key)?));

    let puts: Vec<(&str, &[u8])> = puts
        .iter()
        .map(|(key, bytes)| (key.as_str(), bytes.as_slice()))
        .collect();
    let removes: Vec<&str> = removes.iter().map(String::as_str).collect();
    storage.write_batch(&puts, &removes)?;

    Ok(QueueClaim::Replaced { playlist, restored })
}

/// The `(server URL, username)` pairs that have a queue in storage: the live
/// queue's owner first, then every parked queue's, in key order. Both halves
/// are in their key form (the URL normalized, the username lowercased). The
/// saved-account list starts from these the first time it is read
/// (`crate::accounts`).
pub(crate) fn known_owners(txn: &StorageTxn<'_, '_>) -> Result<Vec<(String, String)>> {
    let mut owners: Vec<(String, String)> = Vec::new();
    let mut note = |owner_key: &str| {
        if let Some((server, user)) = owner_key.split_once(SEP)
            && !server.is_empty()
            && !user.is_empty()
            && !owners.iter().any(|(s, u)| s == server && u == user)
        {
            owners.push((server.to_owned(), user.to_owned()));
        }
    };
    if let Some(live) = txn.get_json::<String>(QUEUE_OWNER)? {
        note(&live);
    }
    let prefix = format!("{QUEUE_SLOT_PREFIX}{SEP}");
    for key in txn.keys_with_prefix(&prefix)? {
        if let Some((owner_key, _part)) = key[prefix.len()..].rsplit_once(SEP) {
            note(owner_key);
        }
    }
    Ok(owners)
}

/// The owner key stamped on the live queue, if any.
fn live_owner(storage: &StateStorage) -> Result<Option<String>> {
    storage.load::<String>(QUEUE_OWNER)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::queue::{QueueManager, tests::make_test_song};

    fn storage() -> (StateStorage, tempfile::TempDir) {
        let temp = tempfile::TempDir::new().expect("temp dir");
        let storage = StateStorage::new(temp.path().join("slots.redb")).expect("storage");
        (storage, temp)
    }

    /// Save `ids` as the live queue, playing the first row.
    fn save_live_queue(storage: &StateStorage, ids: &[&str]) {
        let mut qm = QueueManager::new(storage.clone()).expect("queue manager");
        let songs = ids.iter().map(|id| make_test_song(id)).collect();
        let _ = qm.set_queue(songs, Some(0));
        qm.save_unsaved_now().expect("save the queue");
    }

    fn live_ids(storage: &StateStorage) -> Vec<String> {
        QueueManager::new(storage.clone())
            .expect("queue manager")
            .song_ids_snapshot()
    }

    fn record(id: &str) -> ActivePlaylistRecord {
        ActivePlaylistRecord {
            id: id.to_owned(),
            name: format!("Playlist {id}"),
            ..Default::default()
        }
    }

    fn local() -> QueueOwner {
        QueueOwner::new("http://localhost:4533", "foogs")
    }

    fn demo() -> QueueOwner {
        QueueOwner::new("https://demo.navidrome.org", "demo")
    }

    fn stamp(storage: &StateStorage, owner: &QueueOwner) {
        assert_eq!(
            claim(storage, owner, None, LegacyVerdict::Belongs).expect("claim"),
            QueueClaim::Kept
        );
    }

    /// A session's queue outlives it in memory (an iced task still holding
    /// the old backend). Once the teardown has retired that session's storage
    /// view, its late save fails instead of putting the old account's rows
    /// under the next account's keys.
    #[test]
    fn a_retired_sessions_late_queue_save_leaves_the_next_sessions_queue() {
        let (root, _dir) = storage();
        let old_view = root.session_view();
        let mut old_queue = QueueManager::new(old_view.clone()).expect("queue manager");
        let _ = old_queue.set_queue(vec![make_test_song("a1"), make_test_song("a2")], Some(0));
        old_queue.save_unsaved_now().expect("save the queue");
        stamp(&root, &local());

        // The switch: the old session is retired, the next one claims and
        // fills its own queue.
        old_view.retire();
        let next_view = root.session_view();
        claim(&next_view, &demo(), None, LegacyVerdict::Unknown).expect("claim");
        save_live_queue(&next_view, &["b1"]);

        // The old session's straggler lands now.
        let _ = old_queue.set_queue(vec![make_test_song("a3")], Some(0));
        assert!(
            old_queue.save_unsaved_now().is_err(),
            "the retired view refuses the save"
        );

        assert_eq!(live_ids(&root), vec!["b1"]);
    }

    /// The exact keys, since the waveform cache's directory names hash them:
    /// a change here orphans every cached envelope and parked queue.
    #[test]
    fn server_key_lowercases_scheme_and_host_and_drops_the_trailing_slash() {
        assert_eq!(
            server_key(" HTTP://Music.Example:4533/ "),
            "http://music.example:4533"
        );
        assert_eq!(
            server_key("https://example.org/Navidrome/"),
            "https://example.org/Navidrome"
        );
        assert_eq!(server_key("not a url/"), "not a url");
    }

    #[test]
    fn owner_normalizes_trailing_slash_host_case_and_username_case() {
        assert_eq!(
            QueueOwner::new("HTTP://LocalHost:4533/", "Foogs"),
            QueueOwner::new("http://localhost:4533", "foogs")
        );
        assert_ne!(local(), demo());
    }

    /// The bug: logging into another server showed the previous server's
    /// queue. Switching parks it and starts the new session empty;
    /// switching back brings it back, playlist context included.
    #[test]
    fn switching_servers_parks_the_queue_and_switching_back_restores_it() {
        let (storage, _temp) = storage();
        save_live_queue(&storage, &["l1", "l2"]);
        stamp(&storage, &local());

        let outcome = claim(
            &storage,
            &demo(),
            Some(record("pl-local")),
            LegacyVerdict::Unknown,
        )
        .expect("claim demo");
        assert_eq!(
            outcome,
            QueueClaim::Replaced {
                playlist: None,
                restored: false
            },
            "a first visit to the demo starts empty, with no Playing From"
        );
        assert!(live_ids(&storage).is_empty());

        save_live_queue(&storage, &["d1"]);
        let outcome = claim(
            &storage,
            &local(),
            Some(record("pl-demo")),
            LegacyVerdict::Unknown,
        )
        .expect("claim local");
        assert_eq!(
            outcome,
            QueueClaim::Replaced {
                playlist: Some(record("pl-local")),
                restored: true
            },
            "the local queue's Playing From comes back with it"
        );
        assert_eq!(live_ids(&storage), ["l1", "l2"]);

        let outcome = claim(
            &storage,
            &demo(),
            Some(record("pl-local")),
            LegacyVerdict::Unknown,
        )
        .expect("claim demo again");
        assert_eq!(
            outcome,
            QueueClaim::Replaced {
                playlist: Some(record("pl-demo")),
                restored: true
            }
        );
        assert_eq!(live_ids(&storage), ["d1"]);
    }

    /// The library selection belongs to the session like the queue: one
    /// global copy scoped the next server to a library id both happened to
    /// have, or was pruned away by it and lost on the way back.
    #[test]
    fn switching_servers_parks_the_library_selection_too() {
        use std::collections::HashSet;
        let selection = |storage: &StateStorage| {
            storage
                .load_binary::<HashSet<i32>>(ACTIVE_LIBRARY_IDS)
                .expect("load")
        };
        let (storage, _temp) = storage();
        stamp(&storage, &local());
        storage
            .save_binary(ACTIVE_LIBRARY_IDS, &HashSet::from([2]))
            .expect("save");

        claim(&storage, &demo(), None, LegacyVerdict::Unknown).expect("claim demo");
        assert_eq!(selection(&storage), None, "the demo starts unfiltered");
        storage
            .save_binary(ACTIVE_LIBRARY_IDS, &HashSet::from([7]))
            .expect("save");

        claim(&storage, &local(), None, LegacyVerdict::Unknown).expect("claim local");
        assert_eq!(selection(&storage), Some(HashSet::from([2])));

        claim(&storage, &demo(), None, LegacyVerdict::Unknown).expect("claim demo again");
        assert_eq!(selection(&storage), Some(HashSet::from([7])));
    }

    #[test]
    fn the_same_session_keeps_its_queue() {
        let (storage, _temp) = storage();
        save_live_queue(&storage, &["l1"]);
        stamp(&storage, &local());

        let outcome = claim(
            &storage,
            &local(),
            Some(record("pl")),
            LegacyVerdict::Foreign,
        )
        .expect("claim");
        assert_eq!(
            outcome,
            QueueClaim::Kept,
            "a stamped queue never needs a verdict"
        );
        assert_eq!(live_ids(&storage), ["l1"]);
    }

    #[test]
    fn an_unowned_queue_whose_songs_exist_here_is_kept_and_stamped() {
        let (storage, _temp) = storage();
        save_live_queue(&storage, &["l1"]);
        assert_eq!(
            legacy_sample(&storage).expect("sample"),
            LegacySample::Ask(vec!["l1".to_owned()])
        );

        assert_eq!(
            claim(&storage, &local(), None, LegacyVerdict::Belongs).expect("claim"),
            QueueClaim::Kept
        );
        assert_eq!(live_ids(&storage), ["l1"]);
        assert_eq!(
            legacy_sample(&storage).expect("sample"),
            LegacySample::Owned,
            "stamped: never asked again"
        );
    }

    /// The owner's install today: the demo server's queue sits unowned in
    /// the live keys while they log into localhost.
    #[test]
    fn an_unowned_queue_from_another_server_is_dropped() {
        let (storage, _temp) = storage();
        save_live_queue(&storage, &["d1", "d2"]);

        let outcome = claim(
            &storage,
            &local(),
            Some(record("pl-demo")),
            LegacyVerdict::Foreign,
        )
        .expect("claim");
        assert_eq!(
            outcome,
            QueueClaim::Replaced {
                playlist: None,
                restored: false
            }
        );
        assert!(live_ids(&storage).is_empty());
        assert_eq!(
            legacy_sample(&storage).expect("sample"),
            LegacySample::Owned
        );
    }

    #[test]
    fn an_unowned_queue_the_server_could_not_judge_is_left_alone() {
        let (storage, _temp) = storage();
        save_live_queue(&storage, &["x1"]);

        assert_eq!(
            claim(&storage, &local(), None, LegacyVerdict::Unknown).expect("claim"),
            QueueClaim::Kept
        );
        assert_eq!(live_ids(&storage), ["x1"]);
        assert_eq!(
            legacy_sample(&storage).expect("sample"),
            LegacySample::Ask(vec!["x1".to_owned()]),
            "still unowned, so the next login asks again"
        );
    }

    #[test]
    fn the_sample_names_the_playing_row_then_the_first_row() {
        let (storage, _temp) = storage();
        let mut qm = QueueManager::new(storage.clone()).expect("queue manager");
        let songs = ["a", "b", "c"]
            .iter()
            .map(|id| make_test_song(id))
            .collect();
        let _ = qm.set_queue(songs, Some(2));
        qm.save_unsaved_now().expect("save the queue");

        assert_eq!(
            legacy_sample(&storage).expect("sample"),
            LegacySample::Ask(vec!["c".to_owned(), "a".to_owned()])
        );
    }

    #[test]
    fn an_unowned_empty_queue_needs_no_question() {
        let (storage, _temp) = storage();
        assert_eq!(
            legacy_sample(&storage).expect("sample"),
            LegacySample::Empty
        );
    }

    /// Replace the live song list with bytes no build can decode, as a blob
    /// from a newer nokkvi reads to an older one. Returns the raw order and
    /// song blobs as they now stand.
    fn break_the_song_list(storage: &StateStorage, marker: u8) -> (Vec<u8>, Vec<u8>) {
        let broken = vec![0xFF, marker, 0xFF, 0xFF];
        storage
            .save_binary_batch(&[(KEY_QUEUE_SONGS, &broken)])
            .expect("break the pool");
        let order = storage
            .load_raw(KEY_QUEUE_ORDER)
            .expect("read")
            .expect("order");
        (order, broken)
    }

    fn kept(storage: &StateStorage, owner: &str, part: SlotPart) -> Option<Vec<u8>> {
        storage
            .load_raw(&unreadable_key(owner, part))
            .expect("read")
    }

    /// The bug: an unreadable song list read as "no songs", so every row was
    /// pruned and the empty queue saved over both blobs at once.
    #[test]
    fn an_unreadable_song_list_is_kept_and_the_user_is_told_once() {
        let (storage, _temp) = storage();
        save_live_queue(&storage, &["l1", "l2"]);
        stamp(&storage, &local());
        let (order, songs) = break_the_song_list(&storage, 1);

        assert!(live_ids(&storage).is_empty(), "nothing to play from it");

        let owner = local().key().to_owned();
        assert_eq!(kept(&storage, &owner, SlotPart::Order), Some(order));
        assert_eq!(kept(&storage, &owner, SlotPart::Songs), Some(songs));
        let notices = crate::services::unreadable::take_notices(&storage);
        assert_eq!(notices.len(), 1, "{notices:?}");
        assert!(
            notices[0].contains("queue of foogs@localhost:4533,"),
            "names whose queue, the way the account list does: {notices:?}"
        );

        assert!(live_ids(&storage).is_empty());
        assert!(
            crate::services::unreadable::take_notices(&storage).is_empty(),
            "the empty queue reads fine: nothing more to tell"
        );
    }

    /// The order blob is what names the rows: unreadable, the next save
    /// wrote over it and the song list was an orphan.
    #[test]
    fn an_unreadable_order_is_kept_too() {
        let (storage, _temp) = storage();
        save_live_queue(&storage, &["l1"]);
        let songs = storage.load_raw(KEY_QUEUE_SONGS).expect("read");
        storage
            .save_binary_batch(&[(KEY_QUEUE_ORDER, &[0xFF, 0xFF, 0xFF])])
            .expect("break the order");

        assert!(live_ids(&storage).is_empty());

        assert_eq!(
            kept(&storage, "", SlotPart::Order),
            Some(vec![0xFF, 0xFF, 0xFF]),
            "a queue with no owner stamp is kept under the empty one"
        );
        assert_eq!(kept(&storage, "", SlotPart::Songs), songs);
        assert_eq!(crate::services::unreadable::take_notices(&storage).len(), 1);
    }

    /// What breaks one account's queue breaks every parked one the same way:
    /// the second must not land on the first's copy.
    #[test]
    fn each_accounts_unreadable_queue_is_kept_apart() {
        let (storage, _temp) = storage();
        save_live_queue(&storage, &["l1"]);
        stamp(&storage, &local());
        break_the_song_list(&storage, 1);
        claim(&storage, &demo(), None, LegacyVerdict::Unknown).expect("claim demo");
        save_live_queue(&storage, &["d1"]);
        break_the_song_list(&storage, 2);

        assert!(live_ids(&storage).is_empty(), "the demo's");
        claim(&storage, &local(), None, LegacyVerdict::Unknown).expect("claim local");
        assert!(live_ids(&storage).is_empty(), "the local one's");

        let marker =
            |owner: &QueueOwner| kept(&storage, owner.key(), SlotPart::Songs).map(|bytes| bytes[1]);
        assert_eq!(marker(&local()), Some(1));
        assert_eq!(marker(&demo()), Some(2));
        assert_eq!(crate::services::unreadable::take_notices(&storage).len(), 2);
    }

    /// With no copy made, the original is the only one: it stays where it is.
    #[test]
    fn an_unreadable_queue_that_could_not_be_copied_is_left_alone() {
        let (storage, _temp) = storage();
        save_live_queue(&storage, &["l1"]);
        let (order, songs) = break_the_song_list(&storage, 1);

        // The rescue copy is the first write, and only it fails: a save of the
        // empty queue behind it would go through, over the one original.
        storage.fail_these_writes_for_test(0..1);
        let queue = QueueManager::new(storage.clone()).expect("queue manager");

        assert!(queue.is_queue_empty());
        assert_eq!(kept(&storage, "", SlotPart::Order), None, "no copy");
        assert_eq!(
            storage.load_raw(KEY_QUEUE_ORDER).expect("read"),
            Some(order)
        );
        assert_eq!(
            storage.load_raw(KEY_QUEUE_SONGS).expect("read"),
            Some(songs)
        );
    }
}
