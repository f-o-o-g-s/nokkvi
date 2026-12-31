//! Scrobbling handlers

use iced::Task;
use nokkvi_data::services::api::scrobble::ScrobbleError;
use tracing::{debug, warn};

use crate::{
    Nokkvi,
    app_message::{
        HotkeyMessage, Message, RadioSubmitOutcome, ScrobbleMessage, ScrobbleTargets,
        ScrobbleTrack, ScrobbledSong,
    },
};

/// Debounce before the FIRST now-playing emit after a song change / loop.
const NOW_PLAYING_DEBOUNCE_SECS: u64 = 2;
/// Interval between periodic now-playing heartbeats, comfortably under
/// Navidrome's ephemeral now-playing TTL so a long single track keeps its
/// server-side entry alive.
const NOW_PLAYING_REFRESH_SECS: u64 = 30;

/// Current wall-clock as unix seconds, or `None` on a pre-epoch clock. A radio
/// scrobble is timestamped at the track start, so a bogus pre-1970 clock would
/// stamp the listen at the epoch and get it rejected — the caller skips the tick
/// instead of submitting a junk timestamp.
fn unix_now_secs() -> Option<i64> {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .map(|d| d.as_secs() as i64)
}

impl Nokkvi {
    /// Arm the debounced "now playing" emit for `song_id`.
    ///
    /// Bumps `now_playing_timer_id` first so any in-flight timer from a prior
    /// context (a previous song, or a repeat-one loop) is invalidated, then
    /// returns a task that waits the debounce interval before dispatching a
    /// single `NowPlaying`. Shared by every path that announces a queue song
    /// (a song change, a lap, a resume, the heartbeat) so they never drift.
    ///
    /// Arms nothing while a station plays: the tracker still names the last
    /// queue song then (its listening time is that song's), and a resume of
    /// the paused station once announced it to the server.
    pub(crate) fn arm_now_playing(&mut self, song_id: String) -> Task<Message> {
        if !self.active_playback.is_queue() {
            return Task::none();
        }
        self.scrobble.now_playing_timer_id += 1;
        let timer_id = self.scrobble.now_playing_timer_id;
        debug!(
            "📊 [SCROBBLE] Arming now-playing timer (id={}) for: {}",
            timer_id, song_id
        );
        Task::perform(
            async move {
                tokio::time::sleep(std::time::Duration::from_secs(NOW_PLAYING_DEBOUNCE_SECS)).await;
                (timer_id, song_id)
            },
            |(timer_id, song_id)| Message::Scrobble(ScrobbleMessage::NowPlaying(timer_id, song_id)),
        )
    }

    pub(crate) fn handle_scrobble_now_playing(
        &mut self,
        timer_id: u64,
        song_id: String,
    ) -> Task<Message> {
        // Scrobbling off, or a private play
        if !self.reports_song(&song_id) {
            return Task::none();
        }
        // Only send if timer_id matches (not stale from rapid song changes)
        if timer_id != self.scrobble.now_playing_timer_id {
            return Task::none();
        }
        // Asked again where it is sent: a station started during the
        // debounce plays by now, and the queue song does not. Nor does a
        // song stopped or paused inside it: the tick arms a new one when it
        // is heard again.
        if !self.queue_song_is_playing() {
            return Task::none();
        }
        debug!(" [SCROBBLE] Sending now-playing for: {}", song_id);
        self.scrobble.now_playing_song = Some(song_id.clone());
        // Capture the song id + the live timer generation so the success path
        // can chain a periodic refresh keyed on this generation. A later song
        // change / loop bumps now_playing_timer_id, which the refresh handler
        // checks before re-emitting, so a stale heartbeat self-cancels.
        let refresh_id = song_id.clone();
        self.shell_task(
            move |shell| async move {
                let auth = shell.auth();
                let (server_url, cred) = auth.server_config().await;

                // `send_scrobble` drops the credential-bearing URL from a
                // transport error before it reaches the log.
                let send_result = if let Some(api_client) = auth.get_client().await {
                    nokkvi_data::services::api::scrobble::send_scrobble(
                        &api_client.http_client(),
                        &server_url,
                        &cred,
                        &song_id,
                        false,
                    )
                    .await
                } else {
                    Err(ScrobbleError::Failed("No API client".to_string()))
                };

                if send_result.is_ok() {
                    // Schedule the next heartbeat. The async sleep lives inside
                    // the same task so song_id + timer_id are captured without a
                    // round-trip through the result handler (which drops them).
                    tokio::time::sleep(std::time::Duration::from_secs(NOW_PLAYING_REFRESH_SECS))
                        .await;
                }
                send_result
            },
            move |result| match result {
                Ok(()) => {
                    Message::Scrobble(ScrobbleMessage::NowPlayingRefresh(timer_id, refresh_id))
                }
                Err(e) => Self::now_playing_error_message(e),
            },
        )
    }

