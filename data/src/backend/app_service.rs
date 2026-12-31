//! AppService — top-level orchestrator for backend services
//!
//! Composes domain services (Albums, Artists, Songs, Queue, Settings, Auth) with
//! `PlaybackController`. Provides intent-based methods (play album, add to queue)
//! that encapsulate multi-step workflows.

use std::{collections::HashSet, sync::Arc};

use anyhow::{Context as _, Result};
use parking_lot::RwLock;
use tokio::sync::{Mutex, mpsc::UnboundedReceiver};
use tracing::{debug, info, warn};

use crate::{
    audio::engine::CustomAudioEngine,
    backend::{
        albums::AlbumsService,
        artists::ArtistsService,
        auth::AuthGateway,
        play_record::PlayRecordService,
        playback_controller::{PlaybackController, StartedAgain},
        queue::QueueService,
        queue_orchestrator::{QueueVerb, StartPosition},
        settings::SettingsService,
        songs::SongsService,
    },
    services::{
        radio_scrobble::{
            RadioSubmitOutcome, ScrobbleTargets, ScrobbleTrack,
            lastfm::{LastfmClient, LastfmSession, is_invalid_session},
            listenbrainz::{DEFAULT_API_URL, ListenBrainzClient, TokenValidation},
        },
        storage_keys::{
            ACTIVE_LIBRARY_IDS, LASTFM_API_KEY, LASTFM_API_SECRET, LASTFM_SESSION_KEY,
            LASTFM_USERNAME, LISTENBRAINZ_TOKEN,
        },
        task_manager::TaskManager,
    },
    types::{
        genre::GenreRef, library::Library, library_query::LibraryQuery,
        one_shot_shuffle::OneShotShuffle, queue_sort_mode::QueueSortMode, song_source::SongSource,
    },
};

/// User-Agent for direct scrobble-service requests. ListenBrainz/MusicBrainz
/// etiquette wants a descriptive agent with a contact URL (distinct from the
/// bare `crate::USER_AGENT` used for Navidrome).
const RADIO_SCROBBLE_USER_AGENT: &str = "nokkvi (+https://github.com/f-o-o-g-s/nokkvi)";

/// The client radio plays go to ListenBrainz and Last.fm through.
fn radio_scrobble_client() -> reqwest::Client {
    crate::utils::http::client_base()
        // Its own name: the scrobble services see it, not the server.
        .user_agent(RADIO_SCROBBLE_USER_AGENT)
        .read_timeout(std::time::Duration::from_secs(20))
        // Every request carries the user's token or session key.
        .redirect(crate::utils::redirects::server_only())
        .build()
        .expect("Failed to build radio-scrobble HTTP client")
}

/// Whether saving a Last.fm app key must drop the stored session. A session
/// only works with the API key that minted it, so any change of the effective
/// key ends it, including setting a key while none resolves (the session's
/// minting key is then unknown).
fn key_change_invalidates_session(before: Option<&str>, after: Option<&str>) -> bool {
    after != before
}

/// Blank a radio-scrobble credential's legacy redb copy once config.toml
/// holds it. A failure leaves the old value in redb, where it is only the
/// lowest-priority fallback, so it is logged rather than failing the save.
fn clear_legacy_redb_credential(storage: &crate::services::state_storage::StateStorage, key: &str) {
    if let Err(e) = storage.save(key, &String::new()) {
        warn!("[APP SERVICE] failed to clear the legacy redb copy of {key}: {e}");
    }
}

/// AppService — Application-level orchestration and state management.
///
/// Coordinates between domain services and the playback controller.
/// Direct playback operations are delegated to [`PlaybackController`].
#[derive(Clone)]
pub struct AppService {
    auth_gateway: AuthGateway,
    queue_service: QueueService,
    settings_service: SettingsService,
    albums_service: AlbumsService,
    artists_service: ArtistsService,
    songs_service: SongsService,
    playback: PlaybackController,
    task_manager: Arc<TaskManager>,
    storage: crate::services::state_storage::StateStorage,
    /// Receiver for repeat-one loop song IDs from the audio engine.
    /// Wrapped in `Arc<Mutex<>>` so AppService can be cloned.
    /// The UI takes this once via `take_loop_receiver()` to build a subscription.
    loop_rx: Arc<Mutex<Option<UnboundedReceiver<StartedAgain>>>>,
    /// Receiver for queue-changed events from the completion callback.
    /// Fires after each track auto-advance (post-consume, post-refresh).
    /// The UI takes this once via `take_queue_changed_receiver()` to build a subscription.
    queue_changed_rx: Arc<Mutex<Option<UnboundedReceiver<()>>>>,
    /// User's currently-active library (music folder) ID selection.
    /// Empty == "no filter" (treated as "all"). Shared across clones via
    /// `Arc`, with `parking_lot::RwLock` for cheap read-mostly access on
    /// the hot path (every `load_*` reads on dispatch).
    active_library_ids: Arc<RwLock<HashSet<i32>>>,
    /// Last-seen full list of accessible libraries reported by the
    /// server. Refreshed via [`AppService::refresh_libraries`]; the popover renders
    /// from this snapshot. Shared across clones for the same reason as
    /// `active_library_ids`.
    all_libraries: Arc<RwLock<Vec<Library>>>,
    /// Shared HTTP client for direct scrobble-service submissions (ListenBrainz
    /// and Last.fm). Separate from the Navidrome `ApiClient` and the artwork
    /// client — radio scrobbling does not go through Navidrome.
    radio_scrobble_http: Arc<reqwest::Client>,
    /// Session cache for `resolve_lyrics`, keyed by song id. `Arc` so it
    /// survives the per-`shell_task` `AppService` clone (a plain field would be
    /// cloned independently) — see [`LyricsSessionCache`] for the semantics.
    ///
    /// [`LyricsSessionCache`]: crate::services::lyrics_source::LyricsSessionCache
    lyrics_cache: Arc<crate::services::lyrics_source::LyricsSessionCache>,
    /// The Waveform seek bar's envelopes: the on-disk cache and this
    /// session's scans. `Arc` so the per-`shell_task` clones share one
    /// "scanning stopped" flag.
    waveforms: Arc<crate::services::waveform::WaveformService>,
    /// The EQ modal's AutoEq headphone list (this session's copy once read)
    /// and its on-disk cache. `Arc` so the per-`shell_task` clones share the
    /// session's copy.
    autoeq: Arc<crate::services::autoeq::AutoEqService>,
    /// The signed-in account's kept play log, once it was asked for. Every
    /// clone shares the one store, so its "closed" flag reaches them all.
    history_store: Arc<tokio::sync::OnceCell<Arc<crate::services::history_store::HistoryStore>>>,
    /// nokkvi's own record of the signed-in account's plays.
    play_record: PlayRecordService,
    /// The reader of the token owner's ListenBrainz listens, once ListenBrainz
    /// has said who that is ([`AppService::own_listens_client`]).
    listens_client: Arc<Mutex<Option<crate::services::listenbrainz_history::ListensClient>>>,
}

impl std::fmt::Debug for AppService {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AppService").finish()
    }
}

/// The persisted multi-library selection: the live `ACTIVE_LIBRARY_IDS` key,
/// which a session claim parks and restores per owner (`slots::SlotPart::Libraries`).
/// A read failure is non-fatal: the user gets the "no filter" default and a
/// warning lands in the file log.
fn stored_library_selection(
    storage: &crate::services::state_storage::StateStorage,
) -> HashSet<i32> {
    match storage.load_binary::<HashSet<i32>>(ACTIVE_LIBRARY_IDS) {
        Ok(Some(set)) => {
            debug!(
                " [APP SERVICE] restored {} active library IDs from storage",
                set.len()
            );
            set
        }
        Ok(None) => HashSet::new(),
        Err(e) => {
            warn!(
                "[APP SERVICE] failed to load active_library_ids ({e}); defaulting to empty selection"
            );
            HashSet::new()
        }
    }
}

/// One similar-artists service's part of a blend: its list, or none when it
/// was not asked or failed while the other answered (the failure is logged
/// here, where it is finally handled).
fn answered_or_logged(
    service: &str,
    answer: Option<Result<Vec<crate::types::artist_recs::ArtistRec>>>,
) -> Vec<crate::types::artist_recs::ArtistRec> {
    match answer {
        Some(Ok(recs)) => recs,
        Some(Err(e)) => {
            debug!("{service} similar artists failed; the other service's list stands: {e:#}");
            Vec::new()
        }
        None => Vec::new(),
    }
}

impl AppService {
    pub async fn new() -> Result<Self> {
        // `main()` runs the legacy → XDG-state-dir migration
        // (`paths::migrate_to_state_dir`) before this, so the open below
        // always lands on the correct location.
        let db_path = crate::utils::paths::get_app_db_path()?;
        let storage = crate::services::state_storage::StateStorage::new(db_path)?;
        Self::new_with_storage(storage).await
    }

    /// Create an AppService re-using an existing StateStorage handle.
    ///
    /// This avoids the redb exclusive-lock conflict when re-logging in
    /// after logout, since background tasks may still hold Arc clones
    /// of the old AppService (and its inner StateStorage).
    pub async fn new_with_storage(
        storage: crate::services::state_storage::StateStorage,
    ) -> Result<Self> {
        // This session's own view of the database: when the session ends, the
        // teardown retires it, and nothing the session left running can save
        // over the next account's queue or settings (`StateStorage::retire`).
        let storage = storage.session_view();

        // Move any GUI-entered radio creds left in redb into config.toml (the
        // GUI write target) so existing values surface where they're now stored.
        Self::migrate_radio_creds_to_config(&storage);

        let auth_gateway = AuthGateway::new()?;
        let settings_service = SettingsService::new(storage.clone())?;
        // The queue builds every stream URL, so it starts from the persisted
        // Streaming Quality; later changes arrive through the settings push.
        let stream_quality = settings_service
            .settings_manager()
            .lock()
            .await
            .stream_quality();
        let queue_service =
            QueueService::new(auth_gateway.clone(), storage.clone(), stream_quality)?;
        // Here rather than at the claim: a sign-in that then fails has saved
        // the empty queue, and the next one finds nothing wrong with it.
        if queue_service.started_unreadable().await
            && let Err(e) = settings_service.set_active_playlist(None).await
        {
            warn!(" [QUEUE] Couldn't clear the unreadable queue's playlist: {e:#}");
        }

        // Restore the persisted multi-library selection (re-read after a
        // session claim moves another owner's in). The pruning step
        // (validating each ID against the server's current library list)
        // happens lazily on the first `refresh_libraries` call.
        let active_library_ids = stored_library_selection(&storage);

        let play_record = PlayRecordService::new(auth_gateway.clone(), &storage);
        let task_manager = Arc::new(TaskManager::new());
        // The queue's one writer, for this session (`services::queue::saver`).
        queue_service.start_saver(&task_manager);
        let radio_scrobble_http = Arc::new(radio_scrobble_client());
        let albums_service = AlbumsService::new().with_auth(auth_gateway.clone());
        let artists_service = ArtistsService::new().with_auth(auth_gateway.clone());
        let songs_service = SongsService::new().with_auth(auth_gateway.clone());

        // Create the playback controller (owns audio engine + queue navigator)
        let (playback, loop_rx, queue_changed_rx) = PlaybackController::new(
            queue_service.clone(),
            settings_service.clone(),
            task_manager.clone(),
        )
        .await?;

        // Trim the waveform cache once per session, in the background.
        let waveforms = Arc::new(crate::services::waveform::WaveformService::new());
        {
            let waveforms = Arc::clone(&waveforms);
            task_manager.spawn("waveform_cache_prune", move || async move {
                waveforms.prune().await;
            });
        }

        Ok(Self {
            auth_gateway,
            queue_service,
            settings_service,
            albums_service,
            artists_service,
            songs_service,
            playback,
            task_manager,
            storage,
            loop_rx: Arc::new(Mutex::new(Some(loop_rx))),
            queue_changed_rx: Arc::new(Mutex::new(Some(queue_changed_rx))),
            active_library_ids: Arc::new(RwLock::new(active_library_ids)),
            all_libraries: Arc::new(RwLock::new(Vec::new())),
            radio_scrobble_http,
            lyrics_cache: Arc::new(crate::services::lyrics_source::LyricsSessionCache::default()),
            waveforms,
            autoeq: Arc::new(crate::services::autoeq::AutoEqService::new()),
            history_store: Arc::default(),
            play_record,
            listens_client: Arc::default(),
        })
    }

    // =========================================================================
    // Service Accessors
    // =========================================================================

    /// Get reference to AuthGateway
    pub fn auth(&self) -> &AuthGateway {
        &self.auth_gateway
    }

    /// Get reference to QueueService
    pub fn queue(&self) -> &QueueService {
        &self.queue_service
    }

    /// Get reference to AlbumsService
    pub fn albums(&self) -> &AlbumsService {
        &self.albums_service
    }

    /// Get reference to ArtistsService
    pub fn artists(&self) -> &ArtistsService {
        &self.artists_service
    }

    /// Get reference to SongsService
    pub fn songs(&self) -> &SongsService {
        &self.songs_service
    }

    /// Get reference to SettingsService for preferences, player settings, and hotkeys
    pub fn settings(&self) -> &SettingsService {
        &self.settings_service
    }

    /// What nokkvi's own player row on the server forces on its streams (a
    /// transcoding, a max bit rate), for the read-only row in Settings →
    /// Playback → Streaming Quality; `None` when it forces nothing or there
    /// is no such row ([`AuthGateway::own_player`] says which row that is).
    /// The forced transcoding's own row names its format. Read only: nokkvi
    /// never writes either row.
    pub async fn server_player_override(
        &self,
    ) -> Result<Option<crate::types::player_override::PlayerOverride>> {
        use crate::types::player_override::{ForcedTranscoding, PlayerOverride, positive_kbps};
        let Some(player) = self.auth_gateway.own_player(&self.storage).await? else {
            return Ok(None);
        };
        let forced = if player.transcoding_id.is_empty() {
            None
        } else {
            let transcoding = self
                .auth_gateway
                .build_native_api(crate::services::api::transcodings::TranscodingsApiService::new)
                .await?
                .get(&player.transcoding_id)
                .await?;
            Some(ForcedTranscoding {
                format: transcoding.target_format,
                default_bitrate_kbps: positive_kbps(transcoding.default_bit_rate),
            })
        };
        Ok(PlayerOverride::of(forced, player.max_bit_rate))
    }

    /// Make this session's `/rest` requests send an OpenSubsonic API key when
    /// the server offers keys. See [`AuthGateway::establish_api_key`]; errs
    /// only when the session is left with no `/rest` credential, which must
    /// fail a login.
    pub async fn establish_api_key(&self) -> Result<crate::backend::auth::ApiKeyOutcome> {
        self.auth_gateway.establish_api_key(&self.storage).await
    }

    /// Move a resumed session that still sends the token pair to an API key
    /// when the server offers keys, and save the new credential so the next
    /// launch resumes with it. A resume runs this in the background, so
    /// startup never waits on it; any failure leaves the session as it was.
    pub async fn upgrade_resumed_session_to_api_key(&self) {
        use crate::backend::auth::ApiKeyOutcome;
        match self.establish_api_key().await {
            Ok(ApiKeyOutcome::Adopted { .. }) => {
                let owner = crate::credentials::SessionOwner {
                    server_url: self.auth_gateway.get_server_url().await,
                    username: self.auth_gateway.username().await,
                };
                let credential = self.auth_gateway.get_subsonic_credential().await;
                // Owner-checked: this task can outlive a switch to another
                // account, whose session it must not write into.
                if let Err(e) =
                    crate::accounts::save_upgraded_credential(&self.storage, &owner, &credential)
                {
                    warn!(" [API KEY] Couldn't save the session's API key: {e:#}");
                }
            }
            Ok(
                ApiKeyOutcome::AlreadyKeyed
                | ApiKeyOutcome::NotOffered
                | ApiKeyOutcome::FellBack(_),
            ) => {}
            Err(e) => warn!(" [API KEY] {e:#}"),
        }
    }

