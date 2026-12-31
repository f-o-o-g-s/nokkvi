//! PlaybackController — audio engine and transport controls
//!
//! Owns the audio engine and queue navigator. Handles play/pause/stop/seek,
//! volume, mode toggles (random/repeat/consume), and gapless playback preparation.

use std::sync::Arc;

use anyhow::Result;
use tokio::sync::{
    Mutex,
    mpsc::{self, UnboundedReceiver},
};
use tracing::{debug, warn};

use crate::{
    audio::engine::CustomAudioEngine,
    backend::{queue::QueueService, settings::SettingsService},
    services::{
        playback::{
            Landing, PreviousStep, QueueNavigator, RemovalAftermath, StageStart, StagedSong,
            StreamSession, TrackTransitionPlan,
        },
        queue::PreviousOutcome,
        task_manager::TaskManager,
    },
    utils::url_redaction::redact_subsonic_url,
};

/// After a completion-driven transition, tell the UI the queue changed: it
/// reloads the queue's rows ([`QueueService::rows`]). A closed channel means
/// the UI side is gone.
fn signal_queue_changed(queue_tx: &mpsc::UnboundedSender<()>) {
    if queue_tx.send(()).is_err() {
        debug!(" [COMPLETION] Queue-changed listener is gone");
    }
}

/// PlaybackController — Owns the audio engine and queue navigator.
///
/// Handles all direct playback operations: play/pause/stop/next/previous,
/// seeking, volume control, mode toggles (random/repeat/consume), and
/// gapless playback preparation.
///
/// Higher-level orchestration ("play album X", "add genre to queue") remains
/// on [`AppService`](super::app_service::AppService).
#[derive(Clone)]
pub struct PlaybackController {
    audio_engine: Arc<Mutex<CustomAudioEngine>>,
    queue_navigator: Arc<Mutex<QueueNavigator>>,
    queue_service: QueueService,
    settings_service: SettingsService,
    task_manager: Arc<TaskManager>,
    /// M7/M10 skip supersession counter: stamped (under the engine+navigator
    /// locks) at the START of every manual next/previous, by every click
    /// that plans a fade ([`plan_click_play`], M10 — one shared counter so
    /// skips and clicks supersede each other), and re-checked
    /// before a [`SkipFadePlan`](crate::services::playback::SkipFadePlan)
    /// fires — the plan's decoder builds with NO locks held, so a newer skip
    /// can land mid-build and must win (only the LATEST skip may drive the
    /// engine). Competing NON-skip actions are covered separately by the
    /// source-generation snapshot inside `crossfade_to_next`.
    skip_fade_seq: Arc<std::sync::atomic::AtomicU64>,
    /// The navigator's queue-end counter
    /// ([`Self::queue_ran_out_epoch`]), held here so the UI tick reads it
    /// without the navigator lock.
    queue_ran_out: Arc<std::sync::atomic::AtomicU64>,
    /// The navigator's count of tracks that ended by themselves
    /// ([`Self::went_on_epoch`]), held here for the same reason.
    went_on: Arc<std::sync::atomic::AtomicU64>,
    /// The last of those that was cut short ([`Self::last_cut_end`]).
    last_cut_end: Arc<std::sync::atomic::AtomicU64>,
    /// Tells the UI's scrobbler that a song starts again with no song
    /// change ([`Self::signal_started_again`]). The completion callback
    /// holds the other sender, for a lap.
    started_again_tx: mpsc::UnboundedSender<StartedAgain>,
}

/// The song `song_id` starts again from its top with no song change
/// ([`PlaybackController::signal_started_again`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StartedAgain {
    pub song_id: String,
    /// The play before ran to its end (a lap); else the user started it again.
    pub by_itself: bool,
    /// With `by_itself`: the audio of the play before stopped short of its
    /// length ([`TrackCompletion::cut_short`](crate::audio::engine::TrackCompletion::cut_short)).
    pub cut_short: bool,
}

/// Which play of a queued row [`PlaybackController::play_queued_entry`]
/// runs.
#[derive(Debug, Clone, Copy)]
enum QueuedPlay {
    /// A click (or Append and Play): re-anchors the shuffle when it starts
    /// playback; a missing row is an error.
    Click,
    /// Autoplay continuing after the queue ran out: only with no current
    /// row and a stopped engine, never re-anchoring.
    ResumeAfterRunOut,
}

impl std::fmt::Debug for PlaybackController {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PlaybackController").finish()
    }
}

impl PlaybackController {
    /// Create a new PlaybackController.
    ///
    /// Sets up the audio engine, queue navigator, completion callback for
    /// auto-advance, and engine self-reference for the renderer.
    ///
    /// Returns `(controller, loop_receiver, queue_changed_receiver)`. The caller
    /// should store both receivers and expose them via subscriptions so that
    /// a lap (a track completion after which the same song plays again:
    /// repeat-one, a one-song queue under Repeat, the same song on the next
    /// row) routes to `ScrobbleMessage::SongStartedAgain` and queue mutations
    /// (consume mode) route to `Message::LoadQueue`.
    pub async fn new(
        queue_service: QueueService,
        settings_service: SettingsService,
        task_manager: Arc<TaskManager>,
    ) -> Result<(Self, UnboundedReceiver<StartedAgain>, UnboundedReceiver<()>)> {
        let queue_manager = queue_service.queue_manager();
        let navigator = QueueNavigator::new(queue_manager).await?;
        let queue_ran_out = navigator.queue_ran_out_counter();
        let went_on = navigator.went_on_counter();
        let last_cut_end = navigator.last_cut_end_counter();
        let queue_navigator = Arc::new(Mutex::new(navigator));
        let audio_engine = Arc::new(Mutex::new(CustomAudioEngine::new()));
        let (loop_tx, loop_rx) = mpsc::unbounded_channel::<StartedAgain>();
        let (queue_changed_tx, queue_changed_rx) = mpsc::unbounded_channel::<()>();

        // Set up engine reference in renderer (required for on_renderer_finished callback)
        {
            let engine_weak = Arc::downgrade(&audio_engine);
            let mut engine = audio_engine.lock().await;
            engine.set_engine_reference(engine_weak);
        }

        // Set up completion callback to trigger auto-advance on track finish
        {
            let navigator_arc = queue_navigator.clone();
            // Downgrade to Weak to avoid a strong-Arc cycle: the closure is stored
            // inside the engine itself via `set_completion_callback`, so capturing a
            // strong Arc here would make the engine's refcount never reach zero.
            // Mirror the `engine_weak` pattern used above for `set_engine_reference`.
            let engine_weak = Arc::downgrade(&audio_engine);
            let queue_vm = queue_service.clone();
            let task_manager_for_callback = task_manager.clone();
            // The closure's own sender — it lives as long as the completion
            // callback is set on the engine, which the struct owns.
            let loop_tx_cb = loop_tx.clone();
            let queue_changed_tx_cb = queue_changed_tx;

            let mut engine = audio_engine.lock().await;
            engine.set_completion_callback(move |completion| {
                let nav = navigator_arc.clone();
                let ew = engine_weak.clone();
                let qvm = queue_vm.clone();
                let tm = task_manager_for_callback.clone();
                let tx = loop_tx_cb.clone();
                let queue_tx = queue_changed_tx_cb.clone();
                tm.spawn_result("track_completion", move || async move {
                    let Some(session) = qvm.stream_session().await else {
                        debug!(" [COMPLETION] No server session, cannot auto-advance");
                        return Ok::<_, anyhow::Error>(());
                    };
                    let Some(ea) = ew.upgrade() else {
                        // Engine has already been dropped — nothing to advance.
                        return Ok(());
                    };
                    let mut engine = ea.lock().await;
                    // The Streaming Quality as of now, under the engine lock: a
                    // settings push holds this lock while it changes the setting
                    // and drops the prepared track, so one landing between the
                    // snapshot above and here must not leave the fresh load on
                    // the old setting.
                    let session = session.with_quality(qvm.stream_quality());
                    // Phase 1 lock-discipline: hold the outer `nav` mutex only
                    // for the queue-mutation half of the work. Drop it before
                    // running the engine ops so concurrent navigator calls
                    // (e.g. hotkey-triggered `play_next`) aren't blocked
                    // behind `engine.play()`'s network probe + prebuffer.
                    let plan = {
                        let nav_guard = nav.lock().await;
                        nav_guard
                            .decide_transition(&mut engine, &session, completion)
                            .await
                    };
                    if matches!(plan, TrackTransitionPlan::Overtaken) {
                        // The action that overtook this completion owns the
                        // queue and has refreshed the view itself.
                        return Ok(());
                    }
                    let outcome = QueueNavigator::execute_transition(plan, &mut engine).await;
                    // Every outcome releases the engine, then tells the UI the
                    // queue changed: the advanced (or consumed) queue, or
                    // after a failure the view reconciled with the
                    // now-stopped engine.
                    drop(engine);
                    signal_queue_changed(&queue_tx);
                    match outcome {
                        Ok(Some(Landing { song, reason, lap })) => {
                            debug!(
                                " [COMPLETION] Auto-advanced to: {} - {} ({})",
                                song.title, song.artist, reason
                            );
                            // The same song starts again: the UI's tick sees
                            // no song change, so its scrobbler is told a new
                            // play began (`Landing::lap`).
                            if lap {
                                debug!(
                                    " [COMPLETION] The same song starts again, notifying scrobble layer: {}",
                                    song.id
                                );
                                let again = StartedAgain {
                                    song_id: song.id,
                                    by_itself: true,
                                    cut_short: completion.cut_short(),
                                };
                                if tx.send(again).is_err() {
                                    debug!(" [COMPLETION] Lap listener is gone");
                                }
                            }
                        }
                        Ok(None) => debug!(" [COMPLETION] No next track, playback stopped"),
                        Err(e) => {
                            // Surface rather than swallow. A failed transition
                            // leaves the engine stopped while the UI still shows
                            // "playing", and a debug-only log gave the user no
                            // signal whatsoever — silence is the worst possible
                            // response to playback simply stopping mid-queue.
                            // Return Err so TaskManager reports
                            // `TaskStatus::Failed` and the UI toasts it
                            // (`handle_task_status_changed`).
                            warn!(" [COMPLETION] Auto-advance failed: {}", e);
                            return Err(e);
                        }
                    }
                    Ok(())
                });
            });
        }

        Ok((
            Self {
                audio_engine,
                queue_navigator,
                queue_service,
                settings_service,
                task_manager,
                skip_fade_seq: Arc::new(std::sync::atomic::AtomicU64::new(0)),
                queue_ran_out,
                went_on,
                last_cut_end,
                started_again_tx: loop_tx,
            },
            loop_rx,
            queue_changed_rx,
        ))
    }

