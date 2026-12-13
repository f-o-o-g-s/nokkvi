//! Queue service — playback queue state and UI projection
//!
//! `QueueService` wraps `QueueManager` with reactive properties and transforms
//! raw `Song` data into `QueueSongUIViewData` for the view layer.

use std::sync::Arc;

use anyhow::Result;
use tokio::sync::Mutex;

use crate::{
    backend::auth::AuthGateway,
    services::queue::QueueManager,
    types::{
        NextTrackResetEffect,
        queue_sort_mode::QueueSortFields,
        reactive::{ReactiveInt, ReactiveVecProperty},
        song::{Song, SongCover},
        stream_quality::{SharedStreamQuality, StreamQuality},
    },
    utils::artwork_url,
};

/// UI-specific view data for queue songs
/// UI-projected data
#[derive(Debug, Clone)]
pub struct QueueSongUIViewData {
    pub id: String,
    /// Per-row identifier handed out by `QueueManager` at insertion time.
    /// Two rows sharing the same `id` (a song queued twice) carry distinct
    /// `entry_id`s, so the view can echo a single row back on right-click
    /// "Remove from queue" without taking the other duplicate with it.
    /// Runtime-only — not persisted, regenerated on every load.
    pub entry_id: u64,
    pub track_number: i32,
    pub title: String,
    pub artist: String,
    pub artist_id: String,
    pub album: String,
    pub album_id: String,
    /// The `mf-<id>` key of the art in the song's own file
    /// ([`SongCover::own_cover`]); `None` when it has none. Not persisted.
    pub own_cover: Option<String>,
    pub artwork_url: String,
    /// Per-song `updated_at` (Subsonic per-mediafile timestamp), copied from
    /// `Song.updated_at`. It is NOT an album cover version. The passive queue
    /// mini-thumbnail prefetch deliberately discards it for the album_id-keyed
    /// dedup gate — a per-song value oscillates across one album's tracks and
    /// re-fetches every tick — so the UI feeds a constant `None` there instead
    /// (`update::components::passive_artwork_version`).
    pub updated_at: Option<String>,
    pub duration: String,
    pub duration_seconds: u32, // For sorting
    pub genre: String,         // For sorting/display
    pub starred: bool,
    pub rating: Option<u32>,
    pub play_count: Option<u32>, // For Most Played sort
    /// Pre-lowercased search index — see `crate::utils::search::Searchable`.
    pub searchable_lower: String,
    /// Whether Autoplay added this row (`QueueManager::is_autoplay_entry`).
    /// Runtime-only, like `entry_id`; always false outside the live queue.
    pub autoplay: bool,
}

impl SongCover for QueueSongUIViewData {
    fn own_cover(&self) -> Option<&str> {
        self.own_cover.as_deref()
    }

    fn album_cover(&self) -> Option<&str> {
        Some(&self.album_id)
    }
}

impl crate::backend::Starable for QueueSongUIViewData {
    fn entity_id(&self) -> &str {
        &self.id
    }
    fn set_starred(&mut self, starred: bool) {
        self.starred = starred;
    }
    fn display_label(&self) -> String {
        format!("{} - {}", self.title, self.artist)
    }
}

impl crate::backend::Ratable for QueueSongUIViewData {
    fn entity_id(&self) -> &str {
        &self.id
    }
    fn set_rating(&mut self, rating: Option<u32>) {
        self.rating = rating;
    }
    fn display_label(&self) -> String {
        format!("{} - {}", self.title, self.artist)
    }
}

impl crate::backend::PlayCountable for QueueSongUIViewData {
    fn entity_id(&self) -> &str {
        &self.id
    }
    fn play_count(&self) -> Option<u32> {
        self.play_count
    }
    fn set_play_count(&mut self, count: Option<u32>) {
        self.play_count = count;
    }
    fn display_label(&self) -> String {
        format!("{} - {}", self.title, self.artist)
    }
}

impl crate::utils::search::Searchable for QueueSongUIViewData {
    fn matches_query(&self, query_lower: &str) -> bool {
        self.searchable_lower.contains(query_lower)
    }
}