    /// Revoke this session's API key (an explicit logout). The key-write lock
    /// is taken now, before the future runs, so a login that starts first
    /// waits for the revoke instead of having its new key revoked. The whole
    /// revoke, lock wait included, is bounded by `KEY_REVOKE_BUDGET`. A
    /// revoke that fails resolves to the reason (the next login on this
    /// install replaces the key anyway).
    pub fn revoke_api_key(&self) -> impl Future<Output = Result<(), String>> + Send + 'static {
        let held = crate::services::api_key::try_claim_key_writes();
        let auth = self.auth_gateway.clone();
        // Its own view: the revoke runs beside the logout's teardown, which
        // retires the session's, and it only touches this owner's player
        // record.
        let storage = self.storage.session_view();
        async move {
            let revoke = async {
                let _writes = match held {
                    Some(guard) => guard,
                    None => crate::services::api_key::claim_key_writes().await,
                };
                auth.revoke_api_key(&storage).await
            };
            let result =
                match tokio::time::timeout(crate::backend::auth::KEY_REVOKE_BUDGET, revoke).await {
                    Ok(result) => result.map_err(|e| format!("{e:#}")),
                    Err(_) => Err("the server did not answer in time".to_owned()),
                };
            if let Err(reason) = &result {
                warn!(" [API KEY] The API key was not revoked: {reason}");
            }
            result
        }
    }

    /// Get reference to PlaybackController
    /// Load the queue that belongs to the session just logged in (see
    /// [`crate::services::queue::slots`]): the same server and user keep the
    /// live queue; another one parks it and gets its own parked queue back,
    /// or an empty one, with the "Playing From" playlist following its
    /// queue. Both login paths call this after authenticating and before the
    /// UI reads the queue.
    pub async fn claim_queue_for_session(&self) -> Result<()> {
        use crate::services::queue::slots::{self, LegacySample, LegacyVerdict, QueueClaim};

        // The claim reads and parks the live blobs as stored: save first, and
        // let no queue save land until the claimed queue is in memory (it
        // would put this queue over the one the claim moved in).
        let writes_held = self.queue_service.hold_writes().await;
        let owner = slots::QueueOwner::new(
            &self.auth_gateway.get_server_url().await,
            &self.auth_gateway.username().await,
        );
        let legacy = match slots::legacy_sample(&self.storage)? {
            // A stamped queue is judged by its stamp alone.
            LegacySample::Owned => LegacyVerdict::Unknown,
            LegacySample::Empty => LegacyVerdict::Belongs,
            LegacySample::Ask(ids) => self.legacy_queue_verdict(&ids).await,
        };
        let current_playlist = self
            .settings_service
            .get_player_settings()
            .await
            .active_playlist();

        match slots::claim(&self.storage, &owner, current_playlist, legacy)? {
            QueueClaim::Kept => {}
            QueueClaim::Replaced { playlist, restored } => {
                // The selection moved with the queue (`slots::SlotPart::Libraries`);
                // `new_with_storage` read the previous owner's. First, before
                // anything below can fail: with the old owner's set still in
                // memory, the login's library refresh would prune it against
                // the new server and persist it over the new owner's key.
                *self.active_library_ids.write() = stored_library_selection(&self.storage);
                writes_held.reload_from_storage().await;
                drop(writes_held);
                self.playback.resync_navigator_with_queue().await;
                // A parked queue that can't be read starts empty.
                let playlist = if self.queue_service.started_unreadable().await {
                    None
                } else {
                    playlist
                };
                self.settings_service.set_active_playlist(playlist).await?;
                info!(
                    " [QUEUE] {} for {}",
                    if restored {
                        "Restored the parked queue"
                    } else {
                        "Started an empty queue"
                    },
                    owner.label()
                );
            }
        }
        Ok(())
    }

    /// Whether an unowned queue's songs exist on this server: the first id
    /// found wins, none found means another server's queue, and a failed
    /// lookup leaves it undecided.
    async fn legacy_queue_verdict(
        &self,
        ids: &[String],
    ) -> crate::services::queue::slots::LegacyVerdict {
        use crate::services::queue::slots::LegacyVerdict;

        let api = match self.songs_api().await {
            Ok(api) => api,
            Err(e) => {
                debug!(" [QUEUE] Could not check the saved queue against the server: {e:#}");
                return LegacyVerdict::Unknown;
            }
        };
        for id in ids {
            match api.song_exists(id).await {
                Ok(true) => return LegacyVerdict::Belongs,
                Ok(false) => {}
                Err(e) => {
                    debug!(" [QUEUE] Could not check the saved queue against the server: {e:#}");
                    return LegacyVerdict::Unknown;
                }
            }
        }
        LegacyVerdict::Foreign
    }

    pub fn playback(&self) -> &PlaybackController {
        &self.playback
    }

    /// Get audio engine (forwarded from PlaybackController)
    pub fn audio_engine(&self) -> Arc<Mutex<CustomAudioEngine>> {
        self.playback.audio_engine()
    }

    /// Get task manager for spawning tracked background tasks
    pub fn task_manager(&self) -> Arc<TaskManager> {
        self.task_manager.clone()
    }

    /// Get reference to the shared StateStorage (redb)
    pub fn storage(&self) -> &crate::services::state_storage::StateStorage {
        &self.storage
    }

    /// Take the repeat-one loop receiver (once, synchronously).
    ///
    /// Returns the `UnboundedReceiver<StartedAgain>` that fires a looping song ID
    /// each time a track repeats in repeat-one mode. The UI layer calls this
    /// once at login time to build an iced subscription.
    ///
    /// Uses `try_lock()` — safe from synchronous code because the lock is never
    /// contended at login time (freshly constructed).
    ///
    /// Returns `None` if the receiver was already taken or the lock is contended.
    pub fn take_loop_receiver(&self) -> Option<UnboundedReceiver<StartedAgain>> {
        match self.loop_rx.try_lock() {
            Ok(mut guard) => {
                if guard.is_none() {
                    warn!("[APP SERVICE] take_loop_receiver called after receiver already taken");
                }
                guard.take()
            }
            Err(_) => None,
        }
    }

    /// Take the queue-changed receiver (once, synchronously).
    ///
    /// Returns the `UnboundedReceiver<()>` that fires after each track
    /// auto-advance (after consume); the UI then reloads the queue's rows.
    /// The UI layer calls this once at login time to build an iced subscription.
    ///
    /// Returns `None` if the receiver was already taken or the lock is contended.
    pub fn take_queue_changed_receiver(&self) -> Option<UnboundedReceiver<()>> {
        match self.queue_changed_rx.try_lock() {
            Ok(mut guard) => {
                if guard.is_none() {
                    warn!(
                        "[APP SERVICE] take_queue_changed_receiver called after receiver already taken"
                    );
                }
                guard.take()
            }
            Err(_) => None,
        }
    }

    /// Take the task status receiver (once, synchronously).
    ///
    /// Returns the `UnboundedReceiver<(TaskHandle, TaskStatus)>` for background task updates.
    /// The UI layer calls this once at login time to build an iced subscription.
    pub fn take_task_status_receiver(
        &self,
    ) -> Option<crate::services::task_manager::TaskStatusReceiver> {
        self.task_manager.take_status_receiver()
    }

    // =========================================================================
    // Playback Delegation
    //
    // These delegate to PlaybackController so call sites using
    // `shell.play()`, `shell.next()`, etc. continue to work unchanged.
    // =========================================================================

    pub async fn play_pause(&self) -> Result<()> {
        self.playback.play_pause().await
    }
    pub async fn play(&self) -> Result<()> {
        self.playback.play().await
    }
    pub async fn pause(&self) -> Result<()> {
        self.playback.pause().await
    }
    pub async fn stop(&self) -> Result<()> {
        self.playback.stop().await
    }
    pub async fn next(&self) -> Result<bool> {
        self.playback.next().await
    }
    pub async fn previous(&self) -> Result<crate::services::queue::PreviousOutcome> {
        self.playback.previous().await
    }
    pub async fn seek(&self, position_seconds: f64) -> Result<u64> {
        self.playback.seek(position_seconds).await
    }
    pub async fn seek_relative(&self, delta_seconds: f64) -> Result<u64> {
        self.playback.seek_relative(delta_seconds).await
    }
    pub async fn set_volume(&self, volume: f32) -> Result<()> {
        self.playback.set_volume(volume).await
    }
    pub async fn toggle_random(&self) -> bool {
        self.playback.toggle_random().await
    }
    pub async fn cycle_repeat(&self) -> (bool, bool) {
        self.playback.cycle_repeat().await
    }
    pub async fn toggle_consume(&self) -> bool {
        self.playback.toggle_consume().await
    }
    pub async fn get_modes(&self) -> (bool, bool, bool, bool) {
        self.playback.get_modes().await
    }
    pub async fn prepare_next_for_gapless(&self) -> bool {
        self.playback.prepare_next_for_gapless().await
    }
    /// Drift-immune row-handle play. See
    /// [`crate::backend::playback_controller::PlaybackController::play_entry_from_queue`].
    pub async fn play_entry_from_queue(&self, entry_id: u64) -> Result<()> {
        self.playback.play_entry_from_queue(entry_id).await
    }

    // =========================================================================
    // Intent-Based Orchestration Methods
    //
    // Every public entity-verb wrapper (play_* / add_* / insert_* /
    // play_next_*) delegates to `dispatch` below, or to `dispatch_shuffled`
    // (one-shot shuffle) / `dispatch_anchor_first_from_track` (`*_from_track`).
    // Handlers should call the wrappers instead of defining workflows inline.
    // =========================================================================

    /// Single source-verb entry point behind every entity-verb wrapper:
    /// resolve `source` into songs, apply the one shared empty guard
    /// (entity-named, toast-surfaced message from
    /// [`SongSource::empty_error_message`]), then hand the songs to the
    /// matching [`crate::backend::QueueOrchestrator`] verb.
    ///
    /// Never holds the engine lock — `NextTrackResetEffect` discharge stays
    /// inside the orchestrator verbs.
    async fn dispatch(&self, source: SongSource, verb: QueueVerb) -> Result<()> {
        self.dispatch_shuffled(source, verb, OneShotShuffle::None)
            .await
    }

    /// [`Self::dispatch`] plus an optional one-shot permutation of the resolved
    /// list.
    ///
    /// The shuffle is applied to the detached `Vec<Song>` AFTER resolution and
    /// BEFORE the queue verb runs; it NEVER writes the persistent shuffle MODE
    /// (`queue.shuffle`), so the player-bar indicator stays off (the firmium-trap
    /// guard). A shuffled list is always played from index 0 — `AnchorFirst` has
    /// pre-pinned the intended track there — so any caller-supplied
    /// `StartPosition::Index` is ignored under shuffle.
    async fn dispatch_shuffled(
        &self,
        source: SongSource,
        verb: QueueVerb,
        shuffle: OneShotShuffle,
    ) -> Result<()> {
        self.dispatch_counted(source, verb, shuffle)
            .await
            .map(|_count| ())
    }

    /// [`Self::dispatch_shuffled`] that answers how many songs it handed to
    /// the queue verb (after the source's own de-duplication), for a toast
    /// that counts songs rather than the batch items they came from.
    async fn dispatch_counted(
        &self,
        source: SongSource,
        verb: QueueVerb,
        shuffle: OneShotShuffle,
    ) -> Result<usize> {
        // `resolve` consumes the source — capture the log label and the
        // empty-resolution message first.
        let label = source.log_label();
        let empty_msg = source.empty_error_message();
        let mut songs = self.library_orchestrator().resolve(source).await?;
        if songs.is_empty() {
            return Err(anyhow::anyhow!(empty_msg));
        }
        // One-shot permutation of the detached list (no-op for `None`).
        shuffle.apply(&mut songs);
        let count = songs.len();
        match verb {
            QueueVerb::Play(position) => {
                let start = if shuffle.shuffles() {
                    // The list is already permuted; play from the top.
                    0
                } else {
                    match position {
                        StartPosition::First => 0,
                        // `play_songs_from_index` clamps with `.min(len - 1)`,
                        // identical to the wrappers' former pre-clamps.
                        StartPosition::Index(index) => index,
                        // Safe post-guard: `songs` is non-empty.
                        StartPosition::Random => rand::random_range(0..songs.len()),
                    }
                };
                self.queue_orchestrator().play(songs, start).await?;
            }
            QueueVerb::Enqueue => self.queue_orchestrator().enqueue(songs).await?,
            QueueVerb::EnqueueAndPlay => {
                self.queue_orchestrator().enqueue_and_play(songs).await?;
            }
            QueueVerb::InsertAt(position) => {
                self.queue_orchestrator().insert_at(songs, position).await?;
            }
            QueueVerb::PlayNext => self.queue_orchestrator().play_next(songs).await?,
        }
        debug!(
            "Queue dispatch: {:?} of {} song(s) from {} (shuffle={:?})",
            verb, count, label, shuffle
        );
        Ok(count)
    }

    /// Play an album by ID.
    ///
    /// Loads all songs in the album, sets queue, and starts playback.
    pub async fn play_album(&self, album_id: &str, shuffle: OneShotShuffle) -> Result<()> {
        self.dispatch_shuffled(
            SongSource::Album(album_id.to_owned()),
            QueueVerb::Play(StartPosition::First),
            shuffle,
        )
        .await
    }

    /// Play an album starting from a specific track index.
    ///
    /// Loads all songs in the album, sets queue, and starts playback from `track_idx`.
    pub async fn play_album_from_track(
        &self,
        album_id: &str,
        track_idx: usize,
        shuffle: OneShotShuffle,
    ) -> Result<()> {
        if shuffle == OneShotShuffle::AnchorFirst {
            return self
                .dispatch_anchor_first_from_track(SongSource::Album(album_id.to_owned()), track_idx)
                .await;
        }
        self.dispatch_shuffled(
            SongSource::Album(album_id.to_owned()),
            QueueVerb::Play(StartPosition::Index(track_idx)),
            shuffle,
        )
        .await
    }

    /// Resolve `source` to its tracks, rotate the clicked track to index 0, then
    /// shuffle the tail and play from the top (`AnchorFirst`). Shared by the
    /// album/playlist `*_from_track` paths — `dispatch` resolves internally and
    /// cannot relocate the clicked track, so the pin happens here before dispatch.
    async fn dispatch_anchor_first_from_track(
        &self,
        source: SongSource,
        track_idx: usize,
    ) -> Result<()> {
        let mut songs = self.library_orchestrator().resolve(source).await?;
        if !songs.is_empty() {
            let idx = track_idx.min(songs.len() - 1);
            songs.swap(0, idx);
        }
        self.dispatch_shuffled(
            SongSource::Preloaded(songs),
            QueueVerb::Play(StartPosition::First),
            OneShotShuffle::AnchorFirst,
        )
        .await
    }

    /// Play all songs by an artist.
    ///
    /// Loads all songs by this artist, sets queue, and starts playback.
    pub async fn play_artist(&self, artist_id: &str, shuffle: OneShotShuffle) -> Result<()> {
        self.dispatch_shuffled(
            SongSource::Artist(artist_id.to_owned()),
            QueueVerb::Play(StartPosition::First),
            shuffle,
        )
        .await
    }

    /// Play all songs in a genre.
    ///
    /// Loads all songs in this genre, sets queue, and starts playback.
    pub async fn play_genre(&self, genre: &GenreRef, shuffle: OneShotShuffle) -> Result<()> {
        self.dispatch_shuffled(
            SongSource::Genre(genre.clone()),
            QueueVerb::Play(StartPosition::First),
            shuffle,
        )
        .await
    }

    /// Roulette variant of [`Self::play_genre`]: load all genre songs, then
    /// start playback from a random index. Used by the slot-machine
    /// roulette pick on the Genres view.
    pub async fn play_genre_random(&self, genre: &GenreRef) -> Result<()> {
        self.dispatch(
            SongSource::Genre(genre.clone()),
            QueueVerb::Play(StartPosition::Random),
        )
        .await
    }

    /// Roulette variant of [`Self::play_artist`]: load all artist songs,
    /// then start playback from a random index.
    pub async fn play_artist_random(&self, artist_id: &str) -> Result<()> {
        self.dispatch(
            SongSource::Artist(artist_id.to_owned()),
            QueueVerb::Play(StartPosition::Random),
        )
        .await
    }

    /// Play all songs in a playlist.
    ///
    /// Loads all songs in this playlist, sets queue, and starts playback.
    pub async fn play_playlist(&self, playlist_id: &str, shuffle: OneShotShuffle) -> Result<()> {
        self.dispatch_shuffled(
            SongSource::Playlist(playlist_id.to_owned()),
            QueueVerb::Play(StartPosition::First),
            shuffle,
        )
        .await
    }

    /// Play a playlist starting from a specific track index.
    ///
    /// Loads all songs in the playlist, sets queue, and starts playback from `track_idx`.
    pub async fn play_playlist_from_track(
        &self,
        playlist_id: &str,
        track_idx: usize,
        shuffle: OneShotShuffle,
    ) -> Result<()> {
        if shuffle == OneShotShuffle::AnchorFirst {
            return self
                .dispatch_anchor_first_from_track(
                    SongSource::Playlist(playlist_id.to_owned()),
                    track_idx,
                )
                .await;
        }
        self.dispatch_shuffled(
            SongSource::Playlist(playlist_id.to_owned()),
            QueueVerb::Play(StartPosition::Index(track_idx)),
            shuffle,
        )
        .await
    }

    /// Resolve a playlist's tracks into UI view-data WITHOUT touching the play
    /// queue, the audio engine, or persisted state.
    ///
    /// This is the playlist editor's load path: the editor owns an independent
    /// in-memory buffer, so editing a playlist never disturbs what the user is
    /// hearing.
    pub async fn resolve_playlist_for_editor(
        &self,
        playlist_id: &str,
    ) -> Result<Vec<crate::backend::queue::QueueSongUIViewData>> {
        let songs = self
            .library_orchestrator()
            .resolve_playlist(playlist_id)
            .await?;
        Ok(self.project_songs_for_editor(&songs).await)
    }

    /// Resolve a `BatchPayload` (e.g. a cross-pane drag from the browsing
    /// panel) into editor view-data rows WITHOUT touching the queue, audio
    /// engine, or redb.
    ///
    /// The caller assigns final `entry_id`s when splicing the rows into the
    /// editor buffer (they must not collide with existing buffer ids); the
    /// `entry_id`/`track_number` baked in here are placeholders derived from
    /// the batch's own ordering.
    pub async fn resolve_batch_for_editor(
        &self,
        batch: crate::types::batch::BatchPayload,
    ) -> Result<Vec<crate::backend::queue::QueueSongUIViewData>> {
        self.resolve_source_for_editor(SongSource::Batch(batch))
            .await
    }

    /// [`Self::resolve_batch_for_editor`] for any source: a row dropped into
    /// the playlist editor resolves as the row it is.
    pub async fn resolve_source_for_editor(
        &self,
        source: SongSource,
    ) -> Result<Vec<crate::backend::queue::QueueSongUIViewData>> {
        let songs = self.library_orchestrator().resolve(source).await?;
        Ok(self.project_songs_for_editor(&songs).await)
    }

    /// Shared projection tail for the editor resolvers above. Rows use the
    /// shared projection
    /// ([`crate::backend::queue::build_queue_song_ui_view_data`]) so they
    /// match live-queue rows exactly; `entry_id`s/`track_number`s are
    /// positional placeholders (the editor has no `QueueManager` to hand
    /// them out — callers re-assign on splice).
    async fn project_songs_for_editor(
        &self,
        songs: &[crate::types::song::Song],
    ) -> Vec<crate::backend::queue::QueueSongUIViewData> {
        let (server_url, subsonic_credential) = self.auth_gateway.server_config().await;
        songs
            .iter()
            .enumerate()
            .map(|(index, song)| {
                crate::backend::queue::build_queue_song_ui_view_data(
                    song,
                    index,
                    index as u64,
                    false,
                    &server_url,
                    &subsonic_credential,
                )
            })
            .collect()
    }

    /// Play a pre-loaded list of songs, starting at a specific index.
    ///
    /// Use this when you already have the songs list (e.g., Songs view with current sort).
    pub async fn play_songs(
        &self,
        songs: Vec<crate::types::song::Song>,
        start_index: usize,
        shuffle: OneShotShuffle,
    ) -> Result<()> {
        // Under `Full` the supplied `start_index` is ignored (dispatch plays the
        // permuted list from the top); `None` preserves the click-to-play index.
        self.dispatch_shuffled(
            SongSource::Preloaded(songs),
            QueueVerb::Play(StartPosition::Index(start_index)),
            shuffle,
        )
        .await
    }
}

/// Outcome summary of a pull-from-server queue restore.
#[derive(Debug, Clone, Copy)]
pub struct PullSummary {
    /// Entries actually restored (0 = nothing saved on the server).
    pub restored: usize,
    /// Clamped physical playhead index the queue was anchored on.
    pub current_index: Option<usize>,
    /// Server-saved offset into the current track, in milliseconds.
    pub position_ms: i64,
}

// === Server queue sync (OpenSubsonic indexBasedQueue) ===
impl AppService {
    /// PUSH — serialize the whole ordered song queue to the server via
    /// `savePlayQueueByIndex` (full replace; one queue per user, each save
    /// overwrites the previous). Returns the pushed row count.
    ///
    /// An empty local queue is refused rather than silently CLEARING the
    /// server's saved queue (an empty save is a clear, server-side).
    pub async fn push_queue(&self) -> Result<usize> {
        // Read the id list + derived playhead in ONE queue-lock snapshot so a
        // gapless auto-advance can't land between two separate reads.
        let (ids, current_index): (Vec<String>, Option<usize>) = {
            let qm_arc = self.queue_service.queue_manager();
            let qm = qm_arc.lock().await;
            (qm.song_ids_snapshot(), qm.current_index())
        };
        if ids.is_empty() {
            anyhow::bail!("Queue is empty — nothing to push");
        }
        // Position in ms from the ENGINE (u64 ms; a stopped engine reads 0).
        // A staged-but-never-played pull keeps its server position in the
        // armed one-shot offset while `position()` reads 0 — prefer it so a
        // pull→push round trip without pressing Play doesn't zero the
        // server's saved position. The tokio mutex hold is trivially short.
        let position_ms = {
            let engine_arc = self.audio_engine();
            let engine = engine_arc.lock().await;
            engine
                .pending_start_ms()
                .unwrap_or_else(|| engine.position()) as i64
        };
        // A None cursor on a non-empty queue is coerced to 0 inside the API
        // layer (Navidrome range-checks currentIndex on non-empty saves).
        let id_refs: Vec<&str> = ids.iter().map(String::as_str).collect();
        self.play_queue_api()
            .await?
            .save_play_queue_by_index(&id_refs, current_index, position_ms)
            .await?;
        info!("🌊 Pushed {} queue rows to the server", ids.len());
        Ok(ids.len())
    }

    /// Whether the engine's source is still `url`. A queue play that failed
    /// before reaching the engine leaves a radio station streaming; the UI
    /// checks this to hand radio mode back.
    pub async fn engine_source_is(&self, url: &str) -> bool {
        self.playback.engine_source_snapshot().await.0 == url
    }

    /// PULL — fetch the server's saved queue, clamp the playhead against the
    /// actually-returned entries (the server silently drops library-missing
    /// ids), replace the local queue model, and cue the engine ("cue, don't
    /// play" — play/pause state is preserved).
    ///
    /// `before_replace` runs right before the local queue is replaced, and
    /// only when the server returned entries: an empty or failed pull leaves
    /// the local queue, and anything still filling it, alone.
    pub async fn pull_queue(&self, before_replace: impl FnOnce()) -> Result<PullSummary> {
        use crate::services::api::play_queue::clamp_pulled_index;

        let pq = self
            .play_queue_api()
            .await?
            .get_play_queue_by_index()
            .await?;
        let Some(pq) = pq else {
            return Ok(PullSummary {
                restored: 0,
                current_index: None,
                position_ms: 0,
            });
        };
        if pq.entry.is_empty() {
            return Ok(PullSummary {
                restored: 0,
                current_index: None,
                position_ms: 0,
            });
        }

        let clamped = clamp_pulled_index(pq.current_index, pq.entry.len());
        let restored = pq.entry.len();
        let position_ms = pq.position.max(0);
        let current_song_id = clamped.and_then(|i| pq.entry.get(i)).map(|s| s.id.clone());

        // Capture play/pause BEFORE mutating anything.
        let was_playing = self.playback.engine_is_playing().await;

        // 1. Replace the queue MODEL + reactive playhead; discharge the
        //    gapless-prep reset obligation against the engine.
        before_replace();
        let effect = self.queue_service.set_queue(pq.entry, clamped).await;
        let engine_arc = self.audio_engine();
        effect.apply_to(&engine_arc).await;

        // 2. Cue the engine: set_queue touched neither the engine source nor
        //    the navigator — without this, play() would resume the PRE-pull
        //    song (its non-empty-source early return).
        if let Some(song_id) = current_song_id {
            self.playback
                .cue_pulled_queue(&song_id, position_ms, was_playing)
                .await?;
        }
        info!(
            "🌊 Pulled {restored} queue rows from the server (index {clamped:?}, {position_ms}ms)"
        );
        Ok(PullSummary {
            restored,
            current_index: clamped,
            position_ms,
        })
    }
}

impl AppService {
    /// nokkvi's own record of how long each play was heard and how it ended,
    /// the signed-in account's.
    pub fn play_record(&self) -> &PlayRecordService {
        &self.play_record
    }

    /// The signed-in account's kept play log (server and user, as its queue
    /// is).
    pub async fn history_store(&self) -> Result<Arc<crate::services::history_store::HistoryStore>> {
        use crate::services::{history_store::HistoryStore, queue::slots::QueueOwner};
        self.history_store
            .get_or_try_init(|| async {
                let owner = QueueOwner::new(
                    &self.auth_gateway.get_server_url().await,
                    &self.auth_gateway.username().await,
                );
                HistoryStore::for_owner(&owner).map(Arc::new)
            })
            .await
            .cloned()
    }
}

macro_rules! native_api_factory {
    ( $( ($method:ident, $ty:path) ),+ $(,)? ) => {
        $(
            /// Construct an authenticated Native-API service. Use `.await?` in `shell_task` closures.
            pub async fn $method(&self) -> anyhow::Result<$ty> {
                self.auth_gateway.build_native_api(<$ty>::new).await
            }
        )+
    };
}

macro_rules! subsonic_api_factory {
    ( $( ($method:ident, $ty:path) ),+ $(,)? ) => {
        $(
            /// Construct an authenticated Subsonic-API service. Use `.await?` in `shell_task` closures.
            pub async fn $method(&self) -> anyhow::Result<$ty> {
                self.auth_gateway.build_subsonic_api(<$ty>::new).await
            }
        )+
    };
}

// === API factory methods ===
impl AppService {
    native_api_factory!(
        (songs_api, crate::services::api::songs::SongsApiService),
        (albums_api, crate::services::api::albums::AlbumsApiService),
        (
            artists_api,
            crate::services::api::artists::ArtistsApiService
        ),
        (tags_api, crate::services::api::tags::TagsApiService),
        (
            scrobble_log_api,
            crate::services::api::scrobble_log::ScrobbleLogApi
        ),
    );

    subsonic_api_factory!(
        (
            album_info_api,
            crate::services::api::album_info::AlbumInfoApiService
        ),
        (
            artist_info_api,
            crate::services::api::artist_info::ArtistInfoApiService
        ),
        (genres_api, crate::services::api::genres::GenresApiService),
        (
            libraries_api,
            crate::services::api::libraries::LibrariesApiService
        ),
        (
            playlists_api,
            crate::services::api::playlists::PlaylistsApiService
        ),
        (radios_api, crate::services::api::radios::RadiosApiService),
        (random_api, crate::services::api::random::RandomApiService),
        (
            similar_api,
            crate::services::api::similar::SimilarApiService
        ),
        (lyrics_api, crate::services::api::lyrics::LyricsApiService),
        (
            play_queue_api,
            crate::services::api::play_queue::PlayQueueApiService
        ),
    );
}

// === Lyrics resolution ===
impl AppService {
    /// The queue song `song_id`'s waveform envelope from the cache, when one
    /// was worked out from the same audio.
    pub async fn cached_waveform(
        &self,
        song_id: &str,
    ) -> crate::services::waveform::WaveformLookup {
        use crate::services::waveform::{WaveformIdentity, WaveformLookup};
        let Some(song) = self.queue_song(song_id).await else {
            return WaveformLookup::NotInQueue;
        };
        let (server_url, _) = self.auth_gateway.server_config().await;
        match self
            .waveforms
            .cached(&server_url, &WaveformIdentity::of(&song))
            .await
        {
            Some(waveform) => WaveformLookup::Cached(waveform),
            None => WaveformLookup::NotCached,
        }
    }

    /// Work the queue song `song_id`'s waveform envelope out from its stream
    /// (the URL playback uses) and cache it. `cancel` stops the scan; a song
    /// that left the queue ends as [`ScanEnd::NotInQueue`].
    ///
    /// [`ScanEnd::NotInQueue`]: crate::services::waveform::ScanEnd::NotInQueue
    pub async fn scan_waveform(
        &self,
        song_id: &str,
        cancel: tokio_util::sync::CancellationToken,
    ) -> Result<crate::services::waveform::ScanEnd> {
        let Some(song) = self.queue_song(song_id).await else {
            return Ok(crate::services::waveform::ScanEnd::NotInQueue);
        };
        let session = self
            .queue_service
            .stream_session()
            .await
            .context("no server to stream from")?;
        // The stream the engine plays for the queue's track: a song already
        // playing is judged by the stream it actually opened.
        let playing_source = self
            .playback
            .audio_engine()
            .lock()
            .await
            .queue_track_source()
            .map(str::to_owned);
        let Some(stream_url) =
            crate::services::waveform::scan_url(&session, &song, playing_source.as_deref())
        else {
            debug!(song = %song.id, "waveform scan skipped: the song streams as a transcode");
            return Ok(crate::services::waveform::ScanEnd::SkippedTranscode);
        };
        let (server_url, _) = self.auth_gateway.server_config().await;
        self.waveforms
            .scan(
                &server_url,
                &crate::services::waveform::WaveformIdentity::of(&song),
                song.expected_duration_ms(),
                &stream_url,
                cancel,
            )
            .await
    }

    /// Whether this session still scans for waveforms (it stops after a scan
    /// that ran too slowly for the link).
    pub fn waveform_scanning(&self) -> bool {
        self.waveforms.scanning()
    }

    /// The id of the song after the playing one in play order, for the
    /// waveform prefetch.
    pub async fn next_song_id_in_play_order(&self) -> Option<String> {
        let qm = self.queue_service.queue_manager();
        let qm = qm.lock().await;
        qm.next_in_play_order().map(|song| song.id)
    }

    /// The queued `Song` for `song_id`, from the queue's song pool (the UI
    /// holds only the projected rows). Harbour's Instant Mix seeds from the
    /// playing song through it.
    pub async fn queue_song(&self, song_id: &str) -> Option<crate::types::song::Song> {
        let qm = self.queue_service.queue_manager();
        let qm = qm.lock().await;
        qm.get_song(song_id).cloned()
    }

    /// The AutoEq headphone list for the EQ modal's search panel: this
    /// session's copy once read, else the cached list while it is fresh, else
    /// a download from GitHub (`services::autoeq::load_index`).
    /// `force_refresh` downloads it again. `app_version` goes into the
    /// request's user agent (`nokkvi/<version>`), the one thing it sends.
    /// Called only when the user opens the panel or asks for a refresh.
    pub async fn autoeq_index(
        &self,
        force_refresh: bool,
        app_version: &str,
    ) -> Result<Arc<Vec<crate::services::autoeq::AutoEqEntry>>> {
        self.autoeq.index(force_refresh, app_version).await
    }

    /// The AutoEq list this session already read, so the panel's next open
    /// shows it without waiting for a task.
    pub fn autoeq_session_index(&self) -> Option<Arc<Vec<crate::services::autoeq::AutoEqEntry>>> {
        self.autoeq.session_index()
    }

    /// One headphone's AutoEq bands: the cached profile, else a download
    /// from GitHub, parsed with `apo::parse` (a profile that doesn't parse is
    /// an error with its reason and is not cached). Called only when the user
    /// picks the headphone.
    pub async fn autoeq_profile(
        &self,
        entry: &crate::services::autoeq::AutoEqEntry,
        app_version: &str,
    ) -> Result<Vec<crate::audio::eq::EqBand>> {
        self.autoeq.profile(entry, app_version).await
    }

    /// Shared session cache for `resolve_lyrics`. The UI drops entries from it
    /// when the server announces a library change, so lyrics added by a rescan
    /// show up without a restart.
    pub fn lyrics_cache(&self) -> &crate::services::lyrics_source::LyricsSessionCache {
        &self.lyrics_cache
    }

