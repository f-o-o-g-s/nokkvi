use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};

use anyhow::Result;
use tokio::sync::Mutex;
use tracing::debug;

use crate::{
    audio::engine::{CustomAudioEngine, SkipTransition, TrackCompletion},
    services::queue::{PreviousOutcome, QueueManager, TransitionReason},
    types::{
        NextTrackResetEffect,
        player_settings::FadeOnSkip,
        song::Song,
        stream_quality::{StreamParams, StreamQuality, stream_params},
    },
};

/// The server URL and Subsonic credential a queue song's stream URL is
/// built from, resolved once per operation, with the Streaming Quality
/// setting as it was then (so building a URL stays a pure function of the
/// song). Constructing one is the single "can we stream?" check:
/// [`Self::new`] refuses when either half is missing (logged out, or a
/// session that never finished resuming), so no path can build the relative
/// `/rest/stream?…` an empty server URL gives, or a URL without credentials.
#[derive(Clone)]
pub struct StreamSession {
    server_url: String,
    credential: String,
    quality: StreamQuality,
}

impl StreamSession {
    /// A session that streams every song as its file (Original); see
    /// [`Self::with_quality`].
    pub fn new(server_url: String, credential: String) -> Option<Self> {
        (!server_url.is_empty() && !credential.is_empty()).then_some(Self {
            server_url,
            credential,
            quality: StreamQuality::default(),
        })
    }

    /// This session, building its URLs under `quality`.
    #[must_use]
    pub fn with_quality(mut self, quality: StreamQuality) -> Self {
        self.quality = quality;
        self
    }

    /// The transcode `song` is asked for under this session's quality, or
    /// `None` when it streams as its file.
    pub fn transcode_for(&self, song: &Song) -> Option<StreamParams> {
        stream_params(song, self.quality)
    }

    /// The stream URL for `song`, asking for the transcode
    /// [`Self::transcode_for`] picks.
    pub fn stream_url(&self, song: &Song) -> String {
        self.build(&song.id, self.transcode_for(song))
    }

    /// The stream URL for the queue row `song_id`, whose song is `song` from
    /// the pool. A pool miss (`None`, defensive) leaves nothing to judge the
    /// setting by, so the file is asked for as it is.
    pub fn stream_url_for(&self, song_id: &str, song: Option<&Song>) -> String {
        self.build(song_id, song.and_then(|song| self.transcode_for(song)))
    }

    fn build(&self, song_id: &str, transcode: Option<StreamParams>) -> String {
        crate::utils::artwork_url::build_stream_url(
            song_id,
            &self.server_url,
            &self.credential,
            transcode,
        )
    }

    /// The song id of a URL [`Self::stream_url`] built, or `None` for any
    /// other URL (a station's stream, an empty engine source). Compare songs
    /// by this rather than by whole URL: every built URL ends in a fresh
    /// `_=<timestamp>` cache-buster, so two URLs for one song never match.
    pub fn song_id_of(url: &str) -> Option<&str> {
        let (_, query) = url.split_once("/rest/stream?id=")?;
        query.split('&').next().filter(|id| !id.is_empty())
    }
}

impl std::fmt::Debug for StreamSession {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // The credential is a secret; the server URL is enough to tell
        // sessions apart in a log.
        f.debug_struct("StreamSession")
            .field("server_url", &self.server_url)
            .finish_non_exhaustive()
    }
}

/// A manual skip that the queue layer has fully sequenced (cursor advanced,
/// history recorded, consume applied, `current_song_id` set) but whose
/// AUDIO transition is a skip-crossfade the caller must complete: build the
/// incoming decoder with NO locks held (invariant 14 — the navigator runs
/// under the engine lock, where a network decoder build must never happen),
/// then fire `engine.crossfade_to_next` (M7).
#[derive(Debug, Clone)]
pub struct SkipFadePlan {
    /// The skipped-to song (already the queue's current row).
    pub song: Song,
    /// Why the queue advanced — for the caller's "Now Playing" log line.
    pub reason: TransitionReason,
    /// The song's stream URL (built under the lock so the plan is
    /// self-contained).
    pub stream_url: String,
}

/// How a staged song starts once it is the engine's source.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StageStart {
    /// Start playing it.
    Play,
    /// Leave it cued: the engine names it and nothing plays. No network I/O
    /// happens until a later `play()`.
    Cue,
}

/// One hard load of a queue song, described: which song, where it streams
/// from, where it starts and whether it plays. [`Self::load`] is the one
/// load sequence every queue → engine path shares.
pub(crate) struct StagedSong<'a> {
    pub(crate) song_id: &'a str,
    pub(crate) url: &'a str,
    /// The song's metadata, for its ReplayGain and expected length. `None`
    /// only on a defensive pool miss: the load then carries neither.
    pub(crate) song: Option<&'a Song>,
    /// Where the fresh start begins (a resumed position); `None` is 0:00.
    pub(crate) start_ms: Option<u64>,
    pub(crate) start: StageStart,
}

impl<'a> StagedSong<'a> {
    pub(crate) fn new(
        song_id: &'a str,
        url: &'a str,
        song: Option<&'a Song>,
        start: StageStart,
    ) -> Self {
        Self {
            song_id,
            url,
            song,
            start_ms: None,
            start,
        }
    }

    /// Start the fresh `play()` at `start_ms` instead of 0:00.
    pub(crate) fn starting_at(mut self, start_ms: Option<u64>) -> Self {
        self.start_ms = start_ms;
        self
    }

    /// Make the song the engine's source with its ReplayGain and expected
    /// length (`load_track_with_rg`), arm the start offset, then play when
    /// asked. The offset is armed after the load, whose `set_source` clears
    /// any older one, and before `play()`, whose fresh-start branch
    /// consumes it.
    pub(crate) async fn load(&self, engine: &mut CustomAudioEngine) -> Result<()> {
        let (replay_gain, expected_duration_ms, expected_file_size) =
            self.song.map_or((None, None, None), |song| {
                (
                    song.replay_gain.clone(),
                    song.expected_duration_ms(),
                    song.expected_file_size(),
                )
            });
        engine
            .load_track_with_rg(
                self.url,
                replay_gain,
                expected_duration_ms,
                expected_file_size,
            )
            .await;
        if let Some(start_ms) = self.start_ms {
            engine.set_pending_start_ms(start_ms);
        }
        match self.start {
            StageStart::Play => engine.play().await,
            StageStart::Cue => Ok(()),
        }
    }
}

/// What a manual Next resolved to at the queue layer (M7).
#[derive(Debug)]
pub enum NextOutcome {
    /// End of order — nothing to advance to. Neither the queue cursor nor
    /// the engine moved (the current song was still recorded in history).
    NoNext,
    /// End of order under consume: the finished song was consumed, the
    /// cursor emptied and the engine stopped.
    Drained,
    /// The queue advanced and the engine was told to play (hard cut or
    /// boundary fade) — the historical behavior.
    Played(Song, TransitionReason),
    /// The queue advanced; the caller must complete the skip-crossfade
    /// (see [`SkipFadePlan`]). The engine is still playing the outgoing.
    FadePlanned(SkipFadePlan),
}

/// What a manual Previous resolved to at the queue layer (M7).
#[derive(Debug)]
pub enum PreviousStep {
    /// Nothing to step back to, or a step-back blocked under consume +
    /// shuffle ([`PreviousOutcome::BlockedConsumeShuffle`]): neither the
    /// queue cursor nor the engine moved.
    Stayed(PreviousOutcome),
    /// The cursor stepped back and the engine was told to play it (hard cut
    /// or boundary fade).
    Played,
    /// The cursor stepped back; the caller must complete the skip-crossfade
    /// (see [`SkipFadePlan`]). The engine is still playing the outgoing.
    FadePlanned(Box<SkipFadePlan>),
}

impl PreviousStep {
    fn stepped(plan: Option<SkipFadePlan>) -> Self {
        plan.map_or(Self::Played, |plan| Self::FadePlanned(Box::new(plan)))
    }
}

/// Plan describing what the audio engine still needs to do after the queue
/// has been advanced to the next track.
///
/// Returned by [`QueueNavigator::decide_transition`] and consumed by
/// [`QueueNavigator::execute_transition`]. Splitting the work this way
/// lets the completion callback drop the outer `QueueNavigator` mutex
/// before any network-bound engine ops run.
#[derive(Debug, Clone)]
pub enum TrackTransitionPlan {
    /// A user action overtook the completion (a click, a skip, a Stop): the
    /// queue was left alone and the engine needs nothing.
    Overtaken,
    /// Queue exhausted or no transition available — stop the engine.
    Stop,
    /// The engine moved to the next track by itself and the queue has
    /// followed. Nothing to do: the transport stays as it is (a join that
    /// landed while paused stays paused).
    Advanced {
        song: Song,
        reason: TransitionReason,
        lap: bool,
    },
    /// The ended track's prepared decoder was loaded. Just ensure playback
    /// is running.
    PlayPrepared {
        song: Song,
        reason: TransitionReason,
        lap: bool,
    },
    /// Need to load a fresh stream URL (path 3).
    LoadFresh {
        stream_url: String,
        song: Song,
        reason: TransitionReason,
        lap: bool,
    },
}

/// Where a track completion left the queue: the song now current.
///
/// `lap` says the transition landed on the same song as the row it left: a
/// repeat-one lap, a one-song queue under Repeat, the same song on the next
/// row. A UI that follows the song id sees no change then, so the completion
/// task tells its scrobbler a new play began. It is read off the queue rows
/// the transition moved between, under the queue lock that moved them, and
/// never off how the engine got there (a lap joins gaplessly, blends or
/// loads afresh like any song change) or off the navigator's
/// `current_song_id`, which a play that failed after its load leaves on the
/// song before.
#[derive(Debug, Clone)]
pub struct Landing {
    pub song: Song,
    pub reason: TransitionReason,
    pub lap: bool,
}

/// Plan describing what the audio engine must do after a queue-removal has
/// already moved the queue play cursor (from which the physical index derives).
///
/// Returned by [`decide_removal_aftermath`]. The decision is pure — no engine
/// I/O, no further queue mutation — so the orchestrator can drop the queue
/// lock before applying the plan via
/// [`PlaybackController::apply_removal_aftermath`].
///
/// [`PlaybackController::apply_removal_aftermath`]: crate::backend::playback_controller::PlaybackController::apply_removal_aftermath
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RemovalAftermath {
    /// Either nothing was playing or the playing song survived the removal.
    /// The engine and the navigator stay as they are.
    NoCurrentChange,
    /// The current row was removed and the queue still has songs. The engine
    /// must load `new_song_id` (which the queue model has already promoted to
    /// the play cursor now derives `new_index`) so its source follows the queue
    /// instead of streaming the deleted track, and the navigator's
    /// `current_song_id` must follow.
    ///
    /// `resume` carries the engine's *real* transport state at removal time:
    /// `true` only when the engine was genuinely [`PlaybackState::Playing`].
    /// When `false` (stopped or paused — including a just-reopened app whose
    /// navigator merely names a persisted `current_index`), the executor loads
    /// the new source but must NOT call `play()`, so removing the centered row
    /// of a stopped queue can't spuriously start playback.
    ///
    /// [`PlaybackState::Playing`]: crate::audio::engine::PlaybackState::Playing
    LoadNewCurrent {
        new_song_id: String,
        new_index: usize,
        resume: bool,
    },
    /// The playing song was removed and the queue is now empty. The engine
    /// must stop and the navigator's `current_song_id` must clear.
    StopEmpty,
    /// A radio station is the live audio source, so the queue removal must not
    /// reach the engine at all: point the navigator at whatever the play cursor
    /// now names (`None` when the removal emptied the queue) and touch nothing
    /// else. Keeps the navigator from naming a song the queue no longer holds
    /// while leaving the stream playing.
    RetargetNavigator { new_song_id: Option<String> },
}