    /// Whether a queue song is being heard: the transport plays, unpaused,
    /// no station has the engine, and the last tick found the engine on the
    /// queue's song (not on a station a play just left, nor on the song
    /// before while a skip's decoder builds). A now-playing goes out only
    /// then, the first one and every heartbeat after it.
    fn queue_song_is_playing(&self) -> bool {
        self.playback.playing
            && !self.playback.paused
            && self.active_playback.is_queue()
            && !self.playback.engine_elsewhere
    }

    /// Map a scrobble submission's outcome to its message. A rejected session
    /// goes to login; its in-flight guard stays up, so the dead session is
    /// not asked again (`reset_session_state` clears it for the next login).
    pub(crate) fn scrobble_submission_message(
        play: u64,
        result: Result<ScrobbledSong, ScrobbleError>,
    ) -> Message {
        match result {
            Err(ScrobbleError::SessionRejected) => Message::SessionExpired,
            result => Message::Scrobble(ScrobbleMessage::SubmissionResult { play, result }),
        }
    }

    /// Map a failed now-playing heartbeat to its message: a rejected session
    /// goes to login, anything else is only logged.
    pub(crate) fn now_playing_error_message(e: ScrobbleError) -> Message {
        match e {
            ScrobbleError::SessionRejected => Message::SessionExpired,
            e @ (ScrobbleError::Refused(_) | ScrobbleError::Failed(_)) => {
                Message::Scrobble(ScrobbleMessage::NowPlayingResult(Err(e)))
            }
        }
    }

    /// Periodic now-playing heartbeat. Re-arms a now-playing emit for the same
    /// song only while the heartbeat is still live: the timer generation must
    /// still match (a song change or repeat-one loop bumps it and cancels the
    /// chain), playback must be active (playing, not paused), and the source
    /// must be the queue (radio has its own metadata path). Any other state is
    /// a no-op, so a single stale chain dies on the next tick.
    ///
    /// Re-arming bumps `now_playing_timer_id`, so the just-superseded heartbeat
    /// (if any duplicate is in flight) self-cancels via the generation guard,
    /// and the fresh emit chains the next refresh on its own success.
    pub(crate) fn handle_scrobble_now_playing_refresh(
        &mut self,
        timer_id: u64,
        song_id: String,
    ) -> Task<Message> {
        if !self.reports_song(&song_id) {
            return Task::none();
        }
        let live = timer_id == self.scrobble.now_playing_timer_id && self.queue_song_is_playing();
        if !live {
            return Task::none();
        }
        debug!(
            " [SCROBBLE] Heartbeat re-arming now-playing for: {}",
            song_id
        );
        self.arm_now_playing(song_id)
    }

    /// Send the scrobble for `song_id`. `play` is the tracked play it was
    /// decided for and comes back with the answer.
    pub(crate) fn handle_scrobble_submit(&self, song_id: String, play: u64) -> Task<Message> {
        // Scrobbling off, or a private play (the decision asked too, but this
        // message may have waited while private mode went on)
        if !self.reports_song(&song_id) {
            return Task::none();
        }
        debug!(" [SCROBBLE] Submitting scrobble for: {}", song_id);
        let scrobbled = self.scrobbled_song(song_id.clone());
        self.shell_task(
            move |shell| async move {
                let auth = shell.auth();
                let (server_url, cred) = auth.server_config().await;

                if let Some(api_client) = auth.get_client().await {
                    nokkvi_data::services::api::scrobble::send_scrobble(
                        &api_client.http_client(),
                        &server_url,
                        &cred,
                        &song_id,
                        true,
                    )
                    .await
                    .map(|()| scrobbled)
                } else {
                    Err(ScrobbleError::Failed("No API client".to_string()))
                }
            },
            move |result| Self::scrobble_submission_message(play, result),
        )
    }