    /// Resolve lyrics for a song through the four-channel chain — the user's own
    /// `.lrc` files, then `getLyricsBySongId`, then LRCLIB downloads already
    /// cached on disk, then the LRCLIB network fetch — caching a hit, and a
    /// miss when the chain was complete (never a failed lookup). The server outranks both LRCLIB channels: its
    /// answer is the user's own library (a sidecar file or the lyrics embedded
    /// in the track's tags), and it wins even when it is plain untimed text.
    /// Iced-free; the UI's `shell_task` drives it with the current index and the
    /// gating opts. Probes are lazy — a store hit never touches the network.
    pub async fn resolve_lyrics(
        &self,
        song: &crate::types::song::Song,
        index: Option<std::sync::Arc<crate::types::lyrics::LyricsIndex>>,
        opts: crate::services::lyrics_source::ResolveOpts,
    ) -> Option<crate::types::lyrics::LrcDocument> {
        use crate::{
            services::lyrics_source::LyricsLookup,
            types::lyrics::{LrcDocument, parse},
        };

        if let Some(cached) = self.lyrics_cache.get(&song.id) {
            return cached;
        }
        // Snapshot BEFORE the chain runs: a library change mid-resolve bumps
        // the generation, and this resolve's verdict is then stale by
        // definition — it consulted the server the change was announcing.
        let generation = self.lyrics_cache.generation();

        let album = (!song.album.is_empty()).then_some(song.album.as_str());
        let length_ms = Some(song.duration.saturating_mul(1000));
        // Both disk channels read a real `.lrc`, so both keep the timestamp
        // requirement spelled out: plain lyrics come from the server or a live
        // LRCLIB answer, never from disk.
        let read_lrc = async |path: std::path::PathBuf| -> LyricsLookup<LrcDocument> {
            let text = match tokio::fs::read_to_string(&path).await {
                Ok(text) => text,
                // The index is built at boot, so a file deleted since is gone
                // for good: an answer, not a failure worth retrying per play.
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => return LyricsLookup::Miss,
                Err(e) => {
                    tracing::debug!(error = %e, "lyrics file read failed");
                    return LyricsLookup::Failed;
                }
            };
            let doc = parse(&text);
            if doc.synced && doc.is_renderable() {
                LyricsLookup::Hit(doc)
            } else {
                LyricsLookup::Miss
            }
        };

        let store = || async {
            let Some(entry) = index
                .as_ref()
                .and_then(|index| index.find_user(&song.artist, &song.title, album, length_ms))
            else {
                return LyricsLookup::Miss;
            };
            read_lrc(entry.path.clone()).await
        };
        let cached = || async {
            let Some(entry) = index
                .as_ref()
                .and_then(|index| index.find_cached(&song.artist, &song.title, album, length_ms))
            else {
                return LyricsLookup::Miss;
            };
            read_lrc(entry.path.clone()).await
        };
        let api = || async {
            let list = match self.lyrics_api().await {
                Ok(service) => service.get_lyrics_by_song_id(&song.id, true).await,
                Err(e) => Err(e),
            };
            let list = match list {
                Ok(list) => list,
                Err(e) => {
                    tracing::debug!(error = %e, "server lyrics fetch failed");
                    return LyricsLookup::Failed;
                }
            };
            // Kind-selection is a pure function beside the converter (which
            // takes one entry) — the server's list is never de-duplicated.
            match crate::types::lyrics::pick_structured(&list).map(LrcDocument::from_structured) {
                Some(doc) if doc.is_renderable() => LyricsLookup::Hit(doc),
                Some(_) | None => LyricsLookup::Miss,
            }
        };
        let lrclib = || async {
            match crate::services::lyrics_source::fetch_lrclib(
                &song.artist,
                &song.title,
                &song.album,
                song.duration,
            )
            .await
            {
                LyricsLookup::Hit((doc, raw)) => {
                    // Only a synced sheet is written; a plain one lives in the
                    // session cache alone (see `LrclibHit`).
                    if let Some(raw) = raw {
                        crate::services::lyrics_source::cache_to_store(&raw, song).await;
                    }
                    LyricsLookup::Hit(doc)
                }
                LyricsLookup::Miss => LyricsLookup::Miss,
                LyricsLookup::Failed => LyricsLookup::Failed,
            }
        };

        let lookup =
            crate::services::lyrics_source::resolve_from(store, api, cached, lrclib, opts).await;
        // The boundary that finally handles: one line naming the winning
        // channel, so a live order question is answered from the log rather
        // than by re-reading this chain.
        let won = match &lookup {
            LyricsLookup::Hit(won) => Some(won),
            LyricsLookup::Miss | LyricsLookup::Failed => None,
        };
        tracing::debug!(
            song_id = %song.id,
            channel = won.map_or("none", |(c, _)| c.as_str()),
            failed = lookup == LyricsLookup::Failed,
            synced = won.is_some_and(|(_, d)| d.synced),
            lines = won.map_or(0, |(_, d)| d.lines.len()),
            "lyrics resolved"
        );
        // A miss is complete when the store index was present, online fetch
        // was allowed, AND the server-extension probe had responded (before it
        // lands the api channel is skipped-but-unknown, so a capable server's
        // lyrics were never consulted). A miss recorded with any channel still
        // pending isn't authoritative: caching it would make the track show
        // "no lyrics" for the rest of the session even after the index lands,
        // the probe responds, or the user enables fetch. Incomplete misses and
        // failures stay uncached so a later replay / re-drive retries the
        // full chain.
        let complete =
            index.is_some() && opts.fetch_online && (opts.songlyrics_ext || opts.ext_probe_landed);
        if let Some(verdict) = crate::services::lyrics_source::session_verdict(&lookup, complete) {
            self.lyrics_cache
                .put_if_current(generation, song.id.clone(), verdict);
        }
        lookup.hit().map(|(_, doc)| doc)
    }
}

// === Queue orchestrator accessor ===
impl AppService {
    /// Borrow-handle for queue-mutation verbs. Holds no state.
    pub(crate) fn queue_orchestrator(&self) -> crate::backend::QueueOrchestrator<'_> {
        crate::backend::QueueOrchestrator::new(&self.queue_service, &self.playback)
    }
}

impl AppService {
    /// Load all internet radio stations via the Radios API.
    pub async fn load_radio_stations(
        &self,
    ) -> Result<Vec<crate::types::radio_station::RadioStation>> {
        let radios_service = self.radios_api().await?;
        radios_service.load_radio_stations().await
    }

    // =========================================================================
    // Radio scrobbling (direct to ListenBrainz + Last.fm; bypasses Navidrome)
    // =========================================================================

    /// One-time move of GUI-entered radio creds from redb into `config.toml`,
    /// run at construction. Earlier builds wrote the ListenBrainz token + Last.fm
    /// key/secret to redb; they're now stored in `[radio_scrobble]` in
    /// config.toml. Copies any non-empty redb value forward only when config.toml
    /// doesn't already define that field (never clobbers a hand-edit), then clears
    /// the redb copies (config.toml is authoritative). Best-effort; non-fatal.
    fn migrate_radio_creds_to_config(storage: &crate::services::state_storage::StateStorage) {
        use crate::services::radio_scrobble::source;

        const KEYS: [(&str, &str); 3] = [
            (LISTENBRAINZ_TOKEN, "listenbrainz_token"),
            (LASTFM_API_KEY, "lastfm_api_key"),
            (LASTFM_API_SECRET, "lastfm_api_secret"),
        ];
        let redb_vals: Vec<(&str, String)> = KEYS
            .iter()
            .filter_map(|(redb_key, field)| {
                storage
                    .load::<String>(redb_key)
                    .ok()
                    .flatten()
                    .filter(|v| !v.trim().is_empty())
                    .map(|v| (*field, v))
            })
            .collect();
        if redb_vals.is_empty() {
            return;
        }

        // Only fill fields config.toml doesn't already define.
        let cfg = source::RadioScrobbleToml::load();
        let defined = |field: &str| match field {
            "listenbrainz_token" => cfg.listenbrainz_token.is_some(),
            "lastfm_api_key" => cfg.lastfm_api_key.is_some(),
            "lastfm_api_secret" => cfg.lastfm_api_secret.is_some(),
            _ => true,
        };
        let pending: Vec<(&str, &str)> = redb_vals
            .iter()
            .filter(|(field, _)| !defined(field))
            .map(|(field, val)| (*field, val.as_str()))
            .collect();
        if !pending.is_empty()
            && let Err(e) = source::write_config_fields(&pending)
        {
            warn!("radio-scrobble redb->config migration failed: {e}");
            return;
        }
        // Clear the redb copies — config.toml now owns these.
        for (redb_key, _) in KEYS {
            clear_legacy_redb_credential(storage, redb_key);
        }
    }

    /// Read a non-empty trimmed string from redb, or `None`.
    fn redb_string(&self, key: &str) -> Option<String> {
        match self.storage.load::<String>(key) {
            Ok(Some(s)) if !s.trim().is_empty() => Some(s),
            _ => None,
        }
    }

    /// Resolve every radio-scrobble credential together from a **single**
    /// config.toml read, each by precedence (env, then `[radio_scrobble]` in
    /// config.toml, then redb — the GUI write target), reporting which layer
    /// supplied each. The one shared resolution used by client construction and
    /// the settings badges — call this once rather than the per-field getters
    /// when more than one credential is needed (each getter re-reads config.toml).
    pub fn radio_credentials(&self) -> crate::services::radio_scrobble::source::RadioCreds {
        use crate::services::radio_scrobble::source;
        let cfg = source::RadioScrobbleToml::load();
        let (listenbrainz_token, listenbrainz_source) = source::resolve_with_source(
            std::env::var(source::ENV_LISTENBRAINZ_TOKEN).ok(),
            cfg.listenbrainz_token.as_deref(),
            self.redb_string(LISTENBRAINZ_TOKEN),
        );
        let (lastfm, lastfm_source) = source::resolve_pair_with_source(
            std::env::var(source::ENV_LASTFM_API_KEY).ok(),
            std::env::var(source::ENV_LASTFM_API_SECRET).ok(),
            cfg.lastfm_api_key.as_deref(),
            cfg.lastfm_api_secret.as_deref(),
            self.redb_string(LASTFM_API_KEY),
            self.redb_string(LASTFM_API_SECRET),
        );
        source::RadioCreds {
            listenbrainz_token,
            listenbrainz_source,
            lastfm,
            lastfm_source,
            lastfm_session: self.redb_string(LASTFM_SESSION_KEY),
            lastfm_username: self.redb_string(LASTFM_USERNAME),
        }
    }

    /// The effective ListenBrainz radio-scrobble token, or `None` when unset.
    /// Convenience over [`Self::radio_credentials`] for single-credential callers
    /// (validate / verify); resolves the same precedence.
    pub fn listenbrainz_token(&self) -> Option<String> {
        self.radio_credentials().listenbrainz_token
    }

    /// The reader of the listens of the token's owner. ListenBrainz is asked
    /// whose the token is once, and again for another token; without one it is
    /// refused like a wrong one.
    pub(crate) async fn own_listens_client(
        &self,
    ) -> std::result::Result<
        crate::services::listenbrainz_history::ListensClient,
        crate::services::listenbrainz_history::ListensError,
    > {
        use crate::services::listenbrainz_history::{ListensClient, ListensError};
        let token = (self.listenbrainz_token()).ok_or(ListensError::TokenRefused)?;
        let mut held = self.listens_client.lock().await;
        if let Some(client) = held.as_ref().filter(|client| client.uses(&token)) {
            return Ok(client.clone());
        }
        let client = ListensClient::for_token(self.radio_scrobble_http.clone(), token).await?;
        *held = Some(client.clone());
        Ok(client)
    }

    /// Persist (or clear, with an empty string) the ListenBrainz token to
    /// `config.toml`'s `[radio_scrobble]` — the GUI write target, so the value
    /// lands where the user can see and hand-edit it — and clear any legacy redb
    /// copy so a stale value can't shadow a cleared config entry.
    pub fn set_listenbrainz_token(&self, token: &str) -> Result<()> {
        crate::services::radio_scrobble::source::write_config_fields(&[(
            "listenbrainz_token",
            token,
        )])?;
        clear_legacy_redb_credential(&self.storage, LISTENBRAINZ_TOKEN);
        Ok(())
    }

    /// Validate an arbitrary ListenBrainz token against the API (for the
    /// settings "Verify" action — does not persist).
    pub async fn validate_listenbrainz_token(&self, token: String) -> Result<TokenValidation> {
        ListenBrainzClient::new(self.radio_scrobble_http.clone(), DEFAULT_API_URL, token)
            .validate_token()
            .await
    }

    /// Validate a token and map to the owning username (possibly empty) on
    /// success, or a human-readable reason on failure. The single shared mapping
    /// used by both the settings "Verify" and "Set token" paths so they can't
    /// drift in how they report success/failure for the same token.
    pub async fn validate_listenbrainz_token_to_name(
        &self,
        token: String,
    ) -> std::result::Result<String, String> {
        let v = self
            .validate_listenbrainz_token(token)
            .await
            .map_err(|e| e.to_string())?;
        if v.valid {
            Ok(v.user_name.unwrap_or_default())
        } else {
            Err(v
                .message
                .unwrap_or_else(|| "token is not valid".to_string()))
        }
    }

    /// The effective Last.fm app key + secret, or `None` when unset. Convenience
    /// over [`Self::radio_credentials`]; the pair always resolves from one layer
    /// so the key + secret can't mismatch across registered apps.
    pub fn lastfm_credentials(&self) -> Option<(String, String)> {
        self.radio_credentials().lastfm
    }

    /// Persist the Last.fm app key + secret to `config.toml`'s `[radio_scrobble]`
    /// (the GUI write target), clearing any legacy redb copies. The session key +
    /// username stay in redb (browser-auth output).
    pub fn set_lastfm_credentials(&self, api_key: &str, api_secret: &str) -> Result<()> {
        let key_before = self.lastfm_credentials().map(|(key, _)| key);
        crate::services::radio_scrobble::source::write_config_fields(&[
            ("lastfm_api_key", api_key),
            ("lastfm_api_secret", api_secret),
        ])?;
        clear_legacy_redb_credential(&self.storage, LASTFM_API_KEY);
        clear_legacy_redb_credential(&self.storage, LASTFM_API_SECRET);
        let key_after = self.lastfm_credentials().map(|(key, _)| key);
        if key_change_invalidates_session(key_before.as_deref(), key_after.as_deref()) {
            debug!("Last.fm API key changed; clearing the session it can no longer sign");
            self.disconnect_lastfm()?;
        }
        Ok(())
    }

    /// The linked Last.fm username, or `None` when not connected.
    pub fn lastfm_username(&self) -> Option<String> {
        self.redb_string(LASTFM_USERNAME)
    }

    /// Last.fm desktop-auth step 1: fetch a request token (needs key+secret).
    /// Returns `(token, authorize_url)` for the browser step.
    pub async fn lastfm_begin_auth(&self) -> Result<(String, String)> {
        let (key, secret) = self
            .lastfm_credentials()
            .ok_or_else(|| anyhow::anyhow!("Set your Last.fm API key and secret first"))?;
        let client = LastfmClient::new(self.radio_scrobble_http.clone(), key, secret);
        let token = client.get_token().await?;
        let url = client.authorize_url(&token);
        Ok((token, url))
    }

    /// Last.fm desktop-auth step 3: exchange an authorized token for a session,
    /// persist the session key + username, and return the username.
    pub async fn lastfm_complete_auth(&self, token: String) -> Result<String> {
        let (key, secret) = self
            .lastfm_credentials()
            .ok_or_else(|| anyhow::anyhow!("Set your Last.fm API key and secret first"))?;
        debug!("Last.fm complete_auth: exchanging token for a session");
        let LastfmSession { name, key: sk } =
            LastfmClient::new(self.radio_scrobble_http.clone(), key, secret)
                .get_session(&token)
                .await?;
        self.storage.save(LASTFM_SESSION_KEY, &sk)?;
        self.storage.save(LASTFM_USERNAME, &name)?;
        debug!("Last.fm complete_auth: session saved for user '{name}'");
        Ok(name)
    }

    /// Clear the Last.fm session (disconnect); keeps the app key/secret.
    pub fn disconnect_lastfm(&self) -> Result<()> {
        self.storage.save(LASTFM_SESSION_KEY, &String::new())?;
        self.storage.save(LASTFM_USERNAME, &String::new())
    }

    /// Clear the stored Last.fm session after Last.fm rejected `rejected_sk`,
    /// unless a newer session has replaced it since (a reconnect that landed
    /// while the request was in flight). Returns whether it cleared, so only
    /// the one outcome that dropped the session tells the user.
    fn drop_rejected_lastfm_session(&self, rejected_sk: &str) -> bool {
        if self.redb_string(LASTFM_SESSION_KEY).as_deref() != Some(rejected_sk) {
            return false;
        }
        match self.disconnect_lastfm() {
            Ok(()) => {
                warn!("Last.fm rejected the stored session key; cleared it, reconnect required");
                true
            }
            Err(e) => {
                warn!("Last.fm rejected the stored session key, and clearing it failed: {e}");
                false
            }
        }
    }