    /// How many times playback ended because the queue had no next song
    /// (a track completion at the end of the queue with Repeat off, or a Next
    /// past the last song under Consume, which stops too). A user Stop, a
    /// removal, any other skip or a failed load never counts. Autoplay
    /// compares it across a fill to tell the queue running out from the user
    /// emptying it.
    pub fn queue_ran_out_epoch(&self) -> u64 {
        self.queue_ran_out.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// How many tracks ended by themselves, whatever came after: the next one
    /// joined, blended or loaded afresh, the same one again, or nothing. A
    /// skip, a click or a Stop never counts. Read under the queue lock it
    /// moves together with the queue's current song.
    pub fn went_on_epoch(&self) -> u64 {
        self.went_on.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// Which of the ends [`Self::went_on_epoch`] counts was the last one where
    /// the audio stopped short of the track's length (a dead network, a file
    /// cut off), by its number there; 0 for none. Moves with that count.
    pub fn last_cut_end(&self) -> u64 {
        self.last_cut_end.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// Run the track-completion path for a track that ended (no gapless
    /// join), as the engine's completion callback does: decide under the
    /// navigator, then the engine ops. For tests that need a natural
    /// advance or queue end without decoding audio.
    #[cfg(test)]
    pub(crate) async fn complete_track_for_test(&self) {
        let session = crate::services::playback::StreamSession::new(
            "http://127.0.0.1:9".to_owned(),
            "u=t&s=s&t=t".to_owned(),
        )
        .expect("a test session");
        let mut engine = self.audio_engine.lock().await;
        let ended = engine.ended_now(false);
        let plan = {
            let nav = self.queue_navigator.lock().await;
            nav.decide_transition(&mut engine, &session, ended).await
        };
        if let Err(e) = QueueNavigator::execute_transition(plan, &mut engine).await {
            tracing::debug!("test completion: {e:#}");
        }
    }

    /// Get a clone of the audio engine Arc (for external progress polling).
    pub fn audio_engine(&self) -> Arc<Mutex<CustomAudioEngine>> {
        self.audio_engine.clone()
    }

    /// Take the OpenSubsonic extensions the server advertises (the login's
    /// `getOpenSubsonicExtensions` probe): with `transcodeOffset`, a
    /// transcode nokkvi asked for can seek by reopening at an offset. The
    /// engine starts without it, so a session whose probe failed stays
    /// unable to seek such a stream, as before.
    pub async fn apply_server_extensions(&self, names: &[String]) {
        let supported = names.iter().any(|name| name == TRANSCODE_OFFSET_EXTENSION);
        self.audio_engine
            .lock()
            .await
            .set_transcode_offset_supported(supported);
    }

    /// The controller's hard-load epilogue: [`StagedSong::load`] under the
    /// held engine lock, discharge the queue mutation's reset (even when
    /// `play()` failed: the queue changed either way), then name the song on
    /// the navigator so consume and gapless prep follow it. That happens when
    /// `play()` failed too: the engine holds the song by then, and the next
    /// Play starts it. The navigator is named while the engine lock is still
    /// held, so a Next or click queued on that lock names its own song
    /// after this one, never before. Engine before navigator is the lock
    /// order everywhere (`next`, `previous`, the completion callback).
    ///
    /// A load that plays the song the navigator already named starts that
    /// song again ([`Self::name_started_song`]).
    async fn stage_and_name(
        &self,
        mut engine: tokio::sync::MutexGuard<'_, CustomAudioEngine>,
        staged: StagedSong<'_>,
        reset: Option<crate::types::next_track_reset::NextTrackResetEffect>,
    ) -> Result<()> {
        let loaded = staged.load(&mut engine).await;
        if let Some(reset) = reset {
            reset.apply_locked(&mut engine).await;
        }
        let started =
            loaded.is_ok() && matches!(staged.start, StageStart::Play) && staged.start_ms.is_none();
        if started {
            self.name_started_song(staged.song_id).await;
        } else {
            // Cued or failed, nothing plays yet: the Play that starts it says so
            // (`Self::play_loaded`). Played from an offset (a pulled queue's
            // saved position): the play it was pulled from carries on.
            self.queue_navigator
                .lock()
                .await
                .set_current_song_id(Some(staged.song_id.to_string()))
                .await;
        }
        drop(engine);
        loaded
    }

    /// Name `song_id` on the navigator as the song a user action just
    /// started from its top (a click, a cold-start Play), and tell the UI's
    /// scrobbler when it is the song the navigator named already: the
    /// playing row clicked again, the same song played from another view or
    /// after a station. (A removal never lands here on the same song:
    /// `decide_removal_aftermath` leaves the engine alone for a duplicate
    /// row.)
    async fn name_started_song(&self, song_id: &str) {
        let navigator = self.queue_navigator.lock().await;
        let before = navigator.get_current_song_id().await;
        navigator
            .set_current_song_id(Some(song_id.to_string()))
            .await;
        drop(navigator);
        if before.as_deref() == Some(song_id) {
            self.signal_started_again(song_id);
        }
    }

    /// Tell the UI's scrobbler that `song_id` starts again from its top with
    /// no song change in between: the tick compares song ids and sees
    /// nothing, so without the word the new play is never announced, its
    /// seconds run on from the play before, and once that one was submitted
    /// it is never scrobbled. The same channel carries a lap
    /// (`Landing::lap`, sent by the completion task); this is the
    /// user-driven half: every path that starts the song the navigator
    /// already named, and a Play from stopped ([`Self::play`]).
    fn signal_started_again(&self, song_id: &str) {
        debug!(" [PLAY] The same song starts again, notifying scrobble layer: {song_id}");
        let again = StartedAgain {
            song_id: song_id.to_owned(),
            by_itself: false,
            cut_short: false,
        };
        if self.started_again_tx.send(again).is_err() {
            debug!(" [PLAY] Lap listener is gone");
        }
    }

    /// Apply a settings load to the engine and to the stream URL builder.
    /// Every settings save and config.toml hot reload runs this (the UI's
    /// `handle_player_settings_loaded`), so each step must be a no-op when
    /// its value didn't change: the engine setters compare, and the
    /// Streaming Quality push ([`Self::push_stream_quality`]) does too.
    /// `visualizer_enabled` is the UI's feed decision (`visualizer_feed_wanted`)
    /// and `eq_state` its shared EQ gains.
    pub async fn apply_player_settings(
        &self,
        settings: &crate::types::player_settings::LivePlayerSettings,
        visualizer_enabled: bool,
        eq_state: crate::audio::EqState,
    ) {
        let mut engine = self.audio_engine.lock().await;
        Self::push_stream_quality(
            &self.queue_service,
            &mut engine,
            crate::types::stream_quality::StreamQuality::of(settings),
        )
        .await;
        engine
            .set_crossfade_enabled(settings.crossfade_enabled)
            .await;
        engine.set_bit_perfect(settings.bit_perfect).await;
        engine.set_crossfade_duration(settings.crossfade_duration_secs);
        engine.set_crossfade_curve(settings.crossfade_curve);
        engine.set_crossfade_min_track_secs(settings.crossfade_min_track_secs);
        engine
            .set_crossfade_album_gapless(settings.crossfade_album_gapless)
            .await;
        engine.set_smooth_track_starts(settings.smooth_track_starts);
        engine.set_transport_fades(
            settings.fade_on_pause,
            settings.fade_pause_ms,
            settings.fade_on_stop,
            settings.fade_stop_ms,
        );
        engine.set_fade_radio_transitions(settings.fade_radio_transitions);
        engine.set_skip_fade(settings.fade_on_skip, settings.fade_skip_secs);
        engine.set_skip_silence(settings.skip_silence).await;
        engine.set_crossfade_offset(settings.crossfade_offset_secs);
        engine
            .set_crossfade_bar_snap(settings.crossfade_bar_snap)
            .await;
        engine.set_volume_normalization(
            settings.volume_normalization,
            settings.normalization_level.target_level(),
            settings.replay_gain_preamp_db,
            settings.replay_gain_fallback_db,
            settings.replay_gain_fallback_to_agc,
            settings.replay_gain_prevent_clipping,
        );
        engine.set_eq_state(eq_state);
        engine.set_visualizer_enabled(visualizer_enabled);
    }

    /// Put `quality` in force for every stream URL built from now on, under
    /// the engine lock the caller holds (so a transition that also holds it
    /// sees the setting and the reset together). On a real change the
    /// prepared next track is dropped so the next song opens with the new
    /// params, except while an AUTO crossfade blends: the reset would cancel
    /// the blend back to its outgoing, and its prepared track has already
    /// left the slot (it is the incoming), so the next prep, after the blend,
    /// reads the new setting anyway. The song playing keeps its stream.
    pub(crate) async fn push_stream_quality(
        queue: &QueueService,
        engine: &mut CustomAudioEngine,
        quality: crate::types::stream_quality::StreamQuality,
    ) {
        let effect = queue.set_stream_quality(quality);
        let blending = engine.auto_crossfade_live();
        effect.only_if(!blending).apply_locked(engine).await;
    }

    /// The session a requested play streams from: an error when there is
    /// none, so the caller's toast says why nothing played.
    async fn require_stream_session(&self) -> Result<StreamSession> {
        self.queue_service
            .stream_session()
            .await
            .ok_or_else(|| anyhow::anyhow!("No server session to stream from"))
    }

    // =========================================================================
    // Transport Controls
    // =========================================================================

    /// Play/pause playback
    pub async fn play_pause(&self) -> Result<()> {
        let mut audio = self.audio_engine.lock().await;
        if let Some(row) = self.row_after_the_end(&audio).await {
            drop(audio);
            return self.play_after_the_end(row).await;
        }
        if audio.playing() {
            audio.pause();
        } else if audio.source().is_empty() {
            // Cold start: no source loaded (e.g. after app restart with persisted queue).
            // Delegate to play() which resolves the current song from the queue.
            drop(audio);
            self.play().await?;
        } else {
            // Source exists but not playing: a paused engine resumes, a
            // stopped one starts its song again.
            self.play_loaded(&mut audio).await?;
        }
        Ok(())
    }

    /// The row a Play starts once the queue has ended: the engine still holds
    /// the last song, but the queue names no row, so starting the engine alone
    /// played it as "Not Playing" and stopped after it. The row that ended, or
    /// the first row when that one has left the queue (Consume took it): a copy
    /// of its song queued since is another play. `Some(None)` when Consume
    /// emptied the queue. `None` while a row is current, the engine is not
    /// stopped, or it holds no queue song.
    async fn row_after_the_end(&self, audio: &CustomAudioEngine) -> Option<Option<u64>> {
        if audio.playing() || audio.state() != crate::audio::engine::PlaybackState::Stopped {
            return None;
        }
        crate::services::playback::StreamSession::song_id_of(audio.source())?;
        let queue_manager = self.queue_service.queue_manager();
        let queue_manager = queue_manager.lock().await;
        if queue_manager.current_index().is_some() {
            return None;
        }
        let ended = queue_manager.ended_row();
        Some(ended.or_else(|| queue_manager.entry_id_at(0)))
    }

    /// Play the row [`Self::row_after_the_end`] named; an empty queue has
    /// nothing to start.
    async fn play_after_the_end(&self, row: Option<u64>) -> Result<()> {
        match row {
            Some(entry_id) => self.play_entry_from_queue(entry_id).await,
            None => Ok(()),
        }
    }

    /// `play()` on an engine that holds a source. From stopped (after Stop,
    /// on a song left cued at its top) that starts the song from its top,
    /// which the UI's scrobbler is told for a queue song: it tracks the
    /// same song before and after. A resume from pause, a station, and a
    /// song cued at an offset (a pulled queue's saved position: the play it
    /// was pulled from carries on) say nothing. The word is sent for the
    /// song the engine holds, whatever the queue names: the scrobbler
    /// ignores one for a song it does not track.
    async fn play_loaded(&self, audio: &mut CustomAudioEngine) -> Result<()> {
        let from_the_top = audio.state() == crate::audio::engine::PlaybackState::Stopped
            && audio.pending_start_ms().is_none_or(|ms| ms == 0);
        audio.play().await?;
        if from_the_top
            && let Some(song_id) =
                crate::services::playback::StreamSession::song_id_of(audio.source())
        {
            self.signal_started_again(song_id);
        }
        Ok(())
    }

    /// Start playback
    pub async fn play(&self) -> Result<()> {
        let mut audio = self.audio_engine.lock().await;

        if let Some(row) = self.row_after_the_end(&audio).await {
            drop(audio);
            return self.play_after_the_end(row).await;
        }

        // If we have a source set, try to play/resume
        if !audio.source().is_empty() {
            return self.play_loaded(&mut audio).await;
        }

        // Nothing loaded: a cold start streams a queue song, which needs a
        // server session. Checked before anything moves the queue cursor.
        let Some(session) = self.queue_service.stream_session().await else {
            return Ok(());
        };

        // No source set - check if we have a current song to play
        {
            let queue_navigator = self.queue_navigator.lock().await;
            if let Some(song_id) = queue_navigator.get_current_song_id().await {
                drop(queue_navigator);

                // Find the song in the pool (O(1) lookup)
                let song = self
                    .queue_service
                    .queue_manager()
                    .lock()
                    .await
                    .get_song(&song_id)
                    .cloned();
                if let Some(song) = song {
                    let stream_url = session.stream_url(&song);
                    let staged =
                        StagedSong::new(&song.id, &stream_url, Some(&song), StageStart::Play);
                    return self.stage_and_name(audio, staged, None).await;
                }
            }
        }

        // No current song - try to play the song at the current queue index.
        // If current_index is None but songs exist (e.g. after add_songs() to an
        // empty queue), default to index 0 as a cold-start fallback so the play
        // button works identically to pressing Enter on the first queue slot.
        {
            let queue_manager_arc = self.queue_service.queue_manager();
            let mut queue_manager = queue_manager_arc.lock().await;
            let current_index = queue_manager.current_index().or_else(|| {
                if queue_manager.is_queue_empty() {
                    None
                } else {
                    Some(0)
                }
            });
            let song = current_index
                .and_then(|idx| queue_manager.song_id_at(idx))
                .and_then(|id| queue_manager.get_song(id))
                .cloned();

            // Persist the resolved current_index so the queue navigator and UI
            // stay in sync (mirrors what play_entry_from_queue does). Engine is
            // already locked above, so the next-track-reset effect is
            // discharged in-line against the held lock.
            if let Some(idx) = current_index
                && queue_manager.current_index().is_none()
            {
                let effect = queue_manager.reposition_to_index(Some(idx));
                queue_manager.mark_unsaved(crate::services::queue::saver::Unsaved::Order);
                effect.apply_locked(&mut audio).await;
            }
            drop(queue_manager);

            if let Some(song) = song {
                let stream_url = session.stream_url(&song);
                let staged = StagedSong::new(&song.id, &stream_url, Some(&song), StageStart::Play);
                return self.stage_and_name(audio, staged, None).await;
            }
        }

        Ok(())
    }

    /// Pause playback
    pub async fn pause(&self) -> Result<()> {
        let mut audio = self.audio_engine.lock().await;
        audio.pause();
        Ok(())
    }

    /// Stop playback (pause and reset to beginning)
    pub async fn stop(&self) -> Result<()> {
        let mut audio = self.audio_engine.lock().await;
        audio.stop().await;
        Ok(())
    }

    // =========================================================================
    // Track Navigation
    // =========================================================================

    /// Play next track. Returns `true` if a next track was played, `false` if at end of queue.
    pub async fn next(&self) -> Result<bool> {
        use crate::services::playback::NextOutcome;

        let Some(session) = self.queue_service.stream_session().await else {
            return Ok(false);
        };

        let mut engine = self.audio_engine.lock().await;
        // Re-stamped under the engine lock, like the completion's (a push
        // between the snapshot and the lock would otherwise be missed).
        let session = session.with_quality(self.queue_service.stream_quality());
        let queue_navigator = self.queue_navigator.lock().await;
        let skip_fade = engine.skip_fade_mode();
        let before = queue_navigator.get_current_song_id().await;

        let outcome = queue_navigator
            .play_next(&mut engine, &session, skip_fade)
            .await;
        // A skip that lands on the song it left (a one-song queue under
        // Repeat, the same song on the next row) starts it again.
        if matches!(
            outcome,
            Ok(NextOutcome::Played(..) | NextOutcome::FadePlanned(_))
        ) {
            self.signal_if_started_again(&queue_navigator, before).await;
        }
        // A skip that moved the cursor or the engine is the latest one: stamp
        // it while both locks are still held, so an in-flight skip-fade build
        // (which checks the stamp under the engine lock) is superseded. A
        // Next that moved nothing (end of the queue) must NOT stamp: the
        // in-flight build would abandon and leave the engine on the outgoing
        // while the queue names its target.
        let seq = match &outcome {
            Ok(NextOutcome::Played(..) | NextOutcome::FadePlanned(_) | NextOutcome::Drained) => {
                self.stamp_skip()
            }
            Ok(NextOutcome::NoNext) | Err(_) => 0,
        };

        match outcome {
            Ok(NextOutcome::NoNext | NextOutcome::Drained) => {
                drop(queue_navigator);
                drop(engine);
                Ok(false)
            }
            Ok(NextOutcome::Played(..)) => {
                drop(queue_navigator);
                drop(engine);
                Ok(true)
            }
            Ok(NextOutcome::FadePlanned(plan)) => {
                // Snapshot for the fire-time staleness check while the lock
                // is still held — this reads the POST-plan value
                // (`plan_skip_fade` bumped it inside `play_next`), so every
                // completion dispatch from before the plan is already stale.
                let generation = engine.source_generation();
                drop(queue_navigator);
                drop(engine);
                self.complete_skip_fade(plan, generation, seq).await?;
                Ok(true)
            }
            Err(e) => {
                drop(queue_navigator);
                drop(engine);
                Err(e)
            }
        }
    }

    /// After a skip that moved the queue: signal when the navigator names
    /// the song it named `before` the skip.
    async fn signal_if_started_again(&self, navigator: &QueueNavigator, before: Option<String>) {
        if let Some(song_id) = before
            && navigator.get_current_song_id().await.as_deref() == Some(song_id.as_str())
        {
            self.signal_started_again(&song_id);
        }
    }

    /// Stamp a manual skip as the latest one (`skip_fade_seq`): an in-flight
    /// skip-fade build with an older stamp abandons at its fire. Call it with
    /// the engine lock held, and only for a skip that moved the queue cursor
    /// or the engine.
    fn stamp_skip(&self) -> u64 {
        self.skip_fade_seq
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst)
            + 1
    }

    /// Play previous track
    pub async fn previous(&self) -> Result<PreviousOutcome> {
        let Some(session) = self.queue_service.stream_session().await else {
            return Ok(PreviousOutcome::Stepped);
        };

        let mut engine = self.audio_engine.lock().await;
        // Re-stamped under the engine lock (see `next`).
        let session = session.with_quality(self.queue_service.stream_quality());
        let queue_navigator = self.queue_navigator.lock().await;
        let skip_fade = engine.skip_fade_mode();
        let before = queue_navigator.get_current_song_id().await;

        let step = queue_navigator
            .play_previous(&mut engine, &session, skip_fade)
            .await;
        // As in `next`: a step back onto the song it left starts it again.
        if matches!(
            step,
            Ok(PreviousStep::Played | PreviousStep::FadePlanned(_))
        ) {
            self.signal_if_started_again(&queue_navigator, before).await;
        }
        // Stamp only a Previous that moved something (see `next`).
        let seq = match &step {
            Ok(PreviousStep::Played | PreviousStep::FadePlanned(_)) => self.stamp_skip(),
            Ok(PreviousStep::Stayed(_)) | Err(_) => 0,
        };

        match step {
            Ok(PreviousStep::Stayed(outcome)) => {
                drop(queue_navigator);
                drop(engine);
                Ok(outcome)
            }
            Ok(PreviousStep::Played) => {
                drop(queue_navigator);
                drop(engine);
                Ok(PreviousOutcome::Stepped)
            }
            Ok(PreviousStep::FadePlanned(plan)) => {
                let generation = engine.source_generation();
                drop(queue_navigator);
                drop(engine);
                self.complete_skip_fade(*plan, generation, seq).await?;
                Ok(PreviousOutcome::Stepped)
            }
            Err(e) => {
                drop(queue_navigator);
                drop(engine);
                Err(e)
            }
        }
    }

    /// Complete a queue-layer [`SkipFadePlan`](crate::services::playback::SkipFadePlan):
    /// build the incoming decoder with NO locks held (invariants 13 + 14 —
    /// through the shared registry via `AudioDecoder::init`, never under the
    /// engine lock), then briefly lock the engine to fire the blend. When
    /// the blend is refused (`Blocked`) or the build failed, fall back to
    /// the boundary out-fade (self-refusing) + a plain hard load so the skip
    /// still lands; when superseded (`Stale` / a newer skip stamped the
    /// sequence), do nothing — the competing action owns the engine.
    ///
    /// Body lives in the module-level [`complete_skip_fade`] so the fallback
    /// branches are testable without constructing a full controller.
    async fn complete_skip_fade(
        &self,
        plan: crate::services::playback::SkipFadePlan,
        generation: u64,
        seq: u64,
    ) -> Result<()> {
        complete_skip_fade(
            &self.audio_engine,
            &self.skip_fade_seq,
            plan,
            generation,
            seq,
        )
        .await
    }

    /// Seek to an absolute position, in seconds. Returns where the engine
    /// actually landed, in milliseconds — which is the position BEFORE the
    /// seek when the engine refused it (stopped, radio, an uninitialized
    /// decoder), so the caller's clock never claims a jump that did not
    /// happen.
    pub async fn seek(&self, position_seconds: f64) -> Result<u64> {
        let position_ms = (position_seconds * 1000.0) as u64;
        let mut engine = self.audio_engine.lock().await;
        let begun = engine.begin_seek(position_ms).await;
        let (outcome, landed) = finish_begun_seek(&self.audio_engine, engine, begun).await;
        self.after_seek(outcome).await;
        Ok(landed)
    }

    /// Move the playhead by `delta_seconds` from wherever the engine is now.
    /// Returns the landed position in milliseconds.
    ///
    /// The base is read from the engine's own millisecond clock under the SAME
    /// lock acquisition as the seek, never from the UI's whole-second
    /// `playback.position`. Two consequences the held-key path depends on:
    ///
    /// - the base names the track the seek will apply to, even mid-skip;
    /// - calls queued behind one another each read the previous one's result,
    ///   so a burst of repeats accumulates instead of all landing on one
    ///   frozen base (the UI clock cannot move while a seek holds this lock).
    ///
    /// The low clamp is [`offset_position_ms`]; the high clamp is the track's
    /// length, so a jump past the end ends the track exactly as dragging the
    /// slider there does.
    ///
    /// On a track that seeks by reopening its stream at an offset (a
    /// transcode nokkvi asked for, [`CustomAudioEngine::seek_reopens`]), every
    /// seek is a new transcode on the server, so a held key must not send one
    /// per repeat: the target is held ([`CustomAudioEngine::defer_seek`]) and
    /// sent once no repeat came for [`SEEK_SETTLE`], by a tracked task. The
    /// engine reports the held target meanwhile, so the base of the next
    /// repeat and the clock are both the target the repeats add up to, and
    /// this returns at once with it. Every other seek runs here, as before.
    ///
    /// [`SEEK_SETTLE`]: crate::audio::engine::SEEK_SETTLE
    pub async fn seek_relative(&self, delta_seconds: f64) -> Result<u64> {
        let mut engine = self.audio_engine.lock().await;
        let base = engine.position();
        let Some(target) = relative_seek_target(base, delta_seconds) else {
            // Already parked where this would land — at 0:00, every further
            // rewind computes the same target. Seeking anyway would supersede
            // the decode loop, sleep 20 ms, re-seek the decoder and TEAR DOWN
            // AND REBUILD the PipeWire stream, ~25 times a second under a held
            // key: the first fraction of the track machine-guns.
            return Ok(base);
        };
        // A known length: a track is playing or paused (and no skip is
        // landing, which the seek below resolves first).
        let duration = engine.duration();
        // The high clamp is made here, where a step past the end is known to
        // be one: the engine takes a place past the track for another one's.
        // A step back stops short of the end, a place that ends the song: a
        // song longer than the engine's length for it plays on past that,
        // and a step back can still land there.
        let target = match duration {
            0 => target,
            _ if target < base => target.min(duration - 1),
            _ => target.min(duration),
        };
        if duration > 0 && engine.seek_reopens() {
            let first = engine.defer_seek(target);
            drop(engine);
            if first {
                let controller = self.clone();
                self.task_manager.spawn("seek_settle", move || async move {
                    if let Some(outcome) = run_seek_settle(&controller.audio_engine).await {
                        controller.after_seek(outcome).await;
                    }
                });
            }
            return Ok(target);
        }
        let begun = engine.begin_seek(target).await;
        let (outcome, landed) = finish_begun_seek(&self.audio_engine, engine, begun).await;
        self.after_seek(outcome).await;
        Ok(landed)
    }

    /// Shared tail of both seek paths: re-prepare the gapless next track when
    /// the seek cancelled a live automatic crossfade.
    ///
    /// The cancelled blend dropped the prepared next track without a
    /// `reset_next_track` (the start took it out of the slot), so the
    /// next-track epoch did not move and the UI's prep latch stays shut until
    /// the song changes. MUST run with the engine lock
    /// released — the decoder builds unlocked (a no-op when a prep already
    /// exists).
    async fn after_seek(&self, outcome: crate::audio::engine::SeekOutcome) {
        if outcome == crate::audio::engine::SeekOutcome::AbandonedAutoCrossfade {
            self.prepare_next_for_gapless().await;
        }
    }

    // =========================================================================
    // Volume Control
    // =========================================================================

    /// Set volume (0.0 to 1.0), apply to audio engine, and persist
    pub async fn set_volume(&self, volume: f32) -> Result<()> {
        let mut audio = self.audio_engine.lock().await;
        audio.set_volume(volume as f64);
        drop(audio);
        self.settings_service.set_volume(volume).await?;
        Ok(())
    }

    // =========================================================================
    // Playback Modes
    // =========================================================================

    /// Toggle random mode
    ///
    /// Clears the engine's prepared next-track decoder because toggling shuffle
    /// reshuffles the order array, invalidating any pre-buffered gapless song.
    pub async fn toggle_random(&self) -> bool {
        let queue_manager_arc = self.queue_service.queue_manager();
        let mut queue_manager = queue_manager_arc.lock().await;
        let effect = queue_manager.toggle_shuffle();
        let is_random = queue_manager.get_queue().shuffle;
        drop(queue_manager);

        // Invalidate engine-level gapless prep (stale after order change)
        effect.apply_to(&self.audio_engine).await;

        is_random
    }

    /// Cycle repeat mode: None → Track → Playlist → None
    /// ([`RepeatMode::next`](crate::types::queue::RepeatMode::next)).
    pub async fn cycle_repeat(&self) -> (bool, bool) {
        self.update_repeat(crate::types::queue::RepeatMode::next)
            .await
    }

    /// Set repeat mode to a specific value (idempotent; used by MPRIS LoopStatus).
    ///
    /// MPRIS clients (`playerctl`, KDE Plasma media controls, GNOME Shell
    /// extensions) emit
    /// `org.mpris.MediaPlayer2.Player.LoopStatus = "Track" | "Playlist" | "None"`
    /// as a *direct* request — routing those through `cycle_repeat` would
    /// land on the wrong mode whenever the current state isn't `None`.
    ///
    /// A no-op set (current == target) still applies the engine effect, which
    /// is harmless: gapless prep is invalidated and the next `peek_next_song`
    /// re-resolves under the same mode.
    pub async fn set_repeat_mode(&self, mode: crate::types::queue::RepeatMode) -> (bool, bool) {
        self.update_repeat(|_| mode).await
    }

    /// The one body behind [`Self::cycle_repeat`] and
    /// [`Self::set_repeat_mode`]: `pick` maps the current repeat mode to the
    /// new one, read and written under ONE queue lock, so two cycles queued
    /// behind each other each step from the other's result. Clears the
    /// queued next song and the engine's prep, because repeat mode decides
    /// what `peek_next_song` returns (repeat-track → the same song).
    /// Returns `(repeat_track, repeat_queue)`.
    async fn update_repeat(
        &self,
        pick: impl FnOnce(crate::types::queue::RepeatMode) -> crate::types::queue::RepeatMode,
    ) -> (bool, bool) {
        use crate::types::queue::RepeatMode;

        let queue_manager_arc = self.queue_service.queue_manager();
        let mut queue_manager = queue_manager_arc.lock().await;
        let mode = pick(queue_manager.get_queue().repeat);

        // `set_repeat` commits via `QueueWriteGuard::commit_save_order`, which
        // already clears the queued next song and marks the order unsaved.
        let effect = queue_manager.set_repeat(mode);
        drop(queue_manager);

        // Invalidate engine-level gapless prep (stale after mode change)
        effect.apply_to(&self.audio_engine).await;

        (mode == RepeatMode::Track, mode == RepeatMode::Playlist)
    }

    /// Toggle consume mode
    ///
    /// Clears the engine's prepared next-track decoder because consume mode
    /// affects post-transition queue state (the finished song may be removed).
    pub async fn toggle_consume(&self) -> bool {
        let queue_manager_arc = self.queue_service.queue_manager();
        let mut queue_manager = queue_manager_arc.lock().await;
        let effect = queue_manager.toggle_consume();
        let consume = queue_manager.get_queue().consume;
        drop(queue_manager);

        // Invalidate engine-level gapless prep (stale after mode change)
        effect.apply_to(&self.audio_engine).await;

        consume
    }

    /// Get current modes (random, repeat_track, repeat_queue, consume)
    pub async fn get_modes(&self) -> (bool, bool, bool, bool) {
        use crate::types::queue::RepeatMode;

        let queue_manager_arc = self.queue_service.queue_manager();
        let queue_manager = queue_manager_arc.lock().await;
        let queue = queue_manager.get_queue();
        (
            queue.shuffle,
            queue.repeat == RepeatMode::Track,
            queue.repeat == RepeatMode::Playlist,
            queue.consume,
        )
    }

    // =========================================================================
    // Gapless Playback
    // =========================================================================

    /// Prepare next track for gapless playback
    /// Should be called when current track is ~80% complete
    /// Spawns preparation in background to avoid blocking the audio engine/visualizer
    ///
    /// CRITICAL: Downloads the track OUTSIDE the engine lock to prevent visualizer stalls.
    /// The engine lock is only held briefly to store the already-downloaded decoder.
    /// Returns true if preparation was triggered, false if not needed
    pub async fn prepare_next_for_gapless(&self) -> bool {
        // Quick check if already prepared (minimal lock time); also snapshot
        // the crossfade-policy inputs (min-track floor + album-continuity
        // gate) for the M4 decision below, plus the M8 transition-shaping
        // knobs (bar-snap, gap offset, leading-trim verdict).
        //
        // The prep ticket (next-track epoch + slot takes) is snapshotted here,
        // BEFORE the queue peek: a queue edit whose reset lands after this
        // point (during the peek or the decoder build) makes the store refuse
        // the build, which may name the old queue's next track, and so does a
        // prepared track taken out meanwhile (an overlapping prep of the
        // same epoch already played it). The UI sees the epoch move and
        // prepares again.
        let (prep_cfg, ticket) = {
            let engine = self.audio_engine.lock().await;
            if engine.is_next_track_prepared().await {
                return false; // Already prepared
            }
            // A seek past the song's end has just ended it: the completion
            // loads the next song itself, and its stop would throw a prep
            // away after the server started its transcode.
            if engine.track_ended_by_seek() {
                return false;
            }
            (engine.transition_prep_cfg(), engine.prep_ticket().await)
        };

        let Some(session) = self.queue_service.stream_session().await else {
            return false;
        };

        // Get the next track URL from queue manager WITHOUT holding the engine
        // lock. Also resolve the CURRENT song + the transition reason — the
        // engine boundary carries no Song metadata, so the crossfade-vs-gapless
        // policy decision (M4) is computed here, controller-side.
        struct PeekedPrep {
            song_id: String,
            url: String,
            replay_gain: Option<crate::types::song::ReplayGain>,
            expected_duration_ms: Option<u64>,
            expected_file_size: Option<u64>,
            directives: crate::audio::engine::PreparedTransitionDirectives,
        }
        let (prep, is_repeat_track): (Option<PeekedPrep>, bool) = {
            let queue_manager_arc = self.queue_service.queue_manager();
            let mut queue_manager = queue_manager_arc.lock().await;
            let repeat_track =
                queue_manager.get_queue().repeat == crate::types::queue::RepeatMode::Track;
            let current_song = queue_manager.get_current_song();

            if let Some(peeked) = queue_manager.peek_next_song() {
                let next_song = peeked.song().clone();
                let reason = peeked.reason();
                drop(peeked); // explicit: clears queued; gapless prep proceeds with the captured data
                let url = session.stream_url(&next_song);
                // The per-transition verdicts ride down to
                // `store_prepared_decoder` (the engine boundary carries no
                // Song metadata). An unresolvable current song can't prove a
                // continuation and carries no BPM — default to not
                // suppressing / no snap (crossfade proceeds exactly as
                // before M4/M8); the gap offset still applies (it is a
                // spacing preference, not a metadata verdict).
                let (decision, outgoing_bpm) = match &current_song {
                    Some(current) => (
                        Some(crate::audio::crossfade_policy::crossfade_decision(
                            current,
                            &next_song,
                            reason,
                            &prep_cfg.policy,
                        )),
                        current.bpm,
                    ),
                    None => (None, None),
                };
                let suppress_crossfade = decision.is_some_and(|d| d.suppresses_crossfade());
                // Bar-snap only shapes a transition that will actually blend.
                let duration_override_ms = if prep_cfg.bar_snap && !suppress_crossfade {
                    crate::audio::crossfade_policy::bar_snapped_crossfade_ms(
                        prep_cfg.crossfade_duration_ms,
                        outgoing_bpm,
                    )
                } else {
                    None
                };
                // "Keep Gapless Albums Seamless" means no gap either —
                // an authored segue stays tight; every other gapless join
                // honors the user's spacing.
                let gap_offset_ms = if decision
                    == Some(
                        crate::audio::crossfade_policy::CrossfadeDecision::GaplessAlbumContinuation,
                    ) {
                    0
                } else {
                    prep_cfg.gap_offset_ms
                };
                (
                    Some(PeekedPrep {
                        song_id: next_song.id.clone(),
                        url,
                        replay_gain: next_song.replay_gain.clone(),
                        expected_duration_ms: next_song.expected_duration_ms(),
                        expected_file_size: next_song.expected_file_size(),
                        directives: crate::audio::engine::PreparedTransitionDirectives {
                            suppress_crossfade,
                            duration_override_ms,
                            gap_offset_ms,
                        },
                    }),
                    repeat_track,
                )
            } else {
                (None, repeat_track)
            }
        };

        let Some(PeekedPrep {
            song_id: next_song_id,
            url,
            replay_gain,
            expected_duration_ms,
            expected_file_size,
            directives,
        }) = prep
        else {
            return false;
        };

        // Check if the song ID matches the currently-playing source
        // (`StreamSession::song_id_of`: a whole-URL compare never matches).
        // Skip this guard in repeat-track mode — same-song prep is intentional there.
        //
        // The guard is for an engine AHEAD of the queue: the inline gapless
        // swap has already moved the engine onto the next song but the
        // completion has not advanced the cursor yet, so the peek names the
        // song now playing. While a manual skip or click is landing the
        // engine is BEHIND the queue instead (its source is still the
        // outgoing), and after Previous the song after the target IS that
        // outgoing: it is the right next track, and the store keeps it for
        // the target (its mid-window branch; finalize re-arms from it).
        if !is_repeat_track {
            let engine = self.audio_engine.lock().await;
            if !engine.skip_landing_pending()
                && StreamSession::song_id_of(engine.source()) == Some(next_song_id.as_str())
            {
                return false;
            }
        }

        // Spawn the actual download/decode work in a background task
        // This download happens WITHOUT holding the engine lock!
        let audio_engine = self.audio_engine.clone();
        let url_for_task = url.clone();
        let rg_for_task = replay_gain;

        let trim_leading_silence = prep_cfg.trim_leading_silence;
        self.task_manager
            .spawn_result("gapless_prep", move || async move {
                // Create and initialize decoder OUTSIDE the engine lock
                // This is the slow part - downloads ~20MB of audio
                let mut decoder = crate::audio::AudioDecoder::default();
                decoder.set_expected_duration_ms(expected_duration_ms);
                decoder.set_expected_file_size(expected_file_size);
                // M8: transition decoders opt into the leading-silence trim
                // (user-initiated loads stay honest; bit-perfect gated off
                // engine-side in `transition_prep_cfg`).
                decoder.set_trim_leading_silence(trim_leading_silence);
                decoder.init(&url_for_task).await?;

                // BRIEF lock to store the already-downloaded decoder
                let mut engine = audio_engine.lock().await;
                let stored = engine
                    .store_prepared_decoder_if_current(
                        ticket,
                        decoder,
                        url_for_task.clone(),
                        rg_for_task,
                        directives,
                    )
                    .await;
                drop(engine);
                if stored {
                    debug!(
                        " [GAPLESS] Prepared next track: {}",
                        redact_subsonic_url(&url_for_task)
                    );
                }

                Ok::<_, anyhow::Error>(())
            });

        true // Preparation triggered (spawned)
    }

    // =========================================================================
    // Queue + Play (used by AppService orchestration methods)
    // =========================================================================

    /// Core helper: set queue, build stream URL, load and play from a specific index.
    ///
    /// All "play X" flows in `AppService` converge here. This is the single
    /// authoritative definition of "what it means to play a list of songs".
    pub(crate) async fn play_songs_from_index(
        &self,
        songs: Vec<crate::types::song::Song>,
        start_index: usize,
    ) -> Result<()> {
        if songs.is_empty() {
            return Err(anyhow::anyhow!("No songs to play"));
        }
        // Before the queue is replaced: no session, no change.
        let session = self.require_stream_session().await?;

        let play_index = start_index.min(songs.len() - 1);

        // The engine lock is held from before the queue changes until the
        // load has it (see `load_play_and_set_current`).
        let engine = self.audio_engine.lock().await;

        // 1. Set queue with songs, starting at play_index. The returned
        //    `NextTrackResetEffect` is dispatched against the engine
        //    further down.
        let effect = self
            .queue_service
            .set_queue(songs.clone(), Some(play_index))
            .await;

        // 2. Build stream URL for the target song
        let song = &songs[play_index];
        let stream_url = session.stream_url(song);

        // 3-4. Load, play (or blend, per "Fade on Skip"), discharge the
        //      set_queue reset, and update the navigator so consume mode
        //      knows what's playing.
        self.load_play_and_set_current(
            engine,
            &stream_url,
            Some(song.clone()),
            effect,
            song.id.clone(),
        )
        .await?;

        Ok(())
    }

    /// Shared engine-load epilogue for the same-shape play primitives. The
    /// caller hands over the engine lock it took BEFORE it moved the queue
    /// cursor: a track-change completion waits for that lock, so one that
    /// ran between the cursor move and this load would advance the queue
    /// past the clicked song, and the load would then play the click with
    /// the queue one song on. Held across both, the completion runs before
    /// the cursor moves or after the load, where the engine tells it it was
    /// overtaken (`CustomAudioEngine::completion_stands`).
    ///
    /// Routes the click through "Fade on Skip"
    /// ([`plan_click_play`], M10), then — on the hard route — hand the load
    /// to [`Self::stage_and_name`] (load, play, discharge the queue
    /// mutation's `NextTrackResetEffect` under the lock, then name the song
    /// on the navigator for consume mode). On the crossfade route the
    /// engine keeps playing the outgoing untouched and the skip-fade plan is
    /// completed via [`Self::complete_skip_fade`] (lock-free decoder build,
    /// then the direct-Active fire).
    ///
    /// `song` carries the clicked song's full metadata for the fade plan +
    /// ReplayGain; `None` (a defensive pool-miss) degrades to the hard route
    /// with no ReplayGain, exactly as before M10.
    ///
    /// Only the clicks route through "Fade on Skip" here: the cold start,
    /// the removal aftermath and the pulled-queue cue go straight to
    /// [`Self::stage_and_name`] (nothing audible to blend, or a resume
    /// offset a blend would lose), and Next/Previous decide in the navigator
    /// under its own lock.
    async fn load_play_and_set_current(
        &self,
        mut engine: tokio::sync::MutexGuard<'_, CustomAudioEngine>,
        stream_url: &str,
        song: Option<crate::types::song::Song>,
        effect: crate::types::next_track_reset::NextTrackResetEffect,
        song_id: String,
    ) -> Result<()> {
        let effect = match plan_click_play(
            &mut engine,
            &self.skip_fade_seq,
            effect,
            song.as_ref(),
            stream_url,
        )
        .await
        {
            ClickPlayRoute::FadePlanned {
                plan,
                generation,
                seq,
            } => {
                drop(engine);
                // Mirror `skip_to_song`: the queue layer names the clicked
                // song BEFORE the unlocked decoder build, so completions
                // deferred by the pending window and UI reads agree with
                // the already-repositioned queue.
                self.name_started_song(&song_id).await;
                return self.complete_skip_fade(*plan, generation, seq).await;
            }
            ClickPlayRoute::BoundaryFadeThenHard(effect) => {
                // M7's ease-out (self-refusing: paused, bit-perfect
                // stream, live blend, drained ring all degrade to the
                // honest instant cut), then the normal hard load below —
                // M2's onset ramp covers the incoming edge.
                engine.run_skip_out_fade().await;
                effect
            }
            ClickPlayRoute::Hard(effect) => effect,
        };
        let staged = StagedSong::new(&song_id, stream_url, song.as_ref(), StageStart::Play);
        self.stage_and_name(engine, staged, Some(effect)).await
    }

    /// Whether a play-from-here click should re-anchor the shuffle order
    /// (start a fresh shuffle headed by the clicked track) instead of
    /// repositioning into the existing order — true when the engine is not
    /// actively producing audio (`Stopped` or `Paused`).
    ///
    /// A click in either state begins playback fresh: `load_play_and_set_current`
    /// always calls `engine.play()`, and a `Paused` engine tears down and
    /// restarts on a new source exactly like `Stopped`, so repositioning into a
    /// spent order there would reproduce the tail dead-end. Only an actively
    /// `Playing` engine is a true mid-session listen whose upcoming order must
    /// be preserved. Trade-off: clicking the row of the already-paused track
    /// also reshuffles next-up (otherwise a no-op resume), which is the intended
    /// "fresh start" semantics; resuming via the transport play button does not
    /// route through here and is unaffected.
    fn should_reanchor_for_play(state: crate::audio::engine::PlaybackState) -> bool {
        !matches!(state, crate::audio::engine::PlaybackState::Playing)
    }

    /// Play an already-queued song addressed by its per-row `entry_id`.
    ///
    /// A click on a queued row, through the one play-from-queue body
    /// ([`Self::play_queued_entry`]; the test helper `play_song_from_queue`
    /// resolves its row to an `entry_id` and comes here). The `entry_id` →
    /// (queue_index, song_id) resolution happens under the queue lock, so a
    /// stale UI snapshot cannot send a wrong raw index.
    /// Duplicate-aware — two queue rows that share a `song_id` carry
    /// distinct `entry_id`s, so the user gets the exact instance they
    /// clicked.
    pub async fn play_entry_from_queue(&self, entry_id: u64) -> Result<()> {
        self.play_queued_entry(entry_id, QueuedPlay::Click)
            .await
            .map(|_played| ())
    }

    /// Play the Autoplay row `entry_id` after the queue ran out, continuing
    /// into the batch: only while NO row is current and the engine is
    /// stopped (both read under the locks the play takes), so it does
    /// nothing once the user started or cued something since. The play
    /// order is left as it is (no shuffle re-anchor) and the cursor moves to
    /// the row's slot, so what follows is the rest of the batch, which
    /// `QueueManager::append_autoplay_songs` put at the tail. `Ok(false)`
    /// when it did nothing (a row is current, the engine is not stopped,
    /// the row is gone).
    pub async fn resume_into_autoplay(&self, entry_id: u64) -> Result<bool> {
        self.play_queued_entry(entry_id, QueuedPlay::ResumeAfterRunOut)
            .await
    }

    /// The one play-a-queued-row body behind [`Self::play_entry_from_queue`]
    /// and [`Self::resume_into_autoplay`]; `how` picks the guard and whether
    /// the shuffle re-anchors. `Ok(false)` only from the resume's guards.
    async fn play_queued_entry(&self, entry_id: u64, how: QueuedPlay) -> Result<bool> {
        // Before the cursor moves: no session, no change.
        let session = self.require_stream_session().await?;
        let queue_manager = self.queue_service.queue_manager();

        // Under shuffle, a click that STARTS a new session re-anchors the play
        // order so the chosen track heads a fresh shuffle — otherwise
        // repositioning into a spent order can strand the user at its tail
        // (clicking the last shuffle slot would play once and stop). Scope
        // lives in `should_reanchor_for_play`. The engine lock is taken here,
        // before the cursor moves, and held until the load has it (see
        // `load_play_and_set_current`); the queue lock nests under it, never
        // the other way round.
        let engine = self.audio_engine.lock().await;
        let reanchor = match how {
            QueuedPlay::Click => Self::should_reanchor_for_play(engine.state()),
            QueuedPlay::ResumeAfterRunOut => {
                // Stopped by both of the engine's reckonings: its transport
                // state and its playing flag (a paused engine holds a source
                // the user can resume).
                if engine.state() != crate::audio::engine::PlaybackState::Stopped
                    || engine.playing()
                {
                    return Ok(false);
                }
                false
            }
        };

        // 0+1. Record history, resolve entry_id, reposition — all under
        //      one qm lock so the resolution is atomic with the reposition.
        let (song_id, reposition_effect) = {
            let current_id = self
                .queue_navigator
                .lock()
                .await
                .get_current_song_id()
                .await;

            let mut qm = queue_manager.lock().await;
            if matches!(how, QueuedPlay::ResumeAfterRunOut)
                && (qm.current_index().is_some() || qm.index_of_entry(entry_id).is_none())
            {
                return Ok(false);
            }
            if let Some(ref cid) = current_id {
                // Key history by the leaving row's stable entry_id, resolved
                // from the recorded song's OWN row so (song, entry_id) agree.
                qm.add_to_history_by_song_id(cid);
            }

            let queue_index = qm.index_of_entry(entry_id).ok_or_else(|| {
                anyhow::anyhow!("play_entry_from_queue: entry_id {entry_id} not in queue")
            })?;
            let song_id = qm
                .song_id_at(queue_index)
                .map(str::to_owned)
                .ok_or_else(|| {
                    anyhow::anyhow!(
                        "play_entry_from_queue: song_id missing at queue position {queue_index}"
                    )
                })?;
            let effect = if reanchor {
                // Re-anchor under shuffle (no-op reshuffle when shuffle is off,
                // so this stays a plain reposition for sequential playback).
                qm.reanchor_shuffle_to_index(queue_index)
            } else {
                qm.reposition_to_index(Some(queue_index))
            };
            qm.mark_unsaved(crate::services::queue::saver::Unsaved::Order);
            (song_id, effect)
        };

        // 2. Build stream URL and play
        let song = {
            let qm = queue_manager.lock().await;
            qm.get_song(&song_id).cloned()
        };
        let stream_url = session.stream_url_for(&song_id, song.as_ref());

        self.load_play_and_set_current(engine, &stream_url, song, reposition_effect, song_id)
            .await?;

        Ok(true)
    }

    /// Play a song that's already in the queue by its ID and queue index:
    /// a test convenience. Production plays a queued row by its `entry_id`
    /// ([`Self::play_entry_from_queue`]; Append and Play uses the one its
    /// append handed out), since a raw index drifts across the UI's
    /// optimistic-mutation window and an append can land ahead of pending
    /// Autoplay rows.
    ///
    /// Resolves the row to its `entry_id` and plays it through
    /// [`Self::play_entry_from_queue`], so it records history and moves the
    /// cursor exactly as a queue click does, the shuffle re-anchor of a play
    /// that starts playback included. Fails, changing nothing, when the row
    /// at `queue_index` no longer holds `song_id`.
    #[cfg(test)]
    pub(crate) async fn play_song_from_queue(
        &self,
        song_id: &str,
        queue_index: usize,
    ) -> Result<()> {
        let entry_id = {
            let queue_manager = self.queue_service.queue_manager();
            let qm = queue_manager.lock().await;
            match qm.song_id_at(queue_index) {
                Some(id) if id == song_id => qm.entry_id_at(queue_index),
                _ => None,
            }
        }
        .ok_or_else(|| {
            anyhow::anyhow!(
                "play_song_from_queue: queue position {queue_index} does not hold song {song_id}"
            )
        })?;
        self.play_entry_from_queue(entry_id).await
    }

    /// Snapshot the navigator's current song ID without holding any other lock.
    ///
    /// Callers use this to capture "what was playing" before a queue mutation
    /// so [`crate::services::playback::decide_removal_aftermath`] can later
    /// detect whether the removal unhooked the engine.
    /// Point the navigator at the queue's playing row after the queue was
    /// reloaded from storage (a login claimed another session's queue). Same
    /// seed as `QueueNavigator::new`.
    pub async fn resync_navigator_with_queue(&self) {
        let playing = {
            let queue_manager = self.queue_service.queue_manager();
            let qm = queue_manager.lock().await;
            qm.current_index()
                .and_then(|idx| qm.song_id_at(idx))
                .map(str::to_owned)
        };
        self.queue_navigator
            .lock()
            .await
            .set_current_song_id(playing)
            .await;
    }

    pub async fn current_song_id(&self) -> Option<String> {
        self.queue_navigator
            .lock()
            .await
            .get_current_song_id()
            .await
    }

    /// Point the navigator at no song (the queue was cleared). Takes only the
    /// navigator lock.
    pub async fn clear_current_song_id(&self) {
        self.queue_navigator
            .lock()
            .await
            .set_current_song_id(None)
            .await;
    }

    /// Snapshot whether the engine is *genuinely producing audio* right now
    /// (`PlaybackState::Playing`) — as opposed to merely having a navigator
    /// `current_song_id`, which is populated from the persisted queue at
    /// startup even when nothing has ever played.
    ///
    /// Callers snapshot this before a queue mutation so
    /// [`crate::services::playback::decide_removal_aftermath`] can tell a real
    /// "remove the playing track" from "remove the persisted current row of a
    /// stopped/paused app". Reads one `Copy` field under a single,
    /// independently-acquired engine lock that is dropped immediately — never
    /// nested under the navigator or queue lock.
    pub async fn engine_is_playing(&self) -> bool {
        matches!(
            self.audio_engine.lock().await.state(),
            crate::audio::engine::PlaybackState::Playing
        )
    }

    /// Snapshot the engine's live source URL together with whether it is
    /// genuinely producing audio, under ONE lock so the pair cannot disagree.
    ///
    /// [`crate::services::playback::RemovalTransport::from_engine`] needs both
    /// to tell "a station owns the engine" from "the app is merely still in
    /// radio mode while a queue song plays"; reading them under two locks would
    /// let a source change land between them.
    pub async fn engine_source_snapshot(&self) -> (String, bool) {
        let engine = self.audio_engine.lock().await;
        (
            engine.source().to_string(),
            matches!(engine.state(), crate::audio::engine::PlaybackState::Playing),
        )
    }

    /// Apply a [`RemovalAftermath`] plan to the engine + navigator.
    ///
    /// Called from [`super::app_service::AppService::remove_queue_entries`]
    /// after the queue has already been mutated and the plan has been decided.
    /// Mirrors the engine-load body of [`Self::play_entry_from_queue`] but skips
    /// the play-history append (the previous song is being deleted, not skipped).
    ///
    /// Lock discipline: `qm` is only held briefly to read the new current's
    /// metadata, never together with another lock. `LoadNewCurrent` names
    /// the navigator inside [`Self::stage_and_name`]'s engine lock (engine
    /// before navigator, the order everywhere); the other arms take one
    /// lock at a time.
    pub async fn apply_removal_aftermath(&self, plan: RemovalAftermath) -> Result<()> {
        match plan {
            RemovalAftermath::NoCurrentChange => Ok(()),
            RemovalAftermath::StopEmpty => {
                self.audio_engine.lock().await.stop_and_unload().await;
                self.queue_navigator
                    .lock()
                    .await
                    .set_current_song_id(None)
                    .await;
                debug!("⏹️ Queue emptied by removal — engine stopped");
                Ok(())
            }
            RemovalAftermath::LoadNewCurrent {
                new_song_id,
                new_index: _,
                resume,
            } => {
                let song = self
                    .queue_service
                    .queue_manager()
                    .lock()
                    .await
                    .get_song(&new_song_id)
                    .cloned();

                let stream_url = self
                    .require_stream_session()
                    .await?
                    .stream_url_for(&new_song_id, song.as_ref());

                // Always swap the engine source to the new current so the
                // engine never keeps streaming (or stays cued on) the deleted
                // track. A cue on a stopped/paused engine does no network I/O
                // and starts no renderer — the decoder only initialises
                // inside `play()`. Resume playback ONLY when the engine was
                // genuinely playing: a stopped or paused app must not start
                // playing just because its current row was removed.
                let start = if resume {
                    StageStart::Play
                } else {
                    StageStart::Cue
                };
                let staged = StagedSong::new(&new_song_id, &stream_url, song.as_ref(), start);
                self.stage_and_name(self.audio_engine.lock().await, staged, None)
                    .await?;
                if resume {
                    debug!("▶️ Removal advanced engine to new current: {}", new_song_id);
                } else {
                    debug!(
                        "⏸️ Removal re-cued stopped/paused engine to new current (no autoplay): {}",
                        new_song_id
                    );
                }
                Ok(())
            }
            RemovalAftermath::RetargetNavigator { new_song_id } => {
                self.queue_navigator
                    .lock()
                    .await
                    .set_current_song_id(new_song_id.clone())
                    .await;
                debug!(
                    "📻 Removal under a live radio stream — navigator retargeted to {:?}, engine untouched",
                    new_song_id
                );
                Ok(())
            }
        }
    }

    /// Cue a freshly-pulled server queue onto the engine ("cue, don't play").
    ///
    /// Mirrors [`Self::apply_removal_aftermath`]'s `LoadNewCurrent` arm — the
    /// shipped "current row changed under a live engine" primitive — because
    /// `set_queue` mutates only the queue model + reactives: the engine still
    /// holds the pre-pull song and `play()` would resume it (its non-empty
    /// source early return), and any bare `seek()` would seek the OLD song.
    /// Deliberately NOT routed through `play_entry_from_queue` /
    /// `load_play_and_set_current`: their `plan_click_play` fade routes would
    /// blend the pulled song in from position 0, so the saved position could
    /// only land afterwards as an audible jump (a seek promotes the blend
    /// first).
    ///
    /// - `was_playing == true`: hard-load + `play()` — the fresh-start branch
    ///   consumes the pending offset so the decoder sits at `position_ms`
    ///   BEFORE the renderer starts (no position-0 audio).
    /// - `was_playing == false`: stage without playing (no network I/O, no
    ///   decoder until `play()`); the armed offset makes the user's next Play
    ///   resume mid-song at the server-saved position.
    ///
    /// Every pull takes this ONE uniform reload+arm path — including a pull
    /// of the song this engine is already playing (pull-back of this
    /// device's own push): stream URLs carry a per-call cache-buster, so
    /// `set_source` always treats the load as a fresh source. That also
    /// makes repeated pulls idempotent (each restages and re-arms).
    ///
    /// The caller (`AppService::pull_queue`) has already anchored the queue
    /// cursor via `set_queue` and discharged the `NextTrackResetEffect`; this
    /// method finishes the job by syncing the remaining two sources of truth
    /// (engine source, navigator `current_song_id`).
    pub async fn cue_pulled_queue(
        &self,
        song_id: &str,
        position_ms: i64,
        was_playing: bool,
    ) -> Result<()> {
        let song = self
            .queue_service
            .queue_manager()
            .lock()
            .await
            .get_song(song_id)
            .cloned();

        let stream_url = self
            .require_stream_session()
            .await?
            .stream_url_for(song_id, song.as_ref());

        // The offset is consumed inside play()'s fresh-start branch — at once
        // when the engine was playing, otherwise at the user's next Play.
        // The load's set_source cleared any stale offset first, so the arm
        // is always scoped to exactly this staged track.
        let start = if was_playing {
            StageStart::Play
        } else {
            StageStart::Cue
        };
        let staged = StagedSong::new(song_id, &stream_url, song.as_ref(), start)
            .starting_at((position_ms > 0).then_some(position_ms as u64));
        self.stage_and_name(self.audio_engine.lock().await, staged, None)
            .await?;
        debug!(
            "🌊 Pulled queue cued: song={song_id} position={position_ms}ms was_playing={was_playing}"
        );
        Ok(())
    }
}

/// How a user click that starts a track should reach the engine (M10 —
/// clicks honor "Fade on Skip"). Decided by [`plan_click_play`] under the
/// engine lock; the two hard variants carry the still-undischarged
/// [`NextTrackResetEffect`](crate::types::next_track_reset::NextTrackResetEffect)
/// so the hard path keeps today's exact apply-after-play ordering.
enum ClickPlayRoute {
    /// Hard load + play — the historical path, byte-identical.
    Hard(crate::types::next_track_reset::NextTrackResetEffect),
    /// Run M7's `run_skip_out_fade` ease-out first (self-refusing), then the
    /// hard load + play ("Fade on Skip" = Boundary Fade).
    BoundaryFadeThenHard(crate::types::next_track_reset::NextTrackResetEffect),
    /// `plan_skip_fade` ran under the engine lock ("Fade on Skip" =
    /// Crossfade, viable): the caller must complete the blend via
    /// [`complete_skip_fade`] — build the incoming decoder with NO locks
    /// held, then fire `crossfade_to_next`. The effect was already
    /// discharged at plan time, voiding the pre-click prepared transition
    /// before the build starts.
    FadePlanned {
        /// Boxed: `SkipFadePlan` carries a full `Song`, which would bloat
        /// the two lean hard variants (clippy `large_enum_variant`).
        plan: Box<crate::services::playback::SkipFadePlan>,
        generation: u64,
        seq: u64,
    },
}

/// M10 phase 1 for the click paths (queue click / play-from-here /
/// browse-view play): decide, UNDER the engine lock, how a user click that
/// starts a track honors "Fade on Skip" — the same setting M7 wired into
/// manual Next/Previous.
///
/// The route comes from the engine's one "Fade on Skip" decision
/// ([`CustomAudioEngine::skip_transition`], shared with Next/Previous). Its
/// Crossfade verdict mirrors `QueueNavigator::skip_to_song`'s plan arm:
/// stamp this click as the latest manual skip (`skip_fade_seq` — a
/// competing skip or click during the unlocked build must win), discharge
/// the click's queue-mutation `NextTrackResetEffect` (voiding the pre-click
/// prepared transition), then `plan_skip_fade` (cancel any live blend +
/// generation bump + pending-window latch), so nothing can finalize against
/// the just-repositioned/replaced queue during the build while the
/// outgoing's decode loop keeps producing. A Boundary Fade verdict routes
/// through the M7 ease-out before the hard load. A cut — and a
/// metadata-less click — takes today's hard path unchanged.
///
/// Module-level (over `&mut CustomAudioEngine` + the supersession counter)
/// so the routing matrix is unit testable without a full controller.
async fn plan_click_play(
    engine: &mut CustomAudioEngine,
    skip_fade_seq: &std::sync::atomic::AtomicU64,
    effect: crate::types::next_track_reset::NextTrackResetEffect,
    song: Option<&crate::types::song::Song>,
    stream_url: &str,
) -> ClickPlayRoute {
    use crate::audio::engine::SkipTransition;

    match engine.skip_transition(engine.skip_fade_mode()) {
        SkipTransition::Crossfade => {
            let Some(song) = song else {
                return ClickPlayRoute::Hard(effect);
            };
            // Stamp this click as the latest manual skip while the lock is
            // held (mirrors `PlaybackController::next`) — a competing skip
            // or click during the unlocked decoder build must win.
            let seq = skip_fade_seq.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
            // Discharge the click's queue-mutation reset BEFORE planning:
            // its `reset_next_track` voids the prepared transition from the
            // pre-click queue (and cancels a live AUTO blend). It spares a
            // live SKIP blend — a click inside a previous skip's blend —
            // which `plan_skip_fade` below cancels. The outgoing's PRIMARY
            // decode loop keeps producing — its liveness rides
            // `decode_loop`, not this reset.
            effect.apply_locked(engine).await;
            // Plan-time invalidation (M7 phase 1): cancel any live blend so
            // nothing can finalize against the just-repositioned (or
            // replaced) queue during the build, bump the source generation,
            // latch the generation-keyed pending window so completions
            // dispatched during the build are deferred instead of
            // double-advancing the already-repositioned queue.
            engine.plan_skip_fade().await;
            let generation = engine.source_generation();
            debug!(
                "🔀 Click fade planned: {} - {} (id: {})",
                song.title, song.artist, song.id
            );
            ClickPlayRoute::FadePlanned {
                plan: Box::new(crate::services::playback::SkipFadePlan {
                    song: song.clone(),
                    reason: crate::services::queue::TransitionReason::Click,
                    stream_url: stream_url.to_string(),
                }),
                generation,
                seq,
            }
        }
        SkipTransition::BoundaryFade => ClickPlayRoute::BoundaryFadeThenHard(effect),
        SkipTransition::Cut => ClickPlayRoute::Hard(effect),
    }
}

/// Body of [`PlaybackController::complete_skip_fade`] — see its doc. A
/// module-level function over the shared engine mutex + supersession counter
/// (rather than `&self`) so the phase-3 fire/fallback branches are unit
/// testable without a full controller.
async fn complete_skip_fade(
    audio_engine: &Mutex<CustomAudioEngine>,
    skip_fade_seq: &std::sync::atomic::AtomicU64,
    plan: crate::services::playback::SkipFadePlan,
    generation: u64,
    seq: u64,
) -> Result<()> {
    // Phase 2 — the slow network part, no locks held.
    let mut decoder = crate::audio::AudioDecoder::default();
    decoder.set_expected_duration_ms(plan.song.expected_duration_ms());
    decoder.set_expected_file_size(plan.song.expected_file_size());
    let built = decoder.init(&plan.stream_url).await;

    // Phase 3 — brief engine lock to fire (or fall back).
    let mut engine = audio_engine.lock().await;
    if skip_fade_seq.load(std::sync::atomic::Ordering::SeqCst) != seq {
        debug!("🔀 [SKIP FADE] Superseded by a newer skip — abandoning build");
        // The superseding action normally owns the engine and closes the
        // window with its own generation bump — but a consuming Next at the
        // end of the queue (`NextOutcome::Drained`) stamps the sequence and
        // only STOPS the engine, which bumps nothing, and THIS plan's latch
        // would stay matched to the live generation forever,
        // deferring every end-of-track completion at `on_renderer_finished`
        // (silence, no advance, UI stuck playing). Close the plan's own
        // window; the generation gate inside leaves a newer plan's re-latch
        // (always at a strictly greater generation) untouched.
        engine.close_skip_fade_window(generation);
        return Ok(());
    }

    match built {
        Ok(()) => {
            use crate::audio::engine::SkipFadeOutcome;
            match engine
                .crossfade_to_next(
                    decoder,
                    plan.stream_url.clone(),
                    plan.song.replay_gain.clone(),
                    generation,
                )
                .await
            {
                SkipFadeOutcome::Fired => {
                    debug!(
                        "▶️ Now Playing: {} - {} ({}, skip fade)",
                        plan.song.title, plan.song.artist, plan.reason
                    );
                    // A seek made during the build was aimed at the target:
                    // promote the fresh blend and seek it.
                    engine.apply_deferred_skip_seek(generation).await;
                    return Ok(());
                }
                SkipFadeOutcome::Stale => return Ok(()),
                SkipFadeOutcome::Blocked => {
                    debug!("🔀 [SKIP FADE] Blend blocked — boundary fallback");
                }
            }
        }
        Err(e) => {
            debug!("🔀 [SKIP FADE] Incoming decoder build failed ({e}) — hard fallback");
        }
    }

    // Fallback: the queue already advanced, so the skip MUST still land.
    // Guard against a competing action that took the engine while the build
    // ran (its load owns the state).
    if engine.source_generation() != generation {
        return Ok(());
    }
    // A seek made during the build was aimed at the target: it starts there
    // (the later Play's offset, or this fallback's own play()).
    let start_ms = engine.take_deferred_skip_seek(generation);
    // A Stop or Pause pressed during the unlocked build window flips
    // transport state WITHOUT bumping the source generation (only source
    // CHANGES bump), so the guard above cannot see it — and it must WIN:
    // hard-loading + `play()` here would audibly override the user's
    // action. Stage the skip target as the engine source WITHOUT playing
    // (a cue on a silent engine does no network I/O): the queue already
    // names the target, and the engine's stale source would otherwise make
    // a later Play resume the OUTGOING against the advanced queue. The
    // `set_source` bump also closes the pending window.
    if !engine.immediate_playing() {
        StagedSong::new(
            &plan.song.id,
            &plan.stream_url,
            Some(&plan.song),
            StageStart::Cue,
        )
        .starting_at(start_ms)
        .load(&mut engine)
        .await?;
        debug!(
            "⏹️ [SKIP FADE] Engine stopped/paused during build — staged {} - {} without playing",
            plan.song.title, plan.song.artist
        );
        return Ok(());
    }
    engine.run_skip_out_fade().await;
    StagedSong::new(
        &plan.song.id,
        &plan.stream_url,
        Some(&plan.song),
        StageStart::Play,
    )
    .starting_at(start_ms)
    .load(&mut engine)
    .await?;
    debug!(
        "▶️ Now Playing: {} - {} ({}, skip-fade fallback)",
        plan.song.title, plan.song.artist, plan.reason
    );
    Ok(())
}

/// Apply a signed second offset to a millisecond clock position, flooring at 0.
///
/// The high end is deliberately NOT clamped here: the caller clamps to the
/// track's length, so a huge forward jump saturating to `u64::MAX` lands at
/// the end of the track and ends it the normal way. A non-finite delta casts
/// to 0 (NaN) or a saturated bound (infinities) rather than wrapping.
fn offset_position_ms(base_ms: u64, delta_seconds: f64) -> u64 {
    base_ms.saturating_add_signed((delta_seconds * 1000.0) as i64)
}

/// Where a relative seek from `base_ms` should land, or `None` when it would
/// not move at all.
///
/// The floor is the only place this happens in practice: at position 0 every
/// further rewind resolves to 0 again, and a seek to where the playhead
/// already is is not free — it rebuilds the output stream.
fn relative_seek_target(base_ms: u64, delta_seconds: f64) -> Option<u64> {
    let target = offset_position_ms(base_ms, delta_seconds);
    (target != base_ms).then_some(target)
}

/// The OpenSubsonic extension a server advertises when it honours
/// `timeOffset` on a transcode.
pub const TRANSCODE_OFFSET_EXTENSION: &str = "transcodeOffset";

/// Finish a seek begun under `engine` ([`CustomAudioEngine::begin_seek`]):
/// one that reopens its stream waits for the server with the engine lock
/// RELEASED, then takes it again to land the answer. Returns the outcome and
/// where the engine then stands (ms).
async fn finish_begun_seek(
    engine_mutex: &Mutex<CustomAudioEngine>,
    engine: tokio::sync::MutexGuard<'_, CustomAudioEngine>,
    begun: crate::audio::engine::SeekBegun,
) -> (crate::audio::engine::SeekOutcome, u64) {
    use crate::audio::engine::SeekBegun;

    match begun {
        SeekBegun::Done(outcome) => (outcome, engine.position()),
        SeekBegun::Reopen(ticket) => {
            drop(engine);
            let answer = ticket.open().await;
            let mut engine = engine_mutex.lock().await;
            let outcome = engine.finish_seek(answer).await;
            (outcome, engine.position())
        }
    }
}

/// Wait out a settling relative seek ([`CustomAudioEngine::defer_seek`]),
/// then run it under the engine lock. A repeat that lands meanwhile moves
/// the deadline, so the seek goes to the server [`SEEK_SETTLE`] after the
/// last repeat. Returns its outcome, or `None` when something else replaced
/// it (another seek, a track change, a stop).
///
/// [`SEEK_SETTLE`]: crate::audio::engine::SEEK_SETTLE
async fn run_seek_settle(
    engine_mutex: &Mutex<CustomAudioEngine>,
) -> Option<crate::audio::engine::SeekOutcome> {
    use crate::audio::engine::SettleStep;

    let mut due = engine_mutex.lock().await.settling_seek_due()?;
    loop {
        tokio::time::sleep_until(due).await;
        let mut engine = engine_mutex.lock().await;
        match engine.take_settled_seek(tokio::time::Instant::now()) {
            SettleStep::Wait(later) => due = later,
            SettleStep::Fire(target_ms) => {
                let begun = engine.begin_seek(target_ms).await;
                return Some(finish_begun_seek(engine_mutex, engine, begun).await.0);
            }
            SettleStep::Gone => return None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::engine::{CustomAudioEngine, PlaybackState};

    /// The relative-seek arithmetic, which is all of `seek_relative` that can
    /// be exercised without a server: a rewind past the start parks at 0, a
    /// zero delta stands still, and an absurd jump saturates rather than
    /// wrapping (`seek_relative` clamps it to the track's length).
    #[test]
    fn offset_position_floors_at_zero_and_saturates_high() {
        assert_eq!(offset_position_ms(30_000, 5.0), 35_000);
        assert_eq!(offset_position_ms(30_000, -5.0), 25_000);
        assert_eq!(offset_position_ms(2_000, -5.0), 0, "a rewind parks at 0");
        assert_eq!(offset_position_ms(0, -600.0), 0);
        assert_eq!(offset_position_ms(30_000, 0.0), 30_000);
        assert_eq!(offset_position_ms(30_000, 0.25), 30_250);
        assert_eq!(
            offset_position_ms(30_000, f64::MAX),
            30_000 + i64::MAX as u64,
            "an absurd forward jump saturates the cast instead of wrapping; the caller \
             then clamps it to the duration"
        );
        assert_eq!(offset_position_ms(30_000, f64::NEG_INFINITY), 0);
    }

    /// A rewind held at 0:00 must stop issuing engine seeks: each one rebuilds
    /// the PipeWire stream, and a held key repeats ~25 times a second.
    #[test]
    fn a_relative_seek_that_would_not_move_is_skipped() {
        assert_eq!(relative_seek_target(0, -5.0), None, "parked at 0:00");
        assert_eq!(relative_seek_target(30_000, 0.0), None);
        assert_eq!(relative_seek_target(0, 5.0), Some(5_000));
        assert_eq!(relative_seek_target(30_000, -5.0), Some(25_000));
        assert_eq!(
            relative_seek_target(2_000, -5.0),
            Some(0),
            "the first rewind to 0 still runs"
        );
        assert_eq!(
            offset_position_ms(30_000, f64::NAN),
            30_000,
            "NaN moves nothing"
        );
    }

    /// Locks the play-from-here re-anchor gate contract across every engine
    /// state: a stopped OR paused engine starts a fresh shuffle; only an
    /// actively playing listen keeps the plain reposition (so its upcoming
    /// order isn't re-randomized). Guards against a refactor silently flipping
    /// the `matches!` or swapping in the (differently-scoped) `engine_is_playing()`.
    #[test]
    fn reanchor_gate_reanchors_unless_playing() {
        assert!(
            PlaybackController::should_reanchor_for_play(PlaybackState::Stopped),
            "Stopped must re-anchor (fresh shuffle)"
        );
        assert!(
            PlaybackController::should_reanchor_for_play(PlaybackState::Paused),
            "Paused must re-anchor — a click there restarts playback fresh"
        );
        assert!(
            !PlaybackController::should_reanchor_for_play(PlaybackState::Playing),
            "Playing must keep plain reposition (mid-session listen)"
        );
    }

    /// A `SkipFadePlan` aimed at a port that never listens (connection
    /// refused — fast + offline-safe), so the phase-2 decoder build fails
    /// deterministically and `complete_skip_fade` runs its fallback branch.
    fn unreachable_plan() -> crate::services::playback::SkipFadePlan {
        crate::services::playback::SkipFadePlan {
            song: crate::types::song::Song::test_default("b", "Song b"),
            reason: crate::services::queue::TransitionReason::Next,
            stream_url: "http://127.0.0.1:9/rest/stream?id=b".to_string(),
        }
    }

    /// M7 review cycle 1 — a Stop pressed during the unlocked decoder-build
    /// window must WIN: stop flips transport state without bumping the
    /// source generation, so the fallback's generation guard cannot see it.
    /// The fallback must not hard-load + `play()` (audible override of the
    /// user's stop); it stages the skip target as the engine source WITHOUT
    /// playing, so a later Play starts the target the queue already names —
    /// not the stale outgoing.
    ///
    /// (On the unreachable test URL a `play()` attempt would surface as an
    /// `Err` from decoder init — `is_ok()` therefore pins "no play attempt".)
    #[tokio::test(flavor = "multi_thread")]
    async fn skip_fade_fallback_respects_stop_during_build() {
        let engine = Arc::new(Mutex::new(CustomAudioEngine::new()));
        let seq = std::sync::atomic::AtomicU64::new(1);
        let generation;
        {
            let mut e = engine.lock().await;
            e.force_playing_for_test();
            e.plan_skip_fade().await;
            generation = e.source_generation();
            // The user presses Stop while the incoming decoder builds
            // (locks released).
            e.stop().await;
            assert!(!e.playing(), "precondition: the user stop landed");
        }

        let result = complete_skip_fade(&engine, &seq, unreachable_plan(), generation, 1).await;

        let e = engine.lock().await;
        assert!(
            result.is_ok(),
            "the fallback must not attempt play() after a user stop: {result:?}"
        );
        assert!(
            !e.playing(),
            "the user's Stop must win over the skip fallback"
        );
        assert!(
            e.is_playing_source("http://127.0.0.1:9/rest/stream?id=b"),
            "the skip target must be staged as the engine source (queue is \
             already on it; a later Play then starts IT, not the outgoing)"
        );
    }

    /// M7 review cycle 1 — the Pause variant of the same window: pre-M7,
    /// Next-then-Pause ended silent on the new track; the fallback must not
    /// end PLAYING it. Like the stop case, the target is staged un-played.
    #[tokio::test(flavor = "multi_thread")]
    async fn skip_fade_fallback_respects_pause_during_build() {
        let engine = Arc::new(Mutex::new(CustomAudioEngine::new()));
        let seq = std::sync::atomic::AtomicU64::new(7);
        let generation;
        {
            let mut e = engine.lock().await;
            e.force_playing_for_test();
            e.plan_skip_fade().await;
            generation = e.source_generation();
            e.pause();
            assert!(e.immediate_paused(), "precondition: the user pause landed");
        }

        let result = complete_skip_fade(&engine, &seq, unreachable_plan(), generation, 7).await;

        let e = engine.lock().await;
        assert!(
            result.is_ok(),
            "the fallback must not attempt play() after a user pause: {result:?}"
        );
        assert!(
            !e.playing(),
            "the user's Pause must win — the skip fallback must not resume"
        );
        assert!(
            e.is_playing_source("http://127.0.0.1:9/rest/stream?id=b"),
            "the skip target must be staged so a later Play starts it"
        );
    }

    /// A seek made during the build window is aimed at the skip target. When
    /// the blend can't fire (here the build fails) and the fallback
    /// hard-loads the target, the seek rides along as the start offset the
    /// fallback's `play()` consumes. A failed `play()` returns before it
    /// takes the offset, so the arm is still observable.
    #[tokio::test(flavor = "multi_thread")]
    async fn skip_fade_fallback_carries_a_build_window_seek_to_the_target() {
        let engine = Arc::new(Mutex::new(CustomAudioEngine::new()));
        let seq = std::sync::atomic::AtomicU64::new(1);
        let generation;
        {
            let mut e = engine.lock().await;
            e.force_playing_for_test();
            e.plan_skip_fade().await;
            generation = e.source_generation();
            // `nokkvi next; nokkvi seek 30` — the seek lands mid-build.
            e.seek(30_000).await;
        }

        let result = complete_skip_fade(&engine, &seq, unreachable_plan(), generation, 1).await;

        let e = engine.lock().await;
        assert!(result.is_err(), "the hard fallback attempts play()");
        assert!(e.is_playing_source("http://127.0.0.1:9/rest/stream?id=b"));
        assert_eq!(
            e.pending_start_ms(),
            Some(30_000),
            "the target must start where the user seeked"
        );
    }

    /// The staged-without-playing exit (a Pause landed during the build):
    /// the seek arms the start offset, so a later Play starts the target
    /// there.
    #[tokio::test(flavor = "multi_thread")]
    async fn skip_fade_staged_fallback_carries_a_build_window_seek_to_the_target() {
        let engine = Arc::new(Mutex::new(CustomAudioEngine::new()));
        let seq = std::sync::atomic::AtomicU64::new(1);
        let generation;
        {
            let mut e = engine.lock().await;
            e.force_playing_for_test();
            e.plan_skip_fade().await;
            generation = e.source_generation();
            e.seek(30_000).await;
            e.pause();
        }

        let result = complete_skip_fade(&engine, &seq, unreachable_plan(), generation, 1).await;

        let e = engine.lock().await;
        assert!(result.is_ok(), "the staged exit must not attempt play()");
        assert!(e.is_playing_source("http://127.0.0.1:9/rest/stream?id=b"));
        assert_eq!(
            e.pending_start_ms(),
            Some(30_000),
            "a later Play must start the target where the user seeked"
        );
    }

    /// M10 review cycle 1 — a competing skip that stamps the sequence but
    /// bumps no generation must not strand the pending window. A consuming
    /// Next at the end of the queue (`NextOutcome::Drained`) stamps
    /// `skip_fade_seq` and only stops the engine (a no-op Next or Previous
    /// no longer stamps at all, bug 3), so no generation bump un-matches an
    /// in-flight plan's latch. When that plan's build is then abandoned at the seq gate, the
    /// abandon must close its own window — otherwise every end-of-track
    /// completion defers forever at `on_renderer_finished` (silence, no
    /// advance, UI stuck playing) until the next source-changing action.
    #[tokio::test(flavor = "multi_thread")]
    async fn skip_fade_abandon_after_noop_skip_closes_pending_window() {
        let engine = Arc::new(Mutex::new(CustomAudioEngine::new()));
        let seq = std::sync::atomic::AtomicU64::new(1);
        let generation;
        {
            let mut e = engine.lock().await;
            e.force_playing_for_test();
            // The click's plan (seq 1): window latched at generation G.
            e.plan_skip_fade().await;
            generation = e.source_generation();
        }
        // A competing skip stamps the sequence counter without a plan, a
        // load or a bump (`next()`'s Drained arm, engine-wise).
        seq.fetch_add(1, std::sync::atomic::Ordering::SeqCst);

        let result = complete_skip_fade(&engine, &seq, unreachable_plan(), generation, 1).await;

        let e = engine.lock().await;
        assert!(result.is_ok(), "abandon must be clean: {result:?}");
        assert_eq!(
            e.source_generation(),
            generation,
            "precondition: the no-op skip left the generation unmoved, so \
             only the abandon branch itself can ever close the window"
        );
        assert!(
            !e.skip_fade_window_pending(),
            "the seq-abandon must close the plan's own pending window — a \
             stranded latch defers every end-of-track completion forever"
        );
    }

    /// Plan a skip-fade to "b" (the last queue row, already the queue's
    /// current song) while the engine still plays "a", as Next from "a"
    /// leaves it. Returns the plan's generation and sequence stamp.
    async fn skip_to_b_in_flight(fx: &ClickFixture) -> Result<(u64, u64)> {
        let _ = fx
            .queue
            .set_queue(vec![click_song("a"), click_song("b")], Some(1))
            .await;
        let engine_arc = fx.playback.audio_engine();
        let mut e = engine_arc.lock().await;
        e.load_track_with_rg("http://127.0.0.1:9/rest/stream?id=a&_=1", None, None, None)
            .await;
        e.force_playing_for_test();
        let seq = fx
            .playback
            .skip_fade_seq
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst)
            + 1;
        e.plan_skip_fade().await;
        Ok((e.source_generation(), seq))
    }

    /// The engine must end on the skip target "b" once the in-flight build
    /// completes (here the unreachable build falls back to a hard load,
    /// which stages "b" before its play() fails).
    async fn assert_in_flight_skip_lands(fx: &ClickFixture, generation: u64, seq: u64) {
        let _ = complete_skip_fade(
            &fx.playback.audio_engine(),
            &fx.playback.skip_fade_seq,
            unreachable_plan(),
            generation,
            seq,
        )
        .await;
        let engine_arc = fx.playback.audio_engine();
        let e = engine_arc.lock().await;
        assert!(
            e.source().contains("id=b"),
            "the engine must end on the track the queue names, got {:?}",
            e.source()
        );
    }

    /// Bug 3: Next pressed again on the last song while the first Next's
    /// skip-fade still builds does nothing, so it must not supersede that
    /// build. It used to stamp the sequence first, the build abandoned, and
    /// the engine stayed on the old song while the queue named the last one.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_no_op_next_does_not_strand_an_in_flight_skip() -> Result<()> {
        let fx = click_fixture().await?;
        let (generation, seq) = skip_to_b_in_flight(&fx).await?;

        assert!(!fx.playback.next().await?, "nothing after the last song");

        assert_in_flight_skip_lands(&fx, generation, seq).await;
        Ok(())
    }

    /// Bug 3, the Previous side: a Previous with nothing to step back to
    /// (here an empty history and a single-row queue would do; a blocked
    /// consume+shuffle step-back is the other case) must not supersede the
    /// in-flight skip either.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_no_op_previous_does_not_strand_an_in_flight_skip() -> Result<()> {
        let fx = click_fixture().await?;
        let (generation, seq) = skip_to_b_in_flight(&fx).await?;
        // Nothing to step back to: the queue is "b" alone.
        let _ = fx.queue.set_queue(vec![click_song("b")], Some(0)).await;

        assert_eq!(
            fx.playback.previous().await?,
            crate::services::queue::PreviousOutcome::Stepped
        );

        assert_in_flight_skip_lands(&fx, generation, seq).await;
        Ok(())
    }

    /// The abandon-side close must touch ONLY the abandoned plan's window: a
    /// newer plan re-latches at a strictly greater generation (its
    /// `plan_skip_fade` bump), and the stale build's abandon must leave that
    /// newer window open for the newer completion to consume.
    #[tokio::test(flavor = "multi_thread")]
    async fn skip_fade_abandon_leaves_newer_plan_window_latched() {
        let engine = Arc::new(Mutex::new(CustomAudioEngine::new()));
        let seq = std::sync::atomic::AtomicU64::new(1);
        let stale_generation;
        {
            let mut e = engine.lock().await;
            e.force_playing_for_test();
            e.plan_skip_fade().await; // plan A (seq 1)
            stale_generation = e.source_generation();
            // Plan B supersedes while A's build runs: new seq + new latch.
            seq.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            e.plan_skip_fade().await;
        }

        let result =
            complete_skip_fade(&engine, &seq, unreachable_plan(), stale_generation, 1).await;

        let e = engine.lock().await;
        assert!(result.is_ok(), "abandon must be clean: {result:?}");
        assert!(
            e.skip_fade_window_pending(),
            "plan B's window (latched at a newer generation) must survive \
             plan A's abandon"
        );
    }

    // ── M10 — clicks honor "Fade on Skip": plan_click_play routing matrix ──
    //
    // The routing is decided UNDER the engine lock by the module-level
    // `plan_click_play` (mirroring `complete_skip_fade`'s testable shape).
    // These tests drive it with a bare engine — no audio device, no network.

    fn click_song(id: &str) -> crate::types::song::Song {
        crate::types::song::Song::test_default(id, &format!("Song {id}"))
    }

    fn effect() -> crate::types::next_track_reset::NextTrackResetEffect {
        crate::types::next_track_reset::NextTrackResetEffect::new()
    }

    /// Crossfade mode + audibly playing a finite stream: the click must take
    /// the M7 plan path — `plan_skip_fade` runs under the lock (source
    /// generation bumped, pending window latched), the seq counter stamps
    /// this click as the latest skip, the plan carries the clicked song, and
    /// the engine's outgoing source is left untouched for the blend.
    #[tokio::test(flavor = "current_thread")]
    async fn click_crossfade_mode_playing_plans_fade() {
        let mut engine = CustomAudioEngine::new();
        engine.force_playing_for_test();
        engine.set_skip_fade(crate::types::player_settings::FadeOnSkip::Crossfade, 2);
        let seq_counter = std::sync::atomic::AtomicU64::new(0);
        let gen_before = engine.source_generation();
        let song = click_song("b");

        let route = plan_click_play(
            &mut engine,
            &seq_counter,
            effect(),
            Some(&song),
            "http://server/rest/stream?id=b",
        )
        .await;

        let ClickPlayRoute::FadePlanned {
            plan,
            generation,
            seq,
        } = route
        else {
            panic!("expected FadePlanned for a crossfade-mode click while playing");
        };
        assert_eq!(plan.song.id, "b");
        assert_eq!(
            plan.reason,
            crate::services::queue::TransitionReason::Click,
            "the click plan carries the click reason for its log line"
        );
        assert_eq!(plan.stream_url, "http://server/rest/stream?id=b");
        assert_eq!(seq, 1, "the click stamps itself as the latest skip");
        assert_eq!(
            generation,
            gen_before + 1,
            "plan_skip_fade must invalidate in-flight completions AT PLAN TIME"
        );
        assert_eq!(engine.source_generation(), generation);
        assert!(
            engine.source().is_empty(),
            "the engine must keep the outgoing untouched (no load happened)"
        );
        assert!(
            engine.playing(),
            "the outgoing keeps playing until the fire"
        );
    }

    /// Mode Off is the historical path, byte-identical: hard route, no seq
    /// stamp, no generation bump, no window latch.
    #[tokio::test(flavor = "current_thread")]
    async fn click_mode_off_stays_hard() {
        let mut engine = CustomAudioEngine::new();
        engine.force_playing_for_test();
        let seq_counter = std::sync::atomic::AtomicU64::new(0);
        let gen_before = engine.source_generation();
        let song = click_song("b");

        let route = plan_click_play(
            &mut engine,
            &seq_counter,
            effect(),
            Some(&song),
            "http://server/rest/stream?id=b",
        )
        .await;

        assert!(matches!(route, ClickPlayRoute::Hard(_)));
        assert_eq!(engine.source_generation(), gen_before);
        assert_eq!(seq_counter.load(std::sync::atomic::Ordering::SeqCst), 0);
    }

    /// A stopped app must not fade — clicks there stay instant (hard route).
    #[tokio::test(flavor = "current_thread")]
    async fn click_crossfade_mode_stopped_stays_hard() {
        let mut engine = CustomAudioEngine::new();
        engine.set_skip_fade(crate::types::player_settings::FadeOnSkip::Crossfade, 2);
        let seq_counter = std::sync::atomic::AtomicU64::new(0);
        let gen_before = engine.source_generation();
        let song = click_song("b");

        let route = plan_click_play(
            &mut engine,
            &seq_counter,
            effect(),
            Some(&song),
            "http://server/rest/stream?id=b",
        )
        .await;

        assert!(matches!(route, ClickPlayRoute::Hard(_)));
        assert_eq!(engine.source_generation(), gen_before);
    }

    /// A paused app must not fade either — there is nothing audible to blend.
    #[tokio::test(flavor = "current_thread")]
    async fn click_crossfade_mode_paused_stays_hard() {
        let mut engine = CustomAudioEngine::new();
        engine.force_playing_for_test();
        engine.pause();
        assert!(engine.immediate_paused(), "precondition");
        engine.set_skip_fade(crate::types::player_settings::FadeOnSkip::Crossfade, 2);
        let seq_counter = std::sync::atomic::AtomicU64::new(0);
        let song = click_song("b");

        let route = plan_click_play(
            &mut engine,
            &seq_counter,
            effect(),
            Some(&song),
            "http://server/rest/stream?id=b",
        )
        .await;

        assert!(matches!(route, ClickPlayRoute::Hard(_)));
    }

    /// Clicking out of a playing radio stream is M6's switch-fade domain —
    /// the click path must not double-fade (hard route; `set_source`'s
    /// radio→queue edge handles the fade when enabled).
    #[tokio::test(flavor = "current_thread")]
    async fn click_crossfade_mode_radio_stays_hard() {
        let mut engine = CustomAudioEngine::new();
        engine.force_playing_for_test();
        engine.force_infinite_for_test();
        engine.set_skip_fade(crate::types::player_settings::FadeOnSkip::Crossfade, 2);
        let seq_counter = std::sync::atomic::AtomicU64::new(0);
        let gen_before = engine.source_generation();
        let song = click_song("b");

        let route = plan_click_play(
            &mut engine,
            &seq_counter,
            effect(),
            Some(&song),
            "http://server/rest/stream?id=b",
        )
        .await;

        assert!(matches!(route, ClickPlayRoute::Hard(_)));
        assert_eq!(engine.source_generation(), gen_before);
    }

    /// Active bit-perfect Strict refuses EVERY blend at the fire's format
    /// gate, so a click must not even plan (a plan would buy a wasted network
    /// decoder build before the same hard cut) — today's path, byte-identical.
    #[tokio::test(flavor = "current_thread")]
    async fn click_crossfade_mode_bit_perfect_strict_stays_hard() {
        let mut engine = CustomAudioEngine::new();
        engine.force_playing_for_test();
        engine.force_pw_volume_active_for_test();
        engine
            .set_bit_perfect(crate::types::player_settings::BitPerfectMode::Strict)
            .await;
        engine.set_skip_fade(crate::types::player_settings::FadeOnSkip::Crossfade, 2);
        let seq_counter = std::sync::atomic::AtomicU64::new(0);
        let gen_before = engine.source_generation();
        let song = click_song("b");

        let route = plan_click_play(
            &mut engine,
            &seq_counter,
            effect(),
            Some(&song),
            "http://server/rest/stream?id=b",
        )
        .await;

        assert!(matches!(route, ClickPlayRoute::Hard(_)));
        assert_eq!(engine.source_generation(), gen_before);
        assert_eq!(seq_counter.load(std::sync::atomic::Ordering::SeqCst), 0);
    }

    /// Strict selected without PipeWire-native volume (the cpal fallback) is
    /// a no-op: streams stay on the DSP path and the fire's format gate lets
    /// the blend through, so a Next skip crossfades. A click must plan too,
    /// not hard-cut on the selected mode alone.
    #[tokio::test(flavor = "current_thread")]
    async fn click_crossfade_mode_inactive_strict_still_plans() {
        let mut engine = CustomAudioEngine::new();
        engine.force_playing_for_test();
        engine
            .set_bit_perfect(crate::types::player_settings::BitPerfectMode::Strict)
            .await;
        engine.set_skip_fade(crate::types::player_settings::FadeOnSkip::Crossfade, 2);
        let seq_counter = std::sync::atomic::AtomicU64::new(0);
        let song = click_song("b");

        let route = plan_click_play(
            &mut engine,
            &seq_counter,
            effect(),
            Some(&song),
            "http://server/rest/stream?id=b",
        )
        .await;

        assert!(matches!(route, ClickPlayRoute::FadePlanned { .. }));
    }

    /// Relaxed is NOT pre-gated: its blend verdict needs the incoming
    /// format, which only exists after the build — the click must plan and
    /// let the fire's `crossfade_blocked` decide.
    #[tokio::test(flavor = "current_thread")]
    async fn click_crossfade_mode_bit_perfect_relaxed_still_plans() {
        let mut engine = CustomAudioEngine::new();
        engine.force_playing_for_test();
        engine
            .set_bit_perfect(crate::types::player_settings::BitPerfectMode::Relaxed)
            .await;
        engine.set_skip_fade(crate::types::player_settings::FadeOnSkip::Crossfade, 2);
        let seq_counter = std::sync::atomic::AtomicU64::new(0);
        let song = click_song("b");

        let route = plan_click_play(
            &mut engine,
            &seq_counter,
            effect(),
            Some(&song),
            "http://server/rest/stream?id=b",
        )
        .await;

        assert!(matches!(route, ClickPlayRoute::FadePlanned { .. }));
    }

    /// Boundary Fade mode: the click routes through the M7 ease-out before
    /// the hard load (the caller runs `run_skip_out_fade`, which self-refuses
    /// when there is nothing audible to fade).
    #[tokio::test(flavor = "current_thread")]
    async fn click_boundary_mode_playing_routes_through_ease_out() {
        let mut engine = CustomAudioEngine::new();
        engine.force_playing_for_test();
        engine.set_skip_fade(crate::types::player_settings::FadeOnSkip::BoundaryFade, 2);
        let seq_counter = std::sync::atomic::AtomicU64::new(0);
        let song = click_song("b");

        let route = plan_click_play(
            &mut engine,
            &seq_counter,
            effect(),
            Some(&song),
            "http://server/rest/stream?id=b",
        )
        .await;

        assert!(matches!(route, ClickPlayRoute::BoundaryFadeThenHard(_)));
    }

    /// Boundary Fade from a stopped/paused app (or over radio) is a plain
    /// hard click — instant, exactly as today.
    #[tokio::test(flavor = "current_thread")]
    async fn click_boundary_mode_stopped_stays_hard() {
        let mut engine = CustomAudioEngine::new();
        engine.set_skip_fade(crate::types::player_settings::FadeOnSkip::BoundaryFade, 2);
        let seq_counter = std::sync::atomic::AtomicU64::new(0);
        let song = click_song("b");

        let route = plan_click_play(
            &mut engine,
            &seq_counter,
            effect(),
            Some(&song),
            "http://server/rest/stream?id=b",
        )
        .await;

        assert!(matches!(route, ClickPlayRoute::Hard(_)));
    }

    /// A defensive pool-miss (no Song metadata to build the plan from)
    /// degrades to the hard route even in Crossfade mode.
    #[tokio::test(flavor = "current_thread")]
    async fn click_crossfade_mode_without_song_metadata_stays_hard() {
        let mut engine = CustomAudioEngine::new();
        engine.force_playing_for_test();
        engine.set_skip_fade(crate::types::player_settings::FadeOnSkip::Crossfade, 2);
        let seq_counter = std::sync::atomic::AtomicU64::new(0);

        let route = plan_click_play(
            &mut engine,
            &seq_counter,
            effect(),
            None,
            "http://server/rest/stream?id=b",
        )
        .await;

        assert!(matches!(route, ClickPlayRoute::Hard(_)));
    }

    /// Supersession: a SECOND click stamped during the first click's
    /// unlocked decoder build must win — the first build's completion is
    /// abandoned at the seq gate without touching the engine.
    #[tokio::test(flavor = "multi_thread")]
    async fn second_click_supersedes_first_click_build() {
        let engine = Arc::new(Mutex::new(CustomAudioEngine::new()));
        let seq_counter = std::sync::atomic::AtomicU64::new(0);
        let (first_plan, first_generation, first_seq);
        {
            let mut e = engine.lock().await;
            e.force_playing_for_test();
            e.set_skip_fade(crate::types::player_settings::FadeOnSkip::Crossfade, 2);
            let song_b = click_song("b");
            let ClickPlayRoute::FadePlanned {
                plan,
                generation,
                seq,
            } = plan_click_play(
                &mut e,
                &seq_counter,
                effect(),
                Some(&song_b),
                "http://127.0.0.1:9/rest/stream?id=b",
            )
            .await
            else {
                panic!("first click must plan");
            };
            (first_plan, first_generation, first_seq) = (plan, generation, seq);

            // The second click lands while the first build runs (locks
            // released in production; here we just stamp its plan).
            let song_c = click_song("c");
            let second = plan_click_play(
                &mut e,
                &seq_counter,
                effect(),
                Some(&song_c),
                "http://127.0.0.1:9/rest/stream?id=c",
            )
            .await;
            assert!(matches!(second, ClickPlayRoute::FadePlanned { seq: 2, .. }));
        }

        // The FIRST click's build now completes — it must be abandoned at
        // the seq gate (the second click owns the engine), staging nothing.
        let result = complete_skip_fade(
            &engine,
            &seq_counter,
            *first_plan,
            first_generation,
            first_seq,
        )
        .await;

        assert!(result.is_ok());
        let e = engine.lock().await;
        assert!(
            e.source().is_empty(),
            "the superseded click must not stage or load anything"
        );
        assert!(e.playing(), "the outgoing keeps playing for the winner");
    }

    // ── M10 controller-level integration (fixture over unreachable server) ──
    //
    // Mirrors the queue_orchestrator fixture: real QueueService + real
    // PlaybackController over tempfile-backed storage, with a session resumed
    // against 127.0.0.1:9 (connection refused instantly) so stream URLs
    // build but every network decoder init fails deterministically. The
    // discriminating observable between the plan path and the hard path is
    // the navigator's `current_song_id`: the plan path names the clicked
    // song BEFORE the unlocked build, while the hard path only names it
    // after a successful `play()` — which the unreachable URL denies.

    struct ClickFixture {
        _temp: tempfile::TempDir,
        queue: QueueService,
        playback: PlaybackController,
        tasks: Arc<TaskManager>,
        /// The lap signals the controller sends the UI's scrobbler.
        laps: UnboundedReceiver<StartedAgain>,
        /// The "reload the queue view" signals.
        queue_changes: UnboundedReceiver<()>,
        /// Where the settings are saved.
        settings_storage: crate::services::state_storage::StateStorage,
    }

    async fn click_fixture() -> Result<ClickFixture> {
        controller_fixture(true).await
    }

    /// `with_session: false` leaves the gateway logged out: no server URL,
    /// no credential.
    async fn controller_fixture(with_session: bool) -> Result<ClickFixture> {
        let auth = crate::backend::auth::AuthGateway::new()?;
        if with_session {
            auth.resume_session(
                "http://127.0.0.1:9".to_string(),
                "alice".to_string(),
                "jwt".to_string(),
                "u=alice&s=salt&t=token".to_string(),
            )
            .await?;
        }
        controller_for(auth, crate::types::stream_quality::StreamQuality::default()).await
    }

    /// A controller over tempfile-backed storage, streaming as `auth` at
    /// `quality`.
    async fn controller_for(
        auth: crate::backend::auth::AuthGateway,
        quality: crate::types::stream_quality::StreamQuality,
    ) -> Result<ClickFixture> {
        let temp = tempfile::tempdir()?;
        let storage_q =
            crate::services::state_storage::StateStorage::new(temp.path().join("queue.redb"))?;
        let settings_storage =
            crate::services::state_storage::StateStorage::new(temp.path().join("settings.redb"))?;
        let queue = QueueService::new(auth, storage_q, quality)?;
        let settings = SettingsService::new(settings_storage.clone())?;
        let tm = Arc::new(TaskManager::new());
        let (playback, laps, queue_changes) =
            PlaybackController::new(queue.clone(), settings, tm.clone()).await?;
        Ok(ClickFixture {
            _temp: temp,
            queue,
            playback,
            tasks: tm,
            laps,
            queue_changes,
            settings_storage,
        })
    }

    /// A play with no server session to stream from changes nothing: the
    /// session is checked before the queue is replaced, not after.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_play_without_a_stream_session_leaves_the_queue_alone() -> Result<()> {
        let fx = controller_fixture(false).await?;
        let _ = fx
            .queue
            .set_queue(vec![click_song("x"), click_song("y")], Some(0))
            .await;

        let result = fx
            .playback
            .play_songs_from_index(vec![click_song("a"), click_song("b")], 1)
            .await;

        assert!(result.is_err(), "nothing can stream without a session");
        let ids: Vec<String> = fx.queue.rows().await.iter().map(|s| s.id.clone()).collect();
        assert_eq!(ids, vec!["x", "y"], "the queue must not be replaced");
        Ok(())
    }