    /// Handle the result of a now-playing heartbeat. The server doesn't count
    /// these as plays, so no UI state changes — just log.
    pub(crate) fn handle_scrobble_now_playing_result(
        result: Result<(), ScrobbleError>,
    ) -> Task<Message> {
        match result {
            Ok(()) => debug!(" [SCROBBLE] ✅ Now-playing accepted"),
            Err(e) => debug!(" [SCROBBLE] ❌ Now-playing error: {}", e),
        }
        Task::none()
    }

    /// `song_id` with the album and artist ids of its loaded row: the queue's
    /// first, then the Songs view's. Read when the submission is sent; see
    /// [`ScrobbledSong`].
    pub(crate) fn scrobbled_song(&self, song_id: String) -> ScrobbledSong {
        let non_empty = |id: &str| (!id.is_empty()).then(|| id.to_string());
        let (album_id, artist_id) =
            if let Some(row) = self.library.queue_songs.iter().find(|s| s.id == song_id) {
                (non_empty(&row.album_id), non_empty(&row.artist_id))
            } else if let Some(row) = self.library.songs.iter().find(|s| s.id == song_id) {
                (
                    row.album_id.as_deref().and_then(non_empty),
                    row.artist_id.as_deref().and_then(non_empty),
                )
            } else {
                (None, None)
            };
        ScrobbledSong {
            song_id,
            album_id,
            artist_id,
        }
    }

    /// Handle the result of a scrobble submission. On success, dispatch a local
    /// play-count increment so the UI tracks Navidrome without needing a refetch.
    ///
    /// `play` is the play the submission was for. The latches belong to the
    /// tracked play, so an answer for an earlier one (the previous song's or
    /// lap's submission, sent at the change) leaves them alone: taken as the
    /// tracked play's, an accepted one marked the new play submitted and it
    /// was never scrobbled, and a failed one reopened its in-flight guard.
    /// What the server counted is the same either way, so the play count,
    /// the rating reminder and the list refresh follow every accepted one.
    pub(crate) fn handle_scrobble_submission_result(
        &mut self,
        play: u64,
        result: Result<ScrobbledSong, ScrobbleError>,
    ) -> Task<Message> {
        let tracked = self.scrobble.play.accepts(play);
        match result {
            Ok(scrobbled) => {
                let change = scrobbled.library_change();
                let song_id = scrobbled.song_id;
                debug!(" [SCROBBLE] ✅ Submission accepted for {}", song_id);
                // Latch on CONFIRMED success only, and clear the in-flight guard.
                if tracked {
                    self.scrobble.submitted = true;
                    self.scrobble.submission_in_flight = false;
                }
                // Rating reminder (scrobble-confirmed trigger): a confirmed
                // scrobble means the server counted a real listen — the moment
                // to nudge the user to rate the track before it's gone. This one
                // handler is the fan-in for all submission paths (mid-playback,
                // song-change fallback, repeat-one), so it covers them with no
                // duplication. Suppression lives in `maybe_fire_rating_reminder`.
                if self.settings.rating_reminder_trigger.is_scrobble() {
                    self.maybe_fire_rating_reminder(&song_id);
                }
                // The request carried the client unique id, so Navidrome's
                // refreshResource for this play skips our own event stream
                // (and no longer reaches other users). Replay it here: the
                // reload brings the album and artist play counts, the
                // last-played dates and a Most Played / Recently Played order
                // up to date, which no local field edit can do for a
                // server-sorted paged list. The local bump below still covers
                // the queue and the other song rows the reload doesn't touch.
                self.history.server_may_have_news();
                let refresh = self.handle_library_changed(change);
                Task::batch([
                    Task::done(Message::Hotkey(HotkeyMessage::SongPlayCountIncremented(
                        song_id,
                    ))),
                    refresh,
                ])
            }
            Err(ScrobbleError::Failed(e)) => {
                // Leave `submitted` false so the next tick retries this song's
                // scrobble; clear the in-flight guard so the retry can fire.
                // Transient blips (offline, 5xx) thus survive within the song.
                if tracked {
                    warn!(" [SCROBBLE] Submission failed (will retry): {}", e);
                    self.scrobble.submission_in_flight = false;
                } else {
                    // Nothing retries a play that is no longer tracked.
                    warn!(
                        " [SCROBBLE] Submission failed for a play already left (not retried): {}",
                        e
                    );
                }
                Task::none()
            }
            // The server answered no: asking again gets the same answer, so
            // the in-flight guard stays up until the next song resets it.
            // `submitted` stays false, since no play was counted. A rejected
            // session reaches login through `scrobble_submission_message`
            // and lands here only if dispatched directly.
            Err(e @ (ScrobbleError::Refused(_) | ScrobbleError::SessionRejected)) => {
                warn!(
                    " [SCROBBLE] Submission refused (not retried for this play): {}",
                    e
                );
                Task::none()
            }
        }
    }