/// Build a single [`QueueSongUIViewData`] row from a [`Song`].
///
/// Shared by the live-queue projection ([`QueueService::transform_songs_from_pool`])
/// and the playlist editor's buffer load
/// ([`crate::backend::AppService::resolve_playlist_for_editor`]) so both produce
/// identical rows. The caller supplies `entry_id`: the queue uses
/// manager-assigned ids; the editor uses the row's buffer index. `autoplay`
/// marks a queue row Autoplay added (false for the editor).
pub fn build_queue_song_ui_view_data(
    song: &Song,
    index: usize,
    entry_id: u64,
    autoplay: bool,
    server_url: &str,
    subsonic_credential: &str,
) -> QueueSongUIViewData {
    let genre = song.genre.clone().unwrap_or_default();
    let searchable_lower = crate::utils::search::build_searchable_lower(&[
        &song.title,
        &song.artist,
        &song.album,
        &genre,
    ]);
    QueueSongUIViewData {
        id: song.id.clone(),
        entry_id,
        track_number: (index + 1) as i32,
        title: song.title.clone(),
        artist: song.artist.clone(),
        artist_id: song.artist_id.clone().unwrap_or_default(),
        album: song.album.clone(),
        album_id: song.album_id.clone().unwrap_or_default(),
        own_cover: song.own_cover().map(str::to_string),
        artwork_url: artwork_url::build_song_artwork_url(song, server_url, subsonic_credential),
        updated_at: song.updated_at.clone(),
        duration: crate::utils::formatters::format_duration(song.duration),
        duration_seconds: song.duration,
        genre,
        starred: song.starred,
        rating: song.rating,
        play_count: song.play_count,
        searchable_lower,
        autoplay,
    }
}

// The two sides of a queue sort: the backend keys its rows by their pooled
// `Song`, the UI by the rows the projection above built from that song. Each
// reads what the projection copies (a missing genre as "", a missing rating
// or play count as 0), so both put every row in the same place.
// `sort_queue_orders_rows_like_the_ui` pins the pair together.
impl QueueSortFields for Song {
    fn sort_title(&self) -> &str {
        &self.title
    }
    fn sort_artist(&self) -> &str {
        &self.artist
    }
    fn sort_album(&self) -> &str {
        &self.album
    }
    fn sort_genre(&self) -> &str {
        self.genre.as_deref().unwrap_or_default()
    }
    fn sort_duration_seconds(&self) -> u32 {
        self.duration
    }
    fn sort_rating(&self) -> u32 {
        self.rating.unwrap_or(0)
    }
    fn sort_play_count(&self) -> u32 {
        self.play_count.unwrap_or(0)
    }
}

impl QueueSortFields for QueueSongUIViewData {
    fn sort_title(&self) -> &str {
        &self.title
    }
    fn sort_artist(&self) -> &str {
        &self.artist
    }
    fn sort_album(&self) -> &str {
        &self.album
    }
    fn sort_genre(&self) -> &str {
        &self.genre
    }
    fn sort_duration_seconds(&self) -> u32 {
        self.duration_seconds
    }
    fn sort_rating(&self) -> u32 {
        self.rating.unwrap_or(0)
    }
    fn sort_play_count(&self) -> u32 {
        self.play_count.unwrap_or(0)
    }
}

#[derive(Clone)]
pub struct QueueService {
    // Queue manager for playback queue state
    queue_manager: Arc<Mutex<QueueManager>>,

    // Reactive properties for Views to bind to
    pub songs: ReactiveVecProperty<QueueSongUIViewData>,
    pub current_index: ReactiveInt,
    pub total_count: ReactiveInt,

    // Dependencies
    auth_gateway: Arc<Mutex<Option<AuthGateway>>>,

    /// The Streaming Quality setting every [`Self::stream_session`] takes a
    /// snapshot of. Seeded from the settings at construction; the UI pushes
    /// each later change through [`Self::set_stream_quality`].
    stream_quality: Arc<SharedStreamQuality>,
}

impl QueueService {
    pub fn new(
        auth_gateway: AuthGateway,
        storage: crate::services::state_storage::StateStorage,
        stream_quality: StreamQuality,
    ) -> Result<Self> {
        let queue_manager = QueueManager::new(storage)?;
        Ok(Self {
            queue_manager: Arc::new(Mutex::new(queue_manager)),
            songs: ReactiveVecProperty::new(),
            current_index: ReactiveInt::new(0),
            total_count: ReactiveInt::new(0),
            auth_gateway: Arc::new(Mutex::new(Some(auth_gateway))),
            stream_quality: Arc::new(SharedStreamQuality::new(stream_quality)),
        })
    }

    /// Put the Streaming Quality setting in force for every stream URL built
    /// from now on. The playing song keeps the stream it has. The returned
    /// effect resets the prepared next track only when the setting really
    /// changed, so the next song opens with the new params; an unchanged push
    /// (every other settings save re-pushes it) leaves the prepared track
    /// alone.
    /// The Streaming Quality now in force. A path that took its
    /// [`Self::stream_session`] before locking the engine re-stamps the
    /// session with this under the lock, where a settings push can't land
    /// in between.
    pub fn stream_quality(&self) -> StreamQuality {
        self.stream_quality.get()
    }

    pub fn set_stream_quality(&self, quality: StreamQuality) -> NextTrackResetEffect {
        // Stored before the caller applies the reset: a gapless prep takes its
        // ticket (the next-track epoch) before it reads the session, so one
        // whose ticket outlives this reset is refused at its store, and one
        // that takes its ticket after the reset reads the new quality.
        let changed = self.stream_quality.replace(quality);
        if changed {
            tracing::info!(
                format = %quality.format,
                max_bitrate_kbps = quality.max_bitrate.kbps(),
                "Streaming Quality changed; it applies from the next song"
            );
        }
        NextTrackResetEffect::new().only_if(changed)
    }