    /// Run a submission against each REQUESTED + configured target concurrently,
    /// returning each target's outcome **independently** so a retry can
    /// re-dispatch only the targets that haven't yet succeeded. Resolves
    /// credentials once (single config.toml read) and builds both clients from
    /// that snapshot. A target that's unrequested or unconfigured yields `None`.
    async fn dispatch_radio<'a, LbFut, LfFut>(
        &'a self,
        targets: ScrobbleTargets,
        lb: impl FnOnce(ListenBrainzClient) -> LbFut,
        lf: impl FnOnce(LastfmClient) -> LfFut,
    ) -> RadioSubmitOutcome
    where
        LbFut: std::future::Future<Output = Result<()>> + 'a,
        LfFut: std::future::Future<Output = Result<()>> + 'a,
    {
        let creds = self.radio_credentials();
        let lb_client = (targets.listenbrainz)
            .then(|| creds.listenbrainz_token.clone())
            .flatten()
            .map(|t| ListenBrainzClient::new(self.radio_scrobble_http.clone(), DEFAULT_API_URL, t));
        let lf_client = (targets.lastfm)
            .then(|| match (&creds.lastfm, &creds.lastfm_session) {
                (Some((k, s)), Some(sk)) => Some(
                    LastfmClient::new(self.radio_scrobble_http.clone(), k.clone(), s.clone())
                        .with_session_key(sk.clone()),
                ),
                _ => None,
            })
            .flatten();
        // The session this send signs with, so a rejection clears only it.
        let lf_session = lf_client.as_ref().and(creds.lastfm_session.as_deref());
        debug!(
            "radio scrobble dispatch: listenbrainz={}, lastfm={}",
            lb_client.is_some(),
            lf_client.is_some()
        );
        // Run both targets concurrently — wall-clock is max(lb, lf), not the
        // sum, so a stalled target can't delay the other.
        let lb_fut = lb_client.map(lb);
        let lf_fut = lf_client.map(lf);
        let (lb_res, lf_res) = match (lb_fut, lf_fut) {
            (Some(a), Some(b)) => {
                let (ra, rb) = tokio::join!(a, b);
                (Some(ra), Some(rb))
            }
            (Some(a), None) => (Some(a.await), None),
            (None, Some(b)) => (None, Some(b.await)),
            (None, None) => (None, None),
        };
        let lastfm_session_dropped = match (&lf_res, lf_session) {
            (Some(Err(e)), Some(sk)) if is_invalid_session(e) => {
                self.drop_rejected_lastfm_session(sk)
            }
            _ => false,
        };
        RadioSubmitOutcome {
            listenbrainz: lb_res.map(|r| r.map_err(|e| e.to_string())),
            lastfm: lf_res.map(|r| r.map_err(|e| e.to_string())),
            lastfm_session_dropped,
        }
    }

    /// Submit a now-playing update for a radio track to every configured target.
    /// Best-effort (no per-target retry): the caller collapses the outcome with
    /// [`RadioSubmitOutcome::into_combined`] after checking
    /// `lastfm_session_dropped`.
    pub async fn radio_scrobble_now_playing(&self, track: ScrobbleTrack) -> RadioSubmitOutcome {
        let track = &track;
        self.dispatch_radio(
            ScrobbleTargets::ALL,
            |c| async move { c.submit_playing_now(track).await },
            |c| async move { c.update_now_playing(track).await },
        )
        .await
    }

    /// Submit a completed listen (timestamped at `started_at`) to the requested
    /// targets, returning each target's outcome so the caller can latch / retry
    /// them independently.
    pub async fn radio_scrobble_submit(
        &self,
        track: ScrobbleTrack,
        started_at: i64,
        targets: ScrobbleTargets,
    ) -> RadioSubmitOutcome {
        let track = &track;
        self.dispatch_radio(
            targets,
            |c| async move { c.submit_listen(track, started_at).await },
            |c| async move { c.scrobble(track, started_at).await },
        )
        .await
    }

    // =========================================================================
    // Whole-library search
    // =========================================================================

    /// The artist's own name, read by id, for Deezer's name search. `None`
    /// when the server has no such artist (a 404, or no id at all), so
    /// Deezer has nothing to ask with. Any other failure is Deezer's half
    /// failing: the caller treats it like a Deezer error, so the list is
    /// never cached thinner because the server hiccuped.
    async fn own_artist_name(&self, artist_id: &str) -> Result<Option<String>> {
        if artist_id.is_empty() {
            return Ok(None);
        }
        match self.artists_api().await?.load_artist(artist_id).await {
            Ok(artist) => Ok(Some(artist.name).filter(|name| !name.trim().is_empty())),
            Err(e) if crate::types::error::NokkviError::is_not_found(&e) => {
                debug!("the server has no artist {artist_id}, so Deezer has no name to ask with");
                Ok(None)
            }
            Err(e) => Err(e.context(format!("reading artist {artist_id}'s name for Deezer"))),
        }
    }

    /// Whether an artist has albums of their own, and so a place in a list of
    /// album artists. One a server before Navidrome 0.56 tells nothing of has.
    pub async fn artist_has_albums(&self, artist_id: &str) -> Result<bool> {
        let artist = self.artists_api().await?.load_artist(artist_id).await?;
        Ok(artist.stats.is_empty()
            || (artist.stats.get("albumartist")).is_some_and(|own| own.album_count > 0))
    }

    /// The artists ListenBrainz and Deezer find similar to one artist, at
    /// most `limit` of them, each stamped with its standing in the library,
    /// the artists the library lacks first. ListenBrainz is asked by the
    /// artist's MusicBrainz id `mbid`, Deezer by their own `name`, each when
    /// `sources` says so and its key is known. Without a `name` (the caller
    /// holds no library row for `artist_id`, only a song's display text such
    /// as "A feat. B", which Deezer's exact match never finds) Deezer's name
    /// is read from the server by id first; a failed read fails Deezer's
    /// half, an artist the server lacks leaves Deezer out. The two lists are
    /// blended
    /// (`artist_recs::blend`). The server is then searched for every name
    /// (its name search, scoped to the active libraries) and the match is
    /// made on the MusicBrainz id first, then the exact name
    /// (`artist_recs::match_library`).
    ///
    /// A service that fails while the other answers leaves the list to the
    /// other; the call fails only when every service asked failed. A failed
    /// server lookup leaves that one artist [`LibraryMatch::Unknown`], except
    /// a rejected session, which fails the whole call so the UI drops to
    /// login. Lookups run a few at a time (a semaphore), so one answer costs
    /// a short burst, not a flood; each owns its inputs, so the whole future
    /// can cross to the UI's task.
    ///
    /// [`LibraryMatch::Unknown`]: crate::types::artist_recs::LibraryMatch::Unknown
    pub async fn similar_artists(
        &self,
        artist_id: &str,
        mbid: Option<&str>,
        name: Option<&str>,
        sources: crate::types::artist_recs::RecSources,
        limit: usize,
    ) -> Result<Vec<crate::types::artist_recs::ArtistRec>> {
        use crate::{
            services::{deezer_similar, listenbrainz_similar},
            types::artist_recs::{LibraryMatch, blend, match_library, unowned_first},
        };

        /// Candidates asked of the server per name. Its search matches
        /// substrings and sorts by name, so a short name ("Low") needs
        /// room for the artists it sits inside.
        const CANDIDATES: usize = 25;
        /// Lookups in flight at once.
        const CONCURRENCY: usize = 4;

        let mbid = mbid.filter(|_| sources.listenbrainz);
        // Deezer's name: the caller's, else read by id. `Some(Err)` is a
        // failed read, which fails Deezer's half below.
        let name: Option<Result<String>> = match name.filter(|n| !n.trim().is_empty()) {
            _ if !sources.deezer => None,
            Some(name) => Some(Ok(name.to_owned())),
            None => self.own_artist_name(artist_id).await.transpose(),
        };
        let (listenbrainz, deezer) = tokio::join!(
            async {
                match mbid {
                    Some(mbid) => Some(listenbrainz_similar::fetch_similar_artists(mbid).await),
                    None => None,
                }
            },
            async {
                match name {
                    Some(Ok(name)) => Some(deezer_similar::fetch_similar_artists(&name).await),
                    Some(Err(e)) => Some(Err(e)),
                    None => None,
                }
            },
        );
        let (listenbrainz, deezer) = match (listenbrainz, deezer) {
            // A rejected session on the name read ends the call as one, so
            // the UI drops to login.
            (Some(Err(_)), Some(Err(dz)))
                if crate::types::error::NokkviError::is_unauthorized(&dz) =>
            {
                return Err(dz);
            }
            (Some(Err(lb)), Some(Err(dz))) => {
                return Err(lb.context(format!("and Deezer failed too: {dz:#}")));
            }
            (Some(Err(e)), None) | (None, Some(Err(e))) => return Err(e),
            (listenbrainz, deezer) => (
                answered_or_logged("ListenBrainz", listenbrainz),
                answered_or_logged("Deezer", deezer),
            ),
        };
        let mut recs = blend(listenbrainz, deezer, limit);
        if recs.is_empty() {
            return Ok(recs);
        }

        let svc = Arc::new(self.artists_api().await?);
        let library_ids = Arc::new(self.active_library_ids_vec());
        let gate = Arc::new(tokio::sync::Semaphore::new(CONCURRENCY));
        let lookups = futures::future::join_all(recs.iter().map(|rec| {
            let svc = Arc::clone(&svc);
            let library_ids = Arc::clone(&library_ids);
            let gate = Arc::clone(&gate);
            let mbid = rec.source.mbid().map(str::to_string);
            let name = rec.name.clone();
            async move {
                let _permit = gate
                    .acquire()
                    .await
                    .context("similar-artist lookup gate closed")?;
                let query = LibraryQuery {
                    sort_mode: "name",
                    sort_order: "ASC",
                    search_query: Some(&name),
                    library_ids: &library_ids,
                    ..Default::default()
                };
                let (artists, _total) = svc
                    .load_artists(&query, false, Some(0), Some(CANDIDATES))
                    .await?;
                Ok::<_, anyhow::Error>(match_library(
                    mbid.as_deref(),
                    &name,
                    artists.iter().map(|a| {
                        (
                            a.id.as_str(),
                            a.name.as_str(),
                            a.mbz_artist_id.as_deref(),
                            a.is_album_artist(),
                        )
                    }),
                ))
            }
        }))
        .await;

        for (rec, lookup) in recs.iter_mut().zip(lookups) {
            rec.library = match lookup {
                Ok(Some(artist)) => LibraryMatch::Found(artist),
                Ok(None) => LibraryMatch::Missing,
                Err(e) if crate::types::error::NokkviError::is_unauthorized(&e) => return Err(e),
                Err(e) => {
                    debug!(
                        "library lookup for similar artist {:?} failed: {e:#}",
                        rec.name
                    );
                    LibraryMatch::Unknown
                }
            };
        }
        unowned_first(&mut recs);
        Ok(recs)
    }

    /// Search the entire library across all five entity types at once and
    /// return them as separate typed groups.
    ///
    /// Fans out the five per-entity browse loaders concurrently (each already
    /// maps the right search param: albums/artists/genres by `name`, songs by
    /// `title`, playlists by `q`) and merges via
    /// [`LibrarySearchResults::from_partial`], which is partial-tolerant — one
    /// flaky endpoint degrades to an empty group rather than blanking the whole
    /// search; `Err` only when all five fail (network down / session gone).
    ///
    /// `per_type_limit` caps every group: albums/artists/songs are limited
    /// server-side, genres/playlists (whose loaders have no limit param) are
    /// truncated inside `from_partial`. Callers should gate on a minimum query
    /// length before invoking — this method itself makes five network calls
    /// unconditionally.
    ///
    /// [`LibrarySearchResults::from_partial`]: crate::types::library_search::LibrarySearchResults::from_partial
    pub async fn search_library(
        &self,
        query: &str,
        per_type_limit: usize,
        library_ids: &[i32],
    ) -> Result<crate::types::library_search::LibrarySearchResults> {
        let q = query.trim();

        // Albums / artists / songs go through per-call native API services
        // (constructed by the `*_api()` factories), NOT the shared
        // Albums/Artists/Songs service singletons. Those singletons' raw-page
        // loaders write `total_count` on a process-wide reactive property that
        // the Albums/Artists/Songs browse views read to drive pagination — a
        // search fan-out firing on every keystroke would clobber their totals
        // mid-scroll. A freshly-constructed API service has no such shared
        // state; the search total is unused, so it is dropped like the
        // genres/playlists groups below. Artists: `album_artists_only = false`
        // so a search sees every artist, not just album artists. Each factory's
        // "not authenticated" error folds into the group's Result so one
        // failure degrades that group rather than failing the whole search.
        let albums_fut = async {
            let svc = self.albums_api().await?;
            svc.load_albums(
                &LibraryQuery {
                    sort_mode: "name",
                    sort_order: "ASC",
                    search_query: Some(q),
                    library_ids,
                    ..Default::default()
                },
                Some(0),
                Some(per_type_limit),
            )
            .await
            .map(|(albums, _total)| albums)
        };
        let artists_fut = async {
            let svc = self.artists_api().await?;
            svc.load_artists(
                &LibraryQuery {
                    sort_mode: "name",
                    sort_order: "ASC",
                    search_query: Some(q),
                    library_ids,
                    ..Default::default()
                },
                false,
                Some(0),
                Some(per_type_limit),
            )
            .await
            .map(|(artists, _total)| artists)
        };
        let songs_fut = async {
            let svc = self.songs_api().await?;
            svc.load_songs(
                &LibraryQuery {
                    sort_mode: "title",
                    sort_order: "ASC",
                    search_query: Some(q),
                    library_ids,
                    ..Default::default()
                },
                Some(0),
                Some(per_type_limit),
            )
            .await
            .map(|(songs, _total)| songs)
        };

        // Genres / playlists are Subsonic-factory services; fold the
        // "not authenticated" construction error into the group's Result so a
        // single failure degrades that group instead of failing the whole
        // search (from_partial only errs when ALL five fail). Their loaders
        // return `(Vec, total)` — drop the count.
        let genres_fut = async {
            let svc = self.genres_api().await?;
            svc.load_genres_with_libraries("name", "ASC", Some(q), library_ids)
                .await
                .map(|(genres, _total)| genres)
        };
        let playlists_fut = async {
            let svc = self.playlists_api().await?;
            svc.load_playlists_with_libraries("name", "ASC", Some(q), library_ids)
                .await
                .map(|(playlists, _total)| playlists)
        };

        let (artists, albums, songs, genres, playlists) = futures::join!(
            artists_fut,
            albums_fut,
            songs_fut,
            genres_fut,
            playlists_fut
        );

        crate::types::library_search::LibrarySearchResults::from_partial(
            artists,
            albums,
            songs,
            genres,
            playlists,
            per_type_limit,
        )
    }

    // =========================================================================
    // Batch Orchestration Methods
    //
    // These methods receive a `BatchPayload` and resolve it continuously, flattening
    // the ordered batch items into a de-duplicated `Vec<Song>`.
    // =========================================================================

    /// Resolve a `BatchPayload` into a flat, ordered, de-duplicated Vec of Songs.
    pub async fn resolve_batch(
        &self,
        batch: crate::types::batch::BatchPayload,
    ) -> Result<Vec<crate::types::song::Song>> {
        self.library_orchestrator().resolve_batch(batch).await
    }

    /// Play a batch. Replaces the current queue and starts playing.
    pub async fn play_batch(
        &self,
        batch: crate::types::batch::BatchPayload,
        shuffle: OneShotShuffle,
    ) -> Result<()> {
        self.dispatch_shuffled(
            SongSource::Batch(batch),
            QueueVerb::Play(StartPosition::First),
            shuffle,
        )
        .await
    }

    /// Add a batch to the queue (append).
    /// Returns the number of songs added (a whole playlist or album is one
    /// batch item), for the confirmation toast.
    pub async fn add_batch_to_queue(
        &self,
        batch: crate::types::batch::BatchPayload,
    ) -> Result<usize> {
        self.add_source_to_queue(SongSource::Batch(batch)).await
    }

    /// Insert a batch at a specific position in the queue. Returns the number
    /// of songs inserted, as [`Self::add_batch_to_queue`] does.
    pub async fn insert_batch_at_position(
        &self,
        batch: crate::types::batch::BatchPayload,
        position: usize,
    ) -> Result<usize> {
        self.insert_source_at_position(SongSource::Batch(batch), position)
            .await
    }

    /// Add what `source` resolves to at the end of the queue (ahead of
    /// pending Autoplay rows). Returns the number of songs added. The row
    /// route's add (Enter in the split view's library pane) and every batch
    /// add go through it.
    pub async fn add_source_to_queue(&self, source: SongSource) -> Result<usize> {
        self.dispatch_counted(source, QueueVerb::Enqueue, OneShotShuffle::None)
            .await
    }

    /// Insert what `source` resolves to at `position` in the queue. Returns
    /// the number of songs inserted.
    pub async fn insert_source_at_position(
        &self,
        source: SongSource,
        position: usize,
    ) -> Result<usize> {
        self.dispatch_counted(source, QueueVerb::InsertAt(position), OneShotShuffle::None)
            .await
    }

    /// Enter / Click Behavior = Append & Play: keep the queue, add what
    /// `source` resolves to (one-shot shuffled when asked), and play the
    /// first song added, by the `entry_id` its append handed out. Returns the
    /// number of songs added.
    pub async fn add_source_and_play(
        &self,
        source: SongSource,
        shuffle: OneShotShuffle,
    ) -> Result<usize> {
        self.dispatch_counted(source, QueueVerb::EnqueueAndPlay, shuffle)
            .await
    }

    // =========================================================================
    // Trawl Mix Methods
    //
    // A trawl crate resolves through `LibraryOrchestrator::resolve_trawl`
    // (per-seed fetch → length/rating filters → sample cap → blend) and then
    // dispatches the pre-blended list as `SongSource::Preloaded` — the blend
    // IS the ordering, so no one-shot shuffle is layered on top.
    // =========================================================================

    /// Resolve the trawl crate and replace the queue with the blended mix.
    pub async fn play_trawl(&self, mix: &crate::types::trawl::TrawlCrate) -> Result<()> {
        let songs = self.library_orchestrator().resolve_trawl(mix).await?;
        self.dispatch_shuffled(
            SongSource::Preloaded(songs),
            QueueVerb::Play(StartPosition::First),
            OneShotShuffle::None,
        )
        .await
    }

    /// Resolve the trawl crate WITHOUT touching the queue — the blended
    /// song ids in play order, for the Save-Mix-as-Playlist flow.
    pub async fn resolve_trawl_song_ids(
        &self,
        mix: &crate::types::trawl::TrawlCrate,
    ) -> Result<Vec<String>> {
        let songs = self.library_orchestrator().resolve_trawl(mix).await?;
        Ok(songs.into_iter().map(|s| s.id).collect())
    }

    /// Resolve the trawl crate and append the blended mix to the queue.
    /// Returns the number of songs added, for the confirmation toast.
    pub async fn add_trawl_to_queue(&self, mix: &crate::types::trawl::TrawlCrate) -> Result<usize> {
        let songs = self.library_orchestrator().resolve_trawl(mix).await?;
        self.dispatch_counted(
            SongSource::Preloaded(songs),
            QueueVerb::Enqueue,
            OneShotShuffle::None,
        )
        .await
    }

    // =========================================================================
    // Instant Mix Methods
    //
    // An instant mix is songs LIKE a few seeds; the mix itself never holds a
    // seed: `backend::instant_mix` walks each seed's similar-songs ladder,
    // merges one per seed around and cuts to `INSTANT_MIX_TRACKS`. A mix that
    // plays is resolved first (`resolve_instant_mix`) and played by the UI
    // once it is here, which also decides whether a lone song seed leads the
    // queue (`play_songs`, or `continue_with_mix` behind the current song);
    // Harbour's Shift+A resolves and appends in one go
    // (`add_instant_mix_to_queue`, seeds from
    // `types::instant_mix::pick_instant_mix_seeds`).
    // =========================================================================

    /// Resolve an instant mix for `seeds` against the active libraries,
    /// leaving out the ids in `exclude` and, like every mix, the songs rated
    /// at or under the Skip Low-Rated Songs setting as it is now.
    async fn resolve_seed_mix(
        &self,
        seeds: Vec<crate::types::song::Song>,
        exclude: &HashSet<String>,
    ) -> Result<Vec<crate::types::song::Song>> {
        use crate::backend::instant_mix::{ServerMixSource, mix_rng, resolve_instant_mix};
        let seeds = Self::song_seeds(seeds);
        let skip = self.settings_service.skip_low_rated().await;
        let library_ids = self.active_library_ids_vec();
        let orch = self.library_orchestrator();
        let source = ServerMixSource {
            orch: &orch,
            library_ids: &library_ids,
        };
        resolve_instant_mix(&source, &seeds, exclude, skip, mix_rng()).await
    }

    /// Song seeds as the ladder's [`crate::types::batch::BatchItem`]s.
    fn song_seeds(seeds: Vec<crate::types::song::Song>) -> Vec<crate::types::batch::BatchItem> {
        seeds
            .into_iter()
            .map(|song| crate::types::batch::BatchItem::Song(Box::new(song)))
            .collect()
    }

    /// Resolve an instant mix like the rows the user picked (a row menu's
    /// Instant Mix: one row or a multi-selection, of any kind) against the
    /// active libraries, WITHOUT touching the queue or playback
    /// ([`resolve_picked_mix`]). The picked rows are never filtered by
    /// rating; the songs found for them leave out the ones rated at or under
    /// the Skip Low-Rated Songs setting as it is now. The UI plays the songs
    /// once they are here
    /// ([`Self::play_songs`], or [`Self::continue_with_mix`] when the seed is
    /// the song playing), so the seconds a slow similarity agent takes pass
    /// with the queue, the Playing From header and a playing station as they
    /// were, and a failed mix changes nothing.
    ///
    /// [`resolve_picked_mix`]: crate::backend::instant_mix::resolve_picked_mix
    pub async fn resolve_instant_mix(
        &self,
        picked: Vec<crate::types::batch::BatchItem>,
    ) -> Result<Vec<crate::types::song::Song>> {
        use crate::backend::instant_mix::{ServerMixSource, mix_rng, resolve_picked_mix};
        let skip = self.settings_service.skip_low_rated().await;
        let library_ids = self.active_library_ids_vec();
        let orch = self.library_orchestrator();
        let source = ServerMixSource {
            orch: &orch,
            library_ids: &library_ids,
        };
        resolve_picked_mix(&source, picked, skip, mix_rng()).await
    }

    /// Keep the playing song playing and make `songs` (a resolved mix) the
    /// rest of the queue: the queue's current row (whatever plays by now;
    /// the track can change while the server answers the mix) stays, every
    /// other row goes and the songs land behind it, without the current
    /// row's song. Decided under one queue lock from the live cursor, so the
    /// playing row is never removed and the engine is left alone (only the
    /// gapless prep is reset). With no current row, the songs replace the
    /// queue and play from the first. Returns how many songs were added.
    pub async fn continue_with_mix(&self, songs: Vec<crate::types::song::Song>) -> Result<usize> {
        use crate::{
            backend::instant_mix::NOTHING_SIMILAR_ERROR, services::queue::KeepCurrentAppend,
        };
        match self.queue_service.keep_current_and_append(songs).await {
            KeepCurrentAppend::Appended { added, effect } => {
                effect.apply_to(&self.audio_engine()).await;
                if added == 0 {
                    // The mix held only the song that plays now.
                    return Err(anyhow::anyhow!(NOTHING_SIMILAR_ERROR));
                }
                Ok(added)
            }
            KeepCurrentAppend::NoCurrentRow(songs) => {
                let added = songs.len();
                self.dispatch_shuffled(
                    SongSource::Preloaded(songs),
                    QueueVerb::Play(StartPosition::First),
                    OneShotShuffle::None,
                )
                .await?;
                Ok(added)
            }
        }
    }

    /// The song ids in the queue, in its own order: what a save of the queue
    /// writes. The Queue view's rows come after a reload, so while one is on
    /// its way they can miss songs.
    pub async fn queue_song_ids(&self) -> Vec<String> {
        let qm = self.queue_service.queue_manager();
        qm.lock().await.song_ids_snapshot()
    }

    /// Append an instant mix for `seeds` to the queue, leaving out the songs
    /// the queue holds when the resolve starts (the ladder tops up past
    /// them). Only adds. Returns how many songs were added.
    pub async fn add_instant_mix_to_queue(
        &self,
        seeds: Vec<crate::types::song::Song>,
    ) -> Result<usize> {
        let queued: HashSet<String> = self.queue_song_ids().await.into_iter().collect();
        let songs = self.resolve_seed_mix(seeds, &queued).await?;
        self.dispatch_counted(
            SongSource::Preloaded(songs),
            QueueVerb::Enqueue,
            OneShotShuffle::None,
        )
        .await
    }

    // =========================================================================
    // Autoplay
    //
    // While the mode is on, the UI asks for a batch when the queue runs low
    // (`types::autoplay::autoplay_wants_fill`) and after it ran out
    // (`queue_ran_out_epoch` moved). A batch is `AUTOPLAY_BATCH` songs like
    // the last few of the listening trail, through the instant-mix ladder's
    // Autoplay plan, appended as marked rows that user appends then go
    // ahead of (`QueueManager::enqueue_songs`).
    // =========================================================================

    /// Top the queue up with an Autoplay batch when one is wanted, and say
    /// what happened. Never plays anything.
    ///
    /// 1. Under the queue lock: with `after_run_out == false` a batch is
    ///    wanted while Repeat is off and a current row has at most
    ///    [`AUTOPLAY_LOW_WATERMARK`] songs after it in play order; with
    ///    `after_run_out == true` while Repeat is off and NO row is current
    ///    (the queue ended and nothing was started since), the trail then
    ///    being the play history alone. The seeds are the last
    ///    [`AUTOPLAY_SEEDS`] distinct songs of the trail
    ///    ([`pick_autoplay_seeds`]); every song in the queue or the play
    ///    history is left out of the batch, and so is every song rated at
    ///    or under the Skip Low-Rated Songs setting, read before each batch
    ///    resolves, so a change counts from the next batch. The Autoplay
    ///    setting is not read here:
    ///    the UI asks only while the mode is on, and the toggle's write may
    ///    not have landed yet.
    /// 2. The batch resolves with no lock held (seconds on a slow
    ///    similarity agent).
    /// 3. Under the queue lock again, the batch is appended only if
    ///    Autoplay is on and it is still wanted: the step-1 rule, except that
    ///    a fill started with a current row whose queue ran out meanwhile
    ///    (no row current now, Repeat still off, and
    ///    [`Self::queue_ran_out_epoch`] moved since step 1) still appends,
    ///    so the songs aren't resolved twice. Songs queued meanwhile are
    ///    dropped.
    ///
    /// A rejected session is the one error; a failed request reads as
    /// nothing found, like the instant mix's ladder.
    ///
    /// [`AUTOPLAY_LOW_WATERMARK`]: crate::types::autoplay::AUTOPLAY_LOW_WATERMARK
    /// [`AUTOPLAY_SEEDS`]: crate::types::autoplay::AUTOPLAY_SEEDS
    /// [`pick_autoplay_seeds`]: crate::types::autoplay::pick_autoplay_seeds
    pub async fn autoplay_top_up(
        &self,
        after_run_out: bool,
    ) -> Result<crate::types::autoplay::AutoplayOutcome> {
        use crate::{
            backend::instant_mix::{MixPlan, ServerMixSource, mix_rng, resolve_mix},
            types::{
                autoplay::{
                    AUTOPLAY_SEEDS, AutoplayOutcome, autoplay_wants_fill, autoplay_wants_resume,
                    pick_autoplay_seeds,
                },
                queue::RepeatMode,
            },
        };
        // Whether a batch is wanted for this queue state. `ran_out_since`
        // is false at step 1 (nothing to compare yet).
        let wanted = |repeat_in_effect: RepeatMode, runway: Option<usize>, ran_out_since: bool| {
            let repeat_off = repeat_in_effect == RepeatMode::None;
            if after_run_out {
                autoplay_wants_resume(true, repeat_off, runway)
            } else {
                autoplay_wants_fill(true, repeat_off, runway)
                    || (ran_out_since && autoplay_wants_resume(true, repeat_off, runway))
            }
        };

        let queue_manager = self.queue_service.queue_manager();
        let (seeds, exclude, epoch) = {
            let qm = queue_manager.lock().await;
            let epoch = self.playback.queue_ran_out_epoch();
            if !wanted(qm.get_queue().repeat_in_effect(), qm.runway(), false) {
                return Ok(AutoplayOutcome::NotNeeded);
            }
            let seeds = pick_autoplay_seeds(&qm.autoplay_trail(), AUTOPLAY_SEEDS);
            (seeds, qm.queued_or_heard_song_ids(), epoch)
        };
        if seeds.is_empty() {
            return Ok(AutoplayOutcome::NotNeeded);
        }

        let skip = self.settings_service.skip_low_rated().await;
        let songs = {
            let seeds = Self::song_seeds(seeds);
            let plan = MixPlan::AUTOPLAY.skipping(skip);
            let library_ids = self.active_library_ids_vec();
            let orch = self.library_orchestrator();
            let source = ServerMixSource {
                orch: &orch,
                library_ids: &library_ids,
            };
            resolve_mix(&source, &seeds, &exclude, plan, mix_rng())
                .await?
                .songs
        };

        if !self.settings_service.autoplay_enabled().await {
            return Ok(AutoplayOutcome::NotNeeded);
        }
        let (first_entry_id, count, ran_out, effect) = {
            let mut qm = queue_manager.lock().await;
            let now_epoch = self.playback.queue_ran_out_epoch();
            let ran_out_since = now_epoch != epoch;
            if !wanted(
                qm.get_queue().repeat_in_effect(),
                qm.runway(),
                ran_out_since,
            ) {
                return Ok(AutoplayOutcome::NotNeeded);
            }
            let present = qm.queued_or_heard_song_ids();
            let fresh: Vec<crate::types::song::Song> = songs
                .into_iter()
                .filter(|song| !present.contains(&song.id))
                .collect();
            if fresh.is_empty() {
                return Ok(AutoplayOutcome::NothingFound);
            }
            let ran_out = qm.runway().is_none().then_some(now_epoch);
            let appended = qm.append_autoplay_songs(fresh);
            (
                appended.entry_ids.first().copied(),
                appended.entry_ids.len(),
                ran_out,
                appended.effect,
            )
        };
        // The engine lock is never taken under the queue lock.
        effect.apply_to(&self.audio_engine()).await;
        debug!(
            "Autoplay added {count} songs (after_run_out={after_run_out}, skip_low_rated={skip})"
        );
        Ok(match first_entry_id {
            Some(first_entry_id) => AutoplayOutcome::Added {
                count,
                first_entry_id,
                ran_out,
            },
            // A non-empty append always hands out an id.
            None => AutoplayOutcome::NothingFound,
        })
    }

    /// Remove the Autoplay rows that have not played yet (the ones after the
    /// current row in play order), as when Autoplay is turned off. The
    /// current row is never among them, so playback is left alone and only
    /// the gapless prep resets. Returns the removed rows' `entry_id`s (empty
    /// when there were none).
    pub async fn clear_pending_autoplay(&self) -> Vec<u64> {
        let (removed, effect) = self.queue_service.clear_pending_autoplay().await;
        effect.apply_to(&self.audio_engine()).await;
        removed
    }

    /// After the queue ran out and a batch landed, play its first row
    /// (`first_entry_id` of [`crate::types::autoplay::AutoplayOutcome::Added`])
    /// and continue into the rest of the batch, shuffle or not: no shuffle
    /// re-anchor, so the played rows stay played. Plays only while no row is
    /// current and the engine is stopped; `Ok(false)` when it did nothing
    /// (the user started or cued something since, a station included, or
    /// the row is gone). Not a queue replace.
    pub async fn resume_into_autoplay(&self, entry_id: u64) -> Result<bool> {
        self.playback.resume_into_autoplay(entry_id).await
    }

    /// How many times playback ended because the queue had no next song
    /// ([`PlaybackController::queue_ran_out_epoch`]). The UI's tick carries
    /// it; Autoplay resumes playback when it moves.
    pub fn queue_ran_out_epoch(&self) -> u64 {
        self.playback.queue_ran_out_epoch()
    }

    /// How many tracks ended by themselves
    /// ([`PlaybackController::went_on_epoch`]). The UI's tick carries it: moved
    /// since a play began, that play ran to its end.
    pub fn went_on_epoch(&self) -> u64 {
        self.playback.went_on_epoch()
    }

    /// The last of those ends that was cut short
    /// ([`PlaybackController::last_cut_end`]).
    pub fn last_cut_end(&self) -> u64 {
        self.playback.last_cut_end()
    }

    /// Remove queue rows by per-row `entry_id` and keep the audio engine in
    /// sync. Targets specific rows rather than every row matching a song_id,
    /// so right-click "Remove from queue" on one of several duplicate rows
    /// leaves the other duplicates playing.
    ///
    /// The bare [`QueueService::remove_entries_by_ids`] only mutates queue
    /// state. If the currently-playing row is among those removed, the
    /// queue's `current_index` is clamped to the next valid slot — but the
    /// engine keeps decoding the removed song's URL, so the UI would
    /// advertise a different "now playing" track than the engine is
    /// producing.
    ///
    /// This method closes that gap: snapshot what the navigator was playing,
    /// resolve the removed entry_ids back to song_ids before mutating (so
    /// the aftermath plan can ask "was the playing song among the removed?"),
    /// mutate the queue, then ask
    /// [`crate::services::playback::decide_removal_aftermath`] whether the
    /// engine needs to swap sources or stop, and execute that plan via
    /// [`PlaybackController::apply_removal_aftermath`]. The reactive UI
    /// projection happens atomically inside `remove_entries_by_ids`; the
    /// aftermath step does engine/navigator work only and never mutates the
    /// queue, so no trailing refresh is needed.
    ///
    /// `radio_stream_url` is the station the UI is in radio mode for, if any.
    /// When that stream is what the engine is producing, the queue is just a
    /// list the user is editing, so the aftermath only retargets the navigator
    /// and the engine is never named — otherwise removing the navigator's row
    /// swapped a queue song in under the station's name, and emptying the queue
    /// stopped the stream.
    pub async fn remove_queue_entries(
        &self,
        entry_ids: &[u64],
        radio_stream_url: Option<&str>,
    ) -> Result<()> {
        if entry_ids.is_empty() {
            return Ok(());
        }

        let was_playing_id = self.playback.current_song_id().await;
        // The engine's *real* transport state — distinct from "the navigator
        // names a current song" (which is true on a freshly-reopened, stopped
        // queue). Snapshotted here, before the mutation, as an independent
        // one-shot engine lock so removing the current row of a stopped/paused
        // app re-cues the engine without starting playback.
        //
        // The radio mode comes from the UI (`ActivePlayback`) rather than the
        // engine, whose `stream_is_infinite` follows the decoder and so lags a
        // station start. The engine's own source decides whether that station
        // is actually what it is producing — see `RemovalTransport::from_engine`.
        let (engine_source, engine_playing) = self.playback.engine_source_snapshot().await;
        let transport = crate::services::playback::RemovalTransport::from_engine(
            radio_stream_url,
            &engine_source,
            engine_playing,
        );

        // Resolve the entry_ids → their song_ids *before* the removal, in one
        // pass over the rows. The post-removal queue no longer holds those
        // entries, and `decide_removal_aftermath` needs the song_ids to ask
        // "was the currently-playing song among the removed?".
        let removed_song_ids: Vec<String> = {
            let targets: HashSet<u64> = entry_ids.iter().copied().collect();
            let qm_arc = self.queue_service.queue_manager();
            let qm = qm_arc.lock().await;
            qm.rows()
                .iter()
                .filter(|row| targets.contains(&row.entry_id))
                .map(|row| row.song_id.clone())
                .collect()
        };

        let effect = self.queue_service.remove_entries_by_ids(entry_ids).await;

        let plan = {
            let qm_arc = self.queue_service.queue_manager();
            let qm = qm_arc.lock().await;
            crate::services::playback::decide_removal_aftermath(
                &qm,
                was_playing_id.as_deref(),
                &removed_song_ids,
                transport,
            )
        };

        let aftermath = self.playback.apply_removal_aftermath(plan).await;
        // `apply_removal_aftermath` invalidates engine prep on the
        // `LoadNewCurrent` path (via `load_track_with_rg`), but the
        // `NoCurrentChange` branch doesn't touch the engine — the
        // removed row could still be the song the engine had buffered
        // as the next gapless track. Always discharge the
        // `NextTrackResetEffect`, even when the aftermath's `play()`
        // failed, so that case can't leave a stale prepared decoder
        // pointing at a vanished queue row.
        effect.apply_to(&self.audio_engine()).await;

        aftermath
    }

    /// Remove Duplicates from the queue: drop every later copy of a song,
    /// keeping the row under the play cursor as its song's copy, and return
    /// the dropped `entry_id`s for the UI to mirror (empty: none found).
    ///
    /// The rows are decided in the backend, under the queue lock, from the
    /// live cursor ([`QueueService::remove_duplicates`]); a UI mirror of the
    /// cursor lags a track change, and dropping the row that just started
    /// would cut the song. With the cursor row kept by construction, playback
    /// never has to follow the queue, so this skips
    /// [`crate::services::playback::decide_removal_aftermath`] on purpose:
    /// that plan keys on the navigator's song, which can differ from the
    /// cursor's and would then stop a station or reload the engine.
    /// Only the gapless prep is reset, since a dropped row may be the
    /// prepared next track.
    pub async fn remove_queue_duplicates(&self) -> Vec<u64> {
        let (dropped, effect) = self.queue_service.remove_duplicates().await;
        // Nothing written, nothing to reset: an armed crossfade stays armed.
        if !dropped.is_empty() {
            effect.apply_to(&self.audio_engine()).await;
        }
        dropped
    }

    /// Move queue rows, addressed by per-row `entry_id` (a drag, Shift+↑ /
    /// Shift+↓, one row or a selection).
    /// Resolves entry_ids → current queue positions under the queue lock,
    /// then reorders atomically. See
    /// [`crate::services::queue::QueueManager::move_batch_by_entry_ids`]
    /// for the per-row identity preservation contract; discharges the
    /// resulting `NextTrackResetEffect` against the engine.
    pub async fn move_queue_batch_by_entry_ids(
        &self,
        entry_ids: Vec<u64>,
        target: crate::types::queue::MoveBatchTarget,
    ) {
        let effect = self
            .queue_service
            .move_batch_by_entry_ids(&entry_ids, target)
            .await;
        effect.apply_to(&self.audio_engine()).await;
    }

    /// "Play Next" from the queue's row menu: move the rows right after the
    /// current one ([`crate::services::queue::QueueManager::play_next`]) and
    /// discharge the resulting effect against the engine.
    pub async fn play_next_in_queue(&self, entry_ids: Vec<u64>) {
        let effect = {
            let qm_arc = self.queue_service.queue_manager();
            let mut qm = qm_arc.lock().await;
            qm.play_next(&entry_ids)
        };
        effect.apply_to(&self.audio_engine()).await;
    }

    /// Sort the queue physically by `mode` + `ascending`, persist the new
    /// sort prefs, and discharge the resulting `NextTrackResetEffect`. `Random` falls through to
    /// `shuffle_queue` (which doesn't persist).
    pub async fn sort_queue(&self, mode: QueueSortMode, ascending: bool) -> Result<()> {
        self.reorder_queue(mode, ascending).await;
        self.settings_service.set_queue_prefs(mode, ascending).await
    }

    /// Re-shuffle the queue (the `Random` sort-mode dispatch). Same as
    /// [`Self::sort_queue`] but skips the prefs persistence — picking
    /// `Random` is not a deterministic preference worth saving.
    pub async fn shuffle_queue_randomly(&self) {
        self.reorder_queue(QueueSortMode::Random, true).await;
    }

    /// The reorder behind [`Self::sort_queue`] and
    /// [`Self::shuffle_queue_randomly`]: sort the queue rows under the queue
    /// lock, then discharge the reset against the engine.
    async fn reorder_queue(&self, mode: QueueSortMode, ascending: bool) {
        let effect = {
            let qm_arc = self.queue_service.queue_manager();
            let mut qm = qm_arc.lock().await;
            qm.sort_queue(mode, ascending)
        };
        effect.apply_to(&self.audio_engine()).await;
    }

    /// Put the queue's rows in `order` (their `entry_id`s). The saved sort
    /// preference and a shuffled play order stay.
    pub async fn arrange_queue(&self, order: &[u64]) {
        let effect = {
            let qm_arc = self.queue_service.queue_manager();
            let mut qm = qm_arc.lock().await;
            qm.arrange_rows(order)
        };
        effect.apply_to(&self.audio_engine()).await;
    }

    /// Clear the queue: empty the queue model, stop the engine and drop its source unless a station owns it, and
    /// point the navigator at no song. Discharges the `NextTrackResetEffect`
    /// produced by `set_queue` so a previously prepared gapless decoder
    /// doesn't outlive the cleared queue.
    ///
    /// `radio_stream_url` is the station the UI is in radio mode for, if any
    /// (`ActivePlayback::radio_station()`'s `stream_url`), classified through
    /// the same [`RemovalTransport::from_engine`] as
    /// [`Self::remove_queue_entries`]: when that stream is what the engine is
    /// producing, the queue is just a list the user is editing, so clearing
    /// it leaves the stream playing, the same as removing every row by hand.
    /// The classification and the stop share one engine lock, so a source
    /// change can't land between them. The returned outcome tells the UI
    /// which way it went, so it clears the visualizer only when the engine
    /// stopped.
    ///
    /// [`RemovalTransport::from_engine`]: crate::services::playback::RemovalTransport::from_engine
    pub async fn clear_queue(
        &self,
        radio_stream_url: Option<&str>,
    ) -> crate::services::playback::ClearQueueOutcome {
        use crate::services::playback::{ClearQueueOutcome, RemovalTransport};

        let engine_arc = self.audio_engine();
        let outcome = {
            let mut engine = engine_arc.lock().await;
            let transport = RemovalTransport::from_engine(
                radio_stream_url,
                engine.source(),
                matches!(engine.state(), crate::audio::engine::PlaybackState::Playing),
            );
            if transport == RemovalTransport::StreamingRadio {
                ClearQueueOutcome::StationKept
            } else {
                engine.stop_and_unload().await;
                ClearQueueOutcome::EngineStopped
            }
        };
        let effect = self.queue_service.set_queue(Vec::new(), None).await;
        // The cleared queue holds no song, so the navigator must not keep
        // naming the pre-clear one (it would record a phantom history entry
        // on the next play).
        self.playback.clear_current_song_id().await;
        effect.apply_to(&engine_arc).await;
        outcome
    }
}