    /// Whether the play that just ended (a lap, or the play before a start
    /// by hand) is submitted: heard past its threshold, not submitted yet,
    /// and none of it private. Judged by the tracked play, whose seconds are
    /// on the clock, against its own length.
    pub(crate) fn finished_lap_submits(&self) -> bool {
        !self.private_mode.is_on()
            && !self.scrobble.private
            && self
                .scrobble
                .should_scrobble(self.tracked_song_length(), self.settings.scrobble_threshold)
    }

    /// End the tracked play and start tracking `next` (a song change, or a
    /// new play of the same song). `owed` is the ended play's song when it
    /// is still to be submitted; the submission comes back carrying that
    /// play's own number, read here before the reset moves on, so its
    /// answer is never taken for the new play's
    /// (`handle_scrobble_submission_result`).
    pub(crate) fn track_new_play(
        &mut self,
        owed: Option<String>,
        next: Option<String>,
        position: f32,
        duration: u32,
    ) -> Option<ScrobbleMessage> {
        // nokkvi's own record closes the play first: the reset below forgets
        // whether it was private.
        let same_song = next.is_some() && next == self.scrobble.tracked_song_id;
        self.record_next_play(next.as_deref(), same_song);
        let submit = owed.map(|song_id| ScrobbleMessage::Submit {
            song_id,
            play: self.scrobble.play.current(),
        });
        self.scrobble.reset_for_new_song(next, position, duration);
        submit
    }

    /// The tracked song's length in seconds: the one its play started with
    /// (or the tick filled in), else the tick's. The tick's alone reads 0
    /// for a play told ahead of its first tick and names another stream
    /// while a station plays, and a play judged against 0 is never
    /// submitted.
    fn tracked_song_length(&self) -> u32 {
        if self.scrobble.current_song_duration > 0 {
            self.scrobble.current_song_duration
        } else {
            self.playback.duration
        }
    }