    /// A seek that cancels a live AUTO crossfade (back to the track the UI
    /// still shows) dropped the prepared next track with the blend. The UI's
    /// prep latch stays shut (no next-track reset moved the epoch), so the controller must
    /// re-prepare it — otherwise the next transition hard-loads with no
    /// blend.
    #[tokio::test(flavor = "multi_thread")]
    async fn seek_that_abandons_an_auto_crossfade_re_prepares_the_next_track() -> Result<()> {
        let fx = click_fixture().await?;
        let mut status = fx
            .tasks
            .take_status_receiver()
            .ok_or_else(|| anyhow::anyhow!("status receiver already taken"))?;
        let _ = fx
            .queue
            .set_queue(vec![click_song("a"), click_song("b")], Some(0))
            .await;
        let _keepalive = {
            let engine_arc = fx.playback.audio_engine();
            let mut e = engine_arc.lock().await;
            e.force_live_auto_crossfade_for_test()
        };

        fx.playback.seek(30.0).await?;

        let deadline = std::time::Duration::from_secs(5);
        let mut prep_spawned = false;
        while let Ok(Some((handle, _))) = tokio::time::timeout(deadline, status.recv()).await {
            if handle.name.starts_with("gapless_prep") {
                prep_spawned = true;
                break;
            }
        }
        assert!(
            prep_spawned,
            "the seek must re-prepare the next track after abandoning the blend"
        );
        Ok(())
    }