// =============================================================================
// === Multi-library filter ===
// =============================================================================
impl AppService {
    /// Snapshot the currently-active library (music folder) IDs.
    ///
    /// An empty set is the explicit "all libraries" default — every
    /// `load_*` wrapper should omit the `library_id` filter param in
    /// that case (Navidrome auto-scopes to user-accessible libraries).
    pub fn active_library_ids(&self) -> HashSet<i32> {
        self.active_library_ids.read().clone()
    }

    /// Snapshot the currently-active library IDs as a sorted `Vec<i32>`.
    /// Convenience for callers that want to pass the IDs to a
    /// `library_ids: &[i32]` argument — sorting yields a stable wire
    /// order across calls so cache keys can use the slice directly.
    pub fn active_library_ids_vec(&self) -> Vec<i32> {
        let mut v: Vec<i32> = self.active_library_ids.read().iter().copied().collect();
        v.sort_unstable();
        v
    }

    /// Snapshot the last-seen full list of libraries reported by the
    /// server. Empty until [`Self::refresh_libraries`] succeeds at least
    /// once.
    pub fn all_libraries(&self) -> Vec<Library> {
        self.all_libraries.read().clone()
    }

    /// Number of libraries currently known to the client (the size of
    /// the popover's list). Cheap, avoids cloning the `Vec`.
    pub fn library_count(&self) -> usize {
        self.all_libraries.read().len()
    }

    /// Switch a library on or off, persisting the new set to redb. Returns
    /// whether it is on now.
    ///
    /// The empty set is "every library", drawn as every box checked, so a
    /// click there switches that one library off and leaves the others on.
    /// Switching the last missing one back on is "every library" again, which
    /// takes in one added to the server later.
    ///
    /// Persistence is a best-effort sync write — a failure is logged
    /// at `warn!` and the in-memory state still reflects the toggle so
    /// the UI doesn't appear to swallow the click. The next successful
    /// toggle will re-attempt persistence with the latest snapshot.
    pub fn toggle_library(&self, id: i32) -> bool {
        let all: HashSet<i32> = self.all_libraries.read().iter().map(|l| l.id).collect();
        let (snapshot, now_active) = {
            let mut guard = self.active_library_ids.write();
            if guard.is_empty() && all.len() > 1 && all.contains(&id) {
                guard.extend(all.iter().copied().filter(|other| *other != id));
            } else if !guard.remove(&id) {
                guard.insert(id);
                clear_when_all(&mut guard, &all);
            }
            let now_active = guard.contains(&id) || (guard.is_empty() && all.contains(&id));
            (guard.clone(), now_active)
        };

        if let Err(e) = self.storage.save_binary(ACTIVE_LIBRARY_IDS, &snapshot) {
            warn!("[APP SERVICE] failed to persist active_library_ids after toggling {id}: {e}");
        }

        now_active
    }

    /// Refresh the cached library list from the server and prune the
    /// active selection of any IDs no longer present.
    ///
    /// Returns the new `Vec<Library>` so callers can update view state
    /// without re-reading the lock. The pruning step persists the
    /// pruned `active_library_ids` only if at least one ID was actually
    /// removed (avoids redundant redb writes).
    pub async fn refresh_libraries(&self) -> Result<Vec<Library>> {
        let service = self.libraries_api().await?;
        let libraries = service.load().await?;
        self.apply_library_refresh(libraries.clone());
        Ok(libraries)
    }

    /// Apply a refreshed library list to the in-memory caches, pruning
    /// `active_library_ids` of any IDs no longer present (what is left can
    /// be every library, stored empty) and persisting the pruned set when
    /// the delta is non-empty. Factored out of
    /// [`Self::refresh_libraries`] so the pruning logic can be exercised by
    /// unit tests that don't have a live server.
    pub fn apply_library_refresh(&self, libraries: Vec<Library>) {
        // Compute the pruning delta under the lock — keep this hot
        // path tight so we don't hold the write lock across the redb
        // commit below.
        let snapshot_for_persist = {
            let valid_ids: HashSet<i32> = libraries.iter().map(|l| l.id).collect();
            let mut guard = self.active_library_ids.write();
            let before = guard.len();
            guard.retain(|id| valid_ids.contains(id));
            clear_when_all(&mut guard, &valid_ids);
            let after = guard.len();
            if after < before {
                Some(guard.clone())
            } else {
                None
            }
        };

        if let Some(pruned) = snapshot_for_persist {
            debug!(
                " [APP SERVICE] pruned active_library_ids to {} entries after server refresh",
                pruned.len()
            );
            if let Err(e) = self.storage.save_binary(ACTIVE_LIBRARY_IDS, &pruned) {
                warn!("[APP SERVICE] failed to persist pruned active_library_ids: {e}");
            }
        }

        *self.all_libraries.write() = libraries;
    }
}

/// Every one of several libraries picked is no filter, stored as the empty
/// set: one added to the server later is on then, as its box says.
fn clear_when_all(active: &mut HashSet<i32>, all: &HashSet<i32>) {
    if all.len() > 1 && active == all {
        active.clear();
    }
}

// =============================================================================
// === Shutdown ===
// =============================================================================
impl AppService {
    /// Signal everything to stop before the process exits.
    ///
    /// Saves the queue first (the engine lock can be held for a whole HTTP
    /// probe, and quit bounds this call), then fans out to:
    /// 1. `CustomAudioEngine::request_shutdown` — supersedes the decode-loop
    ///    generation counter, joins the render thread, and stops the renderer.
    ///    The engine mutex is held only for the duration of this synchronous
    ///    call; no network I/O occurs here.
    /// 2. `TaskManager::shutdown_all` — fires the shared `CancellationToken` and
    ///    waits for the tracked tasks up to `TASK_DRAIN_BUDGET`, then stops
    ///    waiting. The queue's writer saves what is unsaved as it ends.
    /// 3. One more queue flush, for anything marked after the writer ended.
    ///
    /// The caller is responsible for wrapping this in a `tokio::time::timeout`
    /// longer than `TASK_DRAIN_BUDGET` (the quit path's `QUIT_BUDGET`) so a slow
    /// engine mutex acquisition or a stuck blocking worker cannot defer window
    /// close beyond user patience.
    ///
    /// Idempotent: generation supersede is monotonic; `CancellationToken::cancel`
    /// is a no-op when already cancelled; `shutdown_all` with nothing in flight
    /// returns 0 at once.
    pub async fn request_shutdown(&self) {
        // The last play and the queue first: the engine lock below can be
        // held for a whole HTTP probe (a hard load), and quit gives this call
        // 750 ms. The play is one small row nothing can give back.
        self.play_record.flush_or_log().await;
        self.queue_service.flush().await;
        debug!(" [APP SERVICE] request_shutdown: locking audio engine");
        let engine_arc = self.audio_engine();
        let mut engine = engine_arc.lock().await;
        engine.request_shutdown();
        drop(engine);

        debug!(" [APP SERVICE] request_shutdown: awaiting task manager drain");
        let clean = self
            .task_manager
            .shutdown_all(crate::services::task_manager::TASK_DRAIN_BUDGET)
            .await;
        debug!(" [APP SERVICE] request_shutdown: {clean} tasks finished cleanly");
        // The queue's writer flushed as the drain cancelled it; save what a
        // task marked after that too.
        self.queue_service.flush().await;
    }
}