    /// Re-read the queue from storage after a login claimed another session's
    /// queue (see [`crate::services::queue::slots`]), and refresh the
    /// reactive properties from it.
    pub async fn reload_from_storage(&self) {
        let mut queue_manager = self.queue_manager.lock().await;
        queue_manager.reload();
        self.refresh_from_locked_manager(&queue_manager).await;
    }

    /// Initialize the viewmodel by loading persisted queue data into reactive properties
    pub async fn initialize(&self) {
        let queue_manager = self.queue_manager.lock().await;
        self.refresh_from_locked_manager(&queue_manager).await;
    }

    /// Get songs UI data (reactive property)
    pub fn get_songs(&self) -> Vec<QueueSongUIViewData> {
        self.songs.get()
    }

    /// Add songs the user queued: at the end, or ahead of the pending
    /// Autoplay rows at the tail ([`QueueManager::enqueue_songs`]). Returns a
    /// [`NextTrackResetEffect`] obligation — the audio engine's prepared
    /// gapless decoder is stale once the queue changes, and the caller must
    /// dispatch the effect against the engine.
    pub async fn add_songs(&self, songs: Vec<Song>) -> NextTrackResetEffect {
        self.enqueue_songs(songs).await.effect
    }

    /// [`Self::add_songs`], also handing back the first new row's
    /// `entry_id` (Append and Play plays it).
    pub async fn enqueue_songs(&self, songs: Vec<Song>) -> crate::services::queue::UserAppend {
        let mut queue_manager = self.queue_manager.lock().await;
        let outcome = queue_manager.enqueue_songs(songs);
        self.refresh_from_locked_manager(&queue_manager).await;
        outcome
    }

    /// Remove the Autoplay rows that have not played yet
    /// ([`QueueManager::clear_pending_autoplay`]) under one hold of the queue
    /// lock. Returns the removed `entry_id`s plus the
    /// [`NextTrackResetEffect`] obligation — see [`Self::add_songs`].
    pub async fn clear_pending_autoplay(&self) -> (Vec<u64>, NextTrackResetEffect) {
        let mut qm = self.queue_manager.lock().await;
        let (removed, effect) = qm.clear_pending_autoplay();
        if !removed.is_empty() {
            self.refresh_from_locked_manager(&qm).await;
        }
        (removed, effect)
    }

    /// Set the queue (replace all songs). Returns a [`NextTrackResetEffect`]
    /// obligation — see [`Self::add_songs`].
    pub async fn set_queue(
        &self,
        songs: Vec<Song>,
        current_index: Option<usize>,
    ) -> NextTrackResetEffect {
        let mut queue_manager = self.queue_manager.lock().await;
        let effect = queue_manager.set_queue(songs, current_index);
        self.refresh_from_locked_manager(&queue_manager).await;
        effect
    }

    /// The session queue songs stream from, or `None` while there is no
    /// server to stream from (see [`StreamSession`]).
    ///
    /// [`StreamSession`]: crate::services::playback::StreamSession
    pub async fn stream_session(&self) -> Option<crate::services::playback::StreamSession> {
        let (server_url, credential) = self.get_server_config().await;
        crate::services::playback::StreamSession::new(server_url, credential)
            .map(|session| session.with_quality(self.stream_quality.get()))
    }

    /// Helper to get server URL and credential
    pub async fn get_server_config(&self) -> (String, String) {
        let auth_guard = self.auth_gateway.lock().await;
        if let Some(auth) = auth_guard.as_ref() {
            auth.server_config().await
        } else {
            (String::new(), String::new())
        }
    }

    /// Transform songs for UI directly from pool references (no intermediate clone).
    ///
    /// Iterates the queue's ordered IDs, looks up each song from the pool,
    /// and builds `QueueSongUIViewData` from the `&Song` reference.
    fn transform_songs_from_pool(
        qm: &QueueManager,
        server_url: &str,
        subsonic_credential: &str,
    ) -> Vec<QueueSongUIViewData> {
        qm.rows()
            .iter()
            .enumerate()
            .filter_map(|(index, row)| {
                let song = qm.get_song(&row.song_id)?;
                Some(build_queue_song_ui_view_data(
                    song,
                    index,
                    row.entry_id,
                    qm.is_autoplay_entry(row.entry_id),
                    server_url,
                    subsonic_credential,
                ))
            })
            .collect()
    }

    /// Get reference to QueueManager (for PlaybackController)
    pub fn queue_manager(&self) -> Arc<Mutex<QueueManager>> {
        self.queue_manager.clone()
    }

    /// Move a queue item from one position to another (drag-and-drop reorder).
    /// Returns a [`NextTrackResetEffect`] obligation — see [`Self::add_songs`].
    pub async fn move_item(&self, from: usize, to: usize) -> NextTrackResetEffect {
        let mut qm = self.queue_manager.lock().await;
        let effect = qm.move_item(from, to);
        self.refresh_from_locked_manager(&qm).await;
        effect
    }