    /// Bug 5: after Previous with Fade on Skip = Crossfade, the song after the
    /// target IS the outgoing, which the engine still names until the blend
    /// promotes the target. A prep in that window (the tick that straddles
    /// the skip triggers one) must still prepare it: the old same-song guard
    /// bailed, and the UI's latch then stayed shut for the whole target, so
    /// its own ending was a hard cut.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_prep_inside_a_previous_skip_window_prepares_the_outgoing_as_next() -> Result<()> {
        let fx = click_fixture().await?;
        let mut status = fx
            .tasks
            .take_status_receiver()
            .ok_or_else(|| anyhow::anyhow!("status receiver already taken"))?;
        // Previous from "b" has moved the queue to "a"; the engine still
        // plays "b" while the skip's decoder for "a" builds.
        let _ = fx
            .queue
            .set_queue(vec![click_song("a"), click_song("b")], Some(0))
            .await;
        {
            let engine_arc = fx.playback.audio_engine();
            let mut e = engine_arc.lock().await;
            e.load_track_with_rg("http://127.0.0.1:9/rest/stream?id=b&_=1", None, None, None)
                .await;
            e.force_playing_for_test();
            e.plan_skip_fade().await;
            assert!(e.skip_fade_window_pending(), "precondition: window open");
        }