    /// The tracked song starts again from its top with no song change in
    /// between: a new play of it. The tick compares song ids and sees
    /// nothing then, so the backend says so (the loop receiver
    /// `PlaybackController::new` returns):
    ///
    /// - a lap: a track completion after which the same song plays again
    ///   (repeat-one, a one-song queue under Repeat, the same song on the
    ///   next queue row), however the engine got there: a lap joined
    ///   gaplessly, one blended and one loaded afresh all send it;
    /// - a start by hand: the playing row clicked again, the song played
    ///   again from a library view or after a station, Next around a
    ///   one-song queue, Play after Stop, the first Play of the song a login
    ///   restored. Previous-as-rewind and the seek bar are seeks: the same
    ///   play carries on.
    ///
    /// Submits a scrobble for the play that just ended (if its threshold was
    /// met and it is still owed), then resets `ScrobbleState` so the new play
    /// counts its own seconds, can be scrobbled again and is announced.
    /// Seconds heard under the threshold before a start by hand are dropped
    /// with their play, as a skip away from the song drops them.
    pub(crate) fn handle_scrobble_song_started_again(&mut self, song_id: String) -> Task<Message> {
        debug!(
            "📊 [SCROBBLE] SongStartedAgain received for song: {} (listened {:.0}s, submitted: {})",
            song_id, self.scrobble.listening_time, self.scrobble.submitted
        );

        // A new play of the tracked song, or nobody's. The seconds on the
        // clock belong to the tracked song, so a signal that names another
        // one (a click that overtook a lap, with its tick already in)
        // submits and resets nothing: that song's own change is the tick's
        // to handle, and a reset here would hide it from the tick.
        if self.scrobble.tracked_song_id.as_deref() != Some(song_id.as_str()) {
            debug!(
                "📊 [SCROBBLE] New play of {} ignored: tracking {:?}",
                song_id, self.scrobble.tracked_song_id
            );
            return Task::none();
        }

        // A seek still out was aimed at the play before, and so was the part
        // of a second one left behind; no row change will tell the clock so.
        self.seek.release_clock();
        self.playback.sought = None;
        self.playback.laps = self.playback.laps.wrapping_add(1);

        // The next lap is prepared like any next track. The latch reopens on
        // a song or queue-row change and a lap is neither, so a lap joined
        // gaplessly (which moves no next-track epoch) left it shut, and the
        // lap after it ended in a stop and a fresh load. The first tick of
        // the new play reopens it (`EngineState::lap_reopens_prep`).
        self.engine.lap_reopens_prep = true;

        // The same song, so the same length (`track_listening_time` fills
        // in one still unknown).
        let dur = self.tracked_song_length();

        // Submit if threshold was met and not already submitted
        let owed = self.finished_lap_submits().then(|| song_id.clone());
        if owed.is_some() {
            debug!(
                "📊 [SCROBBLE] Submitting the play before: {} (listened {:.0}s / {}s total)",
                song_id, self.scrobble.listening_time, dur
            );
        }

        // Reset for the new play (position 0, fresh listening time,
        // submitted=false).
        let submit_task = self
            .track_new_play(owed, Some(song_id.clone()), 0.0, dur)
            .map_or_else(Task::none, |submit| Task::done(Message::Scrobble(submit)));

        // Debounced "now playing" — shared arming helper bumps the timer
        // generation so any in-flight timer from a previous context is
        // invalidated, then waits the debounce interval before emitting.
        let now_playing_task = self.arm_now_playing(song_id);

        Task::batch(vec![submit_task, now_playing_task])
    }

    /// Submit a radio now-playing update directly to the scrobble services
    /// (ListenBrainz, Last.fm). No-ops in the backend for an unconfigured target.
    pub(crate) fn handle_radio_now_playing(&self, track: ScrobbleTrack) -> Task<Message> {
        // This message may have waited while private mode went on.
        if self.hides_radio_track(&track.artist, &track.title) {
            return Task::none();
        }
        debug!(
            " [SCROBBLE] Radio now-playing: {} - {}",
            track.artist, track.title
        );
        self.shell_task(
            move |shell| async move { shell.radio_scrobble_now_playing(track).await },
            |outcome| Message::Scrobble(ScrobbleMessage::RadioResult(outcome)),
        )
    }

    /// Submit a completed radio listen directly to the scrobble service,
    /// timestamped at the track's start. No-ops in the backend when no token is
    /// configured.
    pub(crate) fn handle_radio_submit(
        &self,
        track: ScrobbleTrack,
        started_at: i64,
        targets: ScrobbleTargets,
    ) -> Task<Message> {
        // This message may have waited while private mode went on.
        if self.hides_radio_track(&track.artist, &track.title) {
            return Task::none();
        }
        debug!(
            " [SCROBBLE] Radio submit: {} - {} @ {} (lb={}, lf={})",
            track.artist, track.title, started_at, targets.listenbrainz, targets.lastfm
        );
        // Carry the key back so the timer can latch each target independently.
        let artist = track.artist.clone();
        let title = track.title.clone();
        self.shell_task(
            move |shell| async move {
                shell
                    .radio_scrobble_submit(track, started_at, targets)
                    .await
            },
            move |outcome| {
                Message::Scrobble(ScrobbleMessage::RadioSubmitResult {
                    artist,
                    title,
                    outcome,
                })
            },
        )
    }

    /// Handle a radio now-playing result. Best-effort: logged only, so a
    /// transient now-playing hiccup never toast-spams during listening.
    pub(crate) fn handle_radio_result(&mut self, outcome: RadioSubmitOutcome) -> Task<Message> {
        // Now-playing is best-effort and fired on every track change AND the 30 s
        // keep-alive, so a persistent failure (offline / expired token) would
        // warn!-spam the log all session. Log at debug! like the queue path.
        if outcome.lastfm_session_dropped {
            self.warn_lastfm_session_dropped();
        }
        match outcome.into_combined() {
            Ok(()) => debug!(" [SCROBBLE] ✅ Radio now-playing accepted"),
            Err(e) => debug!(" [SCROBBLE] Radio now-playing failed (best-effort): {}", e),
        }
        Task::none()
    }