// =============================================================================
// === Library orchestrator accessor ===
// =============================================================================
impl AppService {
    /// Borrow-handle for entity-to-songs resolution. Holds no state; the
    /// returned orchestrator borrows the underlying services for the
    /// duration of the call chain.
    pub(crate) fn library_orchestrator(&self) -> crate::backend::LibraryOrchestrator<'_> {
        crate::backend::LibraryOrchestrator::new(
            &self.auth_gateway,
            &self.albums_service,
            &self.artists_service,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::state_storage::{StateStorage, test_db_path};

    /// Build a minimal `AppService` for tests. Uses an isolated redb
    /// path under `std::env::temp_dir()` so independent tests don't
    /// collide on the shared file lock. `CustomAudioEngine::new()`
    /// grabs `tokio::runtime::Handle::current()` inside
    /// `AudioRenderer::new()`, which is why every test below is
    /// annotated `#[tokio::test]`.
    async fn test_app() -> (AppService, std::path::PathBuf) {
        // Every test calls this, so the path must be unique per call:
        // two concurrent tests opening the same redb race its exclusive
        // lock (`test_db_path`).
        let db_path = test_db_path("test_app_libraries");
        let storage = StateStorage::new(db_path.clone()).expect("redb open");
        let app = AppService::new_with_storage(storage)
            .await
            .expect("app service");
        (app, db_path)
    }

    /// Log `app` in without a network call: a resumed session with a fake
    /// token. The legacy ownership check would call `server`, so tests point
    /// it at a closed port and stamp the owner while the queue is empty.
    async fn resume_as(app: &AppService, server: &str, user: &str) {
        app.auth()
            .resume_session(
                server.to_owned(),
                user.to_owned(),
                "not-a-jwt".to_owned(),
                format!("u={user}&t=x&s=y"),
            )
            .await
            .expect("resume");
    }

    /// Deezer goes by the artist's own name. A song row names its artist by
    /// the track's display text, so without a library row the name is read
    /// by id from the native API; an artist the server lacks has none, and
    /// a server failure is an error, never a missing name.
    #[tokio::test]
    async fn an_artists_own_name_is_read_by_id() {
        use crate::services::api::test_server::ScriptedServer;

        let server = ScriptedServer::start(|r| {
            if r.is("GET", "/api/artist/ar1") {
                return (200, r#"{"id":"ar1","name":"Daft Punk"}"#.to_owned());
            }
            if r.is("GET", "/api/artist/down") {
                return (500, "boom".to_owned());
            }
            (404, r#"{"error":"not found"}"#.to_owned())
        })
        .await;
        let (app, _db_path) = test_app().await;
        resume_as(&app, &server.base_url, "alice").await;

        assert_eq!(
            app.own_artist_name("ar1").await.expect("read"),
            Some("Daft Punk".to_owned())
        );
        assert_eq!(app.own_artist_name("gone").await.expect("a miss"), None);
        assert_eq!(app.own_artist_name("").await.expect("no id"), None);
        assert!(
            app.own_artist_name("down").await.is_err(),
            "a 500 is an error"
        );
    }

    /// With Deezer the only source and no name from the caller, the name
    /// read decides the ask: a server failure fails the call (so the UI asks
    /// again later instead of caching an empty list), an artist the server
    /// lacks settles on no similar artists. Neither reaches Deezer.
    #[tokio::test]
    async fn a_failed_name_read_fails_a_deezer_only_ask() {
        use crate::{services::api::test_server::ScriptedServer, types::artist_recs::RecSources};

        let server = ScriptedServer::start(|r| {
            if r.is("GET", "/api/artist/down") {
                return (500, "boom".to_owned());
            }
            (404, r#"{"error":"not found"}"#.to_owned())
        })
        .await;
        let (app, _db_path) = test_app().await;
        resume_as(&app, &server.base_url, "alice").await;
        let deezer_only = RecSources {
            listenbrainz: false,
            deezer: true,
        };

        let failed = app
            .similar_artists("down", None, None, deezer_only, 10)
            .await;
        assert!(failed.is_err(), "{failed:?}");
        let missing = app
            .similar_artists("gone", None, None, deezer_only, 10)
            .await
            .expect("an artist the server lacks is no error");
        assert!(missing.is_empty());
    }

    /// A resumed session on the token pair moves to a key when the server
    /// takes keys, and saves the key with its owner, leaving the JWT on disk
    /// alone, so the next launch resumes keyed.
    #[tokio::test]
    async fn a_resumed_token_session_moves_to_a_key_and_saves_it() {
        use crate::services::{
            api::test_server::{ScriptedServer, extensions, subsonic_failed, subsonic_ok},
            api_key::KEY_WRITES_TEST_LOCK,
            storage_keys,
        };

        let _serial = KEY_WRITES_TEST_LOCK.lock().await;
        let registered = Arc::new(parking_lot::Mutex::new(None::<String>));
        let server = ScriptedServer::start(move |r| {
            if r.is("POST", "/rest/getOpenSubsonicExtensions") {
                return (200, extensions(&["apiKeyAuthentication"]));
            }
            if r.is("GET", "/api/player") {
                return (200, "[]".to_owned());
            }
            if r.is("POST", "/api/player") {
                *registered.lock() = r.json()["apiKey"].as_str().map(str::to_owned);
                return (200, r#"{"id":"p-new"}"#.to_owned());
            }
            if r.is("POST", "/rest/tokenInfo")
                && r.form("apiKey").is_some()
                && r.form("apiKey") == *registered.lock()
            {
                return (200, subsonic_ok(r#""tokenInfo":{"username":"alice"}"#));
            }
            (200, subsonic_failed(44, "Invalid API key"))
        })
        .await;
        let (app, db_path) = test_app().await;
        app.auth()
            .resume_session(
                server.base_url.clone(),
                "alice".to_owned(),
                crate::services::api::client::jwt_for_test(
                    &serde_json::json!({ "sub": "alice", "uid": "u-alice" }),
                ),
                "u=alice&t=x&s=y".to_owned(),
            )
            .await
            .expect("resume");
        // The resume made this the live session before the upgrade started
        // (`accounts::activate_session`), with whatever JWT the refresh
        // policy last persisted.
        crate::accounts::activate_session(
            app.storage(),
            &crate::credentials::SessionOwner {
                server_url: server.base_url.clone(),
                username: "alice".to_owned(),
            },
            "jwt-on-disk",
            "u=alice&t=x&s=y",
        )
        .expect("seed the live session");

        app.upgrade_resumed_session_to_api_key().await;

        let credential = app.auth().get_subsonic_credential().await;
        assert!(credential.starts_with("apiKey=nds_"), "{credential}");
        let stored: Option<String> = app
            .storage()
            .load(storage_keys::SUBSONIC_CREDENTIAL)
            .expect("load");
        assert_eq!(stored.as_deref(), Some(credential.as_str()));
        let owner: Option<crate::credentials::SessionOwner> = app
            .storage()
            .load(storage_keys::SESSION_OWNER)
            .expect("load");
        assert_eq!(
            owner.map(|o| (o.server_url, o.username)),
            Some((server.base_url.clone(), "alice".to_owned()))
        );
        let jwt: Option<String> = app.storage().load(storage_keys::JWT_TOKEN).expect("load");
        assert_eq!(jwt.as_deref(), Some("jwt-on-disk"), "the JWT is left alone");
        drop(app);
        let _ = std::fs::remove_file(&db_path);
    }

    /// A logout's revoke takes the key-write lock when it is built, before it
    /// runs, so a login started right after waits for it.
    #[tokio::test]
    async fn the_revoke_holds_the_key_lock_from_the_moment_it_is_built() {
        use crate::services::api_key::{KEY_WRITES_TEST_LOCK, try_claim_key_writes};

        let _serial = KEY_WRITES_TEST_LOCK.lock().await;
        let (app, db_path) = test_app().await;

        let revoke = app.revoke_api_key();
        assert!(try_claim_key_writes().is_none(), "held before it runs");
        assert_eq!(revoke.await, Ok(()), "no player recorded: nothing to do");
        assert!(try_claim_key_writes().is_some(), "released when done");
        drop(app);
        let _ = std::fs::remove_file(&db_path);
    }

    /// A logout's revoke that cannot get the key-write lock (another key
    /// change is still running) gives up at `KEY_REVOKE_BUDGET`, lock wait
    /// included, so logout never hangs on it.
    #[tokio::test(start_paused = true)]
    async fn a_revoke_stuck_behind_the_key_lock_gives_up_at_its_budget() {
        use crate::services::api_key::{KEY_WRITES_TEST_LOCK, try_claim_key_writes};

        let _serial = KEY_WRITES_TEST_LOCK.lock().await;
        let (app, db_path) = test_app().await;
        let _other_key_change = try_claim_key_writes().expect("the lock starts free");

        let started = tokio::time::Instant::now();
        let result = app.revoke_api_key().await;

        assert!(
            result.is_err(),
            "a revoke that never ran must not report success"
        );
        assert_eq!(
            started.elapsed(),
            crate::backend::auth::KEY_REVOKE_BUDGET,
            "the revoke waits out its budget, then gives up"
        );
        drop(app);
        let _ = std::fs::remove_file(&db_path);
    }

    /// Quit stops waiting for a tracked task that ignores the token once
    /// `TASK_DRAIN_BUDGET` runs out, so a stuck task can't hold the window open.
    #[tokio::test(start_paused = true)]
    async fn request_shutdown_stops_waiting_at_the_task_drain_budget() {
        let (app, db_path) = test_app().await;
        app.task_manager()
            .spawn_cancellable("stuck", |_token| std::future::pending::<()>());

        let started = tokio::time::Instant::now();
        app.request_shutdown().await;

        assert_eq!(
            started.elapsed(),
            crate::services::task_manager::TASK_DRAIN_BUDGET
        );
        drop(app);
        let _ = std::fs::remove_file(&db_path);
    }

    /// Quit saves the queue: the writer flushes as the shutdown cancels it,
    /// well inside the drain budget, and a change marked after that is
    /// flushed too.
    #[tokio::test(start_paused = true)]
    async fn request_shutdown_saves_the_queue() {
        let (app, db_path) = test_app().await;
        let songs = ["q1", "q2"]
            .iter()
            .map(|id| crate::types::song::Song::test_default(id, id))
            .collect();
        drop(app.queue().set_queue(songs, Some(1)).await);

        let started = tokio::time::Instant::now();
        app.request_shutdown().await;
        assert!(
            started.elapsed() < crate::services::queue::SAVE_DELAY,
            "{:?}",
            started.elapsed()
        );
        let saved =
            crate::services::queue::QueueManager::new(app.storage().clone()).expect("reload");
        assert_eq!(saved.song_ids_snapshot(), ["q1", "q2"]);

        app.queue()
            .queue_manager()
            .lock()
            .await
            .increment_song_play_count("q2");
        app.request_shutdown().await;
        let saved =
            crate::services::queue::QueueManager::new(app.storage().clone()).expect("reload");
        assert_eq!(saved.get_song("q2").and_then(|s| s.play_count), Some(1));

        drop(app);
        let _ = std::fs::remove_file(&db_path);
    }

    /// Quit saves the queue before it waits for the engine: a hard load can
    /// hold the engine lock for a whole HTTP probe, past quit's 750 ms.
    #[tokio::test(start_paused = true)]
    async fn quit_saves_the_queue_before_it_waits_for_the_engine() {
        let (app, db_path) = test_app().await;
        let songs = ["e1", "e2"]
            .iter()
            .map(|id| crate::types::song::Song::test_default(id, id))
            .collect();
        drop(app.queue().set_queue(songs, Some(0)).await);

        let engine = app.audio_engine();
        let held = engine.lock().await;
        let quit = tokio::time::timeout(
            std::time::Duration::from_millis(750),
            app.request_shutdown(),
        )
        .await;
        assert!(quit.is_err(), "the engine lock outlasts the quit budget");
        drop(held);

        let saved =
            crate::services::queue::QueueManager::new(app.storage().clone()).expect("reload");
        assert_eq!(saved.song_ids_snapshot(), ["e1", "e2"]);
        drop(app);
        let _ = std::fs::remove_file(&db_path);
    }

    async fn live_queue_ids(app: &AppService) -> Vec<String> {
        app.queue().queue_manager().lock().await.song_ids_snapshot()
    }

    /// The bug: logging into another server showed the previous server's
    /// queue. A claim after the login swaps the in-memory queue, the queue
    /// view's rows and the navigator's playing song along with storage, and
    /// logging back in restores the first server's queue.
    #[tokio::test]
    async fn claiming_after_a_server_switch_swaps_the_live_queue() {
        let (app, db_path) = test_app().await;
        // Closed ports: no claim here may reach a server (an empty queue is
        // stamped without asking, a stamped one is judged by its stamp).
        let local = "http://127.0.0.1:9/local";
        let other = "http://127.0.0.1:9/other";
        resume_as(&app, local, "foogs").await;
        app.claim_queue_for_session().await.expect("stamp local");
        let songs = ["l1", "l2"]
            .iter()
            .map(|id| crate::types::song::Song::test_default(id, id))
            .collect();
        let effect = app.queue().set_queue(songs, Some(1)).await;
        effect.apply_to(&app.audio_engine()).await;

        resume_as(&app, other, "demo").await;
        app.claim_queue_for_session().await.expect("claim other");
        assert!(
            live_queue_ids(&app).await.is_empty(),
            "the other server starts empty"
        );
        assert!(
            app.queue().rows().await.is_empty(),
            "the queue view follows"
        );
        assert_eq!(app.playback().current_song_id().await, None);

        resume_as(&app, local, "Foogs").await;
        app.claim_queue_for_session().await.expect("claim local");
        assert_eq!(live_queue_ids(&app).await, ["l1", "l2"]);
        assert_eq!(app.queue().rows().await.len(), 2);
        assert_eq!(
            app.playback().current_song_id().await.as_deref(),
            Some("l2"),
            "the navigator points at the restored playing row"
        );

        drop(app);
        let _ = std::fs::remove_file(&db_path);
    }

    /// A queue that can't be read starts empty, so nothing plays from its
    /// playlist: the "Playing From" header went on naming it. Read at the
    /// launch, and by a sign-in that brings a parked queue back.
    #[tokio::test]
    async fn an_unreadable_queue_takes_its_playlist_with_it() {
        use crate::types::active_playlist::ActivePlaylistRecord;

        let playlist = async |app: &AppService| {
            let settings = app.settings().get_player_settings().await;
            settings.active_playlist().map(|record| record.id)
        };
        // Bytes no build can decode, as a newer nokkvi's read to an older one.
        let break_the_queue = |app: &AppService| {
            app.storage()
                .save_binary_batch(&[(crate::services::storage_keys::QUEUE_SONGS, &[0xFFu8; 4])])
                .expect("break the song list");
        };
        let local = "http://127.0.0.1:9/local";
        let other = "http://127.0.0.1:9/other";
        for parked in [false, true] {
            let (app, db_path) = test_app().await;
            resume_as(&app, local, "foogs").await;
            app.claim_queue_for_session().await.expect("stamp local");
            let song = crate::types::song::Song::test_default("l1", "l1");
            drop(app.queue().set_queue(vec![song], Some(0)).await);
            app.queue().flush().await;
            let record = ActivePlaylistRecord {
                id: "pl1".to_owned(),
                name: "Diary".to_owned(),
                ..Default::default()
            };
            let saved = app.settings().set_active_playlist(Some(record)).await;
            saved.expect("save the playlist");

            if parked {
                break_the_queue(&app);
                resume_as(&app, other, "demo").await;
                app.claim_queue_for_session().await.expect("claim other");
                resume_as(&app, local, "foogs").await;
                app.claim_queue_for_session().await.expect("claim local");
                assert!(live_queue_ids(&app).await.is_empty(), "nothing to read");
                assert_eq!(playlist(&app).await, None, "parked");
            } else {
                let root = app.storage().session_view();
                drop(app);
                // A queue that reads keeps its playlist.
                let app = AppService::new_with_storage(root.session_view()).await;
                let app = app.expect("app service");
                assert_eq!(live_queue_ids(&app).await, ["l1"]);
                assert_eq!(playlist(&app).await.as_deref(), Some("pl1"));

                break_the_queue(&app);
                drop(app);
                // A sign-in that fails (a wrong password) builds a backend
                // too, and the next one reads the empty queue it saved.
                for attempt in ["first", "second"] {
                    let app = AppService::new_with_storage(root.session_view()).await;
                    let app = app.expect("app service");
                    assert!(live_queue_ids(&app).await.is_empty(), "{attempt}");
                    assert_eq!(playlist(&app).await, None, "{attempt}");
                }
            }
            let _ = std::fs::remove_file(&db_path);
        }
    }

    /// Fresh storage means no persisted selection — the active set
    /// starts empty and is interpreted as "no filter / show all".
    #[tokio::test]
    async fn fresh_app_service_has_empty_active_library_ids() {
        let (app, db_path) = test_app().await;
        assert!(
            app.active_library_ids().is_empty(),
            "fresh app must report no active library IDs (== all)"
        );
        assert!(
            app.all_libraries().is_empty(),
            "fresh app must report no cached library list yet"
        );
        drop(app);
        let _ = std::fs::remove_file(&db_path);
    }

    /// `toggle_library(id)` flips membership and reports the new state.
    /// First call adds, second call removes — the round-trip is what
    /// the popover checkbox row binds to.
    #[tokio::test]
    async fn toggle_library_adds_then_removes_membership() {
        let (app, db_path) = test_app().await;

        let after_add = app.toggle_library(7);
        assert!(after_add, "first toggle must report `now_active = true`");
        assert!(app.active_library_ids().contains(&7));

        let after_remove = app.toggle_library(7);
        assert!(
            !after_remove,
            "second toggle must report `now_active = false`"
        );
        assert!(!app.active_library_ids().contains(&7));

        drop(app);
        let _ = std::fs::remove_file(&db_path);
    }

    /// Toggled selection must survive an AppService rebuild — that's
    /// the persistence contract behind the "restart nokkvi, keep the
    /// same libraries selected" UX requirement.
    #[tokio::test]
    async fn toggled_selection_persists_across_rebuild() {
        let db_path = test_db_path("test_app_libraries_persist");

        // First boot: toggle two libraries on, then drop everything.
        {
            let storage = StateStorage::new(db_path.clone()).expect("first storage");
            let app = AppService::new_with_storage(storage)
                .await
                .expect("first app");
            assert!(app.toggle_library(1));
            assert!(app.toggle_library(2));
            assert_eq!(app.active_library_ids().len(), 2);
            // Drop forces redb to flush its WAL — the next `new` must
            // see the persisted set.
            drop(app);
        }

        // Second boot: a fresh AppService over the same redb file must
        // restore exactly the two IDs we toggled.
        {
            let storage = StateStorage::new(db_path.clone()).expect("second storage");
            let app = AppService::new_with_storage(storage)
                .await
                .expect("second app");
            let restored = app.active_library_ids();
            assert!(restored.contains(&1));
            assert!(restored.contains(&2));
            assert_eq!(restored.len(), 2);
            drop(app);
        }

        let _ = std::fs::remove_file(&db_path);
    }

    /// `apply_library_refresh` must prune IDs that are no longer
    /// present in the refreshed server list, and the pruned set must
    /// be persisted so the next launch doesn't see the ghost IDs.
    #[tokio::test]
    async fn apply_library_refresh_prunes_missing_ids_and_persists() {
        let db_path = test_db_path("test_app_libraries_prune");

        // Boot 1: pre-seed the active set with IDs 1, 2, 3.
        {
            let storage = StateStorage::new(db_path.clone()).expect("boot1 storage");
            let app = AppService::new_with_storage(storage)
                .await
                .expect("boot1 app");
            for id in [1, 2, 3] {
                app.toggle_library(id);
            }

            // Refresh with a server list without ID 3 —
            // the "deleted" library must be pruned.
            app.apply_library_refresh(vec![
                Library {
                    id: 1,
                    name: "Music".to_string(),
                    song_count: None,
                },
                Library {
                    id: 2,
                    name: "Audiobooks".to_string(),
                    song_count: None,
                },
                // Off, so what is left is not every library.
                Library {
                    id: 4,
                    name: "Podcasts".to_string(),
                    song_count: None,
                },
            ]);

            let active = app.active_library_ids();
            assert!(active.contains(&1));
            assert!(active.contains(&2));
            assert!(
                !active.contains(&3),
                "ID 3 (no longer in server list) must be pruned"
            );
            assert_eq!(active.len(), 2);
            assert_eq!(app.all_libraries().len(), 3);
            drop(app);
        }

        // Boot 2: the pruned set must be persisted.
        {
            let storage = StateStorage::new(db_path.clone()).expect("boot2 storage");
            let app = AppService::new_with_storage(storage)
                .await
                .expect("boot2 app");
            let restored = app.active_library_ids();
            assert!(restored.contains(&1));
            assert!(restored.contains(&2));
            assert!(
                !restored.contains(&3),
                "pruned ID must not resurrect from disk"
            );
            assert_eq!(restored.len(), 2);
            drop(app);
        }

        let _ = std::fs::remove_file(&db_path);
    }

    /// The library that was off is deleted: the ones left are all there are,
    /// so there is no filter, and one added later is on.
    #[tokio::test]
    async fn deleting_the_library_that_is_off_leaves_no_filter() {
        let (app, db_path) = test_app().await;
        let library = |id: i32| Library {
            id,
            name: format!("Library {id}"),
            song_count: None,
        };
        app.apply_library_refresh(vec![library(1), library(2), library(9)]);
        assert!(!app.toggle_library(9));
        assert_eq!(app.active_library_ids_vec(), [1, 2]);

        app.apply_library_refresh(vec![library(1), library(2)]);
        assert!(app.active_library_ids().is_empty());

        let _ = std::fs::remove_file(&db_path);
    }

    /// When every active ID is still present in the refreshed list,
    /// `apply_library_refresh` must NOT touch the active set — the
    /// "no-op refresh skips the redb write" optimization.
    #[tokio::test]
    async fn apply_library_refresh_is_no_op_when_no_pruning_needed() {
        let (app, db_path) = test_app().await;
        for id in [1, 2] {
            app.toggle_library(id);
        }

        app.apply_library_refresh(vec![
            Library {
                id: 1,
                name: "Music".to_string(),
                song_count: None,
            },
            Library {
                id: 2,
                name: "Audiobooks".to_string(),
                song_count: None,
            },
            Library {
                id: 3,
                name: "Podcasts".to_string(),
                song_count: None,
            },
        ]);

        let active = app.active_library_ids();
        assert!(active.contains(&1));
        assert!(active.contains(&2));
        assert!(
            !active.contains(&3),
            "ID 3 was NOT in the active set before; refresh must not auto-select it"
        );
        assert_eq!(active.len(), 2);
        assert_eq!(app.all_libraries().len(), 3);

        drop(app);
        let _ = std::fs::remove_file(&db_path);
    }

    /// `active_library_ids_vec` must return a stable sorted slice so
    /// callers can use it as a cache key without re-sorting per call.
    #[tokio::test]
    async fn active_library_ids_vec_is_sorted() {
        let (app, db_path) = test_app().await;
        // Insert in non-monotonic order to make sure sorting is the
        // accessor's responsibility, not the underlying HashSet's.
        app.toggle_library(5);
        app.toggle_library(1);
        app.toggle_library(3);

        let v = app.active_library_ids_vec();
        assert_eq!(v, vec![1, 3, 5]);

        drop(app);
        let _ = std::fs::remove_file(&db_path);
    }

    /// `library_count` reflects the cached `all_libraries` length —
    /// the popover hides at N <= 1 (Phase 7 trigger logic) so this is
    /// the source of truth for the Phase-7 gate too.
    #[tokio::test]
    async fn library_count_reflects_apply_refresh_payload() {
        let (app, db_path) = test_app().await;
        assert_eq!(app.library_count(), 0);

        app.apply_library_refresh(vec![Library {
            id: 1,
            name: "Music".to_string(),
            song_count: None,
        }]);
        assert_eq!(app.library_count(), 1);

        app.apply_library_refresh(vec![
            Library {
                id: 1,
                name: "Music".to_string(),
                song_count: None,
            },
            Library {
                id: 2,
                name: "Audiobooks".to_string(),
                song_count: None,
            },
        ]);
        assert_eq!(app.library_count(), 2);

        drop(app);
        let _ = std::fs::remove_file(&db_path);
    }

    // =========================================================================
    // dispatch (source-verb entry point) tests. Non-empty Play /
    // EnqueueAndPlay inputs are deliberately avoided — those verbs reach the
    // engine-load path (mirrors queue_orchestrator's compile-only smoke
    // convention for playback-touching verbs).
    // =========================================================================

    fn dispatch_test_songs(ids: &[&str]) -> Vec<crate::types::song::Song> {
        ids.iter()
            .map(|id| crate::types::song::Song::test_default(id, &format!("Song {id}")))
            .collect()
    }

    async fn dispatch_queue_ids(app: &AppService) -> Vec<String> {
        app.queue_service
            .rows()
            .await
            .iter()
            .map(|s| s.id.clone())
            .collect()
    }

    /// An empty `Preloaded` source must hit the single shared empty guard
    /// with the Preloaded message — for every non-playback-reaching verb.
    #[tokio::test]
    async fn dispatch_empty_preloaded_errors_no_songs_to_play() {
        let (app, db_path) = test_app().await;

        for verb in [
            QueueVerb::Enqueue,
            QueueVerb::InsertAt(1),
            QueueVerb::PlayNext,
        ] {
            let err = app
                .dispatch(SongSource::Preloaded(Vec::new()), verb)
                .await
                .expect_err("empty preloaded dispatch must error");
            assert!(
                err.to_string().contains("No songs to play"),
                "expected 'No songs to play' for {verb:?}, got: {err}"
            );
        }

        drop(app);
        let _ = std::fs::remove_file(&db_path);
    }

    /// The batch add and insert answer how many songs they put in the queue,
    /// not how many batch items they got (a whole playlist or album is one
    /// item): the songs after the batch's own de-duplication.
    #[tokio::test]
    async fn batch_add_and_insert_count_the_songs_they_queue() {
        use crate::types::batch::{BatchItem, BatchPayload};
        let (app, db_path) = test_app().await;
        let batch = |ids: &[&str]| {
            dispatch_test_songs(ids)
                .into_iter()
                .fold(BatchPayload::new(), |payload, song| {
                    payload.with_item(BatchItem::Song(Box::new(song)))
                })
        };

        let added = app
            .add_batch_to_queue(batch(&["a", "b", "a"]))
            .await
            .expect("batch add");
        assert_eq!(added, 2);
        let inserted = app
            .insert_batch_at_position(batch(&["x", "y", "z"]), 1)
            .await
            .expect("batch insert");
        assert_eq!(inserted, 3);
        assert_eq!(
            dispatch_queue_ids(&app).await,
            vec!["a", "x", "y", "z", "b"]
        );

        drop(app);
        let _ = std::fs::remove_file(&db_path);
    }

    /// `dispatch(Preloaded, InsertAt(1))` splices at the requested position.
    #[tokio::test]
    async fn dispatch_preloaded_insert_at_splices_in_order() {
        let (app, db_path) = test_app().await;

        app.dispatch(
            SongSource::Preloaded(dispatch_test_songs(&["a", "b"])),
            QueueVerb::Enqueue,
        )
        .await
        .expect("seed enqueue");
        app.dispatch(
            SongSource::Preloaded(dispatch_test_songs(&["x", "y"])),
            QueueVerb::InsertAt(1),
        )
        .await
        .expect("insert dispatch");

        assert_eq!(dispatch_queue_ids(&app).await, vec!["a", "x", "y", "b"]);

        drop(app);
        let _ = std::fs::remove_file(&db_path);
    }

    /// A removal whose save fails still resets the engine's prepared next
    /// track. The row left the queue in memory, so a decoder prepared for it
    /// would otherwise play it at the next gapless join.
    #[tokio::test]
    async fn removing_the_prepared_next_row_resets_it_even_when_the_save_fails() {
        let db_path = test_db_path("test_app_unsaved_removal");
        let storage = StateStorage::new(db_path.clone()).expect("redb open");
        let app = AppService::new_with_storage(storage.clone())
            .await
            .expect("app service");

        let seeded = app
            .queue_service
            .set_queue(dispatch_test_songs(&["a", "b", "c"]), Some(0))
            .await;
        seeded.apply_to(&app.audio_engine()).await;
        let engine_arc = app.audio_engine();
        {
            // "b" is the gapless next track.
            let mut engine = engine_arc.lock().await;
            engine
                .store_prepared_decoder(
                    crate::audio::AudioDecoder::default(),
                    "http://127.0.0.1:9/rest/stream?id=b".to_string(),
                    None,
                    crate::audio::engine::PreparedTransitionDirectives::default(),
                )
                .await;
            assert!(engine.is_next_track_prepared().await, "precondition");
        }
        let b_entry = app
            .queue_service
            .queue_manager()
            .lock()
            .await
            .entry_id_at(1)
            .expect("row 1");

        storage.fail_writes_for_test(true);
        let _ = app.remove_queue_entries(&[b_entry], None).await;

        assert_eq!(dispatch_queue_ids(&app).await, vec!["a", "c"]);
        assert!(
            !engine_arc.lock().await.is_next_track_prepared().await,
            "the removed row must not stay prepared as the next track"
        );

        drop(app);
        let _ = std::fs::remove_file(&db_path);
    }

    /// Prepare song `id` as the engine's next track, as the gapless prep does.
    async fn prepare_next_song(app: &AppService, id: &str) {
        let engine = app.audio_engine();
        let mut engine = engine.lock().await;
        engine
            .store_prepared_decoder(
                crate::audio::AudioDecoder::default(),
                format!("http://127.0.0.1:9/rest/stream?id={id}"),
                None,
                crate::audio::engine::PreparedTransitionDirectives::default(),
            )
            .await;
        assert!(engine.is_next_track_prepared().await, "precondition");
    }

    async fn next_song_is_prepared(app: &AppService) -> bool {
        let engine = app.audio_engine();
        let engine = engine.lock().await;
        engine.is_next_track_prepared().await
    }

    /// Remove Duplicates can drop the row that was prepared as the next song.
    /// The preparation goes with it, or the removed song plays anyway.
    #[tokio::test]
    async fn removing_duplicates_drops_the_prepared_next_song() {
        let (app, db_path) = test_app().await;
        let seeded = app
            .queue_service
            .set_queue(dispatch_test_songs(&["a", "b", "a", "c"]), Some(1))
            .await;
        seeded.apply_to(&app.audio_engine()).await;
        // "b" plays, and the second "a" is next.
        prepare_next_song(&app, "a").await;

        let dropped = app.remove_queue_duplicates().await;

        assert_eq!(dropped.len(), 1);
        assert_eq!(dispatch_queue_ids(&app).await, ["a", "b", "c"]);
        assert!(!next_song_is_prepared(&app).await, "the removed song plays");
        drop(app);
        let _ = std::fs::remove_file(&db_path);
    }

    /// Five songs, `t1` to `t5`, for whichever album or playlist is asked for.
    async fn five_track_server() -> crate::services::api::test_server::ScriptedServer {
        crate::services::api::test_server::ScriptedServer::start(|r| {
            let songs: Vec<_> = (1..=5)
                .map(|n| {
                    serde_json::json!({
                        "id": format!("t{n}"), "title": "T", "duration": 200, "trackNumber": n,
                    })
                })
                .collect();
            let songs = serde_json::Value::Array(songs).to_string();
            match r.path.as_str() {
                "/api/song" => (200, songs),
                "/rest/getPlaylist" => (
                    200,
                    crate::services::api::test_server::subsonic_ok(&format!(
                        r#""playlist":{{"id":"p","name":"P","entry":{songs}}}"#
                    )),
                ),
                // No audio: the play fails after the queue is set and the
                // song is loaded, which is what the tests read.
                _ => (404, String::new()),
            }
        })
        .await
    }

    /// Playing an album, a playlist or a list from its fourth track starts
    /// that track, in the list's order, or with Shuffle at the head of a
    /// shuffled list.
    #[tokio::test(flavor = "multi_thread")]
    async fn playing_from_a_track_starts_that_track() {
        for shuffle in [OneShotShuffle::None, OneShotShuffle::AnchorFirst] {
            for from in ["album", "playlist", "list"] {
                // A shuffled list comes with the clicked song first already.
                if from == "list" && shuffle.shuffles() {
                    continue;
                }
                let server = five_track_server().await;
                let (app, db_path) = test_app().await;
                resume_as(&app, &server.base_url, "alice").await;

                let _ = match from {
                    "album" => app.play_album_from_track("al1", 3, shuffle).await,
                    "playlist" => app.play_playlist_from_track("pl1", 3, shuffle).await,
                    _ => {
                        let songs = dispatch_test_songs(&["t1", "t2", "t3", "t4", "t5"]);
                        app.play_songs(songs, 3, shuffle).await
                    }
                };

                let case = format!("{from}, {shuffle:?}");
                let ids = queue_song_ids(&app).await;
                let current = app.queue().queue_manager().lock().await.current_index();
                assert_eq!(
                    current.map(|row| ids[row].as_str()),
                    Some("t4"),
                    "{case}: {ids:?}"
                );
                let (source, _) = app.playback.engine_source_snapshot().await;
                assert!(source.contains("id=t4&"), "{case}: {source}");
                let mut all = ids.clone();
                all.sort();
                assert_eq!(all, ["t1", "t2", "t3", "t4", "t5"], "{case}");
                if !shuffle.shuffles() {
                    assert_eq!(ids, all, "{case}: the list keeps its order");
                }
                drop(app);
                let _ = std::fs::remove_file(&db_path);
            }
        }
    }

    /// Push Queue saves the songs in order, the row that plays and how far
    /// into it playback is.
    #[tokio::test]
    async fn push_queue_sends_the_playing_row_and_its_position() {
        use crate::services::api::test_server::{ScriptedServer, subsonic_ok};
        let server = ScriptedServer::start(|_| (200, subsonic_ok(""))).await;
        let (app, db_path) = test_app().await;
        resume_as(&app, &server.base_url, "alice").await;
        let _ = app
            .queue_service
            .set_queue(dispatch_test_songs(&["a", "b", "c"]), Some(1))
            .await;
        // The clock reads 42 s.
        app.audio_engine().lock().await.defer_seek(42_000);

        assert_eq!(app.push_queue().await.expect("push"), 3);

        let requests = server.requests();
        let push = requests
            .iter()
            .find(|r| r.path == "/rest/savePlayQueueByIndex")
            .expect("the push");
        let ids: Vec<String> = url::form_urlencoded::parse(push.body.as_bytes())
            .filter(|(key, _)| key == "id")
            .map(|(_, id)| id.into_owned())
            .collect();
        assert_eq!(ids, ["a", "b", "c"]);
        assert_eq!(push.param("currentIndex").as_deref(), Some("1"));
        assert_eq!(push.param("position").as_deref(), Some("42000"));
        drop(app);
        let _ = std::fs::remove_file(&db_path);
    }

    /// Pull Queue puts the server's songs in the queue and stands on the song
    /// and position it saved.
    #[tokio::test]
    async fn a_pulled_queue_stands_on_the_song_the_server_saved() {
        use crate::services::api::test_server::{ScriptedServer, subsonic_ok};
        let server = ScriptedServer::start(|r| {
            if r.path != "/rest/getPlayQueueByIndex" {
                return (404, String::new());
            }
            let songs = ["a", "b", "c"]
                .map(|id| format!(r#"{{"id":"{id}","title":"{id}","duration":180}}"#))
                .join(",");
            let queue = format!(r#"{{"entry":[{songs}],"currentIndex":2,"position":5000}}"#);
            (200, subsonic_ok(&format!(r#""playQueueByIndex":{queue}"#)))
        })
        .await;
        let (app, db_path) = test_app().await;
        resume_as(&app, &server.base_url, "alice").await;

        let pulled = app.pull_queue(|| {}).await.expect("pulled");

        assert_eq!((pulled.restored, pulled.current_index), (3, Some(2)));
        assert_eq!(pulled.position_ms, 5_000);
        assert_eq!(queue_song_ids(&app).await, ["a", "b", "c"]);
        let current = app.queue().queue_manager().lock().await.current_index();
        assert_eq!(current, Some(2));
        let engine = app.audio_engine();
        let engine = engine.lock().await;
        assert!(engine.source().contains("id=c&"), "{}", engine.source());
        assert_eq!(engine.pending_start_ms(), Some(5_000));
        drop(engine);
        drop(app);
        let _ = std::fs::remove_file(&db_path);
    }

    const CLEAR_STATION: &str = "http://127.0.0.1:9/stream.mp3";

    /// A test app whose queue holds a/b/c with the navigator on "a" and the
    /// engine audibly playing `engine_source` (a station or a queue song).
    /// `load_track_with_rg` does no network I/O on a stopped engine.
    async fn app_playing_for_clear(engine_source: &str) -> (AppService, std::path::PathBuf) {
        let (app, db_path) = test_app().await;
        let seeded = app
            .queue_service
            .set_queue(dispatch_test_songs(&["a", "b", "c"]), Some(0))
            .await;
        seeded.apply_to(&app.audio_engine()).await;
        app.playback
            .apply_removal_aftermath(
                crate::services::playback::RemovalAftermath::RetargetNavigator {
                    new_song_id: Some("a".to_string()),
                },
            )
            .await
            .expect("name the navigator's song");
        {
            let engine_arc = app.audio_engine();
            let mut engine = engine_arc.lock().await;
            engine
                .load_track_with_rg(engine_source, None, None, None)
                .await;
            engine.force_playing_for_test();
        }
        (app, db_path)
    }

    /// Removing every row leaves the engine with nothing loaded, as Clear Queue
    /// does: Play resumes whatever the engine still holds, so it would bring
    /// back the removed song instead of starting what is queued next.
    #[tokio::test]
    async fn removing_every_row_unloads_the_removed_song() {
        let (app, db_path) = app_playing_for_clear("http://127.0.0.1:9/rest/stream?id=a").await;
        let entries = app.queue_service.queue_manager().lock().await.entry_ids();

        app.remove_queue_entries(&entries, None)
            .await
            .expect("remove every row");

        assert!(dispatch_queue_ids(&app).await.is_empty());
        let (source, playing) = app.playback.engine_source_snapshot().await;
        assert_eq!((source.as_str(), playing), ("", false));

        drop(app);
        let _ = std::fs::remove_file(&db_path);
    }

    /// The same after the queue played to its end, where the navigator names
    /// no song any more but the engine still holds the last one.
    #[tokio::test]
    async fn removing_every_row_of_a_finished_queue_unloads_its_last_song() {
        let (app, db_path) = app_playing_for_clear("http://127.0.0.1:9/rest/stream?id=c").await;
        app.playback
            .apply_removal_aftermath(
                crate::services::playback::RemovalAftermath::RetargetNavigator {
                    new_song_id: None,
                },
            )
            .await
            .expect("name no song");
        app.audio_engine().lock().await.stop().await;
        let entries = app.queue_service.queue_manager().lock().await.entry_ids();

        app.remove_queue_entries(&entries, None)
            .await
            .expect("remove every row");
        assert_eq!(app.playback.engine_source_snapshot().await.0, "");

        drop(app);
        let _ = std::fs::remove_file(&db_path);
    }

    /// Clear Queue under a playing station clears only the queue, exactly as
    /// removing every row does: the station stays the engine's source and
    /// keeps playing, and the navigator names no song.
    #[tokio::test]
    async fn clearing_the_queue_keeps_a_playing_station_streaming() {
        let (app, db_path) = app_playing_for_clear(CLEAR_STATION).await;

        let outcome = app.clear_queue(Some(CLEAR_STATION)).await;

        assert_eq!(
            outcome,
            crate::services::playback::ClearQueueOutcome::StationKept
        );
        assert!(
            dispatch_queue_ids(&app).await.is_empty(),
            "the queue is cleared"
        );
        {
            let engine_arc = app.audio_engine();
            let engine = engine_arc.lock().await;
            assert_eq!(
                engine.source(),
                CLEAR_STATION,
                "the station stays the source"
            );
            assert!(engine.playing(), "the station must not be stopped");
        }
        assert_eq!(
            app.playback.current_song_id().await,
            None,
            "a cleared queue names no song"
        );

        drop(app);
        let _ = std::fs::remove_file(&db_path);
    }

    /// Radio mode alone is not enough: when a queue song is what the engine
    /// produces (a cold-start Play leaves the app in radio mode), Clear Queue
    /// stops it and drops its source, and the navigator names no song.
    #[tokio::test]
    async fn clearing_the_queue_stops_a_playing_queue_song_even_in_radio_mode() {
        const QUEUE_SONG: &str = "http://127.0.0.1:9/rest/stream?id=a";
        let (app, db_path) = app_playing_for_clear(QUEUE_SONG).await;

        let outcome = app.clear_queue(Some(CLEAR_STATION)).await;

        assert_eq!(
            outcome,
            crate::services::playback::ClearQueueOutcome::EngineStopped
        );
        assert!(
            dispatch_queue_ids(&app).await.is_empty(),
            "the queue is cleared"
        );
        {
            let engine_arc = app.audio_engine();
            let engine = engine_arc.lock().await;
            assert_eq!(engine.source(), "", "the queue song's source is dropped");
            assert!(!engine.playing(), "the queue song is stopped");
        }
        assert_eq!(
            app.playback.current_song_id().await,
            None,
            "a cleared queue names no song"
        );

        drop(app);
        let _ = std::fs::remove_file(&db_path);
    }

    /// A Last.fm session only works with the key that minted it, so a saved
    /// key that differs from the effective one ends it. Re-saving the same key
    /// keeps it.
    #[test]
    fn key_change_invalidates_session_only_when_the_key_changes() {
        assert!(!key_change_invalidates_session(Some("a"), Some("a")));
        assert!(key_change_invalidates_session(Some("a"), Some("b")));
        assert!(key_change_invalidates_session(None, Some("a")));
        assert!(key_change_invalidates_session(Some("a"), None));
        assert!(!key_change_invalidates_session(None, None));
    }

    /// Last.fm rejecting the stored session clears it, so the settings row
    /// reads "Not connected" and no further send uses it. The second rejection
    /// of the same session (now-playing and submit race) has nothing to clear.
    #[tokio::test]
    async fn rejected_lastfm_session_is_dropped_once() {
        let (app, db_path) = test_app().await;
        app.storage
            .save(LASTFM_SESSION_KEY, &"sk-old".to_string())
            .expect("save session");
        app.storage
            .save(LASTFM_USERNAME, &"foogs".to_string())
            .expect("save username");

        assert!(app.drop_rejected_lastfm_session("sk-old"));
        assert_eq!(app.redb_string(LASTFM_SESSION_KEY), None);
        assert_eq!(app.lastfm_username(), None);
        assert!(!app.drop_rejected_lastfm_session("sk-old"));

        drop(app);
        let _ = std::fs::remove_file(&db_path);
    }

    /// A rejection that lands after the user reconnected names the old
    /// session, so the new one stays.
    #[tokio::test]
    async fn rejection_of_a_replaced_lastfm_session_keeps_the_new_one() {
        let (app, db_path) = test_app().await;
        app.storage
            .save(LASTFM_SESSION_KEY, &"sk-new".to_string())
            .expect("save session");
        app.storage
            .save(LASTFM_USERNAME, &"foogs".to_string())
            .expect("save username");

        assert!(!app.drop_rejected_lastfm_session("sk-old"));
        assert_eq!(
            app.redb_string(LASTFM_SESSION_KEY).as_deref(),
            Some("sk-new")
        );
        assert_eq!(app.lastfm_username().as_deref(), Some("foogs"));

        drop(app);
        let _ = std::fs::remove_file(&db_path);
    }

    /// Whether the server honours `timeOffset` (its `transcodeOffset`
    /// extension) is learnt per session from the login's probe: every login
    /// builds a new service over the kept storage, which starts without it,
    /// so a logout or another server never inherits the last server's
    /// answer, and a server whose list lacks it turns it off.
    #[tokio::test]
    async fn the_transcode_offset_extension_starts_off_in_every_session() {
        let db_path = test_db_path("test_app_transcode_offset_session");
        let storage = StateStorage::new(db_path.clone()).expect("redb open");
        let first = AppService::new_with_storage(storage.clone())
            .await
            .expect("app service");
        let supported = |app: &AppService| {
            let engine = app.audio_engine();
            async move { engine.lock().await.transcode_offset_supported() }
        };
        assert!(!supported(&first).await, "off until the probe says so");

        first
            .playback()
            .apply_server_extensions(&["formPost".to_owned(), "transcodeOffset".to_owned()])
            .await;
        let advertised = supported(&first).await;
        first
            .playback()
            .apply_server_extensions(&["formPost".to_owned()])
            .await;
        let withdrawn = supported(&first).await;
        first
            .playback()
            .apply_server_extensions(&["transcodeOffset".to_owned()])
            .await;
        drop(first);
        let next_login = AppService::new_with_storage(storage)
            .await
            .expect("app service");
        let next_session = supported(&next_login).await;

        assert!(advertised);
        assert!(!withdrawn, "a server without the extension turns it off");
        assert!(!next_session, "the next session starts without it");
        drop(next_login);
        let _ = std::fs::remove_file(&db_path);
    }

    /// What nokkvi's own player row forces, end to end: the token session's
    /// player forces a transcoding, whose own row names its format, and caps
    /// the bit rate; the result says MP3 at the cap.
    #[tokio::test]
    async fn the_server_player_override_names_the_forced_format_and_cap() {
        use crate::services::api::test_server::{Recorded, ScriptedServer};
        let server = ScriptedServer::start(|r: &Recorded| {
            if r.is("GET", "/api/player") {
                return (
                    200,
                    r#"[{"id":"auto","name":"nokkvi [nokkvi]","client":"nokkvi",
                         "userAgent":"nokkvi","userName":"alice",
                         "lastSeen":"2026-11-10T08:00:00Z","transcodingId":"t-mp3",
                         "maxBitRate":96,"hasApiKey":false}]"#
                        .to_owned(),
                );
            }
            if r.is("GET", "/api/transcoding/t-mp3") {
                return (
                    200,
                    r#"{"id":"t-mp3","name":"mp3 audio","targetFormat":"mp3","defaultBitRate":192}"#
                        .to_owned(),
                );
            }
            (404, r#""not found""#.to_owned())
        })
        .await;
        let db_path = test_db_path("test_app_server_player_override");
        let storage = StateStorage::new(db_path.clone()).expect("redb open");
        let app = AppService::new_with_storage(storage)
            .await
            .expect("app service");
        app.auth()
            .resume_session(
                server.base_url.clone(),
                "alice".to_string(),
                "jwt".to_string(),
                "u=alice&s=salt&t=token".to_string(),
            )
            .await
            .expect("resume");

        let found = app.server_player_override().await.expect("read");

        let found = found.expect("an override");
        assert_eq!(found.summary(), "MP3 at 96 kbps");
        assert!(server.requests().iter().all(|r| r.method == "GET"));
        drop(app);
        let _ = std::fs::remove_file(&db_path);
    }

    // ---- Instant mix ---------------------------------------------------

    use crate::types::{autoplay::AUTOPLAY_BATCH, instant_mix::INSTANT_MIX_TRACKS, song::Song};

    /// A `getSimilarSongs2` answer holding `ids`, three minutes each.
    fn similar_answer(ids: &[String]) -> String {
        let songs: Vec<String> = ids
            .iter()
            .map(|id| format!(r#"{{"id":"{id}","title":"{id}","duration":180,"starred":false}}"#))
            .collect();
        crate::services::api::test_server::subsonic_ok(&format!(
            r#""similarSongs2":{{"song":[{}]}}"#,
            songs.join(",")
        ))
    }

    /// A logged-in app whose server answers `getSimilarSongs2` for the seed
    /// `seed` with `m0..m59` (a full answer, so no fallback rung runs).
    async fn instant_mix_app(
        seed: &'static str,
    ) -> (
        crate::services::api::test_server::ScriptedServer,
        AppService,
        std::path::PathBuf,
    ) {
        use crate::services::api::test_server::ScriptedServer;
        let answer = similar_answer(&(0..60).map(|i| format!("m{i}")).collect::<Vec<_>>());
        let server = ScriptedServer::start(move |r| {
            if r.is("POST", "/rest/getSimilarSongs2") && r.param("id").as_deref() == Some(seed) {
                return (200, answer.clone());
            }
            (404, r#"{"error":"not found"}"#.to_owned())
        })
        .await;
        let (app, db_path) = test_app().await;
        resume_as(&app, &server.base_url, "alice").await;
        (server, app, db_path)
    }

    async fn queue_song_ids(app: &AppService) -> Vec<String> {
        app.queue().queue_manager().lock().await.song_ids_snapshot()
    }

    /// The UI runs these verbs through `shell_task`, which needs a `Send +
    /// 'static` future; a closure over borrowed seeds inside a stream once
    /// broke that for the Trawl verbs (rust-lang/rust#102211). Spawning them
    /// pins it, and no seeds is the documented error.
    #[tokio::test]
    async fn instant_mix_verbs_spawn_and_refuse_an_empty_seed_list() {
        use crate::backend::instant_mix::NO_SEEDS_ERROR;
        let (app, db_path) = test_app().await;
        let resolve = tokio::spawn({
            let app = app.clone();
            async move { app.resolve_instant_mix(Vec::new()).await }
        });
        let add = tokio::spawn({
            let app = app.clone();
            async move { app.add_instant_mix_to_queue(Vec::new()).await }
        });
        let resolve = resolve.await.expect("join").expect_err("no seeds");
        assert_eq!(resolve.to_string(), NO_SEEDS_ERROR);
        let add = add.await.expect("join").expect_err("no seeds");
        assert_eq!(add.to_string(), NO_SEEDS_ERROR);
        drop(app);
        let _ = std::fs::remove_file(&db_path);
    }

    /// A mix resolved for the playing song lands behind it: the very row
    /// stays, and the mix never holds the seed.
    #[tokio::test]
    async fn a_mix_for_the_playing_song_keeps_its_row() {
        use crate::types::batch::BatchItem;
        let (_server, app, db_path) = instant_mix_app("b").await;
        let queue: Vec<Song> = ["a", "b", "c"]
            .iter()
            .map(|id| Song::test_default(id, id))
            .collect();
        let effect = app.queue().set_queue(queue, Some(1)).await;
        effect.apply_to(&app.audio_engine()).await;
        let playing_entry = app.queue().queue_manager().lock().await.entry_id_at(1);

        let seed = app.queue_song("b").await.expect("queued");
        let mix = app
            .resolve_instant_mix(vec![BatchItem::Song(Box::new(seed))])
            .await
            .expect("mix");
        let added = app.continue_with_mix(mix).await.expect("lands");

        assert_eq!(added, INSTANT_MIX_TRACKS);
        let ids = queue_song_ids(&app).await;
        assert_eq!(ids.len(), 1 + INSTANT_MIX_TRACKS);
        assert_eq!(ids[0], "b", "the playing song stays, first");
        assert_eq!(ids[1], "m0");
        assert!(!ids[1..].contains(&"b".to_owned()), "never the seed");
        let qm = app.queue().queue_manager();
        let qm = qm.lock().await;
        assert_eq!(qm.entry_id_at(0), playing_entry, "the same row");
        assert_eq!(qm.current_index(), Some(0));
        drop(qm);
        drop(app);
        let _ = std::fs::remove_file(&db_path);
    }

    /// A row menu's mix resolves without touching the queue: the UI plays
    /// it only once it is here.
    #[tokio::test]
    async fn resolve_instant_mix_leaves_the_queue_alone() {
        use crate::{backend::instant_mix::NO_SEEDS_ERROR, types::batch::BatchItem};
        let (_server, app, db_path) = instant_mix_app("al1").await;
        let queue: Vec<Song> = ["a", "b", "c"]
            .iter()
            .map(|id| Song::test_default(id, id))
            .collect();
        let effect = app.queue().set_queue(queue, Some(1)).await;
        effect.apply_to(&app.audio_engine()).await;

        // Spawned: the UI runs it through `shell_task` (`Send + 'static`).
        let songs = tokio::spawn({
            let app = app.clone();
            async move {
                app.resolve_instant_mix(vec![BatchItem::Album("al1".into())])
                    .await
            }
        })
        .await
        .expect("join")
        .expect("mix");

        assert_eq!(songs.len(), INSTANT_MIX_TRACKS);
        assert_eq!(songs[0].id, "m0");
        assert_eq!(queue_song_ids(&app).await, ["a", "b", "c"], "untouched");
        assert_eq!(
            app.queue().queue_manager().lock().await.current_index(),
            Some(1)
        );

        let err = app
            .resolve_instant_mix(Vec::new())
            .await
            .expect_err("no rows");
        assert_eq!(err.to_string(), NO_SEEDS_ERROR);
        drop(app);
        let _ = std::fs::remove_file(&db_path);
    }

    /// A resolved mix lands behind whatever plays when it arrives, minus
    /// that song.
    #[tokio::test]
    async fn continue_with_mix_keeps_the_row_playing_when_the_mix_lands() {
        let (app, db_path) = test_app().await;
        let queue: Vec<Song> = ["a", "b", "c"]
            .iter()
            .map(|id| Song::test_default(id, id))
            .collect();
        let effect = app.queue().set_queue(queue, Some(2)).await;
        effect.apply_to(&app.audio_engine()).await;
        let playing_entry = app.queue().queue_manager().lock().await.entry_id_at(2);

        let mix: Vec<Song> = ["x", "c", "y"]
            .iter()
            .map(|id| Song::test_default(id, id))
            .collect();
        let added = app.continue_with_mix(mix).await.expect("lands");

        assert_eq!(added, 2, "the playing song is not added again");
        assert_eq!(queue_song_ids(&app).await, ["c", "x", "y"]);
        let qm = app.queue().queue_manager();
        let qm = qm.lock().await;
        assert_eq!(qm.entry_id_at(0), playing_entry, "the same row");
        assert_eq!(qm.current_index(), Some(0));
        drop(qm);
        drop(app);
        let _ = std::fs::remove_file(&db_path);
    }

    /// Add to Queue leaves out what the queue already holds, and says so
    /// when that is everything.
    #[tokio::test]
    async fn add_instant_mix_to_queue_skips_queued_songs() {
        use crate::backend::instant_mix::ALL_QUEUED_ERROR;
        let (_server, app, db_path) = instant_mix_app("seed").await;
        let queue: Vec<Song> = ["m0", "m1", "x"]
            .iter()
            .map(|id| Song::test_default(id, id))
            .collect();
        let effect = app.queue().set_queue(queue, Some(0)).await;
        effect.apply_to(&app.audio_engine()).await;

        let added = app
            .add_instant_mix_to_queue(vec![Song::test_default("seed", "seed")])
            .await
            .expect("mix");
        assert_eq!(
            added, INSTANT_MIX_TRACKS,
            "m2..m51: topped up past the queued"
        );
        let ids = queue_song_ids(&app).await;
        assert_eq!(&ids[..4], ["m0", "m1", "x", "m2"]);
        assert_eq!(ids.iter().filter(|id| *id == "m0").count(), 1);

        // The server knows m0..m59; with m0..m51 queued, a second add finds
        // the last eight and a third finds nothing new.
        let added = app
            .add_instant_mix_to_queue(vec![Song::test_default("seed", "seed")])
            .await
            .expect("the rest");
        assert_eq!(added, 8, "m52..m59");
        let err = app
            .add_instant_mix_to_queue(vec![Song::test_default("seed", "seed")])
            .await
            .expect_err("all queued");
        assert_eq!(err.to_string(), ALL_QUEUED_ERROR);
        drop(app);
        let _ = std::fs::remove_file(&db_path);
    }

    // ---- Autoplay ------------------------------------------------------

    use crate::types::{autoplay::AutoplayOutcome, queue::RepeatMode};

    async fn set_autoplay(app: &AppService, on: bool) {
        app.settings()
            .set_autoplay_enabled(on)
            .await
            .expect("autoplay setting");
    }

    /// Replace the queue with `ids` (each its own song), the cursor on
    /// `current`, and point the navigator at it as a play would.
    async fn queue_of(app: &AppService, ids: &[&str], current: Option<usize>) {
        let songs: Vec<Song> = ids.iter().map(|id| Song::test_default(id, id)).collect();
        let effect = app.queue().set_queue(songs, current).await;
        effect.apply_to(&app.audio_engine()).await;
        app.playback().resync_navigator_with_queue().await;
    }

    fn similar_requests(server: &crate::services::api::test_server::ScriptedServer) -> usize {
        server
            .requests()
            .iter()
            .filter(|r| r.path == "/rest/getSimilarSongs2")
            .count()
    }

    /// An album played out under Consume and queued again plays from its top:
    /// the row that finished is gone, so the queue holds nothing the engine's
    /// last song could stand for. A Next past the last song ends the same way.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn an_album_queued_again_after_consume_emptied_the_queue_starts_at_its_top() {
        for skipped in [false, true] {
            let (_server, app, db_path) = instant_mix_app("seed").await;
            queue_of(&app, &["c"], Some(0)).await;
            let _ = app.playback().toggle_consume().await;
            app.audio_engine()
                .lock()
                .await
                .load_track_with_rg("http://127.0.0.1:9/rest/stream?id=c&_=1", None, None, None)
                .await;
            if skipped {
                let _ = app.playback().next().await;
            } else {
                app.playback().complete_track_for_test().await;
            }
            assert!(queue_song_ids(&app).await.is_empty(), "consumed");
            assert_eq!(app.queue_ran_out_epoch(), 1, "Autoplay still resumes");
            let songs: Vec<Song> = ["a", "b", "c"]
                .iter()
                .map(|id| Song::test_default(id, id))
                .collect();
            let effect = app.queue().add_songs(songs).await;
            effect.apply_to(&app.audio_engine()).await;

            let _ = app.playback().play().await;

            let qm = app.queue().queue_manager();
            let current = qm.lock().await.get_current_song().map(|song| song.id);
            assert_eq!(current.as_deref(), Some("a"), "skipped: {skipped}");
            drop(app);
            let _ = std::fs::remove_file(&db_path);
        }
    }

    /// Consume took the song that ended, and older rows are left: a copy of it
    /// queued later is not what Play starts.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_song_consume_took_does_not_pick_its_later_copy() {
        for skipped in [false, true] {
            let (_server, app, db_path) = instant_mix_app("seed").await;
            queue_of(&app, &["x", "y", "c"], Some(2)).await;
            let _ = app.playback().toggle_consume().await;
            app.audio_engine()
                .lock()
                .await
                .load_track_with_rg("http://127.0.0.1:9/rest/stream?id=c&_=1", None, None, None)
                .await;
            if skipped {
                let _ = app.playback().next().await;
            } else {
                app.playback().complete_track_for_test().await;
            }
            assert_eq!(queue_song_ids(&app).await, ["x", "y"]);
            let songs: Vec<Song> = ["a", "b", "c"]
                .iter()
                .map(|id| Song::test_default(id, id))
                .collect();
            app.queue()
                .add_songs(songs)
                .await
                .apply_to(&app.audio_engine())
                .await;
            let _ = app.playback().play().await;
            let qm = app.queue().queue_manager();
            let current = qm.lock().await.get_current_song().map(|song| song.id);
            assert_ne!(current.as_deref(), Some("c"), "skipped: {skipped}");
            drop(app);
            let _ = std::fs::remove_file(&db_path);
        }
    }

    /// Consume emptied the queue: Play has nothing to start, and must not run
    /// the song the engine still holds with no row to its name.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn play_after_consume_emptied_the_queue_starts_nothing() {
        for (skipped, toggle) in [(false, false), (false, true), (true, false), (true, true)] {
            let (_server, app, db_path) = instant_mix_app("seed").await;
            queue_of(&app, &["c"], Some(0)).await;
            let _ = app.playback().toggle_consume().await;
            app.audio_engine()
                .lock()
                .await
                .load_track_with_rg("http://127.0.0.1:9/rest/stream?id=c&_=1", None, None, None)
                .await;
            if skipped {
                let _ = app.playback().next().await;
            } else {
                app.playback().complete_track_for_test().await;
            }
            assert!(queue_song_ids(&app).await.is_empty());
            // Starting the held song fails on its dead address.
            let played = if toggle {
                app.playback().play_pause().await
            } else {
                app.playback().play().await
            };
            assert!(
                played.is_ok(),
                "skipped {skipped}, toggle {toggle}: {played:?}"
            );
            assert!(!app.audio_engine().lock().await.playing());
            drop(app);
            let _ = std::fs::remove_file(&db_path);
        }
    }

    /// The UI runs both verbs through `shell_task` (`Send + 'static`).
    #[tokio::test]
    async fn autoplay_verbs_spawn() {
        let (app, db_path) = test_app().await;
        let top_up = tokio::spawn({
            let app = app.clone();
            async move { app.autoplay_top_up(false).await }
        });
        let clear = tokio::spawn({
            let app = app.clone();
            async move { app.clear_pending_autoplay().await }
        });
        let outcome = top_up.await.expect("join").expect("top up");
        assert_eq!(outcome, AutoplayOutcome::NotNeeded, "an empty queue");
        assert!(clear.await.expect("join").is_empty());
        assert_eq!(app.queue_ran_out_epoch(), 0);
        drop(app);
        let _ = std::fs::remove_file(&db_path);
    }

    /// On the last row with Autoplay on, a batch lands behind it as marked
    /// rows, and the verb names the first one.
    #[tokio::test]
    async fn autoplay_top_up_appends_a_marked_batch() {
        let (server, app, db_path) = instant_mix_app("seed").await;
        set_autoplay(&app, true).await;
        queue_of(&app, &["a", "seed"], Some(1)).await;
        prepare_next_song(&app, "a").await;

        let outcome = app.autoplay_top_up(false).await.expect("top up");

        assert!(
            !next_song_is_prepared(&app).await,
            "the batch comes next, not the song prepared before it"
        );
        let qm = app.queue().queue_manager();
        let qm = qm.lock().await;
        let first = qm.entry_id_at(2).expect("a new row");
        assert_eq!(
            outcome,
            AutoplayOutcome::Added {
                count: AUTOPLAY_BATCH,
                first_entry_id: first,
                ran_out: None,
            }
        );
        let ids = qm.song_ids_snapshot();
        assert_eq!(&ids[..2], ["a", "seed"]);
        // A batch is a sample of the answer, so only its source is fixed.
        assert!(
            ids[2..].iter().all(|id| id.starts_with('m')),
            "the batch comes from the similar songs: {ids:?}"
        );
        assert_eq!(ids.len(), 2 + AUTOPLAY_BATCH);
        assert_eq!(qm.pending_autoplay_entries().len(), AUTOPLAY_BATCH);
        assert_eq!(qm.current_index(), Some(1), "nothing was played");
        drop(qm);
        assert!(
            app.queue().rows().await[2..].iter().all(|row| row.autoplay),
            "the projection flags the new rows"
        );
        assert!(!app.queue().rows().await[1].autoplay);
        assert_eq!(similar_requests(&server), 1);
        drop(app);
        let _ = std::fs::remove_file(&db_path);
    }

    /// A long runway, Repeat on, or the mode turned off before the songs
    /// arrive: nothing is added.
    #[tokio::test]
    async fn autoplay_top_up_is_not_needed_unless_the_queue_runs_low() {
        let (server, app, db_path) = instant_mix_app("seed").await;
        set_autoplay(&app, true).await;

        queue_of(&app, &["seed", "a", "b"], Some(0)).await;
        let outcome = app.autoplay_top_up(false).await.expect("top up");
        assert_eq!(outcome, AutoplayOutcome::NotNeeded, "two songs left");

        queue_of(&app, &["a", "seed"], Some(1)).await;
        let effect = app
            .queue()
            .queue_manager()
            .lock()
            .await
            .set_repeat(RepeatMode::Playlist);
        effect.apply_to(&app.audio_engine()).await;
        let outcome = app.autoplay_top_up(false).await.expect("top up");
        assert_eq!(outcome, AutoplayOutcome::NotNeeded, "Repeat is on");
        assert_eq!(similar_requests(&server), 0, "nothing was asked");

        let effect = app
            .queue()
            .queue_manager()
            .lock()
            .await
            .set_repeat(RepeatMode::None);
        effect.apply_to(&app.audio_engine()).await;
        set_autoplay(&app, false).await;
        let outcome = app.autoplay_top_up(false).await.expect("top up");
        assert_eq!(outcome, AutoplayOutcome::NotNeeded, "off at the re-check");
        assert_eq!(similar_requests(&server), 1, "the mix was resolved");
        assert_eq!(queue_song_ids(&app).await, vec!["a", "seed"]);

        // The ran-out form wants no current row.
        set_autoplay(&app, true).await;
        let outcome = app.autoplay_top_up(true).await.expect("top up");
        assert_eq!(outcome, AutoplayOutcome::NotNeeded, "a row is current");
        drop(app);
        let _ = std::fs::remove_file(&db_path);
    }

    /// Consume wins over Repeat, so the queue drains: a batch is wanted at
    /// its last song, and again once it ran out, whichever Repeat is on.
    #[tokio::test]
    async fn autoplay_top_up_under_consume_is_wanted_whatever_repeat_says() {
        for repeat in [RepeatMode::Track, RepeatMode::Playlist] {
            let (_server, app, db_path) = instant_mix_app("seed").await;
            set_autoplay(&app, true).await;
            queue_of(&app, &["a", "seed"], Some(1)).await;
            let effect = app.queue().queue_manager().lock().await.set_repeat(repeat);
            effect.apply_to(&app.audio_engine()).await;
            let outcome = app.autoplay_top_up(false).await.expect("top up");
            assert_eq!(outcome, AutoplayOutcome::NotNeeded, "{repeat:?}: it loops");

            let _ = app.playback().toggle_consume().await;
            let outcome = app.autoplay_top_up(false).await.expect("top up");
            assert!(
                matches!(outcome, AutoplayOutcome::Added { .. }),
                "{repeat:?} on the last song: {outcome:?}"
            );

            queue_of(&app, &["seed"], Some(0)).await;
            app.playback().complete_track_for_test().await;
            assert_eq!(app.queue_ran_out_epoch(), 1, "{repeat:?}: it drained");
            let outcome = app.autoplay_top_up(true).await.expect("top up");
            assert!(
                matches!(outcome, AutoplayOutcome::Added { .. }),
                "{repeat:?} after the queue ran out: {outcome:?}"
            );
            drop(app);
            let _ = std::fs::remove_file(&db_path);
        }
    }

    /// A logged-in app whose server answers every `getSimilarSongs2` with
    /// `r0..r59`: `r{i}` carries `stars_of(i)` stars, 0 meaning unrated (no
    /// rating sent). Every other request fails, the random rung included.
    async fn rated_mix_app(
        stars_of: fn(u32) -> u32,
    ) -> (
        crate::services::api::test_server::ScriptedServer,
        AppService,
        std::path::PathBuf,
    ) {
        use crate::services::api::test_server::{ScriptedServer, subsonic_ok};
        let songs: Vec<String> = (0..60)
            .map(|i| {
                let rating = match stars_of(i) {
                    0 => String::new(),
                    stars => format!(r#","userRating":{stars}"#),
                };
                format!(r#"{{"id":"r{i}","title":"r{i}","duration":180,"starred":false{rating}}}"#)
            })
            .collect();
        let answer = subsonic_ok(&format!(
            r#""similarSongs2":{{"song":[{}]}}"#,
            songs.join(",")
        ));
        let server = ScriptedServer::start(move |r| {
            if r.is("POST", "/rest/getSimilarSongs2") {
                return (200, answer.clone());
            }
            (404, r#"{"error":"not found"}"#.to_owned())
        })
        .await;
        let (app, db_path) = test_app().await;
        resume_as(&app, &server.base_url, "alice").await;
        (server, app, db_path)
    }

    /// The Skip Low-Rated Songs row's write, as the Settings tab sends it.
    async fn set_skip_low_rated(app: &AppService, label: &str) {
        use crate::types::setting_value::SettingValue;
        let manager = app.settings().settings_manager();
        let mut mgr = manager.lock().await;
        crate::services::settings_tables::dispatch_playback_tab_setting(
            "general.skip_low_rated",
            SettingValue::Enum {
                val: label.to_owned(),
                options: Vec::new(),
            },
            &mut mgr,
        )
        .expect("a playback row")
        .expect("saved");
    }

    /// The stars `r{i}` carries when the server rates round the clock.
    fn round_the_clock(i: u32) -> u32 {
        i % 6
    }

    /// The ratings of the queue rows after the first `skip`, when
    /// [`rated_mix_app`]'s server rates them [`round_the_clock`].
    async fn queued_ratings_after(app: &AppService, skip: usize) -> Vec<Option<u32>> {
        queue_song_ids(app).await[skip..]
            .iter()
            .map(|id| {
                let i: u32 = id.trim_start_matches('r').parse().expect("an r-song");
                Some(round_the_clock(i)).filter(|stars| *stars > 0)
            })
            .collect()
    }

    /// A queue of three-star songs (an album rated three stars) under "3
    /// stars and below" still seeds a batch, which holds only four- and
    /// five-star or unrated songs.
    #[tokio::test]
    async fn autoplay_batches_follow_the_skip_low_rated_setting() {
        let (_server, app, db_path) = rated_mix_app(round_the_clock).await;
        set_autoplay(&app, true).await;
        // Play the last song of an album rated three stars.
        let album: Vec<Song> = ["t1", "t2", "t3"]
            .iter()
            .map(|id| {
                let mut song = Song::test_default(id, id);
                song.rating = Some(3);
                song
            })
            .collect();
        let effect = app.queue().set_queue(album, Some(2)).await;
        effect.apply_to(&app.audio_engine()).await;
        app.playback().resync_navigator_with_queue().await;

        set_skip_low_rated(&app, "3 stars and below").await;
        let outcome = app.autoplay_top_up(false).await.expect("top up");
        assert!(
            matches!(
                outcome,
                AutoplayOutcome::Added {
                    count: AUTOPLAY_BATCH,
                    ..
                }
            ),
            "three-star seeds still fill the queue: {outcome:?}"
        );
        let batch = queued_ratings_after(&app, 3).await;
        assert_eq!(batch.len(), AUTOPLAY_BATCH);
        assert!(
            batch.iter().all(|r| matches!(r, None | Some(4 | 5))),
            "nothing rated one to three stars: {batch:?}"
        );
        drop(app);
        let _ = std::fs::remove_file(&db_path);
    }

    /// A change while the app runs counts from the next batch. The server
    /// knows only two-star songs, so the cutoff alone decides: nothing under
    /// "2 stars and below", a full batch back under "1 star".
    #[tokio::test]
    async fn a_skip_low_rated_change_counts_from_the_next_batch() {
        let (_server, app, db_path) = rated_mix_app(|_| 2).await;
        set_autoplay(&app, true).await;
        queue_of(&app, &["a", "seed"], Some(1)).await;

        set_skip_low_rated(&app, "2 stars and below").await;
        let outcome = app.autoplay_top_up(false).await.expect("top up");
        assert_eq!(outcome, AutoplayOutcome::NothingFound);

        set_skip_low_rated(&app, "1 star").await;
        let outcome = app.autoplay_top_up(false).await.expect("top up");
        assert!(
            matches!(
                outcome,
                AutoplayOutcome::Added {
                    count: AUTOPLAY_BATCH,
                    ..
                }
            ),
            "{outcome:?}"
        );
        drop(app);
        let _ = std::fs::remove_file(&db_path);
    }

    /// The mix Shift+A adds from Harbour follows the setting.
    #[tokio::test]
    async fn an_added_mix_follows_the_skip_low_rated_setting() {
        let (_server, app, db_path) = rated_mix_app(round_the_clock).await;
        set_skip_low_rated(&app, "2 stars and below").await;

        let added = app
            .add_instant_mix_to_queue(vec![Song::test_default("seed", "seed")])
            .await
            .expect("mix");

        assert_eq!(added, 40, "r0..r59 less the 20 rated one or two stars");
        let ratings = queued_ratings_after(&app, 0).await;
        assert!(
            ratings.iter().all(|r| !matches!(r, Some(1 | 2))),
            "nothing rated one or two stars: {ratings:?}"
        );
        drop(app);
        let _ = std::fs::remove_file(&db_path);
    }

    /// A row menu's mix follows the setting too, and starts from a song at
    /// the cutoff: the picked row is the user's choice.
    #[tokio::test]
    async fn a_picked_mix_follows_the_skip_low_rated_setting() {
        use crate::types::batch::BatchItem;
        let (_server, app, db_path) = rated_mix_app(round_the_clock).await;
        set_skip_low_rated(&app, "2 stars and below").await;
        let mut seed = Song::test_default("seed", "seed");
        seed.rating = Some(2);

        let mix = app
            .resolve_instant_mix(vec![BatchItem::Song(Box::new(seed))])
            .await
            .expect("a mix from a two-star song");

        assert_eq!(mix.len(), 40, "r0..r59 less the 20 rated one or two stars");
        assert!(
            mix.iter().all(|song| !matches!(song.rating, Some(1 | 2))),
            "nothing rated one or two stars"
        );
        drop(app);
        let _ = std::fs::remove_file(&db_path);
    }

    /// Nothing anywhere (every request fails, the random rung too): nothing
    /// found, nothing added, no error.
    #[tokio::test]
    async fn autoplay_top_up_reports_nothing_found() {
        use crate::services::api::test_server::ScriptedServer;
        let server = ScriptedServer::start(|_| (404, r#"{"error":"not found"}"#.to_owned())).await;
        let (app, db_path) = test_app().await;
        resume_as(&app, &server.base_url, "alice").await;
        set_autoplay(&app, true).await;
        queue_of(&app, &["a", "seed"], Some(1)).await;

        let outcome = app.autoplay_top_up(false).await.expect("top up");

        assert_eq!(outcome, AutoplayOutcome::NothingFound);
        assert_eq!(queue_song_ids(&app).await, vec!["a", "seed"]);
        assert!(
            server
                .requests()
                .iter()
                .any(|r| r.path == "/rest/getRandomSongs" && r.param("genre").is_none()),
            "the random rung was tried"
        );
        drop(app);
        let _ = std::fs::remove_file(&db_path);
    }

    /// The queue ran out under Consume: the finished song is in the play
    /// history (and gone from the queue), and the ran-out form seeds from
    /// it into the empty queue.
    #[tokio::test]
    async fn autoplay_after_the_queue_ran_out_seeds_from_the_history() {
        let (_server, app, db_path) = instant_mix_app("seed").await;
        set_autoplay(&app, true).await;
        queue_of(&app, &["seed"], Some(0)).await;
        let _ = app.playback().toggle_consume().await;

        app.playback().complete_track_for_test().await;

        assert_eq!(app.queue_ran_out_epoch(), 1, "a natural queue end");
        {
            let qm = app.queue().queue_manager();
            let qm = qm.lock().await;
            assert!(qm.is_queue_empty(), "consumed");
            assert_eq!(qm.runway(), None);
            assert_eq!(
                qm.playback_history.last().map(|h| h.song.id.as_str()),
                Some("seed"),
                "the finished song is in the history"
            );
        }
        let outcome = app.autoplay_top_up(false).await.expect("top up");
        assert_eq!(outcome, AutoplayOutcome::NotNeeded, "no row is current");

        let outcome = app.autoplay_top_up(true).await.expect("top up");

        let AutoplayOutcome::Added {
            count,
            first_entry_id,
            ran_out,
        } = outcome
        else {
            panic!("expected a batch, got {outcome:?}");
        };
        assert_eq!(ran_out, Some(1), "it goes into a queue that ran out");
        assert_eq!(count, AUTOPLAY_BATCH);
        let qm = app.queue().queue_manager();
        let qm = qm.lock().await;
        assert_eq!(qm.entry_id_at(0), Some(first_entry_id));
        assert!(
            qm.song_id_at(0).is_some_and(|id| id.starts_with('m')),
            "a similar song leads the batch"
        );
        assert_eq!(qm.current_index(), None, "the UI plays it, not the verb");
        drop(qm);
        drop(app);
        let _ = std::fs::remove_file(&db_path);
    }

    /// A fill that starts on the last row and whose queue runs out (under
    /// Consume, to an empty queue) while the mix resolves still appends
    /// once the songs arrive; one whose queue the user empties meanwhile
    /// does not.
    #[tokio::test(flavor = "multi_thread", worker_threads = 3)]
    async fn a_fill_whose_queue_runs_out_meanwhile_still_appends() {
        for ran_out in [true, false] {
            let (_server, mut arrived, release, app, db_path) = held_mix_app().await;
            set_autoplay(&app, true).await;
            queue_of(&app, &["seed"], Some(0)).await;
            let _ = app.playback().toggle_consume().await;

            let fill = tokio::spawn({
                let app = app.clone();
                async move { app.autoplay_top_up(false).await }
            });
            arrived.recv().await.expect("the similar request");
            if ran_out {
                app.playback().complete_track_for_test().await;
                assert_eq!(app.queue_ran_out_epoch(), 1);
            } else {
                let effect = app.queue().set_queue(Vec::new(), None).await;
                effect.apply_to(&app.audio_engine()).await;
                assert_eq!(app.queue_ran_out_epoch(), 0);
            }
            assert!(queue_song_ids(&app).await.is_empty());
            release.send(()).expect("release the answer");

            let outcome = fill.await.expect("join").expect("top up");

            if ran_out {
                let first = app.queue().queue_manager().lock().await.entry_id_at(0);
                assert_eq!(
                    Some(outcome),
                    first.map(|first_entry_id| AutoplayOutcome::Added {
                        count: AUTOPLAY_BATCH,
                        first_entry_id,
                        ran_out: Some(1),
                    })
                );
                let ids = queue_song_ids(&app).await;
                assert_eq!(ids.len(), AUTOPLAY_BATCH);
                assert!(
                    !ids.contains(&"seed".to_owned()),
                    "never the song just heard"
                );
            } else {
                assert_eq!(outcome, AutoplayOutcome::NotNeeded, "the user emptied it");
                assert!(queue_song_ids(&app).await.is_empty());
            }
            drop(app);
            let _ = std::fs::remove_file(&db_path);
        }
    }

    /// A logged-in app whose server answers `getSimilarSongs2` for `seed`
    /// with `m0..m59`, but holds the first answer until `release` fires; the
    /// receiver hears when that request arrived.
    async fn held_mix_app() -> (
        crate::services::api::test_server::ScriptedServer,
        tokio::sync::mpsc::UnboundedReceiver<()>,
        std::sync::mpsc::Sender<()>,
        AppService,
        std::path::PathBuf,
    ) {
        use crate::services::api::test_server::ScriptedServer;
        let answer = similar_answer(&(0..60).map(|i| format!("m{i}")).collect::<Vec<_>>());
        let (arrived_tx, arrived_rx) = tokio::sync::mpsc::unbounded_channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
        let hold = parking_lot::Mutex::new(Some(release_rx));
        let server = ScriptedServer::start(move |r| {
            if r.is("POST", "/rest/getSimilarSongs2") && r.param("id").as_deref() == Some("seed") {
                if let Some(release) = hold.lock().take() {
                    let _ = arrived_tx.send(());
                    // Blocks this server's worker thread (the test runs on
                    // the multi-thread runtime) until the test lets go.
                    let _ = release.recv();
                }
                return (200, answer.clone());
            }
            (404, r#"{"error":"not found"}"#.to_owned())
        })
        .await;
        let (app, db_path) = test_app().await;
        resume_as(&app, &server.base_url, "alice").await;
        (server, arrived_rx, release_tx, app, db_path)
    }

    /// Skips can outrun a fill: a Next past the last row under Consume empties
    /// the queue and stops, which counts as running out, so the resume follows.
    #[tokio::test]
    async fn a_skip_past_the_last_song_under_consume_counts_as_running_out() {
        let (_server, app, db_path) = instant_mix_app("seed").await;
        set_autoplay(&app, true).await;
        queue_of(&app, &["seed"], Some(0)).await;
        let _ = app.playback().toggle_consume().await;

        assert!(!app.playback().next().await.expect("next"), "nothing left");

        assert_eq!(app.queue_ran_out_epoch(), 1);
        assert!(queue_song_ids(&app).await.is_empty());
        let outcome = app.autoplay_top_up(true).await.expect("top up");
        assert!(matches!(outcome, AutoplayOutcome::Added { .. }));
        drop(app);
        let _ = std::fs::remove_file(&db_path);
    }

    /// Play after the queue ended starts the last song as a queue row, so the
    /// app names it. A held song that left the queue gives way to the first
    /// row there is.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn play_after_the_queue_ended_names_the_song_it_starts() {
        for (after, toggle) in [("b", false), ("b", true), ("c", false)] {
            let (_server, app, db_path) = instant_mix_app("seed").await;
            queue_of(&app, &["a", "b"], Some(1)).await;
            {
                let engine = app.audio_engine();
                let mut engine = engine.lock().await;
                engine
                    .load_track_with_rg("http://127.0.0.1:9/rest/stream?id=b&_=1", None, None, None)
                    .await;
            }
            app.playback().complete_track_for_test().await;
            app.audio_engine().lock().await.stop().await;
            assert_eq!(app.playback().current_song_id().await, None, "ended");
            if after == "c" {
                queue_of(&app, &["c", "d"], None).await;
            }

            // The fixture serves no audio: what is started is under test.
            let _ = if toggle {
                app.playback().play_pause().await
            } else {
                app.playback().play().await
            };

            let qm = app.queue().queue_manager();
            let current = qm.lock().await.get_current_song().map(|song| song.id);
            assert_eq!(current.as_deref(), Some(after), "toggle: {toggle}");
            drop(app);
            let _ = std::fs::remove_file(&db_path);
        }
    }

    /// The ran-out count moves only at a natural queue end: a user Stop
    /// leaves it, a completion on the last row bumps it.
    #[tokio::test]
    async fn the_ran_out_epoch_counts_natural_queue_ends_only() {
        let (app, db_path) = test_app().await;
        queue_of(&app, &["a", "b"], Some(0)).await;

        app.playback().stop().await.expect("stop");
        assert_eq!(app.queue_ran_out_epoch(), 0, "a user stop");
        app.playback().complete_track_for_test().await;
        assert_eq!(app.queue_ran_out_epoch(), 0, "a advanced to b");
        assert_eq!(
            app.queue().queue_manager().lock().await.current_index(),
            Some(1)
        );
        app.playback().complete_track_for_test().await;
        assert_eq!(app.queue_ran_out_epoch(), 1, "b was the last song");
        drop(app);
        let _ = std::fs::remove_file(&db_path);
    }

    /// Turning Autoplay off drops the rows it added that have not played,
    /// never the playing one.
    #[tokio::test]
    async fn clear_pending_autoplay_removes_only_unplayed_autoplay_rows() {
        let (_server, app, db_path) = instant_mix_app("seed").await;
        set_autoplay(&app, true).await;
        queue_of(&app, &["a", "seed"], Some(1)).await;
        let _ = app.autoplay_top_up(false).await.expect("top up");
        {
            let qm = app.queue().queue_manager();
            let effect = qm.lock().await.reposition_to_index(Some(2));
            effect.apply_to(&app.audio_engine()).await;
        }

        let removed = app.clear_pending_autoplay().await;

        assert_eq!(removed.len(), AUTOPLAY_BATCH - 1);
        let left = queue_song_ids(&app).await;
        assert_eq!(&left[..2], ["a", "seed"]);
        assert_eq!(left.len(), 3, "the played Autoplay row stays: {left:?}");
        assert!(left[2].starts_with('m'));
        assert_eq!(app.queue().rows().await.len(), 3, "the projection follows");
        drop(app);
        let _ = std::fs::remove_file(&db_path);
    }

    /// A Last.fm scrobble is a form with the session key in it, and a 307 or
    /// 308 asks the client to send that form again wherever it points.
    #[tokio::test]
    async fn a_redirected_scrobble_does_not_take_the_session_key_elsewhere() {
        use crate::services::api::test_server::ScriptedServer;

        let elsewhere = ScriptedServer::start(|_| (200, "{}".to_owned())).await;
        // The same machine by another name: another host to the policy.
        let target = elsewhere.base_url.replace("127.0.0.1", "localhost");
        let service = ScriptedServer::start_with_headers(
            vec![("Location".to_owned(), format!("{target}/collect"))],
            |_| (307, String::new()),
        )
        .await;

        let answer = radio_scrobble_client()
            .post(format!("{}/2.0/", service.base_url))
            .body("method=track.scrobble&sk=session-key")
            .send()
            .await
            .expect("the redirect itself is the answer");

        assert!(
            elsewhere.requests().is_empty(),
            "sent on: {:?}",
            elsewhere.requests()
        );
        assert_eq!(answer.status(), 307, "a failed send, which is retried");
    }

    /// Every group of a whole-library search asks for, or keeps, what was
    /// typed: the server is asked for artists, albums and songs, and the
    /// genres and playlists are picked out here.
    #[tokio::test]
    async fn a_library_search_looks_for_what_was_typed_in_every_group() {
        use crate::services::api::test_server::ScriptedServer;

        let server = ScriptedServer::start(|_| (200, "[]".to_owned())).await;
        let (app, db_path) = test_app().await;
        resume_as(&app, &server.base_url, "alice").await;
        let _ = app.search_library(" sigur ", 5, &[]).await;

        for (path, field) in [
            ("/api/artist", "name"),
            ("/api/album", "name"),
            ("/api/song", "title"),
        ] {
            let requests = server.requests();
            let request = requests
                .iter()
                .find(|request| request.path == path)
                .unwrap_or_else(|| panic!("no request to {path}: {requests:?}"));
            assert_eq!(request.param(field).as_deref(), Some("sigur"), "{path}");
        }
        drop(app);
        let _ = std::fs::remove_file(db_path);
    }
}