        assert!(
            fx.playback.prepare_next_for_gapless().await,
            "the prep must go ahead while the engine is behind the queue"
        );
        let deadline = std::time::Duration::from_secs(5);
        let mut prep_spawned = false;
        while let Ok(Some((handle, _))) = tokio::time::timeout(deadline, status.recv()).await {
            if handle.name.starts_with("gapless_prep") {
                prep_spawned = true;
                break;
            }
        }
        assert!(prep_spawned, "the prep's decoder build must be spawned");
        Ok(())
    }

    /// The guard bug 5 narrowed still protects what it was for: with no skip
    /// in flight, a next song equal to the engine's source means the engine
    /// is AHEAD of the queue (a gapless join the completion has not caught
    /// up with yet), and preparing that song would play it twice.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_prep_while_the_engine_is_ahead_of_the_queue_does_nothing() -> Result<()> {
        let fx = click_fixture().await?;
        let _ = fx
            .queue
            .set_queue(vec![click_song("a"), click_song("b")], Some(0))
            .await;
        {
            let engine_arc = fx.playback.audio_engine();
            let mut e = engine_arc.lock().await;
            e.load_track_with_rg("http://127.0.0.1:9/rest/stream?id=b&_=1", None, None, None)
                .await;
            e.force_playing_for_test();
        }

        assert!(
            !fx.playback.prepare_next_for_gapless().await,
            "the engine already plays the next song"
        );
        Ok(())
    }

    /// Shuffle, Repeat and Consume each decide which song comes next, so
    /// pressing one throws away the song prepared before it. Kept, that song
    /// would play at the coming join whatever the button says.
    #[tokio::test(flavor = "multi_thread")]
    async fn each_mode_button_drops_the_prepared_next_song() -> Result<()> {
        for button in ["Shuffle", "Repeat", "Consume"] {
            let fx = click_fixture().await?;
            let _ = fx
                .queue
                .set_queue(vec![click_song("a"), click_song("b")], Some(0))
                .await;
            let engine = fx.playback.audio_engine();
            engine
                .lock()
                .await
                .store_prepared_decoder(
                    crate::audio::AudioDecoder::default(),
                    "http://127.0.0.1:9/rest/stream?id=b".to_owned(),
                    None,
                    crate::audio::engine::PreparedTransitionDirectives::default(),
                )
                .await;
            assert!(engine.lock().await.is_next_track_prepared().await);

            let on = match button {
                "Shuffle" => fx.playback.toggle_random().await,
                "Repeat" => fx.playback.cycle_repeat().await.0,
                _ => fx.playback.toggle_consume().await,
            };

            assert!(on, "{button} is on");
            assert!(
                !engine.lock().await.is_next_track_prepared().await,
                "{button}: the song prepared before it is gone"
            );
        }
        Ok(())
    }

    /// Queue click (play-from-here) in Crossfade mode while playing: the
    /// controller must route through the skip-fade plan — queue repositioned,
    /// the clicked song named at plan time, and (after the unreachable build
    /// fails) the fallback stages the click target as the engine source.
    #[tokio::test(flavor = "multi_thread")]
    async fn play_song_from_queue_crossfade_mode_takes_plan_path() -> Result<()> {
        let fx = click_fixture().await?;
        let songs = vec![click_song("a"), click_song("b")];
        let _ = fx.queue.set_queue(songs, Some(0)).await;
        {
            let engine_arc = fx.playback.audio_engine();
            let mut e = engine_arc.lock().await;
            e.force_playing_for_test();
            e.set_skip_fade(crate::types::player_settings::FadeOnSkip::Crossfade, 2);
        }

        // The unreachable server makes the fallback's play() fail — the
        // routing itself is what's under test, so tolerate the Err.
        let _ = fx.playback.play_song_from_queue("b", 1).await;

        assert_eq!(
            fx.playback.current_song_id().await.as_deref(),
            Some("b"),
            "the plan path names the clicked song BEFORE the decoder build"
        );
        let engine_arc = fx.playback.audio_engine();
        let e = engine_arc.lock().await;
        assert!(
            e.source().contains("id=b"),
            "the blocked-blend fallback must stage the click target, got {:?}",
            e.source()
        );
        Ok(())
    }

    /// Browse-view play (album/playlist/songs) in Crossfade mode while
    /// playing: `play_songs_from_index` REPLACES the queue, and the fade
    /// plan must target the replaced queue's clicked row.
    #[tokio::test(flavor = "multi_thread")]
    async fn play_songs_from_index_crossfade_mode_plans_against_replaced_queue() -> Result<()> {
        let fx = click_fixture().await?;
        // An old queue is loaded and audibly playing…
        let _ = fx
            .queue
            .set_queue(vec![click_song("x"), click_song("y")], Some(0))
            .await;
        {
            let engine_arc = fx.playback.audio_engine();
            let mut e = engine_arc.lock().await;
            e.force_playing_for_test();
            e.set_skip_fade(crate::types::player_settings::FadeOnSkip::Crossfade, 2);
        }

        // …when a browse click replaces it and starts at index 1 ("b").
        let _ = fx
            .playback
            .play_songs_from_index(vec![click_song("a"), click_song("b"), click_song("c")], 1)
            .await;

        let ids: Vec<String> = fx.queue.rows().await.iter().map(|s| s.id.clone()).collect();
        assert_eq!(ids, vec!["a", "b", "c"], "the queue was replaced");
        assert_eq!(
            fx.playback.current_song_id().await.as_deref(),
            Some("b"),
            "the fade plan must name the REPLACED queue's clicked row"
        );
        let engine_arc = fx.playback.audio_engine();
        let e = engine_arc.lock().await;
        assert!(
            e.source().contains("id=b"),
            "the fallback must stage the replaced queue's target, got {:?}",
            e.source()
        );
        Ok(())
    }

    /// Append and Play under shuffle from a stopped engine re-anchors the
    /// order on the first appended song, as a queue click from a stopped
    /// engine does. Repositioning into the spent order instead put the
    /// appended songs at random slots around that song, so the ones behind
    /// it never played.
    #[tokio::test(flavor = "current_thread")]
    async fn enqueue_and_play_while_stopped_reanchors_the_shuffle() -> Result<()> {
        let fx = click_fixture().await?;
        let _ = fx
            .queue
            .set_queue(
                vec![click_song("a"), click_song("b"), click_song("c")],
                Some(0),
            )
            .await;
        // Shuffle on, cursor on the LAST play-order slot: a spent shuffle.
        {
            let qm_arc = fx.queue.queue_manager();
            let mut qm = qm_arc.lock().await;
            let _ = qm.toggle_shuffle();
            let last_row = *qm.get_queue().order.last().expect("three rows");
            let _ = qm.reposition_to_index(Some(last_row));
        }

        // The engine never played, so it is stopped. The unreachable server
        // makes the load fail; the queue side is what's under test.
        let orch =
            crate::backend::queue_orchestrator::QueueOrchestrator::new(&fx.queue, &fx.playback);
        let _ = orch
            .enqueue_and_play(vec![click_song("x"), click_song("y"), click_song("z")])
            .await;

        let qm_arc = fx.queue.queue_manager();
        let qm = qm_arc.lock().await;
        let queue = qm.get_queue();
        assert_eq!(
            queue.current_order,
            Some(0),
            "the first appended song heads a fresh shuffle, every other song ahead of it"
        );
        let playing = queue.current_index().and_then(|row| qm.song_id_at(row));
        assert_eq!(playing, Some("x"));
        Ok(())
    }

    /// The queue ran out and an Autoplay batch landed: resuming plays its
    /// first row WITHOUT re-anchoring the shuffle, so what follows is the
    /// rest of the batch and none of the played rows, shuffle on or off.
    #[tokio::test(flavor = "current_thread")]
    async fn resume_into_autoplay_continues_into_the_batch_only() -> Result<()> {
        for shuffle in [false, true] {
            let fx = click_fixture().await?;
            let played: Vec<crate::types::song::Song> =
                (0..6).map(|i| click_song(&format!("p{i}"))).collect();
            let _ = fx.queue.set_queue(played, Some(0)).await;
            let batch = {
                let qm_arc = fx.queue.queue_manager();
                let mut qm = qm_arc.lock().await;
                if shuffle {
                    let _ = qm.toggle_shuffle();
                }
                let _ = qm.reposition_to_index(None);
                let appended = qm.append_autoplay_songs(vec![
                    click_song("x"),
                    click_song("y"),
                    click_song("z"),
                ]);
                appended.entry_ids
            };

            // The engine never played, so it is stopped. The unreachable
            // server makes the load fail; the queue side is under test.
            let _ = fx.playback.resume_into_autoplay(batch[0]).await;

            let qm_arc = fx.queue.queue_manager();
            let qm = qm_arc.lock().await;
            let playing = qm.current_index().and_then(|row| qm.entry_id_at(row));
            assert_eq!(
                playing,
                Some(batch[0]),
                "the first added row (shuffle {shuffle})"
            );
            assert_eq!(qm.runway(), Some(batch.len() - 1));
            let cursor = qm.get_queue().current_order.expect("a cursor");
            let upcoming: Vec<u64> = qm.get_queue().order[cursor + 1..]
                .iter()
                .filter_map(|&row| qm.entry_id_at(row))
                .collect();
            assert_eq!(upcoming, batch[1..], "only the rest of the batch is ahead");
        }
        Ok(())
    }

    /// Resume does nothing once the user started or cued something since
    /// the run-out (a current row, a playing engine), nor for a row that is
    /// gone.
    #[tokio::test(flavor = "current_thread")]
    async fn resume_into_autoplay_is_a_no_op_unless_the_queue_ran_out_and_stopped() -> Result<()> {
        let fx = click_fixture().await?;
        let _ = fx
            .queue
            .set_queue(vec![click_song("a"), click_song("b")], Some(0))
            .await;
        let batch = fx
            .queue
            .queue_manager()
            .lock()
            .await
            .append_autoplay_songs(vec![click_song("x")])
            .entry_ids;

        let resumed = fx.playback.resume_into_autoplay(batch[0]).await?;
        assert!(!resumed, "a row is current");
        assert_eq!(fx.queue.current_index().await, Some(0));

        let _ = fx
            .queue
            .queue_manager()
            .lock()
            .await
            .reposition_to_index(None);
        assert!(
            !fx.playback.resume_into_autoplay(u64::MAX).await?,
            "the row is gone"
        );

        fx.playback
            .audio_engine()
            .lock()
            .await
            .force_playing_for_test();
        let resumed = fx.playback.resume_into_autoplay(batch[0]).await?;
        assert!(!resumed, "the engine is playing");
        assert_eq!(
            fx.queue.current_index().await,
            None,
            "the cursor never moved"
        );
        Ok(())
    }

    /// Mode Off keeps the click on the hard path. The song is named already,
    /// so the plan path would say at plan time that it starts again; the
    /// hard path says so only after a successful play(), which the
    /// unreachable server denies here.
    #[tokio::test(flavor = "multi_thread")]
    async fn play_song_from_queue_off_mode_keeps_hard_path() -> Result<()> {
        let mut fx = click_fixture().await?;
        let _ = fx
            .queue
            .set_queue(vec![click_song("a"), click_song("b")], Some(0))
            .await;
        fx.playback
            .queue_navigator
            .lock()
            .await
            .set_current_song_id(Some("b".to_owned()))
            .await;
        {
            let engine_arc = fx.playback.audio_engine();
            let mut e = engine_arc.lock().await;
            e.force_playing_for_test();
        }

        let result = fx.playback.play_song_from_queue("b", 1).await;

        assert!(result.is_err(), "hard play against 127.0.0.1:9 must fail");
        assert_eq!(
            fx.laps.try_recv().ok(),
            None,
            "the hard path must not run any plan-time naming"
        );
        Ok(())
    }

    /// A click whose stream can't be opened (the server is gone) leaves the
    /// engine holding the clicked song, and Play goes on with that one. So
    /// the navigator names it too: the history goes by that name, and took
    /// the song before for the one left, so Previous skipped the clicked one.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_play_that_fails_after_its_load_still_names_the_song() -> Result<()> {
        let fx = click_fixture().await?;
        let songs = vec![click_song("a"), click_song("b"), click_song("c")];
        let _ = fx.queue.set_queue(songs, Some(0)).await;
        fx.playback
            .queue_navigator
            .lock()
            .await
            .set_current_song_id(Some("a".to_owned()))
            .await;

        let clicked = fx.playback.play_song_from_queue("b", 1).await;

        assert!(clicked.is_err(), "precondition: the server is gone");
        let source = fx.playback.audio_engine().lock().await.source().to_owned();
        assert!(source.contains("id=b&"), "Play starts b: {source}");
        assert_eq!(fx.playback.current_song_id().await.as_deref(), Some("b"));
        // Neither starts, with no server; the queue moves all the same.
        assert!(fx.playback.next().await.is_err());
        assert_eq!(queue_current(&fx).await.as_deref(), Some("c"));
        assert!(fx.playback.previous().await.is_err());
        assert_eq!(queue_current(&fx).await.as_deref(), Some("b"));
        Ok(())
    }

    /// A queue removal decided under a live radio stream applies as
    /// `RetargetNavigator`: the navigator follows the queue cursor while the
    /// engine keeps the station's source and its transport state.
    #[tokio::test(flavor = "multi_thread")]
    async fn retarget_navigator_leaves_the_engine_source_and_transport_alone() -> Result<()> {
        let fx = click_fixture().await?;
        let _ = fx
            .queue
            .set_queue(vec![click_song("a"), click_song("b")], Some(0))
            .await;
        const STATION: &str = "http://127.0.0.1:9/stream.mp3";
        {
            let engine_arc = fx.playback.audio_engine();
            let mut e = engine_arc.lock().await;
            // Stage a station as the live source, then mark the engine playing
            // — `load_track_with_rg` does no network I/O on a stopped engine.
            e.load_track_with_rg(STATION, None, None, None).await;
            e.force_playing_for_test();
        }

        fx.playback
            .apply_removal_aftermath(RemovalAftermath::RetargetNavigator {
                new_song_id: Some("b".to_string()),
            })
            .await?;

        assert_eq!(
            fx.playback.current_song_id().await.as_deref(),
            Some("b"),
            "the navigator must follow the queue cursor"
        );
        let engine_arc = fx.playback.audio_engine();
        let e = engine_arc.lock().await;
        assert_eq!(
            e.source(),
            STATION,
            "the station must still be the engine's source"
        );
        assert!(e.playing(), "the station must still be playing");
        Ok(())
    }

    /// A controller that is dropped (a logout) frees its engine. The
    /// completion callback is stored on the engine it advances, so holding
    /// the engine strongly there kept the engine, its render thread and its
    /// sound alive for the rest of the run.
    #[tokio::test]
    async fn a_dropped_controller_frees_its_engine() -> Result<()> {
        let fx = click_fixture().await?;
        let engine = Arc::downgrade(&fx.playback.audio_engine());
        assert!(engine.upgrade().is_some());

        drop(fx);

        assert!(engine.upgrade().is_none(), "something still holds it");
        Ok(())
    }

    // ── Settings load: every other playback setting ─────────────────────────

    /// The lines on which two settings differ.
    fn differing(a: &LivePlayerSettings, b: &LivePlayerSettings) -> Vec<(String, String)> {
        let lines = |s: &LivePlayerSettings| {
            format!("{s:#?}")
                .lines()
                .map(|line| line.trim().to_owned())
                .collect::<Vec<_>>()
        };
        lines(a)
            .into_iter()
            .zip(lines(b))
            .filter(|(a, b)| a != b)
            .collect()
    }

    /// Every playback setting a load carries reaches the engine: a setting
    /// whose push is lost does nothing at all, and the window still shows it
    /// on. Loaded twice, the second time with every switch the other way
    /// round and every number another one.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_settings_load_puts_every_playback_setting_in_force() -> Result<()> {
        use crate::types::player_settings::{
            BitPerfectMode, CrossfadeCurve, FadeOnSkip, NormalizationLevel, VolumeNormalizationMode,
        };
        let fx = settled_fixture().await?;
        let first = LivePlayerSettings {
            crossfade_enabled: true,
            crossfade_duration_secs: 7,
            crossfade_curve: CrossfadeCurve::Linear,
            crossfade_min_track_secs: 25,
            crossfade_album_gapless: false,
            crossfade_offset_secs: 2,
            crossfade_bar_snap: false,
            bit_perfect: BitPerfectMode::Relaxed,
            smooth_track_starts: true,
            fade_on_pause: false,
            fade_pause_ms: 140,
            fade_on_stop: true,
            fade_stop_ms: 330,
            fade_radio_transitions: false,
            fade_on_skip: FadeOnSkip::Crossfade,
            fade_skip_secs: 3,
            skip_silence: true,
            volume_normalization: VolumeNormalizationMode::ReplayGainAlbum,
            normalization_level: NormalizationLevel::Loud,
            replay_gain_preamp_db: 3.0,
            replay_gain_fallback_db: -5.0,
            replay_gain_fallback_to_agc: true,
            replay_gain_prevent_clipping: false,
            ..shipped_settings()
        };
        let second = LivePlayerSettings {
            crossfade_enabled: false,
            crossfade_duration_secs: 4,
            crossfade_curve: CrossfadeCurve::ConstantGain,
            crossfade_min_track_secs: 40,
            crossfade_album_gapless: true,
            crossfade_offset_secs: -1,
            crossfade_bar_snap: true,
            bit_perfect: BitPerfectMode::Strict,
            smooth_track_starts: false,
            fade_on_pause: true,
            fade_pause_ms: 260,
            fade_on_stop: false,
            fade_stop_ms: 90,
            fade_radio_transitions: true,
            fade_on_skip: FadeOnSkip::BoundaryFade,
            fade_skip_secs: 2,
            skip_silence: false,
            volume_normalization: VolumeNormalizationMode::Agc,
            normalization_level: NormalizationLevel::Quiet,
            replay_gain_preamp_db: -2.0,
            replay_gain_fallback_db: 6.0,
            replay_gain_fallback_to_agc: false,
            replay_gain_prevent_clipping: true,
            ..shipped_settings()
        };

        for (settings, visualizer) in [(first, true), (second, false)] {
            let eq = crate::audio::EqState::default();
            fx.playback
                .apply_player_settings(&settings, visualizer, eq.clone())
                .await;

            let engine = fx.playback.audio_engine();
            let engine = engine.lock().await;
            let held = engine.settings_in_force_for_test(&shipped_settings());
            assert_eq!(differing(&held, &settings), []);
            let (held_eq, fed) = engine.eq_and_visualizer_for_test();
            assert_eq!(fed, visualizer);
            // The window's own equalizer: switching it there is heard here.
            eq.set_enabled(true);
            assert!(held_eq.is_enabled(), "the engine holds another equalizer");
        }
        Ok(())
    }

    /// The volume control sets the engine's volume and is remembered.
    #[tokio::test(flavor = "multi_thread")]
    async fn the_volume_reaches_the_engine_and_is_saved() -> Result<()> {
        let fx = click_fixture().await?;

        fx.playback.set_volume(0.25).await?;

        assert_eq!(fx.playback.audio_engine().lock().await.volume(), 0.25);
        let next_launch = SettingsService::new(fx.settings_storage.clone())?;
        let manager = next_launch.settings_manager();
        let saved = manager.lock().await.get_player_settings().volume;
        assert_eq!(f64::from(saved), 0.25);
        Ok(())
    }

    // ── Settings load: the Streaming Quality push ───────────────────────────

    use crate::types::{
        player_settings::{LivePlayerSettings, StreamFormat, StreamMaxBitrate},
        settings::PersistedPlayerSettings,
    };

    /// The live settings a fresh install loads.
    fn shipped_settings() -> LivePlayerSettings {
        use crate::services::settings_tables::{
            dump_columns_tab_player_settings, dump_general_tab_player_settings,
            dump_interface_tab_player_settings, dump_playback_tab_player_settings,
        };
        let persisted = PersistedPlayerSettings::default();
        let mut live = LivePlayerSettings::default();
        dump_general_tab_player_settings(&persisted, &mut live);
        dump_interface_tab_player_settings(&persisted, &mut live);
        dump_playback_tab_player_settings(&persisted, &mut live);
        dump_columns_tab_player_settings(&persisted, &mut live);
        live
    }

    fn streaming(format: StreamFormat, cap: StreamMaxBitrate) -> LivePlayerSettings {
        LivePlayerSettings {
            stream_format: format,
            stream_max_bitrate: cap,
            ..shipped_settings()
        }
    }

    /// A controller that already took the shipped settings once, so a later
    /// load changes only what the test changes.
    async fn settled_fixture() -> Result<ClickFixture> {
        let fx = click_fixture().await?;
        fx.playback
            .apply_player_settings(&shipped_settings(), false, crate::audio::EqState::default())
            .await;
        Ok(fx)
    }

    async fn load(fx: &ClickFixture, settings: &LivePlayerSettings) {
        fx.playback
            .apply_player_settings(settings, false, crate::audio::EqState::default())
            .await;
    }

    async fn epoch(fx: &ClickFixture) -> u64 {
        fx.playback.audio_engine().lock().await.next_track_epoch()
    }

    async fn flac_url(fx: &ClickFixture) -> String {
        let flac = crate::types::song::Song {
            suffix: Some("flac".to_string()),
            bitrate: Some(900),
            ..click_song("f1")
        };
        fx.queue
            .stream_session()
            .await
            .expect("a session")
            .stream_url(&flac)
    }

    /// A settings load puts the Streaming Quality in force for the URLs
    /// built after it.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_settings_load_puts_the_streaming_quality_in_force() -> Result<()> {
        let fx = settled_fixture().await?;
        assert!(!flac_url(&fx).await.contains("format="));

        load(
            &fx,
            &streaming(StreamFormat::Opus, StreamMaxBitrate::Kbps128),
        )
        .await;

        assert!(flac_url(&fx).await.contains("&format=opus&maxBitRate=128&"));
        Ok(())
    }

    /// A real change drops the prepared next track once; the same settings
    /// loaded again (every save re-delivers them) drop nothing.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_streaming_quality_change_resets_the_next_track_once() -> Result<()> {
        let fx = settled_fixture().await?;
        let before = epoch(&fx).await;
        let opus = streaming(StreamFormat::Opus, StreamMaxBitrate::Kbps128);

        load(&fx, &opus).await;
        assert_eq!(epoch(&fx).await, before + 1);
        load(&fx, &opus).await;
        assert_eq!(
            epoch(&fx).await,
            before + 1,
            "an unchanged load resets nothing"
        );
        Ok(())
    }

    /// Under Original the cap is ignored, so clicking through Max Bitrate
    /// there drops nothing.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_max_bitrate_change_under_original_keeps_the_prepared_next_track() -> Result<()> {
        let fx = settled_fixture().await?;
        let before = epoch(&fx).await;

        for cap in StreamMaxBitrate::ALL {
            load(&fx, &streaming(StreamFormat::Original, cap)).await;
        }

        assert_eq!(epoch(&fx).await, before);
        Ok(())
    }

    /// A change while an AUTO crossfade blends must not cancel the blend
    /// (the incoming cut out mid fade-in, the outgoing jumped back to full
    /// volume, and the incoming restarted from 0:00 later). The setting is
    /// still in force for the URLs built next.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_streaming_quality_change_during_an_auto_crossfade_keeps_the_blend() -> Result<()> {
        let fx = settled_fixture().await?;
        let _keepalive = {
            let engine = fx.playback.audio_engine();
            let mut engine = engine.lock().await;
            engine.force_live_auto_crossfade_for_test()
        };
        let before = epoch(&fx).await;

        load(
            &fx,
            &streaming(StreamFormat::Opus, StreamMaxBitrate::Kbps128),
        )
        .await;

        {
            let engine = fx.playback.audio_engine();
            let engine = engine.lock().await;
            assert!(engine.auto_crossfade_live(), "the blend must go on");
            assert_eq!(engine.next_track_epoch(), before);
        }
        assert!(flac_url(&fx).await.contains("&format=opus&maxBitRate=128&"));
        Ok(())
    }

    /// A manual skip's blend is spared by the reset anyway, and the slot
    /// may hold a prep of the song AFTER its target built under the old
    /// setting, so a change there still drops the prepared track.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_streaming_quality_change_during_a_skip_blend_still_drops_the_prepared_track()
    -> Result<()> {
        let fx = settled_fixture().await?;
        let _keepalive = {
            let engine = fx.playback.audio_engine();
            let mut engine = engine.lock().await;
            engine.force_live_skip_crossfade_for_test()
        };
        let before = epoch(&fx).await;

        load(
            &fx,
            &streaming(StreamFormat::Opus, StreamMaxBitrate::Kbps128),
        )
        .await;

        let engine = fx.playback.audio_engine();
        let engine = engine.lock().await;
        assert_eq!(engine.next_track_epoch(), before + 1);
        assert_eq!(
            engine.queue_track_source(),
            Some("http://example.test/next"),
            "the skip blend's incoming is still the queue's track"
        );
        Ok(())
    }

    // ── Seeking a transcode by reopening it at an offset ──

    use crate::{
        audio::decoder::tests::{ClockReply, ClockServer, spawn_clock_server},
        types::stream_quality::StreamQuality,
    };

    /// A FLAC queue song, which Opus or MP3 always asks the server to
    /// transcode (its bitrate is unknown).
    fn flac_song(id: &str) -> crate::types::song::Song {
        let mut song = click_song(id);
        song.suffix = Some("flac".to_owned());
        song.path = format!("/music/{id}.flac");
        song.duration = 10;
        song
    }

    /// A controller logged in to `server` under `quality`, on a server that
    /// honours `timeOffset`, its engine on a device-less output, playing
    /// `flac_song("a")`. Keep the mixer source alive.
    async fn playing_clock_fixture(
        server: &ClockServer,
        quality: StreamQuality,
    ) -> Result<(ClickFixture, rodio::mixer::MixerSource)> {
        playing_clock_fixture_with(server, quality, vec![flac_song("a")]).await
    }

    /// [`playing_clock_fixture`] with `songs` queued, the first one playing.
    async fn playing_clock_fixture_with(
        server: &ClockServer,
        quality: StreamQuality,
        songs: Vec<crate::types::song::Song>,
    ) -> Result<(ClickFixture, rodio::mixer::MixerSource)> {
        let (fx, mixer) = clock_fixture(server, quality).await?;
        fx.playback.play_songs_from_index(songs, 0).await?;
        Ok((fx, mixer))
    }

    /// The controller of [`playing_clock_fixture`] with nothing queued or
    /// loaded yet.
    async fn clock_fixture(
        server: &ClockServer,
        quality: StreamQuality,
    ) -> Result<(ClickFixture, rodio::mixer::MixerSource)> {
        let auth = crate::backend::auth::AuthGateway::new()?;
        auth.resume_session(
            server.base.clone(),
            "alice".to_string(),
            "jwt".to_string(),
            "u=alice&s=salt&t=token".to_string(),
        )
        .await?;
        let fx = controller_for(auth, quality).await?;
        let mixer = fx
            .playback
            .audio_engine()
            .lock()
            .await
            .install_detached_output_for_test();
        fx.playback
            .apply_server_extensions(&["formPost".to_owned(), "transcodeOffset".to_owned()])
            .await;
        Ok((fx, mixer))
    }

    const OPUS_128: StreamQuality = StreamQuality {
        format: StreamFormat::Opus,
        max_bitrate: StreamMaxBitrate::Kbps128,
    };

    /// A held seek key repeats ~25 times a second. On a stream that seeks by
    /// reopening, each repeat would be a new transcode on the server, so the
    /// seek waits until the key lets go: nothing goes out while it is held,
    /// the clock shows the target the repeats add up to meanwhile, and one
    /// reopen at that target follows (at most two requests in all).
    #[tokio::test(flavor = "multi_thread")]
    async fn a_held_relative_seek_settles_into_one_reopen_and_shows_the_pending_target()
    -> Result<()> {
        let server = spawn_clock_server(ClockReply::Live).await;
        let (fx, _mixer) = playing_clock_fixture(&server, OPUS_128).await?;
        let opened = server.requests().len();
        let engine = fx.playback.audio_engine();

        let mut landed = Vec::new();
        for _ in 0..8 {
            landed.push(fx.playback.seek_relative(0.5).await?);
            tokio::time::sleep(std::time::Duration::from_millis(40)).await;
        }
        let while_held = server.requests().len() - opened;
        let shown = engine.lock().await.position();
        // Wait for the settle's reopen to reach the server, with a deadline
        // rather than a fixed grace (a loaded machine runs the tracked task
        // late), then give a stray second request time to show.
        let deadline = std::time::Instant::now()
            + crate::audio::engine::SEEK_SETTLE
            + std::time::Duration::from_secs(5);
        while server.requests().len() == opened && std::time::Instant::now() < deadline {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
        let after: Vec<_> = server.requests().into_iter().skip(opened).collect();
        let position = engine.lock().await.position();
        engine.lock().await.stop().await;

        assert_eq!(
            landed,
            [500, 1_000, 1_500, 2_000, 2_500, 3_000, 3_500, 4_000],
            "each repeat adds to the pending target"
        );
        assert_eq!(
            while_held, 0,
            "nothing goes to the server while the key is held"
        );
        assert_eq!(shown, 4_000, "the clock shows the pending target");
        assert!(after.len() <= 2, "{after:?}");
        assert_eq!(
            after.iter().filter(|r| r.time_offset().is_some()).count(),
            1,
            "one reopen: {after:?}"
        );
        assert_eq!(
            after.first().and_then(|r| r.time_offset()).as_deref(),
            Some("4"),
            "{after:?}"
        );
        assert_eq!(position, 4_000);
        Ok(())
    }

    /// The Streaming Quality setting changed mid-song applies from the next
    /// song: a seek that reopens the playing song keeps the params it opened
    /// with.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_mid_song_setting_change_leaves_a_seeks_reopen_on_the_songs_own_params() -> Result<()>
    {
        let server = spawn_clock_server(ClockReply::Live).await;
        let (fx, _mixer) = playing_clock_fixture(&server, OPUS_128).await?;
        {
            let engine_arc = fx.playback.audio_engine();
            let mut engine = engine_arc.lock().await;
            PlaybackController::push_stream_quality(
                &fx.queue,
                &mut engine,
                StreamQuality {
                    format: StreamFormat::Mp3,
                    max_bitrate: StreamMaxBitrate::Kbps192,
                },
            )
            .await;
        }

        fx.playback.seek(3.0).await?;
        let reopen = server.requests().last().cloned();
        fx.playback.audio_engine().lock().await.stop().await;

        let reopen = reopen.expect("a request");
        assert_eq!(reopen.time_offset().as_deref(), Some("3"), "{reopen:?}");
        assert_eq!(
            reopen.param("format").as_deref(),
            Some("opus"),
            "{reopen:?}"
        );
        assert_eq!(
            reopen.param("maxBitRate").as_deref(),
            Some("128"),
            "{reopen:?}"
        );
        Ok(())
    }

    /// The settle task waits until `SEEK_SETTLE` after the LAST repeat, then
    /// runs the seek once; a repeat while it waits only moves the deadline.
    #[tokio::test(start_paused = true)]
    async fn the_seek_settle_runs_once_after_the_last_repeat() {
        let engine = Arc::new(Mutex::new(CustomAudioEngine::new()));
        let started = tokio::time::Instant::now();
        assert!(engine.lock().await.defer_seek(5_000));
        let settle = {
            let engine = engine.clone();
            tokio::spawn(async move { run_seek_settle(&engine).await })
        };

        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
        assert!(!engine.lock().await.defer_seek(8_000), "a repeat moves it");
        let outcome = settle.await.expect("the settle task");
        let elapsed = started.elapsed();
        let left = engine.lock().await.settling_seek_due();

        assert_eq!(
            elapsed,
            std::time::Duration::from_millis(200) + crate::audio::engine::SEEK_SETTLE
        );
        assert_eq!(outcome, Some(crate::audio::engine::SeekOutcome::Settled));
        assert_eq!(left, None, "it ran once");
    }

    /// The id of the song the queue names as current.
    async fn queue_current(fx: &ClickFixture) -> Option<String> {
        let manager = fx.queue.queue_manager();
        let manager = manager.lock().await;
        manager.get_current_song().map(|song| song.id)
    }

    /// Wait (up to 5 s) for the queue to name `id` as current.
    async fn wait_for_current(fx: &ClickFixture, id: &str) -> bool {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while std::time::Instant::now() < deadline {
            if queue_current(fx).await.as_deref() == Some(id) {
                return true;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        false
    }

    /// `songs` queued on a server that sends each as its own file, the first
    /// playing with the second prepared for the gapless join.
    async fn joinable_fixture(
        server: &ClockServer,
        songs: &[&str],
    ) -> Result<(ClickFixture, rodio::mixer::MixerSource)> {
        let songs = songs.iter().map(|id| flac_song(id)).collect();
        let (fx, mixer) =
            playing_clock_fixture_with(server, StreamQuality::default(), songs).await?;
        prepare_next(&fx).await;
        Ok((fx, mixer))
    }

    /// Prepare the queue's next song for the gapless join and wait for it.
    async fn prepare_next(fx: &ClickFixture) {
        assert!(fx.playback.prepare_next_for_gapless().await);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            let engine_arc = fx.playback.audio_engine();
            if engine_arc.lock().await.is_next_track_prepared().await {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "the next song is prepared"
            );
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    }

    /// End the playing song with nothing prepared, as its natural end does.
    async fn end_track(fx: &ClickFixture) {
        fx.playback
            .audio_engine()
            .lock()
            .await
            .end_track_for_test()
            .await;
    }

    /// The next lap signal sent within `wait`, if any.
    async fn next_lap(fx: &mut ClickFixture, wait: std::time::Duration) -> Option<String> {
        let lap = tokio::time::timeout(wait, fx.laps.recv()).await.ok()??;
        assert!(lap.by_itself, "nobody started it");
        Some(lap.song_id)
    }

    /// With the engine lock held, as an action in progress holds it: `action`
    /// queues for the lock, then the playing song's read-ahead reaches its
    /// end and joins the next song, whose completion queues behind `action`.
    /// Returns once both have run.
    async fn overtake_a_gapless_join<F>(fx: &ClickFixture, action: F) -> Result<()>
    where
        F: std::future::Future<Output = Result<()>> + Send + 'static,
    {
        let engine_arc = fx.playback.audio_engine();
        let mut held = engine_arc.lock().await;
        let action = tokio::spawn(action);
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        let before = held.source_generation();
        held.seek(9_500).await;
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while held.source_generation() == before {
            assert!(std::time::Instant::now() < deadline, "the join lands");
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        drop(held);
        action.await??;
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        Ok(())
    }

    /// The Pause command pauses.
    #[tokio::test(flavor = "multi_thread")]
    async fn pause_pauses_the_playing_song() -> Result<()> {
        let server = spawn_clock_server(ClockReply::Raw).await;
        let (fx, _mixer) = playing_clock_fixture(&server, StreamQuality::default()).await?;

        fx.playback.pause().await?;

        let (paused, playing) = {
            let engine = fx.playback.audio_engine();
            let engine = engine.lock().await;
            (engine.immediate_paused(), engine.immediate_playing())
        };
        stop_engine(&fx).await;
        assert!(paused && !playing);
        Ok(())
    }

    /// Removing the playing row while paused loads the row that follows and
    /// leaves it paused: nothing starts to sound.
    #[tokio::test(flavor = "multi_thread")]
    async fn removing_the_paused_song_starts_nothing() -> Result<()> {
        let server = spawn_clock_server(ClockReply::Raw).await;
        let songs = vec![flac_song("a"), flac_song("b")];
        let (fx, _mixer) =
            playing_clock_fixture_with(&server, StreamQuality::default(), songs).await?;
        fx.playback.audio_engine().lock().await.pause();

        fx.playback
            .apply_removal_aftermath(RemovalAftermath::LoadNewCurrent {
                new_song_id: "b".to_owned(),
                new_index: 0,
                resume: false,
            })
            .await?;

        let on = engine_song(&fx).await;
        stop_engine(&fx).await;
        assert_eq!(on, (Some("b".to_owned()), false));
        Ok(())
    }

    /// Previous after a click goes back to the song the click left, not to
    /// the row above the clicked one.
    #[tokio::test(flavor = "multi_thread")]
    async fn previous_after_a_click_goes_back_to_the_song_it_left() -> Result<()> {
        let server = spawn_clock_server(ClockReply::Raw).await;
        let songs = ["a", "b", "c", "d"].map(flac_song).to_vec();
        let (fx, _mixer) =
            playing_clock_fixture_with(&server, StreamQuality::default(), songs).await?;

        fx.playback.play_song_from_queue("d", 3).await?;
        fx.playback.previous().await?;

        let on = engine_song(&fx).await;
        let current = queue_current(&fx).await;
        stop_engine(&fx).await;
        assert_eq!(on, (Some("a".to_owned()), true));
        assert_eq!(current.as_deref(), Some("a"));
        Ok(())
    }

    /// When a song ends by itself the queue view is told to reload: it is
    /// how the window learns which row plays now.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_song_that_ends_reloads_the_queue_view() -> Result<()> {
        let server = spawn_clock_server(ClockReply::Raw).await;
        let songs = vec![flac_song("a"), flac_song("b")];
        let (mut fx, _mixer) =
            playing_clock_fixture_with(&server, StreamQuality::default(), songs).await?;
        while fx.queue_changes.try_recv().is_ok() {}

        end_track(&fx).await;
        let told =
            tokio::time::timeout(std::time::Duration::from_secs(5), fx.queue_changes.recv()).await;
        let current = queue_current(&fx).await;
        stop_engine(&fx).await;

        assert_eq!(told, Ok(Some(())), "the view is told");
        assert_eq!(current.as_deref(), Some("b"), "after the queue moved on");
        Ok(())
    }

    /// A Streaming Quality change that lands while a song's end waits for
    /// the engine is in force for the very next song.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_quality_change_at_a_songs_end_counts_for_the_next_song() -> Result<()> {
        let server = spawn_clock_server(ClockReply::Raw).await;
        let songs = vec![flac_song("a"), flac_song("b")];
        let (fx, _mixer) =
            playing_clock_fixture_with(&server, StreamQuality::default(), songs).await?;

        {
            let engine = fx.playback.audio_engine();
            let mut held = engine.lock().await;
            held.end_track_for_test().await;
            // The completion has read its session and waits for the lock.
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            PlaybackController::push_stream_quality(&fx.queue, &mut held, OPUS_128).await;
        }
        let followed = wait_for_current(&fx, "b").await;
        let source = fx.playback.audio_engine().lock().await.source().to_owned();
        stop_engine(&fx).await;

        assert!(followed);
        assert!(
            source.contains("id=b&format=opus&maxBitRate=128&"),
            "{source}"
        );
        Ok(())
    }

    /// The next song is prepared with the settings that shape its join. Of
    /// one album played through ("Keep Gapless Albums Seamless"): no blend and
    /// no gap. Of another album: a blend snapped to the outgoing song's bars,
    /// the user's gap, and its opening silence trimmed. Either way with its
    /// own ReplayGain.
    #[tokio::test(flavor = "multi_thread")]
    async fn the_next_song_is_prepared_the_way_the_settings_say() -> Result<()> {
        use crate::audio::engine::PreparedTransitionDirectives;
        let gain = crate::types::song::ReplayGain {
            track_gain: Some(-7.5),
            ..Default::default()
        };
        let settings = LivePlayerSettings {
            crossfade_enabled: true,
            crossfade_duration_secs: 5,
            crossfade_min_track_secs: 0,
            crossfade_album_gapless: true,
            crossfade_offset_secs: 2,
            crossfade_bar_snap: true,
            skip_silence: true,
            ..shipped_settings()
        };
        let on_album = |id: &str, album: &str, track: u32| {
            let mut song = flac_song(id);
            song.album_id = Some(album.to_owned());
            song.track = Some(track);
            song.bpm = Some(100);
            song.replay_gain = Some(gain.clone());
            song
        };
        let flows_on = PreparedTransitionDirectives {
            suppress_crossfade: true,
            duration_override_ms: None,
            gap_offset_ms: 0,
        };
        // A bar at 100 BPM lasts 2.4 s, so 5 s snaps to two of them.
        let blends = PreparedTransitionDirectives {
            suppress_crossfade: false,
            duration_override_ms: Some(4_800),
            gap_offset_ms: 2_000,
        };

        for (next_album, expected) in [("x", flows_on), ("y", blends)] {
            for skip_silence in [true, false] {
                let server = spawn_clock_server(ClockReply::Raw).await;
                let songs = vec![on_album("a", "x", 1), on_album("b", next_album, 2)];
                let (fx, _mixer) =
                    playing_clock_fixture_with(&server, StreamQuality::default(), songs).await?;
                let settings = LivePlayerSettings {
                    skip_silence,
                    ..settings.clone()
                };
                load(&fx, &settings).await;

                prepare_next(&fx).await;
                let prepared = fx
                    .playback
                    .audio_engine()
                    .lock()
                    .await
                    .prepared_transition_for_test()
                    .await;
                stop_engine(&fx).await;

                assert_eq!(
                    prepared,
                    Some((expected, skip_silence, Some(gain.clone()))),
                    "next from album {next_album}"
                );
            }
        }
        Ok(())
    }

    /// Whether the engine is free within 300 ms while the server holds back
    /// its answer about song `id`: what the clock, the media keys and every
    /// button wait for.
    async fn engine_is_free_while_opening(
        fx: &ClickFixture,
        server: &ClockServer,
        id: &str,
    ) -> bool {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while !server
            .requests()
            .iter()
            .any(|r| r.param("id").as_deref() == Some(id))
        {
            assert!(std::time::Instant::now() < deadline, "{id} is asked for");
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
        let engine = fx.playback.audio_engine();
        tokio::time::timeout(std::time::Duration::from_millis(300), engine.lock())
            .await
            .is_ok()
    }

    /// The next song is prepared, and a skip under Fade on Skip builds its
    /// song, with the engine free. Opened under its lock, a slow server froze
    /// the window's clock, the media keys and the buttons until it answered.
    #[tokio::test(flavor = "multi_thread")]
    async fn opening_a_song_on_a_slow_server_leaves_the_engine_free() -> Result<()> {
        for skip in [false, true] {
            let server = spawn_clock_server(ClockReply::Raw).await;
            let songs = vec![flac_song("a"), flac_song("b")];
            let (fx, _mixer) =
                playing_clock_fixture_with(&server, StreamQuality::default(), songs).await?;
            load(
                &fx,
                &LivePlayerSettings {
                    fade_on_skip: crate::types::player_settings::FadeOnSkip::Crossfade,
                    crossfade_min_track_secs: 0,
                    ..shipped_settings()
                },
            )
            .await;
            server.set_answer_delay(std::time::Duration::from_millis(1_500));

            let playback = fx.playback.clone();
            let opening = tokio::spawn(async move {
                if skip {
                    playback.next().await.map(|_| ())
                } else {
                    assert!(playback.prepare_next_for_gapless().await);
                    Ok(())
                }
            });
            let free = engine_is_free_while_opening(&fx, &server, "b").await;
            opening.await??;
            stop_engine(&fx).await;

            assert!(free, "skip: {skip}");
        }
        Ok(())
    }

    /// A pause that gets the engine lock between a gapless join and its
    /// completion: the queue moves on to the joined song and stays paused.
    /// The completion once found the engine not playing, loaded the next
    /// song afresh and played it.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_pause_that_overtakes_a_gapless_join_stays_paused() -> Result<()> {
        let server = spawn_clock_server(ClockReply::Raw).await;
        let (fx, _mixer) = joinable_fixture(&server, &["a", "b", "c"]).await?;
        let prepared = opens_of(&server, "b");

        let playback = fx.playback.clone();
        overtake_a_gapless_join(&fx, async move { playback.pause().await }).await?;

        let followed = wait_for_current(&fx, "b").await;
        let paused = paused_not_playing(&fx).await;
        let opened = opens_of(&server, "b");
        stop_engine(&fx).await;
        assert!(followed, "the queue follows the join to b");
        assert!(paused, "the join leaves playback paused");
        assert_eq!(opened, prepared, "b is not loaded a second time");
        Ok(())
    }

    /// How often `server` was asked for the song `id`.
    fn opens_of(server: &ClockServer, id: &str) -> usize {
        let requests = server.requests();
        requests
            .iter()
            .filter(|r| r.param("id").as_deref() == Some(id))
            .count()
    }

    async fn paused_not_playing(fx: &ClickFixture) -> bool {
        let engine_arc = fx.playback.audio_engine();
        let engine = engine_arc.lock().await;
        engine.immediate_paused() && !engine.immediate_playing()
    }

    /// A paused song dragged to its end stays the queue's song: the
    /// read-ahead reaches the end there and then, and joining the next song
    /// moved the queue under the pause, so a drag back moved the next song.
    /// Play is what goes on: from the place dragged back to, or through the
    /// join, with the song that was prepared.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_paused_song_dragged_to_its_end_stays_the_playing_one() -> Result<()> {
        use crate::types::queue::RepeatMode;
        let settle = || tokio::time::sleep(std::time::Duration::from_millis(300));
        for (songs, repeat, next) in [
            (vec!["a", "b"], RepeatMode::None, Some("b")),
            (vec!["a", "b"], RepeatMode::Track, Some("a")),
            (vec!["a"], RepeatMode::None, None),
        ] {
            for end in [9.5, 10.0] {
                let case = format!("{songs:?} {repeat:?} to {end}");
                let server = spawn_clock_server(ClockReply::Raw).await;
                let queued = songs.iter().map(|id| flac_song(id)).collect();
                let (mut fx, _mixer) =
                    playing_clock_fixture_with(&server, StreamQuality::default(), queued).await?;
                fx.playback.set_repeat_mode(repeat).await;
                if next.is_some() {
                    prepare_next(&fx).await;
                }
                let opened = next.map(|id| opens_of(&server, id));
                fx.playback.pause().await?;
                let playing = fx.playback.audio_engine().lock().await.source_generation();

                fx.playback.seek(end).await?;
                settle().await;
                let joined = fx.playback.audio_engine().lock().await.source_generation() != playing;
                assert!(!joined, "{case}: no join under the pause");
                assert_eq!(queue_current(&fx).await.as_deref(), Some("a"), "{case}");
                fx.playback.seek(2.0).await?;
                settle().await;
                let place = fx.playback.audio_engine().lock().await.position();
                assert_eq!(place, 2_000, "{case}: back in the same song");
                assert_eq!(queue_current(&fx).await.as_deref(), Some("a"), "{case}");
                assert!(paused_not_playing(&fx).await, "{case}: still paused");
                assert_eq!(fx.laps.try_recv().ok(), None, "{case}: no lap");
                assert_eq!(fx.playback.went_on_epoch(), 0, "{case}: nor an end");

                if let Some(next) = next
                    && end < 10.0
                {
                    fx.playback.seek(end).await?;
                    settle().await;
                    fx.playback.play().await?;
                    assert!(wait_for_current(&fx, next).await, "{case}: Play joins");
                    settle().await;
                    let lap = fx.laps.try_recv().ok();
                    assert_eq!(lap.is_some(), repeat == RepeatMode::Track, "{case}");
                    assert_eq!(fx.playback.went_on_epoch(), 1, "{case}: a join ends it");
                    assert_eq!(fx.playback.last_cut_end(), 0, "{case}: at its end");
                    let asked = Some(opens_of(&server, next));
                    // The seeks read "a" again, which is its own next song
                    // under repeat-one.
                    assert!(next == "a" || asked == opened, "{case}: not loaded again");
                }
                stop_engine(&fx).await;
            }
        }
        Ok(())
    }

    /// A click that gets the engine lock between a gapless join and its
    /// completion plays the clicked song, and the queue stays on it. The
    /// completion once moved the queue one song past the click.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_click_that_overtakes_a_gapless_join_keeps_the_queue_on_the_clicked_song()
    -> Result<()> {
        let server = spawn_clock_server(ClockReply::Raw).await;
        let (fx, _mixer) = joinable_fixture(&server, &["a", "b", "c", "d"]).await?;

        let playback = fx.playback.clone();
        overtake_a_gapless_join(
            &fx,
            async move { playback.play_song_from_queue("c", 2).await },
        )
        .await?;

        let source = fx.playback.audio_engine().lock().await.source().to_owned();
        fx.playback.audio_engine().lock().await.stop().await;
        assert_eq!(queue_current(&fx).await.as_deref(), Some("c"));
        assert!(
            source.contains("id=c&"),
            "the engine plays the click: {source}"
        );
        Ok(())
    }

    /// A Stop that gets the engine lock between a gapless join and its
    /// completion stays stopped. The completion once found the engine not
    /// playing, loaded the next song and played it.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_stop_that_overtakes_a_gapless_join_stays_stopped() -> Result<()> {
        let server = spawn_clock_server(ClockReply::Raw).await;
        let (fx, _mixer) = joinable_fixture(&server, &["a", "b", "c"]).await?;

        let playback = fx.playback.clone();
        overtake_a_gapless_join(&fx, async move { playback.stop().await }).await?;

        let engine_arc = fx.playback.audio_engine();
        let engine = engine_arc.lock().await;
        assert!(
            !engine.playing() && !engine.immediate_paused(),
            "the engine stays stopped"
        );
        Ok(())
    }

    /// Repeat-one prepares the same song as its own next track, so a lap
    /// joins gaplessly like any song change. The lap signal once came from
    /// the engine's stop-and-reload path alone, so a joined lap sent none:
    /// the scrobbler never heard that a new play began, and every joined
    /// lap went uncounted.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_repeat_one_lap_joined_gaplessly_signals_a_lap() -> Result<()> {
        let server = spawn_clock_server(ClockReply::Raw).await;
        let songs = vec![flac_song("a"), flac_song("b")];
        let (mut fx, _mixer) =
            playing_clock_fixture_with(&server, StreamQuality::default(), songs).await?;
        fx.playback
            .set_repeat_mode(crate::types::queue::RepeatMode::Track)
            .await;
        prepare_next(&fx).await;
        let before = fx.playback.audio_engine().lock().await.source_generation();

        fx.playback.seek(9.5).await?;
        let lap = next_lap(&mut fx, std::time::Duration::from_secs(5)).await;
        let joined = fx.playback.audio_engine().lock().await.source_generation() != before;
        let current = queue_current(&fx).await;
        fx.playback.audio_engine().lock().await.stop().await;

        assert!(joined, "the lap joins gaplessly");
        assert_eq!(current.as_deref(), Some("a"), "the queue stays on the song");
        assert_eq!(lap.as_deref(), Some("a"), "the join is signalled as a lap");
        Ok(())
    }

    /// A repeat-one lap that was not prepared stops and loads the song
    /// again: a lap all the same.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_repeat_one_lap_loaded_afresh_signals_a_lap() -> Result<()> {
        let server = spawn_clock_server(ClockReply::Raw).await;
        let songs = vec![flac_song("a"), flac_song("b")];
        let (mut fx, _mixer) =
            playing_clock_fixture_with(&server, StreamQuality::default(), songs).await?;
        fx.playback
            .set_repeat_mode(crate::types::queue::RepeatMode::Track)
            .await;

        end_track(&fx).await;
        let lap = next_lap(&mut fx, std::time::Duration::from_secs(5)).await;
        fx.playback.audio_engine().lock().await.stop().await;

        assert_eq!(lap.as_deref(), Some("a"));
        Ok(())
    }

    /// The song's bytes end in the middle, the next lap joined or loaded again:
    /// the lap says that it was cut short, and so does the count.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_lap_cut_short_says_so_joined_or_loaded_afresh() -> Result<()> {
        for joined in [true, false] {
            let server = spawn_clock_server(ClockReply::Raw).await;
            // Five of its ten seconds, in the WAV's 192,000 bytes each.
            server.cut_the_file_at(5 * 192_000);
            let songs = vec![flac_song("a"), flac_song("b")];
            let (mut fx, _mixer) =
                playing_clock_fixture_with(&server, StreamQuality::default(), songs).await?;
            fx.playback
                .set_repeat_mode(crate::types::queue::RepeatMode::Track)
                .await;
            if joined {
                prepare_next(&fx).await;
                fx.playback.seek(4.5).await?;
            } else {
                let engine = fx.playback.audio_engine();
                engine.lock().await.set_cut_short_for_test();
                end_track(&fx).await;
            }
            let lap = tokio::time::timeout(std::time::Duration::from_secs(5), fx.laps.recv());
            let lap = lap.await.ok().flatten();
            let ends = (fx.playback.went_on_epoch(), fx.playback.last_cut_end());
            fx.playback.audio_engine().lock().await.stop().await;

            let lap = lap.expect("a lap");
            assert!(lap.by_itself && lap.cut_short, "joined: {joined}");
            assert_eq!(ends, (1, 1), "joined: {joined}");
        }
        Ok(())
    }

    /// A song that ends with nothing prepared (the prep was slow, or a queue
    /// edit threw it away) stops and the next song is loaded. That is a song
    /// change, not a lap: the engine once called every such end a loop, and
    /// the signal went out under the NEXT song's id, where the scrobbler
    /// took the finished song's seconds for it.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_song_that_ends_unprepared_is_no_lap_of_the_next_song() -> Result<()> {
        let server = spawn_clock_server(ClockReply::Raw).await;
        let songs = vec![flac_song("a"), flac_song("b")];
        let (mut fx, _mixer) =
            playing_clock_fixture_with(&server, StreamQuality::default(), songs).await?;
        let mut status = fx
            .tasks
            .take_status_receiver()
            .ok_or_else(|| anyhow::anyhow!("status receiver already taken"))?;

        end_track(&fx).await;
        // The signal, if any, is the completion task's last step: wait for
        // the task itself, so a slow load cannot hide a late one.
        let deadline = std::time::Duration::from_secs(5);
        let mut completed = false;
        while let Ok(Some((handle, state))) = tokio::time::timeout(deadline, status.recv()).await {
            if handle.name.starts_with("track_completion")
                && state == crate::services::task_manager::TaskStatus::Completed
            {
                completed = true;
                break;
            }
        }
        let current = queue_current(&fx).await;
        let lap = fx.laps.try_recv().ok();
        fx.playback.audio_engine().lock().await.stop().await;

        assert!(completed, "the completion ran to its end");
        assert_eq!(current.as_deref(), Some("b"), "the queue moves on to b");
        assert_eq!(lap, None, "a song change signals no lap");
        assert_eq!(fx.playback.went_on_epoch(), 1, "a ended by itself");
        assert_eq!(fx.playback.last_cut_end(), 0, "and whole");
        Ok(())
    }

    /// A click that gets the engine lock between a repeat-one lap's join and
    /// its completion plays the clicked song: the completion is overtaken
    /// and signals no lap of a song that is no longer playing.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_click_that_overtakes_a_repeat_one_lap_signals_no_lap() -> Result<()> {
        let server = spawn_clock_server(ClockReply::Raw).await;
        let songs = vec![flac_song("a"), flac_song("b")];
        let (mut fx, _mixer) =
            playing_clock_fixture_with(&server, StreamQuality::default(), songs).await?;
        fx.playback
            .set_repeat_mode(crate::types::queue::RepeatMode::Track)
            .await;
        prepare_next(&fx).await;

        let playback = fx.playback.clone();
        overtake_a_gapless_join(
            &fx,
            async move { playback.play_song_from_queue("b", 1).await },
        )
        .await?;
        let lap = fx.laps.try_recv().ok();
        let current = queue_current(&fx).await;
        fx.playback.audio_engine().lock().await.stop().await;

        assert_eq!(current.as_deref(), Some("b"), "the click stands");
        assert_eq!(lap, None, "the overtaken lap is not signalled");
        assert_eq!(fx.playback.went_on_epoch(), 0, "the click ended it");
        Ok(())
    }

    // ── The same song started again by hand ──
    //
    // No track ends in these, so no lap is decided: the controller says so
    // from the paths that start a song.

    /// The signal the controller has sent by now, if any. The user-driven
    /// paths send theirs before they return.
    fn started_again(fx: &mut ClickFixture) -> Option<String> {
        let again = fx.laps.try_recv().ok()?;
        assert!(!again.by_itself, "no track ended");
        Some(again.song_id)
    }

    async fn stop_engine(fx: &ClickFixture) {
        fx.playback.audio_engine().lock().await.stop().await;
    }

    /// Stop, then Play: the engine still holds the song and starts it from
    /// its top. The UI tracks the same song before and after, so without
    /// the word the replay was never announced or scrobbled.
    #[tokio::test(flavor = "multi_thread")]
    async fn play_after_stop_signals_the_song_started_again() -> Result<()> {
        let server = spawn_clock_server(ClockReply::Raw).await;
        let (mut fx, _mixer) = playing_clock_fixture(&server, StreamQuality::default()).await?;

        fx.playback.stop().await?;
        fx.playback.play_pause().await?;
        let first = started_again(&mut fx);
        fx.playback.stop().await?;
        fx.playback.play().await?;
        let second = started_again(&mut fx);
        stop_engine(&fx).await;

        assert_eq!(first.as_deref(), Some("a"), "Play/Pause from stopped");
        assert_eq!(second.as_deref(), Some("a"), "Play from stopped");
        Ok(())
    }

    /// A resume from pause carries the same play on, and a Play on a
    /// playing engine does nothing.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_resume_from_pause_signals_nothing() -> Result<()> {
        let server = spawn_clock_server(ClockReply::Raw).await;
        let (mut fx, _mixer) = playing_clock_fixture(&server, StreamQuality::default()).await?;

        fx.playback.pause().await?;
        fx.playback.play_pause().await?;
        fx.playback.pause().await?;
        fx.playback.play().await?;
        fx.playback.play().await?;
        let signal = started_again(&mut fx);
        stop_engine(&fx).await;

        assert_eq!(signal, None);
        Ok(())
    }

    /// The playing row clicked again loads the song from its top: a new
    /// play of it. A click on another song is a song change, which the UI
    /// sees for itself.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_click_on_the_playing_song_signals_it_started_again() -> Result<()> {
        let server = spawn_clock_server(ClockReply::Raw).await;
        let songs = vec![flac_song("a"), flac_song("b")];
        let (mut fx, _mixer) =
            playing_clock_fixture_with(&server, StreamQuality::default(), songs).await?;
        assert_eq!(
            started_again(&mut fx),
            None,
            "the first play of a session's first song is no restart"
        );

        fx.playback.play_song_from_queue("a", 0).await?;
        let same = started_again(&mut fx);
        fx.playback.play_song_from_queue("b", 1).await?;
        let other = started_again(&mut fx);
        stop_engine(&fx).await;

        assert_eq!(same.as_deref(), Some("a"));
        assert_eq!(other, None, "a song change signals nothing");
        Ok(())
    }

    /// The same song played as a new queue (its album played again from a
    /// library view) starts it again too.
    #[tokio::test(flavor = "multi_thread")]
    async fn the_playing_song_played_as_a_new_queue_signals_it_started_again() -> Result<()> {
        let server = spawn_clock_server(ClockReply::Raw).await;
        let (mut fx, _mixer) = playing_clock_fixture(&server, StreamQuality::default()).await?;

        fx.playback
            .play_songs_from_index(vec![flac_song("a"), flac_song("b")], 0)
            .await?;
        let signal = started_again(&mut fx);
        stop_engine(&fx).await;

        assert_eq!(signal.as_deref(), Some("a"));
        Ok(())
    }

    /// Next around a one-song queue under Repeat lands on the song it left.
    /// With another song to go to, it is a song change.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_skip_onto_the_song_it_left_signals_it_started_again() -> Result<()> {
        let server = spawn_clock_server(ClockReply::Raw).await;
        let (mut fx, _mixer) = playing_clock_fixture(&server, StreamQuality::default()).await?;
        fx.playback
            .set_repeat_mode(crate::types::queue::RepeatMode::Playlist)
            .await;

        assert!(
            fx.playback.next().await?,
            "the queue wraps onto its one song"
        );
        let wrapped = started_again(&mut fx);
        stop_engine(&fx).await;
        assert_eq!(wrapped.as_deref(), Some("a"));

        let songs = vec![flac_song("a"), flac_song("b")];
        let (mut fx, _mixer) =
            playing_clock_fixture_with(&server, StreamQuality::default(), songs).await?;
        assert!(fx.playback.next().await?);
        let advanced = started_again(&mut fx);
        fx.playback.previous().await?;
        let stepped_back = started_again(&mut fx);
        stop_engine(&fx).await;
        assert_eq!(advanced, None, "a to b is a song change");
        assert_eq!(stepped_back, None, "and so is b back to a");
        Ok(())
    }

    /// The playing song clicked again under Fade on Skip = Crossfade takes
    /// the click's blend route, which names the song before the blend is
    /// built: the same word from there.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_crossfaded_click_on_the_playing_song_signals_it_started_again() -> Result<()> {
        let mut fx = click_fixture().await?;
        let _ = fx
            .queue
            .set_queue(vec![click_song("a"), click_song("b")], Some(0))
            .await;
        fx.playback.resync_navigator_with_queue().await;
        {
            let engine_arc = fx.playback.audio_engine();
            let mut e = engine_arc.lock().await;
            e.force_playing_for_test();
            e.set_skip_fade(crate::types::player_settings::FadeOnSkip::Crossfade, 2);
        }

        // The blend's decoder cannot be built (no server): the click still
        // names its song first.
        let _ = fx.playback.play_song_from_queue("a", 0).await;
        let same = started_again(&mut fx);
        let _ = fx.playback.play_song_from_queue("b", 1).await;
        let other = started_again(&mut fx);

        assert_eq!(same.as_deref(), Some("a"));
        assert_eq!(other, None, "a song change signals nothing");
        Ok(())
    }

    /// A pulled queue that names the playing song resumes it at the saved
    /// position: the play it was pulled from carries on, playing or cued.
    /// Cued at its top, the Play that starts it is its start.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_song_resumed_at_a_pulled_position_is_no_new_play() -> Result<()> {
        let server = spawn_clock_server(ClockReply::Raw).await;
        let (mut fx, _mixer) = playing_clock_fixture(&server, StreamQuality::default()).await?;

        fx.playback.cue_pulled_queue("a", 4_000, true).await?;
        let pulled_playing = started_again(&mut fx);
        fx.playback.stop().await?;
        fx.playback.cue_pulled_queue("a", 4_000, false).await?;
        let cued = started_again(&mut fx);
        fx.playback.play_pause().await?;
        let cued_then_played = started_again(&mut fx);
        fx.playback.stop().await?;
        fx.playback.cue_pulled_queue("a", 0, false).await?;
        let cued_at_the_top = started_again(&mut fx);
        fx.playback.play_pause().await?;
        let played_from_the_top = started_again(&mut fx);
        stop_engine(&fx).await;

        assert_eq!(pulled_playing, None, "resumed at 0:04 while playing");
        assert_eq!(cued, None, "a cue plays nothing");
        assert_eq!(cued_then_played, None, "Play resumes it at 0:04");
        assert_eq!(cued_at_the_top, None, "a cue plays nothing");
        assert_eq!(played_from_the_top.as_deref(), Some("a"));
        Ok(())
    }

    /// A launch restores the queue and names its song on the navigator with
    /// nothing loaded, and the UI's scrobbler is seeded with the same song.
    /// The first Play is that song's first play: it is signalled, or the
    /// song is never announced as playing.
    #[tokio::test(flavor = "multi_thread")]
    async fn the_first_play_of_a_restored_song_is_signalled() -> Result<()> {
        let server = spawn_clock_server(ClockReply::Raw).await;
        let (mut fx, _mixer) = clock_fixture(&server, StreamQuality::default()).await?;
        let _ = fx
            .queue
            .set_queue(vec![flac_song("a"), flac_song("b")], Some(0))
            .await;
        fx.playback.resync_navigator_with_queue().await;

        fx.playback.play_pause().await?;
        let signal = started_again(&mut fx);
        stop_engine(&fx).await;

        assert_eq!(signal.as_deref(), Some("a"));
        Ok(())
    }

    /// The same song queued twice in a row: the second row starts the same
    /// song again, which the UI cannot see as a song change, so it is
    /// signalled as a lap.
    #[tokio::test(flavor = "multi_thread")]
    async fn the_same_song_on_the_next_row_signals_a_lap() -> Result<()> {
        let server = spawn_clock_server(ClockReply::Raw).await;
        let songs = vec![flac_song("a"), flac_song("a")];
        let (mut fx, _mixer) =
            playing_clock_fixture_with(&server, StreamQuality::default(), songs).await?;

        end_track(&fx).await;
        let lap = next_lap(&mut fx, std::time::Duration::from_secs(5)).await;
        let row = fx.queue.queue_manager().lock().await.current_index();
        fx.playback.audio_engine().lock().await.stop().await;

        assert_eq!(row, Some(1), "the queue moves to the second row");
        assert_eq!(lap.as_deref(), Some("a"));
        Ok(())
    }

    /// A seek past the song's end ends it at once, and the completion then
    /// loads the next song itself. A gapless prep started meanwhile (the UI
    /// asks for one as soon as its clock reads past 80 %) only races that
    /// load: the completion's stop throws it away, after the server already
    /// started its transcode. So none is started once the track has ended.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_seek_past_the_end_prepares_no_next_track() -> Result<()> {
        let server = spawn_clock_server(ClockReply::Live).await;
        let (fx, _mixer) =
            playing_clock_fixture_with(&server, OPUS_128, vec![flac_song("a"), flac_song("b")])
                .await?;
        server.set_reply(ClockReply::PastEndOgg);

        fx.playback.seek(9.6).await?;
        let prepared = fx.playback.prepare_next_for_gapless().await;
        server.set_reply(ClockReply::Live);
        let opens_of_b = || {
            server
                .requests()
                .iter()
                .filter(|r| r.param("id").as_deref() == Some("b"))
                .count()
        };
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while opens_of_b() == 0 && std::time::Instant::now() < deadline {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        let opened = opens_of_b();
        fx.playback.audio_engine().lock().await.stop().await;

        assert!(!prepared, "no prep once the track has ended");
        assert_eq!(opened, 1, "the next song opens once, by the completion");
        Ok(())
    }

    // =========================================================================
    // A seek to the song's end, in a file the server sends whole
    // =========================================================================

    /// `songs` queued as FLAC files, whose reader refuses a seek to the last
    /// frame, the first one playing from 4 s.
    async fn flac_fixture(
        server: &ClockServer,
        songs: &[&str],
    ) -> Result<(ClickFixture, rodio::mixer::MixerSource)> {
        let songs = songs.iter().map(|id| flac_song(id)).collect();
        let (fx, mixer) =
            playing_clock_fixture_with(server, StreamQuality::default(), songs).await?;
        assert_eq!(fx.playback.seek(4.0).await?, 4_000);
        Ok((fx, mixer))
    }

    /// Follow the clock until the queue names `id` (up to 5 s), then 300 ms
    /// more: every place it read, and whether the queue got there.
    async fn follow_to(fx: &ClickFixture, id: &str) -> (Vec<u64>, bool) {
        let mut read = Vec::new();
        let mut arrived = None;
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while std::time::Instant::now() < deadline {
            read.push(fx.playback.audio_engine().lock().await.position());
            if queue_current(fx).await.as_deref() == Some(id) {
                let at = *arrived.get_or_insert_with(std::time::Instant::now);
                if at.elapsed() > std::time::Duration::from_millis(300) {
                    break;
                }
            }
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
        read.dedup();
        (read, arrived.is_some())
    }

    /// The song the engine is on, by its stream URL, and whether it plays.
    async fn engine_song(fx: &ClickFixture) -> (Option<String>, bool) {
        let engine_arc = fx.playback.audio_engine();
        let engine = engine_arc.lock().await;
        let id = reqwest::Url::parse(engine.source()).ok().and_then(|url| {
            url.query_pairs()
                .find(|(key, _)| key == "id")
                .map(|(_, id)| id.into_owned())
        });
        (id, engine.immediate_playing())
    }

    /// [`engine_song`] once it has settled. A song that plays on carries no
    /// mark of an end a seek reached: left over, it would have every later
    /// seek to the end ignored.
    async fn settled_song(fx: &ClickFixture) -> (Option<String>, bool) {
        let ended = fx
            .playback
            .audio_engine()
            .lock()
            .await
            .track_ended_by_seek();
        assert!(!ended, "the mark of an end is gone");
        engine_song(fx).await
    }

    /// A drag to the very end ends the song there: the clock reads the end,
    /// then the next song's start, and never the place the drag left. The
    /// FLAC reader refuses a target at its last frame, and the song once
    /// went on from the old place until the buffered second of it ran out.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_seek_to_the_end_goes_on_to_the_next_song() -> Result<()> {
        for prepared in [true, false] {
            let server = spawn_clock_server(ClockReply::Flac).await;
            let (fx, _mixer) = flac_fixture(&server, &["a", "b", "c"]).await?;
            if prepared {
                prepare_next(&fx).await;
            }

            let landed = fx.playback.seek(10.0).await?;
            let (read, followed) = follow_to(&fx, "b").await;
            let current = queue_current(&fx).await;
            let on = settled_song(&fx).await;
            stop_engine(&fx).await;

            let the_end_or_the_next_start = |ms: &u64| [10_000, 0].contains(ms);
            assert!(
                the_end_or_the_next_start(&landed),
                "prepared {prepared}: landed at {landed}"
            );
            assert!(
                read.iter().all(the_end_or_the_next_start),
                "prepared {prepared}: {read:?}"
            );
            assert!(followed, "prepared {prepared}: the queue moves on");
            assert_eq!(current.as_deref(), Some("b"), "prepared {prepared}: once");
            assert_eq!(on, (Some("b".to_owned()), true), "prepared {prepared}");
        }
        Ok(())
    }

    /// Repeat One: a seek to the end starts one new lap of the song.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_seek_to_the_end_under_repeat_one_is_one_lap() -> Result<()> {
        for prepared in [true, false] {
            let server = spawn_clock_server(ClockReply::Flac).await;
            let (mut fx, _mixer) = flac_fixture(&server, &["a", "b"]).await?;
            fx.playback
                .set_repeat_mode(crate::types::queue::RepeatMode::Track)
                .await;
            if prepared {
                prepare_next(&fx).await;
            }

            fx.playback.seek(10.0).await?;
            // The old place's buffered second would delay the lap, not lose
            // it: a short wait tells the two apart.
            let lap = next_lap(&mut fx, std::time::Duration::from_secs(2)).await;
            let again = next_lap(&mut fx, std::time::Duration::from_millis(400)).await;
            let current = queue_current(&fx).await;
            let on = settled_song(&fx).await;
            stop_engine(&fx).await;

            assert_eq!(lap.as_deref(), Some("a"), "prepared {prepared}");
            assert_eq!(again, None, "prepared {prepared}: one lap");
            assert_eq!(current.as_deref(), Some("a"), "prepared {prepared}");
            assert_eq!(on, (Some("a".to_owned()), true), "prepared {prepared}");
        }
        Ok(())
    }

    /// Consume: the song a seek ended leaves the queue, and only that one.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_seek_to_the_end_consumes_the_one_song() -> Result<()> {
        for prepared in [true, false] {
            let server = spawn_clock_server(ClockReply::Flac).await;
            let (fx, _mixer) = flac_fixture(&server, &["a", "b", "c"]).await?;
            assert!(fx.playback.toggle_consume().await);
            if prepared {
                prepare_next(&fx).await;
            }

            fx.playback.seek(10.0).await?;
            let (_, followed) = follow_to(&fx, "b").await;
            let current = queue_current(&fx).await;
            let left = {
                let manager = fx.queue.queue_manager();
                let manager = manager.lock().await;
                let rows = &manager.get_queue().rows;
                rows.iter()
                    .map(|row| row.song_id.clone())
                    .collect::<Vec<_>>()
            };
            stop_engine(&fx).await;

            assert!(followed, "prepared {prepared}: the queue moves on");
            assert_eq!(current.as_deref(), Some("b"), "prepared {prepared}");
            assert_eq!(left, ["b", "c"], "prepared {prepared}");
        }
        Ok(())
    }

    /// The last song, with nothing after it, stops as at its natural end:
    /// the engine stopped, its clock at 0, the queue where it was.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_seek_to_the_end_of_the_last_song_stops() -> Result<()> {
        let server = spawn_clock_server(ClockReply::Flac).await;
        let (fx, _mixer) = flac_fixture(&server, &["a"]).await?;
        let (natural, _natural_mixer) = flac_fixture(&server, &["a"]).await?;

        let landed = fx.playback.seek(10.0).await?;
        end_track(&natural).await;
        let mut ends = Vec::new();
        for fixture in [&fx, &natural] {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
            while engine_song(fixture).await.1 && std::time::Instant::now() < deadline {
                tokio::time::sleep(std::time::Duration::from_millis(5)).await;
            }
            tokio::time::sleep(std::time::Duration::from_millis(300)).await;
            let engine_arc = fixture.playback.audio_engine();
            let engine = engine_arc.lock().await;
            ends.push((
                engine.playing(),
                engine.immediate_paused(),
                engine.position(),
                fixture.queue.queue_manager().lock().await.current_index(),
            ));
        }

        assert!([10_000, 0].contains(&landed), "landed at {landed}");
        assert_eq!(ends[0], ends[1], "as at its natural end");
        assert_eq!((ends[0].0, ends[0].1, ends[0].2), (false, false, 0));
        Ok(())
    }

    /// Paused at the drag: playback stays paused at the end, on the same
    /// song, for as long as it is left there. Play then goes on to the next
    /// one from its start.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_paused_seek_to_the_end_waits_there_for_play() -> Result<()> {
        for prepared in [true, false] {
            let server = spawn_clock_server(ClockReply::Flac).await;
            let (fx, _mixer) = flac_fixture(&server, &["a", "b", "c"]).await?;
            if prepared {
                prepare_next(&fx).await;
            }
            fx.playback.play_pause().await?;

            let landed = fx.playback.seek(10.0).await?;
            tokio::time::sleep(std::time::Duration::from_millis(300)).await;
            let waiting = {
                let engine_arc = fx.playback.audio_engine();
                let engine = engine_arc.lock().await;
                (engine.immediate_paused(), engine.position())
            };
            let current = queue_current(&fx).await;
            fx.playback.play_pause().await?;
            let (read, followed) = follow_to(&fx, "b").await;
            let after = queue_current(&fx).await;
            let on = settled_song(&fx).await;
            stop_engine(&fx).await;

            assert_eq!(landed, 10_000, "prepared {prepared}");
            assert_eq!(waiting, (true, 10_000), "prepared {prepared}: still paused");
            assert_eq!(current.as_deref(), Some("a"), "prepared {prepared}");
            assert!(followed, "prepared {prepared}: Play goes on");
            assert!(
                read.iter().all(|ms| [10_000, 0].contains(ms)),
                "prepared {prepared}: {read:?}"
            );
            assert_eq!(after.as_deref(), Some("b"), "prepared {prepared}: once");
            assert_eq!(on, (Some("b".to_owned()), true), "prepared {prepared}");
        }
        Ok(())
    }

    /// Seek Forward held into the end: the song ends once, and the repeats
    /// that come before the next one plays leave the ended song alone.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_held_seek_forward_ends_the_song_once() -> Result<()> {
        for prepared in [true, false] {
            let server = spawn_clock_server(ClockReply::Flac).await;
            let (fx, _mixer) = flac_fixture(&server, &["a", "b", "c"]).await?;
            if prepared {
                prepare_next(&fx).await;
            }

            // From 4 s over the end in one step: from any nearer, the decode
            // loop can have read the rest and joined the next song by itself.
            let mut landed = vec![fx.playback.seek_relative(7.0).await?];
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
            while queue_current(&fx).await.as_deref() == Some("a")
                && std::time::Instant::now() < deadline
            {
                landed.push(fx.playback.seek_relative(1.0).await?);
                tokio::time::sleep(std::time::Duration::from_millis(5)).await;
            }
            tokio::time::sleep(std::time::Duration::from_millis(300)).await;
            let current = queue_current(&fx).await;
            let on = settled_song(&fx).await;
            stop_engine(&fx).await;

            // The end. With the next song prepared the decode loop can have
            // joined it before the seek read back where it landed, at its start.
            assert!(
                landed[0] == 10_000 || (prepared && landed[0] == 0),
                "prepared {prepared}: {landed:?}"
            );
            assert_eq!(current.as_deref(), Some("b"), "prepared {prepared}");
            assert_eq!(on, (Some("b".to_owned()), true), "prepared {prepared}");
        }
        Ok(())
    }

    /// The read-ahead has joined the next song, and the queue has yet to hear
    /// of it, when a seek to the playing song's end gets the engine: that
    /// song is over, and the end the seek would find is the next one's.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_seek_to_the_end_after_the_join_ends_nothing_more() -> Result<()> {
        let server = spawn_clock_server(ClockReply::Flac).await;
        let (fx, _mixer) = flac_fixture(&server, &["a", "b", "c"]).await?;
        prepare_next(&fx).await;
        {
            let engine_arc = fx.playback.audio_engine();
            let mut engine = engine_arc.lock().await;
            let before = engine.source_generation();
            engine.seek(9_500).await;
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
            while engine.source_generation() == before {
                assert!(std::time::Instant::now() < deadline, "the join lands");
                tokio::time::sleep(std::time::Duration::from_millis(5)).await;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            engine.seek(10_000).await;
        }

        let (_, followed) = follow_to(&fx, "b").await;
        let current = queue_current(&fx).await;
        let on = settled_song(&fx).await;
        stop_engine(&fx).await;

        assert!(followed, "the queue follows the join");
        assert_eq!(current.as_deref(), Some("b"), "and stays there");
        assert_eq!(on, (Some("b".to_owned()), true));
        Ok(())
    }

    /// A seek back right after the seek to the end, before the next song
    /// starts, plays the song on from there. The render thread has already
    /// said that the song is over by then, and that word waits behind the
    /// seek for the engine's lock: it is about the end the seek left.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_seek_back_from_the_end_plays_on_from_there() -> Result<()> {
        for prepared in [true, false] {
            let server = spawn_clock_server(ClockReply::Flac).await;
            let (fx, _mixer) = flac_fixture(&server, &["a", "b", "c"]).await?;
            {
                // A blend of the prepared song keeps the decode loop from
                // joining it at once, and a stray end signal would start it.
                let engine_arc = fx.playback.audio_engine();
                let mut engine = engine_arc.lock().await;
                engine.set_crossfade_duration(3);
                engine.set_crossfade_enabled(prepared).await;
            }
            if prepared {
                server.set_reply(ClockReply::Raw44k);
                prepare_next(&fx).await;
                server.set_reply(ClockReply::Flac);
            }

            let (at_the_end, back) = {
                let engine_arc = fx.playback.audio_engine();
                let mut engine = engine_arc.lock().await;
                engine.seek(10_000).await;
                let at_the_end = engine.position();
                // The decode loop finds the end and the render thread
                // signals it, while the lock is held.
                tokio::time::sleep(std::time::Duration::from_millis(150)).await;
                engine.seek(2_000).await;
                (at_the_end, engine.position())
            };
            tokio::time::sleep(std::time::Duration::from_millis(400)).await;
            let (position, blending) = {
                let engine_arc = fx.playback.audio_engine();
                let engine = engine_arc.lock().await;
                (engine.position(), engine.crossfade_live_for_test())
            };
            let current = queue_current(&fx).await;
            let on = settled_song(&fx).await;
            stop_engine(&fx).await;

            assert_eq!((at_the_end, back), (10_000, 2_000), "prepared {prepared}");
            assert_eq!(position, 2_000, "prepared {prepared}: nothing played yet");
            assert!(!blending, "prepared {prepared}: no blend from the old end");
            assert_eq!(current.as_deref(), Some("a"), "prepared {prepared}");
            assert_eq!(on, (Some("a".to_owned()), true), "prepared {prepared}");
        }
        Ok(())
    }

    /// The server's length can be short of the file, and the song then plays
    /// on past it. A step back there lands at that length at the latest,
    /// which for a drag is the song's end: the step ended the song.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_step_back_past_a_short_length_does_not_end_the_song() -> Result<()> {
        for reply in [ClockReply::Raw, ClockReply::Flac] {
            let server = spawn_clock_server(reply).await;
            let mut songs = vec![flac_song("a"), flac_song("b")];
            songs[0].duration = 5;
            let (fx, mut mixer) =
                playing_clock_fixture_with(&server, StreamQuality::default(), songs).await?;
            let engine_arc = fx.playback.audio_engine();
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
            while engine_arc.lock().await.position() < 7_000 {
                assert!(std::time::Instant::now() < deadline, "{reply:?} plays on");
                for _ in 0..50 * 96 {
                    mixer.next();
                }
                tokio::time::sleep(std::time::Duration::from_millis(5)).await;
            }
            assert_eq!(engine_arc.lock().await.duration(), 5_000, "precondition");

            let landed = fx.playback.seek_relative(-1.0).await?;
            tokio::time::sleep(std::time::Duration::from_millis(400)).await;
            let current = queue_current(&fx).await;
            let on = settled_song(&fx).await;
            stop_engine(&fx).await;

            assert_eq!(landed, 4_999, "{reply:?}");
            assert_eq!(current.as_deref(), Some("a"), "{reply:?}");
            assert_eq!(on, (Some("a".to_owned()), true), "{reply:?}");
        }
        Ok(())
    }

    /// Paused inside a blend into the next song, dragged to the end and back:
    /// the drag ended the blend, which had taken the prepared song, and the
    /// end asked for no new one. Going back does, by the epoch the UI's
    /// latch reopens on, or the song's own end would be a hard cut.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_seek_back_from_the_end_asks_for_the_next_song_again() -> Result<()> {
        let server = spawn_clock_server(ClockReply::Raw).await;
        let songs = ["a", "b", "c"].map(flac_song).to_vec();
        let (fx, _mixer) =
            playing_clock_fixture_with(&server, StreamQuality::default(), songs).await?;
        let engine_arc = fx.playback.audio_engine();
        {
            let mut engine = engine_arc.lock().await;
            engine.set_crossfade_duration(3);
            engine.set_crossfade_enabled(true).await;
        }
        prepare_next(&fx).await;
        fx.playback.seek(7.5).await?;
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            let engine = engine_arc.lock().await;
            if engine.auto_crossfade_live() && !engine.is_next_track_prepared().await {
                break;
            }
            drop(engine);
            assert!(std::time::Instant::now() < deadline, "the blend starts");
            tokio::time::sleep(std::time::Duration::from_millis(2)).await;
        }
        fx.playback.pause().await?;

        fx.playback.seek(10.0).await?;
        let at_the_end = engine_arc.lock().await.next_track_epoch();
        let prepared = engine_arc.lock().await.is_next_track_prepared().await;
        fx.playback.seek(2.0).await?;
        let back = engine_arc.lock().await.next_track_epoch();
        assert!(!prepared, "precondition: the blend had taken it");
        assert_ne!(back, at_the_end, "the latch reopens");
        prepare_next(&fx).await;
        fx.playback.seek(3.0).await?;
        let on = engine_arc.lock().await.next_track_epoch();
        let current = queue_current(&fx).await;
        stop_engine(&fx).await;

        assert_eq!(on, back, "a seek inside the song asks for nothing");
        assert_eq!(current.as_deref(), Some("a"));
        Ok(())
    }

    /// With Crossfade on, a seek to the end leaves nothing of the song to
    /// blend out: the next one starts at its own start at full volume, not
    /// faded in over silence. Whether it can join the stream (the same
    /// format) or needs its own.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_seek_to_the_end_fires_no_crossfade() -> Result<()> {
        for next in [ClockReply::Flac, ClockReply::Raw44k] {
            let server = spawn_clock_server(ClockReply::Flac).await;
            let (fx, _mixer) = flac_fixture(&server, &["a", "b", "c"]).await?;
            {
                let engine_arc = fx.playback.audio_engine();
                let mut engine = engine_arc.lock().await;
                engine.set_crossfade_duration(3);
                engine.set_crossfade_enabled(true).await;
            }
            server.set_reply(next);
            prepare_next(&fx).await;

            fx.playback.seek(10.0).await?;
            let mut blended = false;
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
            while engine_song(&fx).await.0.as_deref() != Some("b")
                && std::time::Instant::now() < deadline
            {
                let engine_arc = fx.playback.audio_engine();
                blended |= engine_arc.lock().await.crossfade_live_for_test();
                tokio::time::sleep(std::time::Duration::from_millis(2)).await;
            }
            let followed = wait_for_current(&fx, "b").await;
            blended |= fx
                .playback
                .audio_engine()
                .lock()
                .await
                .crossfade_live_for_test();
            let on = settled_song(&fx).await;
            stop_engine(&fx).await;

            assert!(!blended, "{next:?}: a blend from nothing");
            assert!(followed, "{next:?}: the queue moves on");
            assert_eq!(on, (Some("b".to_owned()), true), "{next:?}");
        }
        Ok(())
    }

    /// A place past the playing song's end is in another song: the seek was
    /// asked for while a longer one played (a drag still waiting for its
    /// turn when the user pressed Next). It leaves this one alone; ending it
    /// there would skip the song the user went to.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_place_past_the_song_is_in_another_one() -> Result<()> {
        let server = spawn_clock_server(ClockReply::Flac).await;
        let (fx, _mixer) = flac_fixture(&server, &["a", "b"]).await?;

        let landed = fx.playback.seek(168.0).await?;
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        let position = fx.playback.audio_engine().lock().await.position();
        let current = queue_current(&fx).await;
        stop_engine(&fx).await;

        assert_eq!((landed, position), (4_000, 4_000));
        assert_eq!(current.as_deref(), Some("a"));
        Ok(())
    }
}