/// What the audio engine was doing when a queue removal started — the
/// three-state replacement for the old `engine_playing: bool`.
///
/// The radio case cannot be read off the engine: `stream_is_infinite` follows
/// the decoder, so it lags a station start by however long the probe takes.
/// The UI owns the radio/queue mode everywhere else (`guard_play_action`, the
/// `supports_index_based_queue` gate), so it passes the mode down here too.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RemovalTransport {
    /// Stopped or paused — including a freshly-reopened app whose navigator
    /// merely names a persisted `current_index`.
    Idle,
    /// Genuinely producing audio from a queue song.
    PlayingQueue,
    /// An internet radio station is the live source. The queue is a separate
    /// thing the user is editing; nothing here may load, play, pause or stop
    /// the stream.
    StreamingRadio,
}

impl RemovalTransport {
    /// Classify the engine from the UI's radio mode plus the engine's own
    /// snapshot.
    ///
    /// `radio_stream_url` is `Some` when the app is in radio mode
    /// (`ActivePlayback::Radio`). That alone is NOT enough: the mode is only
    /// ever cleared by `guard_play_action`, so a cold-start Play, or a dead
    /// station whose completion auto-advances into the queue, leaves the app in
    /// radio mode while a QUEUE song is what the engine is producing. Treating
    /// that as [`Self::StreamingRadio`] would leave the engine decoding a row
    /// the user just deleted. So the station only owns the engine when the
    /// engine's source IS its stream — which also keeps a paused or stopped
    /// station (neither clears `source`) on the radio path.
    pub fn from_engine(
        radio_stream_url: Option<&str>,
        engine_source: &str,
        engine_playing: bool,
    ) -> Self {
        if let Some(url) = radio_stream_url
            && engine_source == url
        {
            return Self::StreamingRadio;
        }
        if engine_playing {
            Self::PlayingQueue
        } else {
            Self::Idle
        }
    }
}

/// What [`crate::backend::app_service::AppService::clear_queue`] did to the
/// audio engine, so the UI can follow the same verdict (it clears the
/// visualizer only when the engine stopped).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClearQueueOutcome {
    /// The queue owned the engine (or nothing was playing): the engine was
    /// stopped and its source dropped.
    EngineStopped,
    /// A station owns the engine ([`RemovalTransport::StreamingRadio`]): only
    /// the queue was cleared, and the stream plays on.
    StationKept,
}

/// Decide what the audio engine must do after a queue-removal mutation has
/// already moved the queue play cursor (from which the physical index derives).
///
/// Pure — reads inputs only, no I/O, no mutation. Runs after
/// `QueueManager::remove_entries_by_ids` so the derived playhead already
/// names whatever now occupies the playing slot (per the clamp in
/// `QueueManager::remove_song`).
///
/// `was_playing_id` is the song the navigator named *before* the removal;
/// the caller must snapshot it because the navigator's stored
/// `current_song_id` is stale by the time this decision runs.
///
/// `transport` is what the engine was doing, snapshotted by the caller. It is
/// distinct from "the navigator names a current song": the navigator's
/// `current_song_id` is populated from the persisted `current_index` at
/// startup, so it is `Some` even on a freshly-reopened, never-played queue.
/// [`RemovalTransport::PlayingQueue`] flows through to
/// [`RemovalAftermath::LoadNewCurrent::resume`] so the executor swaps the engine
/// source to the new current either way, but only resumes playback when the
/// engine was actually playing — a stopped or paused app must not start playing
/// just because its current row was removed.
pub fn decide_removal_aftermath(
    qm: &QueueManager,
    was_playing_id: Option<&str>,
    removed_ids: &[String],
    transport: RemovalTransport,
) -> RemovalAftermath {
    // The last rows went. After the queue played to its end the navigator
    // names no song, yet the engine still holds the last one, and Play would
    // bring it back over what is queued next.
    if qm.current_index().is_none()
        && qm.rows().is_empty()
        && !removed_ids.is_empty()
        && !matches!(transport, RemovalTransport::StreamingRadio)
    {
        return RemovalAftermath::StopEmpty;
    }
    let was_playing = match was_playing_id {
        Some(id) => id,
        None => return RemovalAftermath::NoCurrentChange,
    };
    if !removed_ids.iter().any(|id| id == was_playing) {
        return RemovalAftermath::NoCurrentChange;
    }
    // A station is the live source: the removed row was never what the engine
    // was producing, so nothing here may load, play or stop it. Keep the
    // navigator honest (it must not name a song the queue no longer holds) and
    // stop there — the gapless-prep reset the caller discharges afterwards is
    // the only other thing a removal owes the engine.
    if matches!(transport, RemovalTransport::StreamingRadio) {
        return RemovalAftermath::RetargetNavigator {
            new_song_id: qm
                .current_index()
                .and_then(|idx| qm.song_id_at(idx).map(str::to_owned)),
        };
    }
    let engine_playing = matches!(transport, RemovalTransport::PlayingQueue);
    match qm
        .current_index()
        .and_then(|idx| qm.song_id_at(idx).map(|id| (id.to_owned(), idx)))
    {
        Some((new_id, idx)) => {
            // Duplicate-row case: the current song was removed from one row,
            // but another row with the same song_id still occupies the
            // current slot. If the engine is producing that song it is already
            // correct — leave it alone instead of reloading the same URL.
            if new_id == was_playing {
                RemovalAftermath::NoCurrentChange
            } else {
                RemovalAftermath::LoadNewCurrent {
                    new_song_id: new_id,
                    new_index: idx,
                    resume: engine_playing,
                }
            }
        }
        None => RemovalAftermath::StopEmpty,
    }
}

/// QueueNavigator - Low-level queue navigation and track transition handling
///
/// Handles:
/// - Track-to-track transitions (gapless, consume mode, normal)
/// - Manual next/previous navigation
/// - Current song ID tracking
///
/// Mode state (shuffle, repeat, consume) is read directly from QueueManager.
/// High-level orchestration ("play album X") is handled by AppService.
pub struct QueueNavigator {
    queue_manager: Arc<Mutex<QueueManager>>,
    // Playback state
    current_song_id: Arc<Mutex<Option<String>>>,
    /// Bumped each time playback ends because the queue has no next song: a
    /// track completion, or a Next that drains it under Consume. Shared with the
    /// controller, which reads it without the navigator lock; Autoplay
    /// resumes playback when it moves.
    queue_ran_out: Arc<AtomicU64>,
}

impl std::fmt::Debug for QueueNavigator {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("QueueNavigator").finish()
    }
}

impl QueueNavigator {
    pub async fn new(queue_manager: Arc<Mutex<QueueManager>>) -> Result<Self> {
        // Initialize current_song_id from persisted queue to prevent false "song change"
        // detection on startup. If the queue has a current_index, get that song's ID.
        let initial_song_id = {
            let queue = queue_manager.lock().await;
            queue
                .current_index()
                .and_then(|idx| queue.song_id_at(idx))
                .map(str::to_owned)
        };

        Ok(Self {
            queue_manager,
            current_song_id: Arc::new(Mutex::new(initial_song_id)),
            queue_ran_out: Arc::new(AtomicU64::new(0)),
        })
    }

    /// The natural-queue-end counter, for a reader that must not take the
    /// navigator lock (see the field).
    pub(crate) fn queue_ran_out_counter(&self) -> Arc<AtomicU64> {
        Arc::clone(&self.queue_ran_out)
    }

    // ══════════════════════════════════════════════════════════════════════
    //  Shared helpers
    // ══════════════════════════════════════════════════════════════════════

    /// Record the previous song in history, then consume it if consume mode
    /// is active. Returns the [`NextTrackResetEffect`] produced by the
    /// underlying `remove_song` call, if consume ran — the caller (which
    /// already holds the engine lock) must dispatch it via
    /// [`NextTrackResetEffect::apply_locked`].
    ///
    /// This is the single entry point for all consume-mode cleanup.
    /// Call this after transitioning to the next song.
    fn record_and_consume(
        queue_manager: &mut QueueManager,
        prev_song_id: &str,
        prev_index: usize,
    ) -> Option<NextTrackResetEffect> {
        // Record in history, keyed by the finished row's stable entry_id so
        // Previous lands on the exact physical row (matters for adjacent
        // duplicate-id rows). Resolve the entry_id before the mutable borrow.
        if let Some(prev_song) = queue_manager.get_song(prev_song_id).cloned() {
            let eid = queue_manager.entry_id_at(prev_index);
            queue_manager.add_to_history(prev_song, eid);
        }

        // Consume: remove the finished song from queue + pool
        if queue_manager.get_queue().consume {
            Self::consume_song_at_index(queue_manager, prev_index)
        } else {
            None
        }
    }

    /// Remove a song from the queue by its index.
    /// Uses QueueManager.remove_song() which properly maintains the order array,
    /// adjusts current_index, and persists.
    ///
    /// Returns the [`NextTrackResetEffect`] produced by the underlying
    /// removal so the caller can discharge it against the engine. `None`
    /// when the index is out of bounds.
    fn consume_song_at_index(
        queue_manager: &mut QueueManager,
        index: usize,
    ) -> Option<NextTrackResetEffect> {
        if index >= queue_manager.queue_len() {
            return None;
        }

        if let Some(id) = queue_manager.song_id_at(index)
            && let Some(song) = queue_manager.get_song(id)
        {
            debug!(
                " [CONSUME] Removing: {} - {} (idx: {})",
                song.title, song.artist, index
            );
        }

        let effect = queue_manager.remove_song(index);

        debug!(" [CONSUME] Queue length now: {}", queue_manager.queue_len());

        Some(effect)
    }

    /// Consume the row a manual skip (Next / Previous) left behind: remove it
    /// by the `entry_id` captured before the skip's network await, so a queue
    /// mutation during that await can't shift the target (and a duplicate
    /// row of the same song stays), then discharge the removal's reset
    /// against the engine lock the caller holds.
    async fn consume_entry_after_skip(&self, engine: &mut CustomAudioEngine, entry_id: u64) {
        let effect = self.queue_manager.lock().await.remove_entry_by_id(entry_id);
        effect.apply_locked(engine).await;
    }