    /// Multi-row reorder addressed by per-row `entry_id`s. Drift-immune
    /// across the UI's optimistic-mutation window — see
    /// [`crate::services::queue::QueueManager::move_batch_by_entry_ids`]
    /// for the resolution contract.
    ///
    /// Returns a [`NextTrackResetEffect`] obligation — see [`Self::add_songs`].
    pub async fn move_batch_by_entry_ids(
        &self,
        entry_ids: &[u64],
        target: crate::types::queue::MoveBatchTarget,
    ) -> NextTrackResetEffect {
        let mut qm = self.queue_manager.lock().await;
        let effect = qm.move_batch_by_entry_ids(entry_ids, target);
        self.refresh_from_locked_manager(&qm).await;
        effect
    }

    /// Remove a song from the queue by index. Returns a [`NextTrackResetEffect`]
    /// obligation — see [`Self::add_songs`].
    pub async fn remove_song(&self, index: usize) -> NextTrackResetEffect {
        let mut qm = self.queue_manager.lock().await;
        let effect = qm.remove_song(index);
        self.refresh_from_locked_manager(&qm).await;
        effect
    }

    /// Remove a batch of queue rows by per-row `entry_id`. Drift-immune *and*
    /// duplicate-aware: two rows sharing the same song_id carry distinct
    /// `entry_id`s, so right-click "Remove from queue" can target a single
    /// duplicate without taking the other with it.
    ///
    /// The "drop every row matching this song_id" variant lives on the
    /// inner [`QueueManager::remove_songs_by_ids`] primitive; no async
    /// wrapper is exposed because the UI layer never wants that contract.
    ///
    /// Returns a [`NextTrackResetEffect`] obligation — see [`Self::add_songs`].
    pub async fn remove_entries_by_ids(&self, entry_ids: &[u64]) -> NextTrackResetEffect {
        let mut qm = self.queue_manager.lock().await;
        let effect = qm.remove_entries_by_ids(entry_ids);
        self.refresh_from_locked_manager(&qm).await;
        effect
    }

    /// Remove Duplicates under one hold of the queue lock: decide the rows
    /// from the live play cursor and drop them
    /// ([`QueueManager::remove_duplicates`]). Returns the dropped `entry_id`s
    /// plus the [`NextTrackResetEffect`] obligation — see [`Self::add_songs`].
    pub async fn remove_duplicates(&self) -> (Vec<u64>, NextTrackResetEffect) {
        let mut qm = self.queue_manager.lock().await;
        let (dropped, effect) = qm.remove_duplicates();
        if !dropped.is_empty() {
            self.refresh_from_locked_manager(&qm).await;
        }
        (dropped, effect)
    }

    /// Keep the playing row, drop the rest and append `songs` behind it, all
    /// under one hold of the queue lock
    /// ([`QueueManager::keep_current_and_append`]). The caller applies the
    /// outcome's [`NextTrackResetEffect`].
    pub async fn keep_current_and_append(
        &self,
        songs: Vec<Song>,
    ) -> crate::services::queue::KeepCurrentAppend {
        let mut qm = self.queue_manager.lock().await;
        let outcome = qm.keep_current_and_append(songs);
        if matches!(
            outcome,
            crate::services::queue::KeepCurrentAppend::Appended { added, .. } if added > 0
        ) {
            self.refresh_from_locked_manager(&qm).await;
        }
        outcome
    }

    /// Insert songs at a specific position in the queue (cross-pane drag drop).
    /// Returns a [`NextTrackResetEffect`] obligation — see [`Self::add_songs`].
    pub async fn insert_songs_at(&self, index: usize, songs: Vec<Song>) -> NextTrackResetEffect {
        let mut queue_manager = self.queue_manager.lock().await;
        let effect = queue_manager.insert_songs_at(index, songs);
        self.refresh_from_locked_manager(&queue_manager).await;
        effect
    }

    /// Get the current playing index
    pub async fn current_index(&self) -> Option<usize> {
        let qm = self.queue_manager.lock().await;
        qm.current_index()
    }

    /// Refresh reactive properties from current queue state.
    ///
    /// Used when the queue is mutated through `QueueManager` directly (e.g.,
    /// consume mode advancing the playhead) without going through one of the
    /// `QueueService` mutators. Acquires the queue lock and delegates to the
    /// canonical projection step.
    pub async fn refresh_from_queue(&self) {
        let queue_manager = self.queue_manager.lock().await;
        self.refresh_from_locked_manager(&queue_manager).await;
    }