    /// Handle a radio scrobble-submit result: latch each target on success or
    /// re-arm it (cooldown) on failure, per the bounded re-arm policy.
    pub(crate) fn handle_radio_submit_result(
        &mut self,
        artist: String,
        title: String,
        outcome: RadioSubmitOutcome,
    ) -> Task<Message> {
        // `Some(true)` accepted, `Some(false)` failed (will re-arm), `None` not
        // attempted (unconfigured / already done).
        let lb = outcome.listenbrainz.as_ref().map(Result::is_ok);
        let lf = outcome.lastfm.as_ref().map(Result::is_ok);
        if let Some(Err(e)) = &outcome.listenbrainz {
            debug!(" [SCROBBLE] ListenBrainz scrobble failed (will re-arm): {e}");
        }
        if let Some(Err(e)) = &outcome.lastfm {
            debug!(" [SCROBBLE] Last.fm scrobble failed (will re-arm): {e}");
        }
        debug!(" [SCROBBLE] Radio scrobble outcome {artist} - {title}: lb={lb:?} lf={lf:?}");
        if outcome.lastfm_session_dropped {
            self.warn_lastfm_session_dropped();
        }
        let now = unix_now_secs().unwrap_or(0);
        self.radio_scrobble
            .mark_outcome(&artist, &title, now, lb, lf);
        Task::none()
    }

    /// Last.fm rejected the stored session (revoked on last.fm, or minted for a
    /// different API key) and the backend cleared it: say how to get Last.fm
    /// back, and refresh the settings rows so the Connect row reads
    /// "Not connected".
    fn warn_lastfm_session_dropped(&mut self) {
        self.toast_warn("Last.fm rejected the saved login — use Connect Last.fm in Settings");
        self.settings_page.config_dirty = true;
        self.refresh_settings_entries_if_dirty();
    }

    /// True when a `NOKKVI_RADIO_*` env var overrides the ListenBrainz token in
    /// config.toml (the GUI write target), so a GUI save/clear won't take effect.
    fn listenbrainz_env_overrides(&self) -> bool {
        self.app_service
            .as_ref()
            .is_some_and(|s| s.radio_credentials().listenbrainz_source.env_overrides())
    }

    /// True when a `NOKKVI_RADIO_*` env var overrides the Last.fm key/secret.
    fn lastfm_env_overrides(&self) -> bool {
        self.app_service
            .as_ref()
            .is_some_and(|s| s.radio_credentials().lastfm_source.env_overrides())
    }

    /// Handle a ListenBrainz token set/verify result with a user-facing toast.
    pub(crate) fn handle_radio_verify_result(
        &mut self,
        result: Result<Option<String>, String>,
    ) -> Task<Message> {
        match result {
            // Clearing removes the config.toml value. If a NOKKVI_RADIO_* env var
            // still supplies a token, the disconnect didn't actually take — say so
            // honestly rather than a misleading "cleared" (review #2).
            Ok(None) if self.listenbrainz_env_overrides() => self.toast_warn(
                "Cleared the saved token, but a NOKKVI_RADIO_* env var still overrides it",
            ),
            Ok(None) => self.toast_success("ListenBrainz token cleared"),
            Ok(Some(name)) if name.is_empty() => self.toast_success("ListenBrainz connected"),
            Ok(Some(name)) => self.toast_success(format!("ListenBrainz connected as {name}")),
            Err(e) => self.toast_error(format!("ListenBrainz: {e}")),
        }
        // Refresh the settings rows so the connection status updates at once.
        self.settings_page.config_dirty = true;
        self.refresh_settings_entries_if_dirty();
        self.read_listens_token()
    }