    // ══════════════════════════════════════════════════════════════════════
    //  Track-finished handler (automatic transitions)
    // ══════════════════════════════════════════════════════════════════════

    /// Handle track finished - play next song.
    ///
    /// Three engine states, but ONE queue transition path:
    /// 1. Engine already playing → gapless/crossfade completed by engine
    /// 2. Prepared track available → gapless load
    /// 3. Normal → need to load a new track
    ///
    /// In ALL cases, the queue transition uses `PeekedQueue::transition()`.
    ///
    /// Test-only composition of [`decide_transition`] + [`execute_transition`].
    /// The completion callback in `playback_controller.rs` calls those two halves
    /// directly so the outer `nav` mutex is dropped before engine I/O.
    #[cfg(test)]
    pub async fn on_track_finished(
        &self,
        engine: &mut CustomAudioEngine,
        session: &StreamSession,
    ) -> Result<Option<Landing>> {
        let completion = engine.ended_now();
        let plan = self.decide_transition(engine, session, completion).await;
        Self::execute_transition(plan, engine).await
    }

    /// Decide what should happen at the engine layer for the next track.
    ///
    /// Inspects engine state, mutates the queue + `current_song_id`, and
    /// returns a [`TrackTransitionPlan`] describing the engine ops still
    /// needed. Holds the `queue_manager` lock briefly. Does no network I/O.
    ///
    /// The two engine-state mutations called here
    /// (`consume_gapless_transition`, `load_prepared_track`) are fast
    /// metadata swaps over already-prepared decoders — they do not touch
    /// the network.
    pub async fn decide_transition(
        &self,
        engine: &mut CustomAudioEngine,
        session: &StreamSession,
        completion: TrackCompletion,
    ) -> TrackTransitionPlan {
        // ── Determine engine state and handle audio layer ──
        let advanced = matches!(completion, TrackCompletion::Advanced { .. });
        if !engine.completion_stands(&completion) {
            // A click, a skip or a Stop got the engine lock between the
            // track change and this task, and the queue is where that action
            // put it. Only the engine's own half is left: a swapped-in track
            // a planned skip left playing is still promoted (a new source
            // retired it), and the crossfade label must not leak into the
            // next transition.
            if advanced {
                engine.consume_gapless_transition().await;
                engine.take_last_transition_was_crossfade();
            }
            debug!(" [TRACK FINISHED] Overtaken by a user action - the queue stays where it is");
            return TrackTransitionPlan::Overtaken;
        }
        let mut was_crossfade = false;
        let needs_load = if advanced {
            // Path 1: the engine already moved on (gapless/crossfade completed by engine)
            engine.consume_gapless_transition().await;
            was_crossfade = engine.take_last_transition_was_crossfade();
            debug!(" [TRACK FINISHED] Engine already on the next track - the queue follows");
            false
        } else if engine.load_prepared_track().await.is_ok() {
            // Path 2: Prepared track loaded successfully
            debug!(" [TRACK FINISHED] Loaded prepared track");
            false
        } else {
            // Path 3: No prepared track available
            debug!(" [TRACK FINISHED] No prepared track, will load fresh");
            true
        };

        // ── Single queue transition path ──
        let mut queue_manager = self.queue_manager.lock().await;

        // mpd consume-wins (Queue.cxx: single is disabled while consume is on):
        // a consuming queue ignores repeat-Track and falls through to the
        // advance+consume path so the queue actually drains.
        if queue_manager.get_queue().repeat_in_effect() == crate::types::queue::RepeatMode::Track {
            // Clear queued just in case
            queue_manager.clear_queued();

            let idx = queue_manager.current_index();
            let song = if let Some(idx) = idx {
                if let Some(id) = queue_manager.song_id_at(idx) {
                    queue_manager.get_song(id).cloned()
                } else {
                    None
                }
            } else {
                None
            };

            if let Some(song) = song {
                // Do NOT consume the track since we are repeating it. The
                // played row is `idx` (= current_index); key history by its
                // entry_id (resolve before the mutable borrow).
                let eid = idx.and_then(|i| queue_manager.entry_id_at(i));
                queue_manager.add_to_history(song.clone(), eid);
                drop(queue_manager);

                debug!("▶️ Now Playing: {} - {} (repeat)", song.title, song.artist);
                let reason = TransitionReason::Repeat;
                // The same row plays again: a lap, whatever the navigator
                // names.
                let lap = true;
                return if needs_load {
                    TrackTransitionPlan::LoadFresh {
                        stream_url: session.stream_url(&song),
                        song,
                        reason,
                        lap,
                    }
                } else if advanced {
                    TrackTransitionPlan::Advanced { song, reason, lap }
                } else {
                    TrackTransitionPlan::PlayPrepared { song, reason, lap }
                };
            }

            drop(queue_manager);
            return TrackTransitionPlan::Stop;
        }

        // For path 3, ensure queued is set
        if needs_load && queue_manager.peek_next_song().is_none() {
            // Consume the just-finished song before stopping. Both
            // `record_and_consume` (when consume mode actually ran) and
            // the reposition produce next-track-reset effects; the
            // engine lock is already held, so discharge in-line via
            // `apply_locked` before releasing the queue lock.
            let prev_id = self.current_song_id.lock().await.clone();
            let ended = queue_manager
                .current_index()
                .and_then(|idx| queue_manager.entry_id_at(idx));
            let consume_effect = if let Some(ref pid) = prev_id
                && let Some(idx) = queue_manager.current_index()
            {
                Self::record_and_consume(&mut queue_manager, pid, idx)
            } else {
                None
            };
            *self.current_song_id.lock().await = None;
            let reposition_effect = queue_manager.run_out(ended);
            queue_manager.mark_unsaved(crate::services::queue::saver::Unsaved::All);
            // The natural queue end, counted under the queue lock so a
            // reader holding that lock sees the count and the cleared
            // cursor together. The other `Stop` plans are no queue end: a
            // repeat-one row that is gone, or an engine that already moved
            // to a track the queue no longer holds next; both leave the
            // cursor where it was.
            self.queue_ran_out.fetch_add(1, Ordering::SeqCst);
            drop(queue_manager);
            if let Some(effect) = consume_effect {
                effect.apply_locked(engine).await;
            }
            reposition_effect.apply_locked(engine).await;
            debug!(" No next song available (queue empty or at end)");
            return TrackTransitionPlan::Stop;
        }

        // Transition: peek (re-peek subsumes the previous defense against
        // concurrent queue mutations clearing `queued` between gapless prep
        // and this callback), then consume the guard via `transition()` to
        // update current_index/current_order. This is critical for paths
        // 1/2 where the engine is already playing the next track — stopping
        // it would kill a successful gapless transition.
        let Some(peeked) = queue_manager.peek_next_song() else {
            drop(queue_manager);
            debug!(" No queued song to transition to");
            return TrackTransitionPlan::Stop;
        };
        let queue_reason = peeked.reason();
        let transition = peeked.transition();

        let song = transition.song.clone();
        // Read before a consume takes the row the transition left.
        let lap = transition
            .old_index
            .and_then(|idx| queue_manager.song_id_at(idx))
            .is_some_and(|left| left == song.id);
        // A crossfade is the most specific transition fact for the log, so it
        // wins the label even under shuffle (the engine blended the two tracks).
        // A fresh load is no gapless join: the queue's own reason (next,
        // shuffle, repeat queue) labels it.
        let reason = if was_crossfade {
            TransitionReason::Crossfade
        } else if needs_load {
            queue_reason
        } else if queue_manager.get_queue().shuffle {
            TransitionReason::Shuffle
        } else {
            TransitionReason::Gapless
        };

        // Record history + consume previous song (via remove_song which
        // properly maintains the order array). The consume removal may
        // have invalidated engine gapless prep — discharge the resulting
        // effect against the engine lock we already hold.
        let prev_id = self.current_song_id.lock().await.clone();
        let consume_effect = if let Some(ref pid) = prev_id
            && let Some(old_idx) = transition.old_index
        {
            Self::record_and_consume(&mut queue_manager, pid, old_idx)
        } else {
            None
        };

        *self.current_song_id.lock().await = Some(song.id.clone());
        drop(queue_manager);
        if let Some(effect) = consume_effect {
            effect.apply_locked(engine).await;
        }

        debug!(
            "▶️ Now Playing: {} - {} ({})",
            song.title, song.artist, reason
        );

        if needs_load {
            TrackTransitionPlan::LoadFresh {
                stream_url: session.stream_url(&song),
                song,
                reason,
                lap,
            }
        } else if advanced {
            TrackTransitionPlan::Advanced { song, reason, lap }
        } else {
            TrackTransitionPlan::PlayPrepared { song, reason, lap }
        }
    }

    /// Execute the engine ops described by `plan`.
    ///
    /// Takes no `&self` — safe to call without the outer `QueueNavigator`
    /// mutex held. Concurrent `play_next` / `play_previous` calls can
    /// proceed against the navigator while the engine is busy with
    /// network-bound `play()` work.
    pub async fn execute_transition(
        plan: TrackTransitionPlan,
        engine: &mut CustomAudioEngine,
    ) -> Result<Option<Landing>> {
        match plan {
            TrackTransitionPlan::Overtaken => Ok(None),
            TrackTransitionPlan::Stop => {
                engine.stop().await;
                Ok(None)
            }
            TrackTransitionPlan::Advanced { song, reason, lap } => {
                Ok(Some(Landing { song, reason, lap }))
            }
            TrackTransitionPlan::PlayPrepared { song, reason, lap } => {
                if !engine.immediate_playing() {
                    engine.play().await?;
                }
                Ok(Some(Landing { song, reason, lap }))
            }
            TrackTransitionPlan::LoadFresh {
                stream_url,
                song,
                reason,
                lap,
            } => {
                StagedSong::new(&song.id, &stream_url, Some(&song), StageStart::Play)
                    .load(engine)
                    .await?;
                Ok(Some(Landing { song, reason, lap }))
            }
        }
    }

    // ══════════════════════════════════════════════════════════════════════
    //  Manual navigation (button/hotkey/MPRIS)
    // ══════════════════════════════════════════════════════════════════════

    /// Play a song directly by loading its stream URL.
    ///
    /// Does NOT update `current_index` — callers (`get_next_song`,
    /// `get_previous_song`, etc.) are responsible for setting it before
    /// calling this method. This avoids the `index_of` first-match bug
    /// with duplicate tracks.
    pub async fn play_song_direct(
        &self,
        engine: &mut CustomAudioEngine,
        song: &Song,
        session: &StreamSession,
    ) -> Result<()> {
        debug!(
            " Playing: {} - {} (id: {})",
            song.title, song.artist, song.id
        );

        let stream_url = session.stream_url(song);

        *self.current_song_id.lock().await = Some(song.id.clone());

        StagedSong::new(&song.id, &stream_url, Some(song), StageStart::Play)
            .load(engine)
            .await
    }