    /// Canonical projection step: read queue state and set all three
    /// reactives (`songs`, `current_index`, `total_count`) atomically given
    /// an already-held queue lock.
    ///
    /// All six mutators (`set_queue`, `add_songs`, `insert_songs_at`,
    /// `move_item`, `remove_song`, `remove_entries_by_ids`) — plus
    /// `refresh_from_queue` for direct projection — acquire the queue lock
    /// once, mutate (or skip mutation), then call this method to project,
    /// so a concurrent task cannot mutate the queue between the mutation
    /// and the projection. Closes the 1-tick projection race the previous
    /// unlock-then-relock pattern allowed.
    ///
    /// Lock order: caller already holds `queue_manager`; this method then
    /// acquires `auth_gateway` via `get_server_config()`. The same order is
    /// established codebase-wide — do not invert.
    pub(crate) async fn refresh_from_locked_manager(&self, qm: &QueueManager) {
        let (server_url, subsonic_credential) = self.get_server_config().await;
        let ui_data = Self::transform_songs_from_pool(qm, &server_url, &subsonic_credential);
        let song_count = ui_data.len();
        self.songs.set(ui_data);

        let current_index = qm.current_index().unwrap_or(0) as i32;
        self.current_index.set(current_index);
        self.total_count.set(song_count as i32);

        tracing::trace!(
            "🔄 QueueService refreshed: {} songs, current_index: {}",
            song_count,
            current_index
        );
    }
}

#[cfg(test)]
mod tests {
    use tempfile::TempDir;

    use super::*;
    use crate::{
        backend::auth::AuthGateway, services::state_storage::StateStorage, types::song::Song,
    };

    /// Construct a `QueueService` backed by tempfile storage and an empty
    /// `AuthGateway`. Mirrors the fixture in `queue_orchestrator.rs::tests`.
    fn make_service() -> (QueueService, TempDir) {
        let temp = TempDir::new().expect("temp dir");
        let storage = StateStorage::new(temp.path().join("queue.redb")).expect("storage");
        let auth = AuthGateway::new().expect("auth gateway");
        let service =
            QueueService::new(auth, storage, StreamQuality::default()).expect("queue service");
        (service, temp)
    }

    fn make_songs(ids: &[&str]) -> Vec<Song> {
        ids.iter()
            .map(|id| Song::test_default(id, &format!("Song {id}")))
            .collect()
    }

    #[test]
    fn build_row_carries_the_songs_own_cover() {
        use crate::types::player_settings::TrackArtwork;

        let own = Song {
            cover_art: Some("mf-s7".to_string()),
            album_id: Some("a7".to_string()),
            ..Song::test_default("s7", "Own")
        };
        let row = build_queue_song_ui_view_data(&own, 0, 1, false, "http://server", "cred");
        assert_eq!(row.own_cover.as_deref(), Some("mf-s7"));
        assert_eq!(row.cover_key(TrackArtwork::OwnCover), Some("mf-s7"));
        assert_eq!(row.cover_key(TrackArtwork::AlbumCover), Some("a7"));
        // The row's thumbnail URL stays the album's (the playlist strip
        // quad reuses it under the album id).
        assert!(row.artwork_url.contains("id=al-a7"), "{}", row.artwork_url);

        let bare = Song {
            album_id: Some("a7".to_string()),
            ..Song::test_default("s8", "Bare")
        };
        let row = build_queue_song_ui_view_data(&bare, 0, 2, false, "http://server", "cred");
        assert_eq!(row.own_cover, None);
        assert_eq!(row.cover_key(TrackArtwork::OwnCover), Some("a7"));
    }

    #[test]
    fn build_row_maps_song_fields_and_supplied_entry_id() {
        let song = Song::test_default("s7", "Hello World");
        let row = build_queue_song_ui_view_data(&song, 4, 99, false, "http://server", "cred");

        assert_eq!(row.id, "s7");
        // entry_id is caller-supplied (editor uses buffer index), not derived.
        assert_eq!(row.entry_id, 99);
        // track_number is 1-based on the row's position.
        assert_eq!(row.track_number, 5);
        assert_eq!(row.title, "Hello World");
        assert_eq!(row.duration_seconds, song.duration);
        // searchable index is pre-lowercased.
        assert!(row.searchable_lower.contains("hello world"));
    }

    /// `add_songs` must update `total_count` to match the new queue length,
    /// not leave it stale until the next full refresh.
    #[tokio::test(flavor = "current_thread")]
    async fn add_songs_updates_total_count() {
        let (service, _temp) = make_service();
        let _ = service.set_queue(make_songs(&["a", "b"]), Some(0)).await;
        assert_eq!(service.total_count.get(), 2);

        let _ = service.add_songs(make_songs(&["c", "d", "e"])).await;

        assert_eq!(
            service.total_count.get(),
            5,
            "add_songs must update total_count to match the new queue length"
        );
        assert_eq!(service.songs.get().len(), 5);
    }