    /// Last.fm desktop-auth step 1: open the authorize URL in a browser and the
    /// confirm dialog that completes the exchange once the user has authorized.
    pub(crate) fn handle_lastfm_auth_started(
        &mut self,
        result: Result<(String, String), String>,
    ) -> Task<Message> {
        match result {
            Ok((token, url)) => {
                debug!(
                    " [SCROBBLE] Last.fm auth: token obtained, opening browser + confirm dialog"
                );
                // The authorize URL carries the request token — a credential that
                // can be exchanged for a session during the auth window. Don't log
                // it on the happy path (the browser already has it). Only emit it
                // when xdg-open fails and the user must open it manually; the log
                // is created 0600 so it stays owner-readable.
                if let Err(e) = super::components::spawn_desktop_open(&url) {
                    warn!(" [SCROBBLE] Failed to open Last.fm authorize URL: {e}");
                    tracing::info!(" [SCROBBLE] Open this URL to authorize Last.fm: {url}");
                    self.toast_error("Could not open browser — copy the URL from the log");
                }
                self.text_input_dialog.open_lastfm_auth_confirmation(token);
                Task::none()
            }
            Err(e) => {
                warn!(" [SCROBBLE] Last.fm begin-auth failed: {e}");
                self.toast_error(format!("Last.fm: {e}"));
                Task::none()
            }
        }
    }

    /// Handle a Last.fm credentials-saved / connect result with a toast.
    pub(crate) fn handle_lastfm_auth_result(
        &mut self,
        result: Result<String, String>,
    ) -> Task<Message> {
        match result {
            Ok(name) if name.is_empty() => {
                debug!(" [SCROBBLE] Last.fm credentials saved");
                if self.lastfm_env_overrides() {
                    self.toast_warn(
                        "Saved to config.toml, but a NOKKVI_RADIO_* env var still overrides these",
                    );
                } else {
                    self.toast_success("Last.fm credentials saved — now click Connect Last.fm");
                }
            }
            Ok(name) => {
                tracing::info!(" [SCROBBLE] Last.fm connected as {name}");
                self.toast_success(format!("Last.fm connected as {name}"));
            }
            Err(e) => {
                warn!(" [SCROBBLE] Last.fm auth/save failed: {e}");
                self.toast_error(format!("Last.fm: {e}"));
            }
        }
        // Refresh the settings rows so the connection status updates at once.
        self.settings_page.config_dirty = true;
        self.refresh_settings_entries_if_dirty();
        Task::none()
    }

    /// Drive radio scrobbling from the playback tick. Self-gating: clears all
    /// tracking when not in radio playback, otherwise observes the current ICY
    /// track (dispatching a now-playing on a genuine change) and accumulates
    /// listen time (dispatching a scrobble once the absolute threshold is met).
    ///
    /// Called once per `PlaybackStateUpdated` after the queue-scrobble block.
    /// The listen timer is wall-clock based (seconds since the track was first
    /// observed), so it needs no engine position. Title-only / unparseable ICY
    /// is skipped (no artist → not scrobbled), and submissions only accrue
    /// while actually playing.
    pub(crate) fn handle_radio_scrobble_tick(
        &mut self,
        playing: bool,
        paused: bool,
        tasks: &mut Vec<Task<Message>>,
    ) {
        // Feature gate: when radio scrobbling is off, or private mode hides
        // this title, keep no tracking so a later enable starts fresh.
        if !self.settings.radio_scrobbling_enabled || self.hides_current_play() {
            self.radio_scrobble.clear();
            return;
        }

        // Borrow the radio metadata. `station_name` is cloned (owned for the
        // action-driven tracks below); the ICY fields stay borrowed so the
        // unchanged-tick fast path allocates nothing. Non-radio clears tracking.
        let (icy_artist, icy_title, station_name) = match &self.active_playback {
            crate::state::ActivePlayback::Radio(r) => (
                r.icy_artist.as_deref(),
                r.icy_title.as_deref(),
                r.station.name.clone(),
            ),
            crate::state::ActivePlayback::Queue => {
                self.radio_scrobble.clear();
                return;
            }
        };

        let Some(now) = unix_now_secs() else {
            // Pre-epoch clock — can't produce a valid scrobble timestamp this tick.
            return;
        };
        // Playback active = playing and not paused. The timer accrues only while
        // active, but `tick` still runs so `last_tick` tracks the pause (a resume
        // doesn't credit the paused gap).
        let active = playing && !paused;
        let now_playing_on = self.settings.radio_now_playing_enabled;
        let threshold_secs = i64::from(self.settings.radio_scrobble_threshold_secs);

        // Flush the CURRENT (possibly outgoing) track FIRST, before `observe`
        // can replace it on a title change — a track that crosses the threshold
        // on the same tick its ICY title flips still scrobbles (review #6). The
        // action carries the already-cleaned artist/title, so no re-clean here.
        if let crate::state::RadioScrobbleAction::Scrobble {
            artist,
            title,
            started_at,
            targets,
        } = self.radio_scrobble.tick(now, active, threshold_secs)
        {
            debug!(" [SCROBBLE] Radio listen threshold met → submitting {artist} - {title}");
            tasks.push(Task::done(Message::Scrobble(ScrobbleMessage::RadioSubmit(
                ScrobbleTrack::from_clean(artist, title, Some(station_name.clone())),
                started_at,
                targets,
            ))));
        }

        // Only rebuild + re-observe when the raw ICY actually changed — skips the
        // clean()/alloc churn on the ~10 Hz ticks where the title is unchanged
        // (review #12).
        if self.radio_scrobble.raw_icy_changed(icy_artist, icy_title)
            && let Some(track) =
                ScrobbleTrack::from_icy(icy_artist, icy_title, None, Some(&station_name))
            && matches!(
                self.radio_scrobble
                    .observe(&track.artist, &track.title, now),
                crate::state::RadioScrobbleAction::NowPlaying { .. }
            )
        {
            debug!(
                " [SCROBBLE] Radio track change: {} - {}",
                track.artist, track.title
            );
            if now_playing_on && active {
                tasks.push(Task::done(Message::Scrobble(
                    ScrobbleMessage::RadioNowPlaying(track),
                )));
            }
        }

        // Now-playing keep-alive: re-send periodically so the service's
        // now-playing indicator doesn't expire on a long single-title segment.
        if now_playing_on
            && let Some((artist, title)) = self.radio_scrobble.now_playing_refresh_due(
                now,
                active,
                NOW_PLAYING_REFRESH_SECS as i64,
            )
        {
            tasks.push(Task::done(Message::Scrobble(
                ScrobbleMessage::RadioNowPlaying(ScrobbleTrack::from_clean(
                    artist,
                    title,
                    Some(station_name),
                )),
            )));
        }
    }