    /// Complete a manual skip to `song` per the engine's one "Fade on Skip"
    /// decision ([`CustomAudioEngine::skip_transition`], shared with the
    /// click paths): a hard load (`Cut`), a boundary ease-out then a hard
    /// load (`BoundaryFade`), or a [`SkipFadePlan`] handed back for the
    /// caller to complete (`Crossfade`; the decoder build must run with no
    /// locks held, so it cannot happen here).
    async fn skip_to_song(
        &self,
        engine: &mut CustomAudioEngine,
        song: &Song,
        reason: TransitionReason,
        session: &StreamSession,
        skip_fade: FadeOnSkip,
    ) -> Result<Option<SkipFadePlan>> {
        match engine.skip_transition(skip_fade) {
            SkipTransition::Crossfade => {
                debug!(
                    "🔀 Skip fade planned: {} - {} (id: {})",
                    song.title, song.artist, song.id
                );
                // Plan-time invalidation, UNDER the engine lock: cancel the
                // pre-skip transition, bump the source generation, and latch
                // the pending window — a natural EOF / live-blend finalize
                // processed during the unlocked decoder build would
                // otherwise run `decide_transition` against the cursor this
                // skip is about to advance (a double advance). See
                // `CustomAudioEngine::plan_skip_fade`.
                engine.plan_skip_fade().await;
                *self.current_song_id.lock().await = Some(song.id.clone());
                Ok(Some(SkipFadePlan {
                    song: song.clone(),
                    reason,
                    stream_url: session.stream_url(song),
                }))
            }
            SkipTransition::BoundaryFade => {
                engine.run_skip_out_fade().await;
                self.play_song_direct(engine, song, session).await?;
                Ok(None)
            }
            SkipTransition::Cut => {
                self.play_song_direct(engine, song, session).await?;
                Ok(None)
            }
        }
    }

    /// Play next song (manual skip via button/hotkey/MPRIS).
    ///
    /// `skip_fade` is the EFFECTIVE "Fade on Skip" mode for this skip — the
    /// controller resolves it from the engine mirror and threads it down so
    /// the queue layer stays settings-free.
    pub async fn play_next(
        &self,
        engine: &mut CustomAudioEngine,
        session: &StreamSession,
        skip_fade: FadeOnSkip,
    ) -> Result<NextOutcome> {
        let mut queue_manager = self.queue_manager.lock().await;
        let current_index = queue_manager.current_index();
        let is_consume = queue_manager.get_queue().consume;

        // Anchor the consume target to the current row's stable entry_id
        // (NOT a raw index that a concurrent queue mutation could shift
        // during the dropped-lock network await below). Captured under the
        // lock, removed by id after re-acquiring it. Distinct rows of the
        // same song get distinct entry_ids, so duplicates stay correct.
        let consume_entry: Option<u64> = if is_consume {
            current_index.and_then(|i| queue_manager.entry_id_at(i))
        } else {
            None
        };

        // Record current song in history before advancing. The helper resolves
        // the entry_id from the recorded song's OWN first-match row so the
        // (song, entry_id) pair always agrees; Previous then lands on the exact
        // physical row even with adjacent duplicate-id rows.
        let prev_id = self.current_song_id.lock().await.clone();
        if let Some(ref pid) = prev_id {
            queue_manager.add_to_history_by_song_id(pid);
        }

        let Some(result) = queue_manager.get_next_song() else {
            // End of order with nothing to advance to. Under consume, mirror
            // the auto-advance None branch (decide_transition): consume the
            // finished song, empty the playhead, and stop the engine so a
            // Next over the final track drains the queue instead of leaving
            // the last entry behind. The queue lock has no intervening await
            // here, so the entry_id resolves against the live queue.
            if let Some(eid) = consume_entry {
                let consume_effect = queue_manager.remove_entry_by_id(eid);
                let reposition_effect = queue_manager.run_out(Some(eid));
                // Skips can outrun Autoplay's fill: this end counts like a
                // natural one, or nothing would play the batch on its way.
                self.queue_ran_out.fetch_add(1, Ordering::SeqCst);
                drop(queue_manager);
                *self.current_song_id.lock().await = None;
                consume_effect.apply_locked(engine).await;
                reposition_effect.apply_locked(engine).await;
                engine.stop().await;
                return Ok(NextOutcome::Drained);
            }
            drop(queue_manager);
            return Ok(NextOutcome::NoNext);
        };
        drop(queue_manager);

        let plan = self
            .skip_to_song(engine, &result.song, result.reason, session, skip_fade)
            .await?;

        // Consume: remove the previously played song after starting the next.
        // Resolve by the entry_id captured before the await so a concurrent
        // queue mutation can't desync the removal target (drift-immune).
        //
        // M7 ordering note: on the FadePlanned path this runs BEFORE the fade
        // fires (the caller completes the fade after we return), so the row
        // is consumed at skip time, exactly as on the historical hard path.
        // The removal's `NextTrackResetEffect` lands in the build window,
        // where it only voids the prepared slot (a reset spares a live skip
        // blend in any case).
        if let Some(eid) = consume_entry {
            self.consume_entry_after_skip(engine, eid).await;
        }

        Ok(match plan {
            Some(plan) => NextOutcome::FadePlanned(plan),
            None => NextOutcome::Played(result.song, result.reason),
        })
    }

    /// Play previous song (manual skip via button/hotkey/MPRIS).
    ///
    /// `skip_fade` mirrors [`Self::play_next`]: the effective "Fade on Skip"
    /// mode, resolved by the controller. The [`PreviousStep`] says whether
    /// anything moved and carries the [`SkipFadePlan`] the caller must
    /// complete (Crossfade mode with an audible finite outgoing).
    pub async fn play_previous(
        &self,
        engine: &mut CustomAudioEngine,
        session: &StreamSession,
        skip_fade: FadeOnSkip,
    ) -> Result<PreviousStep> {
        use crate::services::queue::PreviousSongResult;

        let mut queue_manager = self.queue_manager.lock().await;
        let current_index = queue_manager.current_index();
        let is_consume = queue_manager.get_queue().consume;

        match queue_manager.get_previous_song(current_index) {
            PreviousSongResult::InQueue(song, _index) => {
                debug!("⏮️ Previous: {} - {}", song.artist, song.title);

                // Anchor the consume target to the previously-current row's
                // stable entry_id before dropping the lock for the network
                // await — a raw index could shift under a concurrent queue
                // mutation. Note `get_previous_song` has already moved
                // `current_index` to the previous song, so capture from the
                // pre-call `current_index` snapshot.
                let consume_entry: Option<u64> = if is_consume {
                    current_index.and_then(|i| queue_manager.entry_id_at(i))
                } else {
                    None
                };

                *self.current_song_id.lock().await = Some(song.id.clone());
                drop(queue_manager);

                let plan = self
                    .skip_to_song(
                        engine,
                        &song,
                        TransitionReason::Previous,
                        session,
                        skip_fade,
                    )
                    .await?;

                // Consume: remove the previously played song after starting prev.
                // Resolve by the captured entry_id (drift-immune, duplicate-safe).
                // On the FadePlanned path this runs BEFORE the fade fires (see
                // the matching note in `play_next`).
                if let Some(eid) = consume_entry {
                    self.consume_entry_after_skip(engine, eid).await;
                }

                debug!("▶️ Now Playing: {} - {}", song.title, song.artist);
                Ok(PreviousStep::stepped(plan))
            }
            PreviousSongResult::Removed(song) => {
                debug!(
                    "⏮️ Re-inserting consumed song: {} - {}",
                    song.artist, song.title
                );

                let insert_idx = current_index.unwrap_or(0);
                let insert_effect =
                    queue_manager.insert_song_and_make_current(insert_idx, song.clone());

                *self.current_song_id.lock().await = Some(song.id.clone());
                drop(queue_manager);
                insert_effect.apply_locked(engine).await;

                let plan = self
                    .skip_to_song(
                        engine,
                        &song,
                        TransitionReason::Previous,
                        session,
                        skip_fade,
                    )
                    .await?;

                debug!(
                    "▶️ Now Playing (re-inserted): {} - {}",
                    song.title, song.artist
                );
                Ok(PreviousStep::stepped(plan))
            }
            PreviousSongResult::BlockedConsumeShuffle => {
                // Consumed-track step-back under shuffle. History was left
                // intact by `get_previous_song`; nothing to play or mutate —
                // signal the UI to surface an explanatory toast.
                drop(queue_manager);
                debug!("⏮️ Previous blocked: consumed track under shuffle");
                Ok(PreviousStep::Stayed(PreviousOutcome::BlockedConsumeShuffle))
            }
            PreviousSongResult::None => {
                drop(queue_manager);
                debug!("⏮️ No previous song available");
                Ok(PreviousStep::Stayed(PreviousOutcome::Stepped))
            }
        }
    }

    // ══════════════════════════════════════════════════════════════════════
    //  Current song ID tracking
    // ══════════════════════════════════════════════════════════════════════

    pub async fn set_current_song_id(&self, song_id: Option<String>) {
        *self.current_song_id.lock().await = song_id;
    }