    /// `add_songs` must not disturb `current_index` — appended songs land
    /// after the playhead, so the playing position is unchanged.
    #[tokio::test(flavor = "current_thread")]
    async fn add_songs_preserves_current_index() {
        let (service, _temp) = make_service();
        let _ = service
            .set_queue(make_songs(&["a", "b", "c", "d"]), Some(2))
            .await;
        assert_eq!(service.current_index.get(), 2);

        let _ = service.add_songs(make_songs(&["x", "y"])).await;

        assert_eq!(
            service.current_index.get(),
            2,
            "add_songs must not shift current_index"
        );
    }

    /// `insert_songs_at` must update `total_count` to match the new queue length.
    #[tokio::test(flavor = "current_thread")]
    async fn insert_songs_at_updates_total_count() {
        let (service, _temp) = make_service();
        let _ = service
            .set_queue(make_songs(&["a", "b", "c"]), Some(0))
            .await;
        assert_eq!(service.total_count.get(), 3);

        let _ = service.insert_songs_at(1, make_songs(&["x", "y"])).await;

        assert_eq!(
            service.total_count.get(),
            5,
            "insert_songs_at must update total_count to match the new queue length"
        );
        assert_eq!(service.songs.get().len(), 5);
    }

    /// `insert_songs_at` before the playhead must shift `current_index` forward
    /// to keep tracking the same playing song — mirroring
    /// `QueueManager::insert_songs_at`'s contract.
    #[tokio::test(flavor = "current_thread")]
    async fn insert_songs_at_before_current_shifts_index() {
        let (service, _temp) = make_service();
        let _ = service
            .set_queue(make_songs(&["a", "b", "c", "d"]), Some(3))
            .await;
        assert_eq!(service.current_index.get(), 3);

        let _ = service.insert_songs_at(1, make_songs(&["x", "y"])).await;

        assert_eq!(
            service.current_index.get(),
            5,
            "inserting before the playhead must shift current_index forward by the insert count"
        );
    }

    /// `insert_songs_at` after the playhead must leave `current_index` alone.
    #[tokio::test(flavor = "current_thread")]
    async fn insert_songs_at_after_current_preserves_index() {
        let (service, _temp) = make_service();
        let _ = service
            .set_queue(make_songs(&["a", "b", "c"]), Some(1))
            .await;
        assert_eq!(service.current_index.get(), 1);

        let _ = service.insert_songs_at(3, make_songs(&["x"])).await;

        assert_eq!(
            service.current_index.get(),
            1,
            "inserting after the playhead must not shift current_index"
        );
    }

    /// `set_queue` continues to set all three reactives atomically (regression
    /// guard for the projection-after-mutation refactor).
    #[tokio::test(flavor = "current_thread")]
    async fn set_queue_sets_all_three_reactives() {
        let (service, _temp) = make_service();
        let _ = service
            .set_queue(make_songs(&["a", "b", "c"]), Some(1))
            .await;

        assert_eq!(service.songs.get().len(), 3);
        assert_eq!(service.current_index.get(), 1);
        assert_eq!(service.total_count.get(), 3);
    }

    /// `refresh_from_queue` continues to set all three reactives atomically
    /// (regression guard — `refresh_from_queue` becomes a thin wrapper around
    /// the canonical projection step).
    #[tokio::test(flavor = "current_thread")]
    async fn refresh_from_queue_sets_all_three_reactives() {
        let (service, _temp) = make_service();
        let _ = service.set_queue(make_songs(&["a", "b"]), Some(0)).await;

        // Sanity: refresh after a mutation leaves the projection consistent.
        service.refresh_from_queue().await;

        assert_eq!(service.songs.get().len(), 2);
        assert_eq!(service.current_index.get(), 0);
        assert_eq!(service.total_count.get(), 2);
    }

    /// `remove_song` must project all three reactives atomically — closing
    /// the gap left after Tier 0 #0.4 fixed only the append/insert/set
    /// mutators. Removing before the playhead shifts `current_index` back to
    /// keep tracking the playing song, per `QueueManager::remove_song`'s
    /// contract.
    #[tokio::test(flavor = "current_thread")]
    async fn remove_song_projects_reactives_after_mutation() {
        let (service, _temp) = make_service();
        let _ = service
            .set_queue(make_songs(&["a", "b", "c", "d"]), Some(2))
            .await;
        assert_eq!(service.total_count.get(), 4);
        assert_eq!(service.current_index.get(), 2);

        let _ = service.remove_song(0).await;

        assert_eq!(
            service.total_count.get(),
            3,
            "remove_song must update total_count to reflect the shorter queue"
        );
        assert_eq!(
            service.current_index.get(),
            1,
            "removing before the playhead must shift current_index back by one"
        );
        assert_eq!(service.songs.get().len(), 3);
    }