    /// Dispatch a `ScrobbleMessage` to its handler.
    pub(super) fn dispatch_scrobble(&mut self, msg: ScrobbleMessage) -> Task<Message> {
        match msg {
            ScrobbleMessage::NowPlaying(timer_id, song_id) => {
                self.handle_scrobble_now_playing(timer_id, song_id)
            }
            ScrobbleMessage::Submit { song_id, play } => self.handle_scrobble_submit(song_id, play),
            ScrobbleMessage::SubmissionResult { play, result } => {
                self.handle_scrobble_submission_result(play, result)
            }
            ScrobbleMessage::NowPlayingResult(result) => {
                Self::handle_scrobble_now_playing_result(result)
            }
            ScrobbleMessage::NowPlayingWithdrawn(result) => {
                Self::handle_now_playing_withdrawn(result)
            }
            ScrobbleMessage::SongStartedAgain(again) => {
                // For nokkvi's own record, which `track_new_play` closes the
                // play in: it alone asks how the play ended. A signal that
                // names another song starts nothing there either.
                if again.by_itself && self.scrobble.tracked_song_id.as_ref() == Some(&again.song_id)
                {
                    self.play_recorder.lap_ended(again.cut_short);
                }
                self.handle_scrobble_song_started_again(again.song_id)
            }
            ScrobbleMessage::NowPlayingRefresh(timer_id, song_id) => {
                self.handle_scrobble_now_playing_refresh(timer_id, song_id)
            }
            ScrobbleMessage::RadioNowPlaying(track) => self.handle_radio_now_playing(track),
            ScrobbleMessage::RadioSubmit(track, started_at, targets) => {
                self.handle_radio_submit(track, started_at, targets)
            }
            ScrobbleMessage::RadioResult(outcome) => self.handle_radio_result(outcome),
            ScrobbleMessage::RadioSubmitResult {
                artist,
                title,
                outcome,
            } => self.handle_radio_submit_result(artist, title, outcome),
            ScrobbleMessage::RadioVerifyResult(result) => self.handle_radio_verify_result(result),
            ScrobbleMessage::LastfmAuthStarted(result) => self.handle_lastfm_auth_started(result),
            ScrobbleMessage::LastfmAuthResult(result) => self.handle_lastfm_auth_result(result),
        }
    }
}