    pub async fn get_current_song_id(&self) -> Option<String> {
        self.current_song_id.lock().await.clone()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use tokio::sync::Mutex;

    use super::*;
    use crate::{
        audio::engine::CustomAudioEngine,
        services::{
            queue::QueueManager,
            state_storage::{StateStorage, test_db_path},
        },
        types::song::Song,
    };

    fn temp_storage() -> StateStorage {
        StateStorage::new(test_db_path("nokkvi_playback_test")).expect("temp storage")
    }

    fn make_song(id: &str) -> Song {
        Song::test_default(id, &format!("Song {id}"))
    }

    fn session(server_url: &str) -> StreamSession {
        StreamSession::new(server_url.to_string(), "u=test&p=test".to_string())
            .expect("a full session")
    }

    /// A stream URL needs both halves of the session: an empty server URL
    /// would build a relative `/rest/stream?…`, an empty credential a URL
    /// the server refuses.
    #[test]
    fn a_stream_session_needs_a_server_url_and_a_credential() {
        assert!(StreamSession::new(String::new(), "u=x".to_string()).is_none());
        assert!(StreamSession::new("http://server".to_string(), String::new()).is_none());
        let session = session("http://server");
        assert!(
            session
                .stream_url(&make_song("abc"))
                .starts_with("http://server/rest/stream?id=abc&u=test&p=test")
        );
    }

    fn flac_song(id: &str) -> Song {
        Song {
            suffix: Some("flac".to_string()),
            bitrate: Some(900),
            channels: Some(2),
            ..make_song(id)
        }
    }

    /// A session built under Opus / 128 asks for the transcode the rule picks
    /// for each song, keeps `id` first, and asks a pool miss for the file.
    #[test]
    fn a_session_asks_for_the_transcode_its_quality_picks() {
        use crate::types::{
            player_settings::{StreamFormat, StreamMaxBitrate},
            stream_quality::StreamQuality,
        };
        let session = session("http://server").with_quality(StreamQuality {
            format: StreamFormat::Opus,
            max_bitrate: StreamMaxBitrate::Kbps128,
        });

        let flac = session.stream_url(&flac_song("f1"));
        assert!(
            flac.starts_with("http://server/rest/stream?id=f1&format=opus&maxBitRate=128&"),
            "{flac}"
        );
        assert_eq!(StreamSession::song_id_of(&flac), Some("f1"));

        let mp3 = Song {
            suffix: Some("mp3".to_string()),
            bitrate: Some(128),
            ..make_song("m1")
        };
        assert!(!session.stream_url(&mp3).contains("format="));

        assert!(
            session
                .stream_url_for("f1", Some(&flac_song("f1")))
                .contains("&format=opus&maxBitRate=128&")
        );
        assert!(!session.stream_url_for("f1", None).contains("format="));
    }

    /// Every URL a session builds, for every setting and kind of song, asks
    /// either for the file (no `format`, no `maxBitRate`) or for opus / mp3
    /// together with the setting's cap; never `format=raw`, never a cap
    /// alone, never `estimateContentLength`.
    #[test]
    fn every_built_url_asks_for_opus_or_mp3_with_its_cap_or_for_the_file() {
        use crate::types::{
            player_settings::{StreamFormat, StreamMaxBitrate},
            stream_quality::StreamQuality,
        };
        let songs = [
            flac_song("f1"),
            Song {
                suffix: Some("mp3".to_string()),
                bitrate: Some(320),
                ..make_song("m1")
            },
            Song {
                suffix: Some("ape".to_string()),
                channels: Some(6),
                ..make_song("a1")
            },
            make_song("u1"),
        ];
        let mut transcodes = 0;
        for format in [
            StreamFormat::Original,
            StreamFormat::Opus,
            StreamFormat::Mp3,
        ] {
            for cap in StreamMaxBitrate::ALL {
                let session = session("http://server").with_quality(StreamQuality {
                    format,
                    max_bitrate: cap,
                });
                for song in &songs {
                    let url = session.stream_url(song);
                    let pairs: Vec<(String, String)> = url::Url::parse(&url)
                        .expect("a URL")
                        .query_pairs()
                        .map(|(k, v)| (k.into_owned(), v.into_owned()))
                        .collect();
                    let value = |key: &str| {
                        pairs
                            .iter()
                            .filter(|(k, _)| k == key)
                            .map(|(_, v)| v.as_str())
                            .collect::<Vec<_>>()
                    };
                    assert_eq!(pairs[0].0, "id", "{url}");
                    assert!(!url.contains("estimateContentLength"), "{url}");
                    match value("format").as_slice() {
                        [] => assert!(value("maxBitRate").is_empty(), "a cap alone: {url}"),
                        [wire] => {
                            assert!(matches!(*wire, "opus" | "mp3"), "{url}");
                            assert_ne!(format, StreamFormat::Original, "{url}");
                            let kbps = cap.kbps().to_string();
                            assert_eq!(value("maxBitRate"), [kbps.as_str()], "{url}");
                            transcodes += 1;
                        }
                        many => panic!("{} formats: {url}", many.len()),
                    }
                }
            }
        }
        assert!(
            transcodes > 0,
            "the FLAC and the APE transcode under Opus and MP3"
        );
    }

    /// A session with no quality given streams every song as its file.
    #[test]
    fn a_session_without_a_quality_streams_every_song_as_its_file() {
        assert!(
            !session("http://server")
                .stream_url(&flac_song("f1"))
                .contains("format=")
        );
    }

    /// `song_id_of` reads back the id `stream_url` put in, cache-buster and
    /// all, and names no song for a URL the builder didn't make.
    #[test]
    fn song_id_of_reads_back_the_built_stream_url() {
        let session = session("http://server");
        assert_eq!(
            StreamSession::song_id_of(&session.stream_url(&make_song("abc"))),
            Some("abc")
        );
        assert_eq!(StreamSession::song_id_of(""), None);
        assert_eq!(
            StreamSession::song_id_of("http://radio.example/live?station_id=abc"),
            None
        );
    }

    fn manager_with_songs(songs: Vec<Song>, current_index: Option<usize>) -> QueueManager {
        let storage = temp_storage();
        let mut qm = QueueManager::new(storage).expect("queue manager");
        let ids: Vec<String> = songs.iter().map(|s| s.id.clone()).collect();
        qm.pool.insert_many(songs);
        qm.replace_song_ids_for_test(ids, current_index);
        qm
    }

    /// Path 3 + empty queue: `on_track_finished` must clear `current_song_id`,
    /// reset `current_index` to None, and return `Ok(None)` without panicking.
    /// This is the regression net for Phase 1 (lock-across-await refactor) —
    /// any rewrite of `on_track_finished` must preserve this behavior.
    ///
    /// PipeWire is never touched here: `engine.stop()` early-returns when not
    /// playing, `load_prepared_track` returns Err immediately when no decoder
    /// is prepared, and the test only sets up the empty-queue path.
    #[tokio::test(flavor = "current_thread")]
    async fn playback_callback_path3_empty_queue_clears_state() {
        let song = make_song("only");
        let mut qm = manager_with_songs(vec![song], Some(0));
        // Drain peek so peek_next_song() returns None on the next call:
        // the queue has one song, current_index=0, no repeat → no next song.
        assert!(qm.peek_next_song().is_none());

        let qm = Arc::new(Mutex::new(qm));
        let nav = QueueNavigator::new(qm.clone()).await.expect("navigator");
        // Simulate that "only" is currently playing.
        nav.set_current_song_id(Some("only".to_string())).await;

        let mut engine = CustomAudioEngine::new();
        // Engine is in default Stopped state — `immediate_playing` is false,
        // `load_prepared_track` returns Err (no prepared decoder), `stop` early-returns.
        let result = nav
            .on_track_finished(&mut engine, &session("http://example"))
            .await
            .expect("no error from path 3 empty queue");

        assert!(result.is_none(), "no transition expected on empty queue");
        assert!(
            nav.get_current_song_id().await.is_none(),
            "current_song_id must clear when queue is exhausted"
        );
        assert!(
            qm.lock().await.current_index().is_none(),
            "current_index must reset to None"
        );
    }

    // ── decide_transition unit tests (Phase 1 lock-discipline) ──
    //
    // These exercise the decide half in isolation so engine I/O is
    // never triggered. The plan returned describes what `execute_transition`
    // would do — assertions are pure value-equality on the plan + observable
    // queue/navigator state.

    #[tokio::test(flavor = "current_thread")]
    async fn decide_path3_empty_queue_returns_stop() {
        let song = make_song("only");
        let mut qm = manager_with_songs(vec![song], Some(0));
        assert!(qm.peek_next_song().is_none());

        let qm = Arc::new(Mutex::new(qm));
        let nav = QueueNavigator::new(qm.clone()).await.expect("navigator");
        nav.set_current_song_id(Some("only".to_string())).await;

        let mut engine = CustomAudioEngine::new();
        let ended = engine.ended_now();
        let plan = nav
            .decide_transition(&mut engine, &session("http://example"), ended)
            .await;

        assert!(
            matches!(plan, TrackTransitionPlan::Stop),
            "expected Stop, got {plan:?}"
        );
        assert!(nav.get_current_song_id().await.is_none());
        assert!(qm.lock().await.current_index().is_none());
    }

    #[tokio::test(flavor = "current_thread")]
    async fn decide_path3_normal_advance_returns_load_fresh() {
        let songs = vec![make_song("a"), make_song("b")];
        let qm = manager_with_songs(songs, Some(0));
        let qm = Arc::new(Mutex::new(qm));
        let nav = QueueNavigator::new(qm.clone()).await.expect("navigator");
        nav.set_current_song_id(Some("a".to_string())).await;

        let mut engine = CustomAudioEngine::new();
        let ended = engine.ended_now();
        let plan = nav
            .decide_transition(&mut engine, &session("http://server"), ended)
            .await;

        match plan {
            TrackTransitionPlan::LoadFresh {
                stream_url,
                song,
                reason,
                lap,
            } => {
                assert_eq!(song.id, "b");
                assert!(!lap, "a song change is no lap");
                // A fresh load is no gapless join: the queue's own reason
                // labels it (the log once called every hard load "gapless").
                assert_eq!(reason, TransitionReason::Next);
                assert!(stream_url.starts_with("http://server/rest/stream?id=b"));
            }
            other => panic!("expected LoadFresh, got {other:?}"),
        }

        // Navigator advanced current_song_id to the new track before returning.
        assert_eq!(nav.get_current_song_id().await.as_deref(), Some("b"));
        assert_eq!(qm.lock().await.current_index(), Some(1));
    }

    #[tokio::test(flavor = "current_thread")]
    async fn decide_path3_repeat_track_returns_load_fresh_with_repeat_reason() {
        let songs = vec![make_song("a")];
        let mut qm = manager_with_songs(songs, Some(0));
        let _ = qm.set_repeat(crate::types::queue::RepeatMode::Track);

        let qm = Arc::new(Mutex::new(qm));
        let nav = QueueNavigator::new(qm.clone()).await.expect("navigator");
        // The navigator can name another song than the row that plays (a
        // click whose play failed after its load never named its song). The
        // lap is the row's, so it is read off the queue.
        nav.set_current_song_id(Some("stale".to_string())).await;

        let mut engine = CustomAudioEngine::new();
        let ended = engine.ended_now();
        let plan = nav
            .decide_transition(&mut engine, &session("http://server"), ended)
            .await;

        match plan {
            TrackTransitionPlan::LoadFresh {
                stream_url,
                song,
                reason,
                lap,
            } => {
                assert_eq!(song.id, "a", "repeat-track plays the same song again");
                assert_eq!(reason, TransitionReason::Repeat);
                assert!(lap, "the same row playing again is a lap");
                assert!(stream_url.starts_with("http://server/rest/stream?id=a"));
            }
            other => panic!("expected LoadFresh, got {other:?}"),
        }

        // Repeat-track preserves current_index.
        assert_eq!(qm.lock().await.current_index(), Some(0));
    }

    /// The same song on the next row (or a one-song queue wrapping under
    /// Repeat) lands on the id it left: a lap, with no repeat-one involved.
    #[tokio::test(flavor = "current_thread")]
    async fn decide_advance_onto_the_same_song_is_a_lap() {
        let songs = vec![make_song("a"), make_song("a"), make_song("b")];
        let qm = manager_with_songs(songs, Some(0));
        let qm = Arc::new(Mutex::new(qm));
        let nav = QueueNavigator::new(qm.clone()).await.expect("navigator");
        nav.set_current_song_id(Some("a".to_string())).await;

        let mut engine = CustomAudioEngine::new();
        let mut laps = Vec::new();
        for _ in 0..2 {
            let ended = engine.ended_now();
            match nav
                .decide_transition(&mut engine, &session("http://server"), ended)
                .await
            {
                TrackTransitionPlan::LoadFresh { song, lap, .. } => laps.push((song.id, lap)),
                other => panic!("expected LoadFresh, got {other:?}"),
            }
        }

        assert_eq!(
            laps,
            vec![("a".to_string(), true), ("b".to_string(), false)],
            "row 2 repeats row 1's song, row 3 is another song"
        );
    }

    #[tokio::test(flavor = "current_thread")]
    async fn decide_consume_repeat_track_advances_and_consumes() {
        // mpd consume-wins: end-of-track under consume + repeat-Track must
        // advance + drain, not replay the current song.
        let songs = vec![make_song("a"), make_song("b")];
        let mut qm = manager_with_songs(songs, Some(0));
        qm.queue.consume = true;
        let _ = qm.set_repeat(crate::types::queue::RepeatMode::Track);

        let qm = Arc::new(Mutex::new(qm));
        let nav = QueueNavigator::new(qm.clone()).await.expect("navigator");
        nav.set_current_song_id(Some("a".to_string())).await;

        let mut engine = CustomAudioEngine::new();
        let ended = engine.ended_now();
        let plan = nav
            .decide_transition(&mut engine, &session("http://server"), ended)
            .await;

        match plan {
            TrackTransitionPlan::LoadFresh { song, reason, .. } => {
                assert_eq!(song.id, "b", "must advance, not replay 'a'");
                // A fresh load carries the queue's own reason (not Repeat).
                assert_eq!(
                    reason,
                    TransitionReason::Next,
                    "fell through to the advance path"
                );
            }
            other => panic!("expected LoadFresh advancing to b, got {other:?}"),
        }

        // The finished song "a" was consumed (removed) from the queue.
        let song_ids = qm.lock().await.song_ids_snapshot();
        assert_eq!(song_ids, vec!["b"], "'a' must be consumed");
    }

    #[tokio::test(flavor = "current_thread")]
    async fn decide_path3_no_queued_returns_stop() {
        // Single song at last index, no repeat → peek_next_song() returns
        // None, decide_transition must yield Stop without erroring.
        let songs = vec![make_song("only")];
        let qm = manager_with_songs(songs, Some(0));
        let qm = Arc::new(Mutex::new(qm));
        let nav = QueueNavigator::new(qm.clone()).await.expect("navigator");

        let mut engine = CustomAudioEngine::new();
        let ended = engine.ended_now();
        let plan = nav
            .decide_transition(&mut engine, &session("http://server"), ended)
            .await;

        assert!(
            matches!(plan, TrackTransitionPlan::Stop),
            "expected Stop, got {plan:?}"
        );
    }

    /// N19: manual Next over the final track under consume must consume the
    /// finished song and stop (mirroring the auto-advance None branch), not
    /// leave the last entry behind.
    #[tokio::test(flavor = "current_thread")]
    async fn play_next_last_song_consume_removes_and_stops() {
        // Single-song queue: a is current and last, consume on, no repeat.
        let mut qm = manager_with_songs(vec![make_song("a")], Some(0));
        qm.queue.consume = true;
        let qm = Arc::new(Mutex::new(qm));
        let nav = QueueNavigator::new(qm.clone()).await.expect("navigator");
        nav.set_current_song_id(Some("a".to_string())).await;

        let mut engine = CustomAudioEngine::new();
        let result = nav
            .play_next(&mut engine, &session("http://server"), FadeOnSkip::Off)
            .await
            .expect("play_next ok");

        assert!(
            matches!(result, NextOutcome::Drained),
            "no next track at end of queue: drained"
        );
        let q = qm.lock().await;
        assert!(q.is_queue_empty(), "the finished song must be consumed",);
        assert_eq!(q.current_index(), None);
    }

    /// N19 multi-song variant: at the last index of a multi-song queue,
    /// consume + Next removes the last song and stops.
    #[tokio::test(flavor = "current_thread")]
    async fn play_next_at_last_index_consume_removes_and_stops() {
        let mut qm = manager_with_songs(vec![make_song("a"), make_song("b")], Some(1));
        qm.queue.consume = true;
        let qm = Arc::new(Mutex::new(qm));
        let nav = QueueNavigator::new(qm.clone()).await.expect("navigator");
        nav.set_current_song_id(Some("b".to_string())).await;

        let mut engine = CustomAudioEngine::new();
        let result = nav
            .play_next(&mut engine, &session("http://server"), FadeOnSkip::Off)
            .await
            .expect("play_next ok");

        assert!(matches!(result, NextOutcome::Drained));
        let q = qm.lock().await;
        assert_eq!(q.song_ids_snapshot(), vec!["a"], "b consumed");
        assert_eq!(q.current_index(), None);
    }

    /// N19 negative: at the last index WITHOUT consume, Next is a plain no-op
    /// — the song stays and current_index is unchanged.
    #[tokio::test(flavor = "current_thread")]
    async fn play_next_last_song_no_consume_is_noop() {
        let qm = manager_with_songs(vec![make_song("a")], Some(0));
        let qm = Arc::new(Mutex::new(qm));
        let nav = QueueNavigator::new(qm.clone()).await.expect("navigator");
        nav.set_current_song_id(Some("a".to_string())).await;

        let mut engine = CustomAudioEngine::new();
        let result = nav
            .play_next(&mut engine, &session("http://server"), FadeOnSkip::Off)
            .await
            .expect("play_next ok");

        assert!(matches!(result, NextOutcome::NoNext));
        let q = qm.lock().await;
        assert_eq!(
            q.song_ids_snapshot(),
            vec!["a"],
            "song stays without consume"
        );
        assert_eq!(q.current_index(), Some(0));
    }

    // ── M7 manual-skip fade plans ──

    /// M7 skip-overlap: with "Fade on Skip: Crossfade" and the engine
    /// audibly playing a finite stream, `play_next` fully sequences the
    /// queue (cursor, history, `current_song_id`) but returns a
    /// `FadePlanned` instead of loading — the ENGINE keeps playing the
    /// outgoing untouched (its source never changes here; the caller builds
    /// the incoming decoder lock-free and fires `crossfade_to_next`).
    #[tokio::test(flavor = "current_thread")]
    async fn play_next_crossfade_mode_returns_fade_plan_and_leaves_outgoing_playing() {
        let qm = manager_with_songs(vec![make_song("a"), make_song("b")], Some(0));
        let qm = Arc::new(Mutex::new(qm));
        let nav = QueueNavigator::new(qm.clone()).await.expect("navigator");
        nav.set_current_song_id(Some("a".to_string())).await;

        let mut engine = CustomAudioEngine::new();
        engine.force_playing_for_test();
        let gen_before = engine.source_generation();

        let result = nav
            .play_next(
                &mut engine,
                &session("http://server"),
                FadeOnSkip::Crossfade,
            )
            .await
            .expect("play_next ok");

        let NextOutcome::FadePlanned(plan) = result else {
            panic!("expected FadePlanned, got {result:?}");
        };
        assert_eq!(
            engine.source_generation(),
            gen_before + 1,
            "the plan must invalidate in-flight completions AT PLAN TIME \
             (plan_skip_fade bumps under the lock) — a natural EOF processed \
             during the unlocked decoder build would otherwise advance the \
             already-advanced cursor"
        );
        assert_eq!(plan.song.id, "b");
        assert_eq!(plan.reason, TransitionReason::Next);
        assert!(
            plan.stream_url.contains("id=b"),
            "the plan must carry b's stream URL, got {}",
            plan.stream_url
        );
        assert_eq!(
            nav.get_current_song_id().await.as_deref(),
            Some("b"),
            "the queue layer must already name the skipped-to song"
        );
        assert_eq!(qm.lock().await.current_index(), Some(1));
        assert!(
            engine.source().is_empty(),
            "the engine must keep the outgoing untouched (no load happened)"
        );
    }

    /// M7 consume ordering: under consume the outgoing's row is removed at
    /// skip time — BEFORE the fade fires (the plan is completed by the
    /// caller afterwards), exactly as on the hard path — and the skip fade
    /// stays planned.
    #[tokio::test(flavor = "current_thread")]
    async fn play_next_crossfade_mode_with_consume_removes_row_before_fade() {
        let mut qm = manager_with_songs(vec![make_song("a"), make_song("b")], Some(0));
        qm.queue.consume = true;
        let qm = Arc::new(Mutex::new(qm));
        let nav = QueueNavigator::new(qm.clone()).await.expect("navigator");
        nav.set_current_song_id(Some("a".to_string())).await;

        let mut engine = CustomAudioEngine::new();
        engine.force_playing_for_test();

        let result = nav
            .play_next(
                &mut engine,
                &session("http://server"),
                FadeOnSkip::Crossfade,
            )
            .await
            .expect("play_next ok");

        assert!(
            matches!(result, NextOutcome::FadePlanned(_)),
            "consume must not downgrade the skip fade, got {result:?}"
        );
        let q = qm.lock().await;
        assert_eq!(
            q.song_ids_snapshot(),
            vec!["b"],
            "the skipped-away row is consumed at skip time"
        );
    }

    /// Active bit-perfect Strict refuses every blend at the fire's format
    /// gate, so a Next skip in Crossfade mode cuts at once, as a click does,
    /// instead of planning a fade whose decoder build is thrown away (and
    /// then probing the target a second time for the fallback hard load).
    #[tokio::test(flavor = "multi_thread")]
    async fn play_next_crossfade_mode_under_active_strict_cuts() {
        let qm = manager_with_songs(vec![make_song("a"), make_song("b")], Some(0));
        let qm = Arc::new(Mutex::new(qm));
        let nav = QueueNavigator::new(qm.clone()).await.expect("navigator");
        nav.set_current_song_id(Some("a".to_string())).await;

        let mut engine = CustomAudioEngine::new();
        engine.force_playing_for_test();
        engine.force_pw_volume_active_for_test();
        engine
            .set_bit_perfect(crate::types::player_settings::BitPerfectMode::Strict)
            .await;

        // The cut's play() can't reach 127.0.0.1:9; the route is what's
        // under test, so its Err is tolerated.
        let result = nav
            .play_next(
                &mut engine,
                &session("http://127.0.0.1:9"),
                FadeOnSkip::Crossfade,
            )
            .await;

        assert!(
            !matches!(result, Ok(NextOutcome::FadePlanned(_))),
            "active Strict must not plan a skip fade"
        );
        assert!(
            engine.source().contains("id=b"),
            "the cut loads the target at once, got {:?}",
            engine.source()
        );
    }

    /// M7 Previous: the step-back takes the same plan path — queue fully
    /// sequenced, engine untouched, plan carries the previous song.
    #[tokio::test(flavor = "current_thread")]
    async fn play_previous_crossfade_mode_returns_fade_plan() {
        let qm = manager_with_songs(vec![make_song("a"), make_song("b")], Some(1));
        let qm = Arc::new(Mutex::new(qm));
        let nav = QueueNavigator::new(qm.clone()).await.expect("navigator");
        nav.set_current_song_id(Some("b".to_string())).await;

        let mut engine = CustomAudioEngine::new();
        engine.force_playing_for_test();
        let gen_before = engine.source_generation();

        let step = nav
            .play_previous(
                &mut engine,
                &session("http://server"),
                FadeOnSkip::Crossfade,
            )
            .await
            .expect("play_previous ok");

        let PreviousStep::FadePlanned(plan) = step else {
            panic!("a fade plan for the step-back, got {step:?}");
        };
        assert_eq!(plan.song.id, "a");
        assert_eq!(plan.reason, TransitionReason::Previous);
        assert_eq!(
            engine.source_generation(),
            gen_before + 1,
            "the step-back plan must run the same plan-time invalidation"
        );
        assert!(
            engine.source().is_empty(),
            "the engine must keep the outgoing untouched (no load happened)"
        );
    }

    /// Previous under Consume takes away the song it leaves, like Next does,
    /// and no other.
    #[tokio::test(flavor = "current_thread")]
    async fn play_previous_with_consume_removes_the_song_it_left() {
        let mut qm = manager_with_songs(
            vec![make_song("a"), make_song("b"), make_song("c")],
            Some(1),
        );
        qm.queue.consume = true;
        let qm = Arc::new(Mutex::new(qm));
        let nav = QueueNavigator::new(qm.clone()).await.expect("navigator");
        nav.set_current_song_id(Some("b".to_string())).await;

        let mut engine = CustomAudioEngine::new();
        engine.force_playing_for_test();

        let step = nav
            .play_previous(
                &mut engine,
                &session("http://server"),
                FadeOnSkip::Crossfade,
            )
            .await
            .expect("play_previous ok");

        assert!(matches!(step, PreviousStep::FadePlanned(_)), "{step:?}");
        let q = qm.lock().await;
        assert_eq!(q.song_ids_snapshot(), vec!["a", "c"]);
        assert_eq!(q.current_index(), Some(0), "on the song before");
    }

    // ── decide_removal_aftermath unit tests ──
    //
    // These cover the "remove from queue" decision matrix in isolation.
    // The contract: after `QueueManager::remove_songs_by_ids` has already
    // mutated the queue, `decide_removal_aftermath` reads the post-removal
    // state plus the snapshotted `was_playing_id` and decides whether the
    // engine must keep going as-is, swap to a new source, or stop.
    //
    // Engine is never constructed here; the function under test is a pure
    // free function over `QueueManager` + `Option<&str>` + `&[String]` + the
    // `engine_playing` snapshot (`bool`).

    /// Nothing was playing → removal can't have unhooked anything.
    #[test]
    fn removal_aftermath_no_playing_song_returns_no_change() {
        let qm = manager_with_songs(vec![make_song("a"), make_song("b")], None);
        let plan = decide_removal_aftermath(&qm, None, &["a".to_string()], RemovalTransport::Idle);
        assert_eq!(plan, RemovalAftermath::NoCurrentChange);
    }

    /// Playing song was NOT among the removed → engine should be left alone.
    #[test]
    fn removal_aftermath_other_song_removed_returns_no_change() {
        // Queue: [a, b, c], current = a (idx 0). Remove b. a still plays.
        let mut qm = manager_with_songs(
            vec![make_song("a"), make_song("b"), make_song("c")],
            Some(0),
        );
        let _ = qm.remove_song_by_id("b");

        let plan = decide_removal_aftermath(
            &qm,
            Some("a"),
            &["b".to_string()],
            RemovalTransport::PlayingQueue,
        );

        assert_eq!(
            plan,
            RemovalAftermath::NoCurrentChange,
            "removing a non-playing song must not retarget the engine",
        );
    }

    /// Playing song was removed *while genuinely playing* and the queue still
    /// has songs → the engine must load the song the queue now exposes at
    /// `current_index` and resume (`resume: true`).
    #[test]
    fn removal_aftermath_playing_song_removed_loads_new_current() {
        // Queue: [a, b, c], current = b (idx 1). Remove b.
        // After: [a, c], queue's `remove_song` clamp leaves current_index = 1
        // (now pointing at c). The engine must transition to c.
        let mut qm = manager_with_songs(
            vec![make_song("a"), make_song("b"), make_song("c")],
            Some(1),
        );
        let _ = qm.remove_song_by_id("b");

        let plan = decide_removal_aftermath(
            &qm,
            Some("b"),
            &["b".to_string()],
            RemovalTransport::PlayingQueue,
        );

        assert_eq!(
            plan,
            RemovalAftermath::LoadNewCurrent {
                new_song_id: "c".to_string(),
                new_index: 1,
                resume: true,
            },
            "engine must follow the queue's clamped current_index to the next song",
        );
    }

    /// The playing song was removed in a multi-ID batch → still loads
    /// whatever now occupies `current_index` (immune to ID order).
    #[test]
    fn removal_aftermath_playing_in_batch_loads_new_current() {
        // Queue: [a, b, c, d], current = b (idx 1). Remove [b, d].
        // After: [a, c]. current_index clamped to 1 (c). Engine → c.
        let mut qm = manager_with_songs(
            vec![
                make_song("a"),
                make_song("b"),
                make_song("c"),
                make_song("d"),
            ],
            Some(1),
        );
        let _ = qm.remove_songs_by_ids(&["b".to_string(), "d".to_string()]);

        let plan = decide_removal_aftermath(
            &qm,
            Some("b"),
            &["b".to_string(), "d".to_string()],
            RemovalTransport::PlayingQueue,
        );

        assert_eq!(
            plan,
            RemovalAftermath::LoadNewCurrent {
                new_song_id: "c".to_string(),
                new_index: 1,
                resume: true,
            },
        );
    }

    /// Playing song was the last in queue and gets removed → queue empty,
    /// engine must stop and the navigator's current_song_id must clear.
    #[test]
    fn removal_aftermath_last_song_removed_returns_stop_empty() {
        // Queue: [only], current = 0. Remove only. After: [], current_index = None.
        let mut qm = manager_with_songs(vec![make_song("only")], Some(0));
        let _ = qm.remove_song_by_id("only");

        let plan = decide_removal_aftermath(
            &qm,
            Some("only"),
            &["only".to_string()],
            RemovalTransport::PlayingQueue,
        );

        assert_eq!(
            plan,
            RemovalAftermath::StopEmpty,
            "empty queue after removing the playing song must stop the engine",
        );
    }

    /// Mirrors what `AppService::remove_queue_entries` does at the queue
    /// layer: resolve entry_ids → song_ids *before* the mutation, then
    /// `remove_entries_by_ids`, then `decide_removal_aftermath` with the
    /// pre-mutation song_ids. The ordering matters — after the removal,
    /// the entry_ids are gone and the resolution would yield an empty Vec,
    /// making the aftermath plan return `NoCurrentChange` when it should
    /// return `LoadNewCurrent`.
    #[test]
    fn orchestrator_resolves_entry_ids_to_song_ids_before_mutation() {
        // Queue: [a, b, c], playing = "b". Remove the row whose entry_id
        // currently sits at index 1 ("b").
        let mut qm = manager_with_songs(
            vec![make_song("a"), make_song("b"), make_song("c")],
            Some(1),
        );
        let target_entry_id = qm.entry_id_at(1).expect("entry_id for b");

        // Resolve first — this is the bit the orchestrator must do *before*
        // mutating so it knows what song_ids were removed.
        let removed_song_ids: Vec<String> = [target_entry_id]
            .iter()
            .filter_map(|&eid| {
                qm.index_of_entry(eid)
                    .and_then(|idx| qm.song_id_at(idx).map(str::to_owned))
            })
            .collect();
        assert_eq!(
            removed_song_ids,
            vec!["b".to_string()],
            "resolution must read the pre-mutation queue",
        );

        // Now mutate.
        let _ = qm.remove_entry_by_id(target_entry_id);
        assert_eq!(qm.song_ids_snapshot(), vec!["a", "c"]);
        // After removal the entry_id is gone, so a resolution attempt would
        // return an empty Vec — proves the ordering is load-bearing.
        let post_mutation_resolved: Vec<String> = [target_entry_id]
            .iter()
            .filter_map(|&eid| {
                qm.index_of_entry(eid)
                    .and_then(|idx| qm.song_id_at(idx).map(str::to_owned))
            })
            .collect();
        assert!(
            post_mutation_resolved.is_empty(),
            "post-mutation resolution must be empty — confirms ordering matters",
        );

        // And the aftermath plan, fed the pre-mutation resolution, correctly
        // routes the engine to "c" (queue's clamp landed there).
        let plan = decide_removal_aftermath(
            &qm,
            Some("b"),
            &removed_song_ids,
            RemovalTransport::PlayingQueue,
        );
        assert_eq!(
            plan,
            RemovalAftermath::LoadNewCurrent {
                new_song_id: "c".to_string(),
                new_index: 1,
                resume: true,
            },
        );
    }

    /// Duplicate row removed: queue had two rows of the same song_id, the
    /// playing row was removed by entry_id. The post-removal `current_index`
    /// lands on the surviving duplicate — same song_id as `was_playing`, so
    /// the engine must NOT reload (a no-op reload would re-buffer audio
    /// that's already playing).
    #[test]
    fn removal_aftermath_duplicate_survives_keeps_engine_running() {
        // Queue: [dup, dup, b], current = first dup (idx 0).
        // Remove the first dup row. After: [dup, b], current_index clamps
        // to 0, pointing at the surviving "dup" row.
        let mut qm = manager_with_songs(
            vec![make_song("dup"), make_song("dup"), make_song("b")],
            Some(0),
        );
        // Remove only the row at index 0 (one of the duplicates).
        let _ = qm.remove_song(0);
        assert_eq!(qm.song_ids_snapshot(), vec!["dup", "b"]);
        assert_eq!(qm.current_index(), Some(0));

        let plan = decide_removal_aftermath(
            &qm,
            Some("dup"),
            &["dup".to_string()],
            RemovalTransport::PlayingQueue,
        );

        assert_eq!(
            plan,
            RemovalAftermath::NoCurrentChange,
            "removing one of two duplicate rows must not retarget the engine",
        );
    }

    /// Edge case: every remaining queue song is also removed in the same
    /// batch → still StopEmpty, never panics on `song_ids.get(idx)`.
    #[test]
    fn removal_aftermath_clear_queue_returns_stop_empty() {
        // Queue: [a, b], current = a (idx 0). Remove [a, b]. After: [].
        let mut qm = manager_with_songs(vec![make_song("a"), make_song("b")], Some(0));
        let _ = qm.remove_songs_by_ids(&["a".to_string(), "b".to_string()]);

        let plan = decide_removal_aftermath(
            &qm,
            Some("a"),
            &["a".to_string(), "b".to_string()],
            RemovalTransport::PlayingQueue,
        );

        assert_eq!(plan, RemovalAftermath::StopEmpty);
    }

    // ── Regression: removal must not start playback from a non-playing app ──
    //
    // Root cause: `was_playing_id` is the navigator's `current_song_id`, which
    // `QueueNavigator::new` seeds from the persisted `current_index` at startup
    // — so it is `Some` on a freshly-reopened, never-played queue. The engine's
    // real transport state (`engine_playing`) is the discriminator: a stopped
    // or paused app re-cues its source to the new current (`LoadNewCurrent`)
    // but must NOT resume (`resume: false`).

    /// THE REPORTED BUG. Stopped engine (e.g. app reopened, or user pressed
    /// Stop), the navigator still names the persisted current row, and that row
    /// is removed. The engine source must follow the queue to the next song so
    /// a later manual Play is correct — but playback must NOT auto-start.
    #[test]
    fn removal_aftermath_stopped_engine_removed_current_recues_without_resume() {
        // Queue: [a, b, c], current = b (idx 1). Remove b. After: [a, c],
        // current_index clamps to 1 (c). engine_playing = false (Stopped).
        let mut qm = manager_with_songs(
            vec![make_song("a"), make_song("b"), make_song("c")],
            Some(1),
        );
        let _ = qm.remove_song_by_id("b");

        let plan =
            decide_removal_aftermath(&qm, Some("b"), &["b".to_string()], RemovalTransport::Idle);

        assert_eq!(
            plan,
            RemovalAftermath::LoadNewCurrent {
                new_song_id: "c".to_string(),
                new_index: 1,
                resume: false,
            },
            "a stopped app must re-cue to the new current WITHOUT starting playback",
        );
    }

    /// Paused engine snapshots to `engine_playing = false` exactly like a
    /// stopped one — removing the paused current row re-cues the source but
    /// must not resume into playback.
    #[test]
    fn removal_aftermath_paused_engine_removed_current_recues_without_resume() {
        let mut qm = manager_with_songs(
            vec![make_song("a"), make_song("b"), make_song("c")],
            Some(1),
        );
        let _ = qm.remove_song_by_id("b");

        let plan =
            decide_removal_aftermath(&qm, Some("b"), &["b".to_string()], RemovalTransport::Idle);

        assert_eq!(
            plan,
            RemovalAftermath::LoadNewCurrent {
                new_song_id: "c".to_string(),
                new_index: 1,
                resume: false,
            },
            "a paused app must re-cue to the new current WITHOUT resuming playback",
        );
    }

    /// The play-state gate is scoped strictly to the `LoadNewCurrent` arm:
    /// emptying the queue from a stopped app still routes to `StopEmpty`
    /// (engine.stop() + navigator clear), never a re-cue.
    #[test]
    fn removal_aftermath_stopped_engine_emptied_still_stops() {
        let mut qm = manager_with_songs(vec![make_song("only")], Some(0));
        let _ = qm.remove_song_by_id("only");

        let plan = decide_removal_aftermath(
            &qm,
            Some("only"),
            &["only".to_string()],
            RemovalTransport::Idle,
        );

        assert_eq!(
            plan,
            RemovalAftermath::StopEmpty,
            "emptying the queue must stop the engine regardless of play-state",
        );
    }

    /// The duplicate-row guard precedes the play-state gate: a surviving
    /// duplicate of the same song still occupies `current_index`, so the
    /// engine is left alone — `NoCurrentChange`, not a re-cue — whether or not
    /// the engine was playing.
    #[test]
    fn removal_aftermath_duplicate_survives_no_change_when_stopped() {
        let mut qm = manager_with_songs(
            vec![make_song("dup"), make_song("dup"), make_song("b")],
            Some(0),
        );
        let _ = qm.remove_song(0);

        let plan = decide_removal_aftermath(
            &qm,
            Some("dup"),
            &["dup".to_string()],
            RemovalTransport::Idle,
        );

        assert_eq!(
            plan,
            RemovalAftermath::NoCurrentChange,
            "a surviving duplicate keeps the engine untouched regardless of play-state",
        );
    }

    // ── Regression: a queue removal must not disturb a live radio stream ──
    //
    // The navigator names a QUEUE song even while a station plays (only
    // `guard_play_action` moves the app back to queue mode), and the engine
    // reads as "playing" for a stream. Fed as `PlayingQueue`, removing the
    // navigator's row therefore planned `LoadNewCurrent` and a queue song
    // replaced the station under its own name; emptying the queue planned
    // `StopEmpty` and killed the stream. Under `StreamingRadio` the plan must
    // never name the engine at all.

    /// THE REPORTED BUG. Station playing, the navigator's queue row is removed
    /// by hand: the plan must retarget the navigator only, never load.
    #[test]
    fn removal_aftermath_radio_stream_retargets_instead_of_loading() {
        // Queue: [a, b, c], current = b (idx 1). Remove b. After: [a, c],
        // current_index clamps to 1 (c).
        let mut qm = manager_with_songs(
            vec![make_song("a"), make_song("b"), make_song("c")],
            Some(1),
        );
        let _ = qm.remove_song_by_id("b");

        let plan = decide_removal_aftermath(
            &qm,
            Some("b"),
            &["b".to_string()],
            RemovalTransport::StreamingRadio,
        );

        assert_eq!(
            plan,
            RemovalAftermath::RetargetNavigator {
                new_song_id: Some("c".to_string()),
            },
            "a live station must keep playing — the plan may only move the navigator",
        );
    }

    /// Removing every row while a station plays must not stop the stream.
    #[test]
    fn removal_aftermath_radio_stream_emptied_queue_does_not_stop() {
        let mut qm = manager_with_songs(vec![make_song("only")], Some(0));
        let _ = qm.remove_song_by_id("only");

        let plan = decide_removal_aftermath(
            &qm,
            Some("only"),
            &["only".to_string()],
            RemovalTransport::StreamingRadio,
        );

        assert_eq!(
            plan,
            RemovalAftermath::RetargetNavigator { new_song_id: None },
            "emptying the queue must clear the navigator, not stop the station",
        );
    }

    /// Removing some other row while a station plays is the same no-op it is
    /// for queue playback.
    #[test]
    fn removal_aftermath_radio_stream_other_row_is_no_change() {
        let mut qm = manager_with_songs(
            vec![make_song("a"), make_song("b"), make_song("c")],
            Some(0),
        );
        let _ = qm.remove_song_by_id("b");

        let plan = decide_removal_aftermath(
            &qm,
            Some("a"),
            &["b".to_string()],
            RemovalTransport::StreamingRadio,
        );

        assert_eq!(plan, RemovalAftermath::NoCurrentChange);
    }

    /// Duplicate row removed under a station: the surviving copy keeps the
    /// navigator's song valid, so the retarget names it again (a no-op write)
    /// and the engine is still never named.
    #[test]
    fn removal_aftermath_radio_stream_duplicate_retargets_to_survivor() {
        let mut qm = manager_with_songs(
            vec![make_song("dup"), make_song("dup"), make_song("b")],
            Some(0),
        );
        let _ = qm.remove_song(0);

        let plan = decide_removal_aftermath(
            &qm,
            Some("dup"),
            &["dup".to_string()],
            RemovalTransport::StreamingRadio,
        );

        assert_eq!(
            plan,
            RemovalAftermath::RetargetNavigator {
                new_song_id: Some("dup".to_string()),
            },
        );
    }

    // ── RemovalTransport::from_engine ──
    //
    // `ActivePlayback::Radio` is written when a station starts and cleared ONLY
    // by `guard_play_action`. Two ordinary routes therefore leave the app in
    // radio mode while the engine produces a QUEUE song: the player-bar Play
    // button's cold start (`handle_play` never calls `guard_play_action`), and
    // a station that drops out, whose completion callback auto-advances the
    // queue. Trusting the mode alone there would leave the engine decoding the
    // row the user just deleted — worse than the bug this fix is for.

    const STATION: &str = "http://example.invalid/stream.mp3";
    const QUEUE_TRACK: &str = "http://server.invalid/rest/stream?id=b";

    /// THE REVIEWER'S CASE. Radio mode, but the engine is on a queue song
    /// (stop → Play cold-start, or a dead station that auto-advanced): this is
    /// queue playback and the removal must follow the queue as it always did.
    #[test]
    fn removal_transport_radio_mode_over_a_queue_song_is_playing_queue() {
        assert_eq!(
            RemovalTransport::from_engine(Some(STATION), QUEUE_TRACK, true),
            RemovalTransport::PlayingQueue,
            "the app's radio MODE must not shield a queue song the engine is really playing",
        );
    }

    /// The station is loaded but not yet playing (the app was in radio mode and
    /// the engine has not started, or the user paused): still the radio path.
    #[test]
    fn removal_transport_station_source_not_playing_is_still_radio() {
        assert_eq!(
            RemovalTransport::from_engine(Some(STATION), STATION, false),
            RemovalTransport::StreamingRadio,
            "neither pause nor stop clears the engine's source — the station still owns it",
        );
    }

    /// The engine really is on the station: the radio path.
    #[test]
    fn removal_transport_station_source_playing_is_radio() {
        assert_eq!(
            RemovalTransport::from_engine(Some(STATION), STATION, true),
            RemovalTransport::StreamingRadio,
        );
    }

    /// Radio mode armed but the station's load has not reached the engine yet:
    /// classified from the transport, exactly as before this fix existed.
    #[test]
    fn removal_transport_radio_mode_before_the_station_loads_reads_the_transport() {
        assert_eq!(
            RemovalTransport::from_engine(Some(STATION), "", false),
            RemovalTransport::Idle,
        );
        assert_eq!(
            RemovalTransport::from_engine(Some(STATION), QUEUE_TRACK, false),
            RemovalTransport::Idle,
        );
    }

    /// No radio mode at all: the plain two-state classification.
    #[test]
    fn removal_transport_queue_mode_maps_the_old_bool() {
        assert_eq!(
            RemovalTransport::from_engine(None, QUEUE_TRACK, true),
            RemovalTransport::PlayingQueue,
        );
        assert_eq!(
            RemovalTransport::from_engine(None, QUEUE_TRACK, false),
            RemovalTransport::Idle,
        );
    }

    /// Nothing named as playing: the station case short-circuits exactly like
    /// the others, before the transport is consulted.
    #[test]
    fn removal_aftermath_radio_stream_no_playing_song_is_no_change() {
        let qm = manager_with_songs(vec![make_song("a"), make_song("b")], None);

        let plan = decide_removal_aftermath(
            &qm,
            None,
            &["a".to_string()],
            RemovalTransport::StreamingRadio,
        );

        assert_eq!(plan, RemovalAftermath::NoCurrentChange);
    }
}