    /// `remove_entries_by_ids` must project all three reactives atomically.
    /// Removing two rows before the playhead shifts `current_index` back by
    /// the count actually removed.
    #[tokio::test(flavor = "current_thread")]
    async fn remove_entries_by_ids_projects_reactives_after_mutation() {
        let (service, _temp) = make_service();
        let _ = service
            .set_queue(make_songs(&["a", "b", "c", "d", "e"]), Some(3))
            .await;
        assert_eq!(service.total_count.get(), 5);
        assert_eq!(service.current_index.get(), 3);

        // Snapshot the entry_ids of the first two rows so we can target
        // them through the entry-id API.
        let qm_arc = service.queue_manager();
        let first_two_entry_ids: Vec<u64> = {
            let qm = qm_arc.lock().await;
            qm.entry_ids()[..2].to_vec()
        };

        let _ = service.remove_entries_by_ids(&first_two_entry_ids).await;

        assert_eq!(
            service.total_count.get(),
            3,
            "remove_entries_by_ids must update total_count to reflect the batch removal"
        );
        assert_eq!(
            service.current_index.get(),
            1,
            "removing two rows before the playhead must shift current_index back by two"
        );
        assert_eq!(service.songs.get().len(), 3);
    }

    /// `move_item` must project all three reactives atomically. When the
    /// playing song itself is moved, `current_index` follows it to the new
    /// position, per `QueueManager::move_item`'s contract.
    #[tokio::test(flavor = "current_thread")]
    async fn move_item_projects_reactives_after_mutation() {
        let (service, _temp) = make_service();
        let _ = service
            .set_queue(make_songs(&["a", "b", "c", "d"]), Some(0))
            .await;
        assert_eq!(service.total_count.get(), 4);
        assert_eq!(service.current_index.get(), 0);

        // Move the playing song (at index 0) to the back. `move_item`
        // computes `insert_at = to - 1` when moving forward, so the playing
        // song lands at index 2 (in a 4-song queue, `to = 3` → `insert_at = 2`).
        let _ = service.move_item(0, 3).await;

        assert_eq!(
            service.total_count.get(),
            4,
            "move_item must not change total_count"
        );
        assert_eq!(
            service.current_index.get(),
            2,
            "moving the playing song must update current_index to its new position"
        );
        assert_eq!(service.songs.get().len(), 4);
    }

    // ── Streaming Quality push ──────────────────────────────────────────────

    use crate::types::{
        player_settings::{StreamFormat, StreamMaxBitrate},
        stream_quality::StreamQuality,
    };

    const OPUS_128: StreamQuality = StreamQuality {
        format: StreamFormat::Opus,
        max_bitrate: StreamMaxBitrate::Kbps128,
    };

    /// A service whose stream URLs start from `quality`, with a session to
    /// stream from (never reached: these tests only build URLs).
    async fn service_streaming_at(quality: StreamQuality) -> (QueueService, TempDir) {
        let temp = TempDir::new().expect("temp dir");
        let storage = StateStorage::new(temp.path().join("queue.redb")).expect("storage");
        let auth = AuthGateway::new().expect("auth gateway");
        auth.resume_session(
            "http://127.0.0.1:9".to_string(),
            "alice".to_string(),
            "jwt".to_string(),
            "u=alice&s=salt&t=token".to_string(),
        )
        .await
        .expect("resume");
        let service = QueueService::new(auth, storage, quality).expect("queue service");
        (service, temp)
    }

    /// Push `quality` and say whether that threw the engine's prepared next
    /// track away (its next-track epoch moved).
    async fn push_resets_the_next_track(
        service: &QueueService,
        engine: &Mutex<crate::audio::engine::CustomAudioEngine>,
        quality: StreamQuality,
    ) -> bool {
        let before = engine.lock().await.next_track_epoch();
        service.set_stream_quality(quality).apply_to(engine).await;
        let after = engine.lock().await.next_track_epoch();
        assert!(
            after.wrapping_sub(before) <= 1,
            "at most one reset per push"
        );
        before != after
    }

    /// Every settings save re-pushes the Streaming Quality. A push of the
    /// value already in force must keep the prepared next track, or every
    /// unrelated save would throw it away and rebuild it.
    #[tokio::test(flavor = "current_thread")]
    async fn an_unchanged_stream_quality_push_keeps_the_prepared_next_track() {
        let (service, _temp) = service_streaming_at(OPUS_128).await;
        let engine = Mutex::new(crate::audio::engine::CustomAudioEngine::new());

        assert!(!push_resets_the_next_track(&service, &engine, OPUS_128).await);
        assert!(!push_resets_the_next_track(&service, &engine, OPUS_128).await);
    }

    /// A real change resets the prepared next track once, so the next song
    /// opens with the new params; pushing the new value again does nothing.
    #[tokio::test(flavor = "current_thread")]
    async fn a_changed_stream_quality_push_resets_the_next_track_once() {
        let (service, _temp) = service_streaming_at(OPUS_128).await;
        let engine = Mutex::new(crate::audio::engine::CustomAudioEngine::new());
        let mp3 = StreamQuality {
            format: StreamFormat::Mp3,
            ..OPUS_128
        };

        assert!(push_resets_the_next_track(&service, &engine, mp3).await);
        assert!(!push_resets_the_next_track(&service, &engine, mp3).await);
        let lower_cap = StreamQuality {
            max_bitrate: StreamMaxBitrate::Kbps96,
            ..mp3
        };
        assert!(push_resets_the_next_track(&service, &engine, lower_cap).await);
    }

    /// Stream URLs follow the quality the service started from, then the
    /// last one pushed.
    #[tokio::test(flavor = "current_thread")]
    async fn the_stream_session_builds_urls_under_the_quality_last_pushed() {
        let (service, _temp) = service_streaming_at(OPUS_128).await;
        let flac = Song {
            suffix: Some("flac".to_string()),
            bitrate: Some(900),
            ..Song::test_default("f1", "Flac")
        };
        let url = |service: &QueueService| {
            let service = service.clone();
            let flac = flac.clone();
            async move {
                service
                    .stream_session()
                    .await
                    .expect("a session")
                    .stream_url(&flac)
            }
        };

        assert!(url(&service).await.contains("&format=opus&maxBitRate=128&"));
        let _ = service.set_stream_quality(StreamQuality {
            format: StreamFormat::Mp3,
            max_bitrate: StreamMaxBitrate::Kbps192,
        });
        assert!(url(&service).await.contains("&format=mp3&maxBitRate=192&"));
        let _ = service.set_stream_quality(StreamQuality::default());
        assert!(!url(&service).await.contains("format="));
    }

    /// A song about the size of a real one in the pool: Navidrome-length ids,
    /// a library path, dates and a genre (the pool's songs encode to roughly
    /// 600-750 bytes each).
    fn sized_song(i: usize) -> Song {
        let id = format!("{i:0>22}");
        Song {
            artist_id: Some(format!("ar{i:0>20}")),
            album_id: Some(format!("al{:0>20}", i / 12)),
            cover_art: Some(format!("al-{:0>20}_6741b2c3", i / 12)),
            track: Some(u32::try_from(i % 12).unwrap_or(0) + 1),
            disc: Some(1),
            year: Some(1999),
            genre: Some("Electronic".to_string()),
            path: format!(
                "/music/Some Artist {}/Some Album Title {}/{:02} - Song Title Number {i}.flac",
                i / 120,
                i / 12,
                i % 12
            ),
            size: 31_457_280,
            bitrate: Some(1011),
            channels: Some(2),
            album_artist: Some(format!("Some Artist {}", i / 120)),
            suffix: Some("flac".to_string()),
            sample_rate: Some(44_100),
            bit_depth: Some(16),
            created_at: Some("2026-07-01T12:34:56.789Z".to_string()),
            updated_at: Some("2026-07-01T12:34:56.789Z".to_string()),
            play_date: Some("2026-11-30T21:04:05.123Z".to_string()),
            ..Song::test_default(&id, &format!("Song Title Number {i}"))
        }
    }

    /// Manual probe: what a whole-library Play All costs the queue's storage
    /// and its UI projection, appended a page at a time as the progressive
    /// load does (`add_songs` per page), then what one play-count bump costs.
    /// Asserts nothing about time.
    ///
    /// `cargo test -p nokkvi-data --release queue_save_probe -- --ignored --nocapture`
    #[tokio::test(flavor = "current_thread")]
    #[ignore = "manual perf probe"]
    async fn queue_save_probe() {
        use crate::services::storage_keys::{QUEUE_ORDER, QUEUE_SONGS};

        const PAGE: usize = 500;
        for rows in [20_000_usize, 50_000] {
            let (service, _temp) = make_service();
            let storage = service.queue_manager().lock().await.storage.clone();
            let start = std::time::Instant::now();
            for first in (0..rows).step_by(PAGE) {
                let page = (first..first + PAGE).map(sized_song).collect();
                let effect = service.add_songs(page).await;
                drop(effect);
            }
            let elapsed = start.elapsed();
            let pool = storage.writes_to_for_test(QUEUE_SONGS);
            let order = storage.writes_to_for_test(QUEUE_ORDER);
            eprintln!(
                "[queue_save_probe] play all {rows:>6} rows in pages of {PAGE}: {elapsed:>10.2?}, \
                 pool written {} times ({:.2} GB), order {} times ({:.1} MB)",
                pool.writes,
                pool.bytes as f64 / 1e9,
                order.writes,
                order.bytes as f64 / 1e6,
            );

            let before = storage.writes_to_for_test(QUEUE_SONGS);
            let start = std::time::Instant::now();
            service
                .queue_manager()
                .lock()
                .await
                .increment_song_play_count(&sized_song(rows / 2).id);
            let elapsed = start.elapsed();
            let after = storage.writes_to_for_test(QUEUE_SONGS);
            eprintln!(
                "[queue_save_probe] one play-count bump at {rows:>6} rows: {elapsed:>10.2?}, \
                 pool written {} times ({:.1} MB)",
                after.writes - before.writes,
                (after.bytes - before.bytes) as f64 / 1e6,
            );
        }
    }
}
