//! Message enum for the application
//!
//! All messages that flow through the Iced update loop are defined here.
//! Messages are organized by domain:
//! - Navigation & Login
//! - Data Loading
//! - Playback Control
//! - ViewHeader (search/sort/filter)
//! - Slot List Navigation
//! - Window Events
//! - Component Bubbling

use iced::widget::image;
use nokkvi_data::{
    backend::app_service::AppService, services::api::scrobble::ScrobbleError, utils::noun::Noun,
};

use crate::{View, services, views, widgets};

/// Kind of playlist mutation — drives toast messages and reload.
#[derive(Debug, Clone)]
pub enum PlaylistMutation {
    Deleted(String),
    Renamed(String),
    /// (name, playlist_id) — playlist_id used to set queue header when created from queue
    Created(String, Option<String>),
    /// (name, playlist_id) — playlist_id used to set queue header when overwritten from queue
    Overwritten(String, Option<String>),
    /// Songs appended to a playlist. `name` drives the toast; `id` lets the
    /// handler re-resolve the open editor's buffer when the append targeted the
    /// playlist currently being edited (so the new tracks appear).
    Appended {
        name: String,
        id: String,
        /// Songs written to the playlist.
        added: usize,
        /// Songs of the batch left out because the playlist already had them.
        skipped: usize,
    },
    /// A smart playlist's rules were saved (created or updated).
    RulesSaved {
        name: String,
    },
}

impl std::fmt::Display for PlaylistMutation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Deleted(name) => write!(f, "Deleted '{name}'"),
            Self::Renamed(name) => write!(f, "Renamed to '{name}'"),
            Self::Created(name, _) => write!(f, "Created playlist '{name}'"),
            Self::Overwritten(name, _) => write!(f, "Overwritten playlist '{name}'"),
            Self::Appended {
                name,
                added,
                skipped,
                ..
            } => {
                if *added == 0 {
                    // The confirm's skip found every song there by add time.
                    write!(f, "Nothing added to '{name}'")?;
                } else {
                    write!(f, "Added {} to '{name}'", Noun::SONG.count(*added))?;
                }
                if *skipped > 0 {
                    write!(f, " ({skipped} already there)")?;
                }
                Ok(())
            }
            Self::RulesSaved { name } => write!(f, "Saved rules for '{name}'"),
        }
    }
}

/// Radio scrobble track payload — canonical definition in data crate
pub(crate) use nokkvi_data::services::radio_scrobble::{
    RadioSubmitOutcome, ScrobbleTargets, ScrobbleTrack,
};
/// Named struct for player settings — canonical definition in data crate
pub(crate) use nokkvi_data::types::player_settings::LivePlayerSettings;
/// Named struct for all view sort preferences — canonical definition in data crate
pub(crate) use nokkvi_data::types::view_preferences::AllViewPreferences;

/// A successful login/resume: the authenticated backend plus the RESOLVED
/// server URL (the candidate that actually connected, e.g. `https://host` for a
/// bare-host input). The resolved URL — not the raw typed input — is what gets
/// persisted to config and registered for SSE, so a scheme-less or
/// trailing-slash input can't break the resume path or the event stream.
#[derive(Debug, Clone)]
pub struct LoginSuccess {
    pub shell: AppService,
    pub resolved_url: String,
    /// The username the session authenticated as. config.toml and the
    /// stored session's owner are both written from it, so a login form
    /// edited while the login ran can't leave them naming different users.
    pub username: String,
    /// The authenticated user's Navidrome id (login response `id`, or the
    /// JWT `uid` claim on resume). Stored on `Nokkvi.session_user_id` for
    /// the playlist ownership gate. Empty when unavailable — conservative:
    /// every ownership check then reads "not owned".
    pub user_id: String,
    /// Saved state that couldn't be read, for the user: a sentence each
    /// (`nokkvi_data::services::unreadable`).
    pub unreadable: Vec<String>,
    /// The config.toml values that couldn't be
    /// (`SettingsManager::take_load_notice`). Every session reads the file
    /// again and brings the sentence again: `Nokkvi::told_config_notice`.
    pub config_notice: Option<String>,
}

/// Why a login or resume ended without a session.
#[derive(Debug, Clone)]
pub enum LoginFailure {
    /// The attempt failed; the form shows the text.
    Failed(String),
    /// The server no longer takes the saved session a resume tried, which
    /// is already cleared from storage (that account's only).
    SessionEnded,
    /// A switch to a saved account found no session saved for it (it ended
    /// or was removed since the list was read): the form takes its password.
    PasswordNeeded,
}

/// Saved accounts and switching between them (`update/accounts.rs`; the
/// store is `nokkvi_data::accounts`). Not session-scoped: the list outlives
/// every session, and a switch crosses from one to the next.
#[derive(Debug, Clone)]
pub enum AccountsMessage {
    /// The saved accounts as storage holds them now, read after a login, a
    /// switch, a logout or a removal changed them.
    Loaded(Vec<nokkvi_data::accounts::SavedAccount>),
    /// Use this saved account. From the session of another account this
    /// parks that session first; an account whose saved session is gone or
    /// past its lifetime lands on the login form, filled in, for its
    /// password.
    Switch(nokkvi_data::credentials::SessionOwner),
    /// The teardown a switch started has parked the old session: resume the
    /// saved one. Sent only by that switch.
    ResumeSaved(nokkvi_data::credentials::SessionOwner),
    /// Park the session in use and show an empty login form for an account
    /// that is not saved yet.
    AddAccount,
    /// Forget a saved account and its saved session. Never the one in use.
    Remove(nokkvi_data::credentials::SessionOwner),
    /// A change to the saved accounts could not be written.
    Failed(String),
}

impl From<anyhow::Error> for LoginFailure {
    fn from(e: anyhow::Error) -> Self {
        Self::Failed(format!("{e:#}"))
    }
}

/// What a login in flight tells the form while it is still running.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoginProgress {
    /// The server took the password but turns the new session's requests
    /// away: Navidrome's failed-login lockout, which the login waits out.
    WaitingOutLockout,
}

/// Grouped playback state for cleaner message passing (R1 refactoring)
#[derive(Debug, Clone)]
pub struct PlaybackStateUpdate {
    pub position: u32,
    /// Authoritative engine position in milliseconds (`position` is whole
    /// seconds for the scrobble math; lyrics line-sync needs sub-second).
    pub position_ms: u32,
    pub duration: u32,
    pub playing: bool,
    pub paused: bool,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub art_url: Option<String>,
    /// The cover file behind `art_url`, for a desktop notification.
    pub cover: crate::services::mpris_art_writer::CoverFile,
    /// Whether the engine is on the item this update names. `playing` alone
    /// says only that something sounds: a skip's decoder may still be building
    /// under the song before, and a play from a library list leaves a station
    /// streaming until its songs are resolved.
    pub engine_on_item: bool,
    /// Whether the engine holds a source: a stopped or paused song, a
    /// station, or a song cued for the next Play (a pulled queue, a removal
    /// while stopped). Nothing is held before the first play of a session.
    /// A Play from stopped starts what is held (`Nokkvi::start_from_stopped`).
    pub engine_loaded: bool,
    /// The queue row a song change was last announced for, when the queue no
    /// longer holds it (read under the same queue lock as the current row).
    pub announced_row_gone: Option<u64>,
    /// When the tick read the player. The update lands later than that, by as
    /// long as the cover held it (`mpris_art_writer`'s bounded wait, and the
    /// ticks queued before it).
    pub read_at: std::time::Instant,
    pub random: bool,
    pub repeat: bool,
    pub repeat_queue: bool,
    pub consume: bool,
    pub current_index: Option<usize>,
    /// Snapshot of the playing row's per-row `entry_id`, taken under the
    /// same queue lock as `current_index`. Drift-immune handle that
    /// survives intervening optimistic UI mutations — see
    /// `QueueAction::FocusOnSong`.
    pub current_entry_id: Option<u64>,
    pub song_id: Option<String>,
    /// The radio station `handle_tick` built this update for (its
    /// `active_playback` snapshot at dispatch), `None` for a queue tick. The
    /// art, title and `song_id` all describe that item, so a result landing
    /// after a queue/radio switch is recognisable as describing the old one
    /// (see `tick_matches_active_item`).
    pub station_id: Option<String>,
    pub format_suffix: String,
    pub sample_rate: u32,
    /// Whether the CURRENTLY-PLAYING stream was actually built bit-perfect
    /// (build-time fact from the renderer, not the live setting). Drives the
    /// honest now-playing badge so a mid-track toggle can't claim BIT-PERFECT
    /// for a stream still on the DSP path.
    pub current_stream_bit_perfect: bool,
    /// Bitrate in kbps (e.g., 320 for MP3, 1411 for CD-quality FLAC)
    pub bitrate: u32,
    /// Whether the engine can seek the item it plays
    /// (`CustomAudioEngine::seekable`): false for a station and for a song
    /// the server transcodes on the fly that the engine can't reopen at an
    /// offset (one nokkvi did not ask for, or a server without
    /// `transcodeOffset`).
    pub seekable: bool,
    /// Whether the playing song is the server's live transcode
    /// (`CustomAudioEngine::is_live_transcode`): lossy whatever the file is.
    pub live_transcode: bool,
    /// Whether the queue song's stream is its own file, a transcode, or
    /// can't be told (`StreamOrigin::of`); only the file can show BIT-PERFECT.
    /// `Unknown` for a radio tick.
    pub stream_origin: crate::state::StreamOrigin,
    /// Live ICY-metadata parsed by IcyMetadataReader
    pub live_icy_metadata: Option<String>,
    /// Tagged BPM of the current song, if the file/server reports one.
    /// Optional because not all music has BPM metadata; the boat
    /// physics falls back to the spectral-flux envelope when absent.
    pub bpm: Option<u32>,
    /// `Nokkvi.seek.epoch` as it stood when `handle_tick` read the engine.
    /// `handle_playback_state_updated` drops an update whose epoch no longer
    /// matches: that update was built before a seek (or while one was in
    /// flight), so its clock, its listening-time delta and its MPRIS push all
    /// describe a position the user has already moved away from.
    pub seek_epoch: u64,
    /// The engine's next-track epoch (`CustomAudioEngine::next_track_epoch`),
    /// read under the same engine lock as the position. It moves whenever the
    /// prepared next track is thrown away, which reopens the UI's gapless
    /// prep latch.
    pub next_track_epoch: u64,
    /// Why a seek that reopened the stream failed since the last tick
    /// (`CustomAudioEngine::take_seek_failure`); the old stream played on.
    /// Shown once as a warning.
    pub seek_failure: Option<nokkvi_data::audio::engine::SeekFailure>,
    /// The stream that plays: codec, live bitrate, delivery, how a seek
    /// moves, whether nokkvi asked for the transcode (`origin` is left at
    /// its default: `stream_origin` above carries it).
    pub stream_status: crate::state::StreamStatus,
    /// A requested transcode's stream dropped and could not be resumed
    /// since the last tick (`CustomAudioEngine::take_stream_lost`): its song
    /// ended early. Shown once as a warning.
    pub stream_lost: bool,
    /// Songs after the current one in play order (`QueueManager::runway`),
    /// read under the same queue lock as `current_index`; `None` with no
    /// current row. Autoplay's fill trigger reads it.
    pub autoplay_runway: Option<usize>,
    /// How many times the queue ran out (`AppService::queue_ran_out_epoch`;
    /// starts at 0 with every login). Autoplay resumes when it moves.
    pub queue_ran_out_epoch: u64,
}

/// Async lyrics-resolve pipeline messages, carried by `Message::LyricsLoader`.
#[derive(Debug, Clone)]
pub enum LyricsLoaderMessage {
    /// The post-song-change debounce window elapsed; fire the resolve if this
    /// song is still current (a skip storm supersedes it via the epoch/id guard
    /// before any network request is sent).
    DebounceElapsed { song_id: String, epoch: u64 },
    /// A resolve finished. `doc` is empty/unsynced on a no-match (rendered as
    /// the empty state). Applied only under the stale-load guard.
    Loaded {
        song_id: String,
        doc: Box<nokkvi_data::types::lyrics::LrcDocument>,
        epoch: u64,
    },
    /// A next-track prefetch finished; parked in `pending_next` for
    /// `promote_next` to swap in synchronously at the transition.
    PrefetchLoaded {
        song_id: String,
        doc: Box<nokkvi_data::types::lyrics::LrcDocument>,
    },
}

/// Waveform seek bar results, carried by `Message::Waveform` (see
/// `update/waveform.rs`). Each carries the number of the job that produced it
/// (`WaveformState::started`), so a late result from a dropped job leaves a
/// newer job alone.
#[derive(Debug, Clone)]
pub enum WaveformMessage {
    /// A cache lookup finished.
    Looked {
        job: u64,
        song_id: String,
        lookup: nokkvi_data::services::waveform::WaveformLookup,
    },
    /// A scan finished. `scanning` is whether the session still scans after
    /// it (a too-slow scan turns scanning off).
    Scanned {
        job: u64,
        song_id: String,
        end: Result<nokkvi_data::services::waveform::ScanEnd, String>,
        scanning: bool,
    },
    /// The song after `for_current` in play order (`None` at the end).
    NextFound {
        job: u64,
        for_current: String,
        next: Option<String>,
    },
}

/// Playback-related messages, namespaced under `Message::Playback(..)`
#[derive(Debug, Clone)]
pub enum PlaybackMessage {
    Tick,
    /// Grouped playback state update (replaces 16 positional params)
    PlaybackStateUpdated(Box<PlaybackStateUpdate>),
    TogglePlay,
    Play,
    Pause,
    Stop,
    NextTrack,
    /// A Next under Consume found no song: it can have taken the last one out
    /// of the queue, so the rows are loaded again.
    QueueRanOut,
    PrevTrack,
    ToggleRandom,
    RandomToggled(bool),
    ToggleRepeat,
    /// Set repeat mode to a specific value — used by MPRIS `LoopStatus`
    /// (`playerctl`, KDE Plasma media controls, GNOME Shell extensions),
    /// which emits the target mode directly rather than a cycle request.
    /// The on-screen repeat button still uses `ToggleRepeat`.
    SetRepeatMode(nokkvi_data::types::queue::RepeatMode),
    RepeatToggled(bool, bool),
    ToggleConsume,
    ConsumeToggled(bool),
    /// Turn Autoplay on or off (player bar, kebab, hotkey, CLI).
    ToggleAutoplay,
    /// Turn private mode on or off (app menu, hotkey, tray, CLI).
    TogglePrivateMode,
    /// An Autoplay fill (`AppService::autoplay_top_up`) answered.
    AutoplayFilled {
        after_run_out: bool,
        fill: crate::state::AutoplayFill,
    },
    /// Autoplay went off and its unplayed rows were cleared: how many.
    AutoplayCleared {
        removed: usize,
    },
    /// The resume into an Autoplay batch after the queue ran out answered:
    /// whether it played (`AppService::resume_into_autoplay`).
    AutoplayResumed {
        played: bool,
    },
    ToggleSoundEffects,
    SfxVolumeChanged(f32),
    CycleVisualization,
    ToggleCrossfade,
    ToggleBitPerfect,
    /// Result of the off-thread `/proc/asound` device-rate probe for the honest
    /// bit-perfect badge. `generation` is the dispatch id (only the latest is
    /// applied, so an out-of-order stale probe can't clobber a fresher result);
    /// `track_rate` is the rate at dispatch time (dropped if the track changed
    /// under it); `device_rate` is the real ALSA clock, or `None` when unknown.
    BitPerfectDeviceRateProbed {
        generation: u64,
        track_rate: u32,
        device_rate: Option<u32>,
        /// The app holding the sink at a different rate (when resampled + the
        /// PipeWire graph could be read) — the "who" of the blocker diagnostic.
        holder: Option<String>,
    },
    Seek(f32),
    /// Move the playhead by this many seconds from wherever the ENGINE is
    /// (negative rewinds). The arithmetic happens in the backend under one
    /// engine-lock acquisition — see `PlaybackController::seek_relative` — so
    /// repeats from a held key accumulate rather than all landing on one
    /// frozen UI clock.
    SeekRelative(f32),
    /// A dispatched seek landed at `landed` seconds; `None` when the backend
    /// errored. Clears the in-flight flag and dispatches whatever merged
    /// behind it.
    ///
    /// `epoch` is `Nokkvi.seek.epoch` as it stood when the seek was
    /// dispatched. A result carrying any other epoch belongs to a seek the app
    /// has moved on from — a logout or session expiry cleared the cluster
    /// while the task was in flight — and is ignored outright, so it can
    /// neither write a dead session's position onto the clock (nor onto D-Bus)
    /// nor clear the in-flight flag a LATER seek is relying on.
    SeekApplied {
        epoch: u64,
        landed: Option<f32>,
    },
    VolumeChanged(f32),
    /// Discrete user-committed volume value — always persists to disk
    /// regardless of the in-flight 500ms `VolumeChanged` throttle. Covers
    /// slider drag-release (the final cursor position once the user lets
    /// go) and individual wheel notches (each notch is an atomic gesture
    /// with no "still scrolling" state). Without bypassing the throttle,
    /// commits that fit inside the 500ms window silently drop on next
    /// launch.
    VolumeCommitted(f32),
    /// Result of persisting the volume from `VolumeChanged` / `VolumeCommitted`.
    VolumeSaved(Result<(), String>),
    /// A queue play (play attempt `attempt`) failed while the station it
    /// switched away from was still the engine's source.
    QueuePlayFailedOnStation {
        attempt: u64,
    },
    /// Trigger gapless preparation when track is ~80% complete
    PrepareNextForGapless,
    /// Persisted player settings loaded from redb
    PlayerSettingsLoaded(Box<LivePlayerSettings>),
    /// Initialize scrobble state with current song ID from persisted queue
    InitializeScrobbleState(Option<String>),
    /// Live ICY-metadata parsed from internet radio stream (Artist, Title)
    RadioMetadataUpdate(Option<String>, Option<String>),
}

/// A song whose scrobble submission is in flight or confirmed, with the album
/// and artist ids read from the loaded rows when the submission was sent
/// (`Nokkvi::scrobbled_song`), since the row may be gone (consume) by the
/// time the server answers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScrobbledSong {
    pub song_id: String,
    pub album_id: Option<String>,
    pub artist_id: Option<String>,
}

impl ScrobbledSong {
    /// The `refreshResource` Navidrome sends for a confirmed scrobble names the
    /// song, its album and its album artist (`core/scrobbler/play_tracker.go`),
    /// whose play counts and last-played dates it just bumped. This carries
    /// the row's track artist id instead, which is enough: the reload keys
    /// only on which kinds are named, never on the ids. A kind whose id is
    /// unknown (the row was gone at submit time) is left out, so that rare
    /// scrobble reloads only the Songs list.
    pub fn library_change(&self) -> crate::services::navidrome_sse::LibraryChange {
        crate::services::navidrome_sse::LibraryChange {
            song_ids: vec![self.song_id.clone()],
            album_ids: self.album_id.iter().cloned().collect(),
            artist_ids: self.artist_id.iter().cloned().collect(),
            ..Default::default()
        }
    }
}

/// Scrobbling-related messages, namespaced under `Message::Scrobble(..)`
#[derive(Debug, Clone)]
pub enum ScrobbleMessage {
    /// timer_id, song_id - debounced "now playing" notification
    NowPlaying(u64, String),
    /// Submit a scrobble for `song_id`. `play` is the tracked play it is
    /// for (`ScrobbleState::play`), read when the submission was decided:
    /// the previous song's goes out after the tracker moved on.
    Submit { song_id: String, play: u64 },
    /// Submission result for that `play`. `Ok` carries the scrobbled song so
    /// the UI can bump its local play count and refresh the lists the play
    /// changed.
    SubmissionResult {
        play: u64,
        result: Result<ScrobbledSong, ScrobbleError>,
    },
    /// Now-playing heartbeat result — does not affect server play counts.
    NowPlayingResult(Result<(), ScrobbleError>),
    /// The server took back its now-playing entry (private mode went on).
    NowPlayingWithdrawn(Result<(), ScrobbleError>),
    /// song_id — the song starts again from its top with no song change in
    /// between, which the tick cannot see: a lap (a track ended and the same
    /// song plays again: repeat-one, a one-song queue under Repeat, the same
    /// song on the next queue row) or a start by hand (the playing row
    /// clicked again, Play after Stop, the first Play of a restored song).
    /// Submits the play before if it is owed and starts a new one.
    SongStartedAgain(String),
    /// timer_id, song_id — periodic now-playing heartbeat. Fired ~30s after a
    /// successful now-playing send so the server's ephemeral now-playing entry
    /// does not age out during a long single track. Re-emits a `NowPlaying`
    /// only when still live (matching timer_id, playing, not paused, queue
    /// playback); otherwise it is a no-op.
    NowPlayingRefresh(u64, String),
    /// Submit a now-playing update for an internet-radio track DIRECTLY to the
    /// configured scrobble services (ListenBrainz, Last.fm). Radio has no Navidrome song
    /// id, so it bypasses the Subsonic relay entirely.
    RadioNowPlaying(ScrobbleTrack),
    /// Submit a completed listen for a radio track, timestamped at the track's
    /// start (unix seconds), to the requested `targets` (a retry narrows to the
    /// not-yet-succeeded targets).
    RadioSubmit(ScrobbleTrack, i64, ScrobbleTargets),
    /// Per-target outcome of a radio now-playing. Best-effort: a failure is
    /// logged only (a failed radio now-playing must not toast-spam during
    /// normal listening); a dropped Last.fm session is the one toast.
    RadioResult(RadioSubmitOutcome),
    /// Per-target outcome of a radio scrobble SUBMIT, carrying the `(artist,
    /// title)` it was for so the timer can latch each target on success or
    /// re-arm it on failure (`RadioScrobbleState::mark_outcome`). A stale result
    /// (track since changed) is ignored by the key match.
    RadioSubmitResult {
        artist: String,
        title: String,
        outcome: RadioSubmitOutcome,
    },
    /// Result of a ListenBrainz token set/verify action (settings GUI). Toasted
    /// as explicit user feedback. `Ok(None)` = token cleared (disconnected);
    /// `Ok(Some(name))` = connected (name may be empty for endpoints that omit
    /// it); `Err` = the failure reason.
    RadioVerifyResult(Result<Option<String>, String>),
    /// Last.fm desktop-auth step 1 result: `Ok((token, authorize_url))` →
    /// open the browser + the confirm dialog; `Err` → toast.
    LastfmAuthStarted(Result<(String, String), String>),
    /// Last.fm credentials-saved / connect result (toasted). `Ok("")` = creds
    /// saved; `Ok(name)` = connected as `name`; `Err` = the failure reason.
    LastfmAuthResult(Result<String, String>),
}

/// Hotkey action messages, namespaced under `Message::Hotkey(..)`
#[derive(Debug, Clone)]
pub enum HotkeyMessage {
    ClearSearch,
    /// Zoom In / Zoom Out / Reset Zoom: step the Interface Scale
    /// (`Nokkvi::handle_zoom`).
    Zoom(nokkvi_data::types::player_settings::ZoomStep),
    /// A TV remote's Back: `ClearSearch`, except that with nothing left to back
    /// out of it highlights the view tabs (`Nokkvi::handle_back`).
    RemoteBack,
    /// Highlight the nav bar's tabs for the arrow keys (a TV remote's Menu),
    /// or drop the highlight when it is already up.
    FocusNavigation,
    CycleSortMode(bool),
    /// Seek by the Seek Step setting: `true` = forward, `false` = backward.
    ///
    /// Shares the horizontal-arrow context helper with `CycleSortMode`, so
    /// wherever the arrows already EDIT something — the Trawl tray, a Settings
    /// value — these keys do that instead of seeking, and a user rebinding
    /// either pair keeps both behaviours.
    SeekStep(bool),
    CenterOnPlaying,
    ToggleStar,
    /// Set a song's starred flag locally (song_id, starred): the user's own
    /// change, or the restore after the server refused it. The flag only; a
    /// love's five stars wait for [`SongLoved`](Self::SongLoved).
    SongStarredStatusUpdated(String, bool),
    /// The server took a love on a song (song_id): rate it five stars,
    /// locally and on the server.
    SongLoved(String),
    /// Update starred status locally (album_id, new_starred_status)
    AlbumStarredStatusUpdated(String, bool),
    /// Update starred status locally for artist (artist_id, new_starred_status)
    ArtistStarredStatusUpdated(String, bool),
    /// Update starred status locally for a playlist (playlist_id, new_starred_status)
    PlaylistStarredStatusUpdated(String, bool),

    /// Add centered album/song to queue (Shift+A)
    AddToQueue,
    SaveQueueAsPlaylist,
    /// Remove centered item from queue (Ctrl+D) - Queue view only
    RemoveFromQueue,
    /// Clear entire queue (Shift+D) - Queue view only
    ClearQueue,
    FocusSearch,
    /// Increase rating of centered item by 1 (max 5)
    IncreaseRating,
    /// Decrease rating of centered item by 1 (min 0)
    DecreaseRating,
    /// Update song rating locally (song_id, new_rating)
    SongRatingUpdated(String, u32),
    /// Increment a song's local play count by 1 after a successful scrobble.
    SongPlayCountIncremented(String),
    /// Update album rating locally (album_id, new_rating)
    AlbumRatingUpdated(String, u32),
    ArtistRatingUpdated(String, u32),
    /// Update playlist rating locally (playlist_id, new_rating)
    PlaylistRatingUpdated(String, u32),
    /// The server took nokkvi's star or rating on a playlist (playlist_id).
    /// The list reloads only under a sort that orders by it.
    PlaylistAnnotated(String),
    /// Expand/collapse center item inline (Shift+Enter)
    ExpandCenter,
    /// Move centered queue track up (Shift+↑)
    /// Edit the centered Playlists-view row — kind-dispatched: rules
    /// session for owned smart, Tracks editor for regular, ownership toast
    /// for unowned smart. The keyboard front door the mouse-only entry
    /// points were missing.
    EditCenteredPlaylist,
    /// Save the Trawl mix as an ordinary playlist (Shift+P) — mix-builder
    /// only; a quiet no-op with the modal closed.
    TrawlSaveAsPlaylist,
    MoveTrackUp,
    /// Move centered queue track down (Shift+↓)
    MoveTrackDown,
    /// Open Get Info modal for centered item (Shift+I)
    GetInfo,
    /// Find Similar songs for the currently playing track (Shift+S)
    FindSimilar,
    /// Show Top Songs for the currently playing track's artist (Shift+T)
    FindTopSongs,
    /// Open Similar Artists for the focused row's artist (Shift+R); again
    /// closes it.
    SimilarArtists,
    /// Build an Instant Mix like the focused row (or the selection).
    InstantMix,
    /// Settings edit value up (enable) or down (disable)
    EditValue(bool),
    /// Settings sidebar category motion: true = next, false = previous
    SettingsCategoryMotion(bool),
    /// Refresh data for the current active view (except Queue/Settings)
    RefreshView,
    /// Start a Roulette spin on the current pane's view (Ctrl+R).
    /// Resolves the target view at dispatch time, then forwards to
    /// `RouletteMessage::Start`. Settings is a natural no-op (zero items).
    StartRoulette,
}

/// Discriminant for genre vs playlist collage artwork pipelines
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CollageTarget {
    Genre,
    Playlist,
}

/// The album ids one genre's or playlist's collage resolved to, with the
/// row version they were asked for (`CollageArtworkItem::collage_version`).
/// Empty when the request failed or the item holds no album.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CollageIds {
    pub id: String,
    pub version: String,
    pub album_ids: Vec<String>,
}

/// Outcome of a mini (80px) cover fetch, so the loaded-handlers can tell a
/// DETERMINISTIC "no art for this id" (safe to negative-cache) from a TRANSIENT
/// failure (HTTP 429 throttle / timeout / empty body — re-attempt on the next
/// prefetch revisit, never cached). Distinguishing them is what keeps a single
/// throttle drop from permanently blanking a thumbnail that actually has art.
#[derive(Debug, Clone)]
pub enum MiniArt {
    /// Decoded cover handle.
    Loaded(image::Handle),
    /// Navidrome has no artwork for this id (code-70 / non-image 200 body, per
    /// `nokkvi_data::backend::albums::is_missing_artwork`). Negative-cacheable.
    Missing,
    /// Transient failure — record nothing so the next revisit re-attempts.
    Transient,
}

impl MiniArt {
    /// Classify a raw 80px artwork fetch result: `Ok` → `Loaded`; a deterministic
    /// `NonImageResponse` (code-70) → `Missing`; any other error → `Transient`.
    pub fn from_fetch(result: anyhow::Result<Vec<u8>>) -> Self {
        match result {
            Ok(bytes) => MiniArt::Loaded(image::Handle::from_bytes(bytes)),
            Err(e) if nokkvi_data::backend::albums::is_missing_artwork(&e) => MiniArt::Missing,
            Err(_) => MiniArt::Transient,
        }
    }
}

/// Outcome of a "Set Custom Artwork…" / "Reset Artwork" round-trip, flattened
/// to a Clone-able payload at the task boundary (typed errors can't cross the
/// `Message` boundary — same convention as the `Result<_, String>` loaders).
#[derive(Debug, Clone)]
pub enum CustomArtworkOutcome {
    /// The server accepted the upload / delete.
    Applied,
    /// The user dismissed the file picker — a silent no-op.
    Cancelled,
    /// The upload/DELETE **API call** failed; carries the flattened detail
    /// (`NokkviError::is_unauthorized_str` / `is_forbidden_str` match on it).
    /// Only server-side failures may land here — see [`Self::LocalFailed`].
    Failed(String),
    /// The **local** pick/read step failed (file unreadable, over the size
    /// ceiling). Kept apart from [`Self::Failed`] by ORIGIN so the detail —
    /// which embeds the user-picked path — can never flow through the
    /// substring-based server-error classifiers (a folder literally named
    /// "Unauthorized Bootlegs" must not trigger session teardown). Surfaced
    /// as a plain error toast, verbatim.
    LocalFailed(String),
}

/// Artwork pipeline messages, namespaced under `Message::Artwork(..)`
///
/// Covers shared album artwork, collage artwork (genre/playlist), and song artwork.
#[derive(Debug, Clone)]
pub enum ArtworkMessage {
    // --- Shared Album Artwork ---
    /// `(album_id, updated_at, MiniArt)`. `updated_at` is the cache-buster the
    /// fetch URL carried; on `MiniArt::Loaded` it is recorded into
    /// `album_art_versions` in lockstep with the handle so a later server cover
    /// change is a version-aware prefetch miss (N17). `MiniArt::Missing` is
    /// negatively cached; `MiniArt::Transient` records nothing.
    Loaded(String, Option<String>, MiniArt),
    LargeLoaded(String, Option<image::Handle>),
    LargeArtistLoaded(String, Option<image::Handle>),
    /// The full-size cover staged for `id` (`ArtworkState::large_staging`,
    /// the handle `handle_id`) is on the GPU, `allocation` holding it there,
    /// or with `None` could not be put there (a decode error, no window
    /// open): either way the panel is given it now.
    LargeStaged {
        id: String,
        handle_id: iced::advanced::image::Id,
        allocation: Option<image::Allocation>,
    },
    LoadLarge(String),
    /// A navigation step in `source`'s list (`None`: the Similar tab, as in
    /// `Nokkvi::current_target_view`) centred a row: its big panel cover is
    /// fetched now, or once the full-size cover on its way lands
    /// (`PanelArtGate`), or after `PANEL_ART_OVERDUE` (`Nokkvi::panel_art_step`).
    /// Sent by a path that plans the step while it borrows the rows (the
    /// queue's viewport warm); the others call `panel_art_step` directly.
    PanelArtStep {
        source: Option<crate::View>,
        target: crate::state::PanelArt,
    },
    /// The overdue timer of a row that waited, in `source`'s list, for the
    /// cover on its way (`PANEL_ART_OVERDUE`).
    PanelArtOverdue {
        source: Option<crate::View>,
        target: crate::state::PanelArt,
    },
    /// Force-refresh a specific album's artwork (evict all cached sizes, re-fetch).
    /// User-initiated: shows "Refreshing artwork…" / "Artwork refreshed" toasts.
    RefreshAlbumArtwork(String),
    /// Result of a refresh: (album_id, thumb_handle, large_handle).
    RefreshComplete(String, Option<image::Handle>, Option<image::Handle>),

    /// Result of the lyrics cover-blur job: `(album_id, level, source_id,
    /// blurred)`. `blurred = None` records a decode failure so the tick's
    /// dispatch gate negative-caches this exact source instead of re-firing.
    LyricsBlurReady(
        String,
        nokkvi_data::types::player_settings::LyricsBackdropBlur,
        iced::advanced::image::Id,
        Option<image::Handle>,
    ),
    /// Result of the Now Playing card's tint job (`update/cover_card.rs`).
    CoverCardTintReady(Box<crate::state::CoverCardTint>),
    /// Result of the job that makes the card's small cover and Frosted's
    /// ground (`update/cover_card.rs`).
    CoverCardFrostReady(Box<crate::state::CoverCardFrostRead>),
    /// The renderer's answer to keeping one of the lyrics backdrop's covers on
    /// the GPU: `cover` is the frosted cover itself or its sharp source, and
    /// `frosted` names the cached blur it was asked for. `answer` is `None`
    /// when no window could take the request.
    LyricsCoverHeld {
        frosted: iced::advanced::image::Id,
        cover: iced::advanced::image::Id,
        answer: Option<Result<image::Allocation, image::Error>>,
    },

    /// Result of the cover-color job for the playing `owner` (album id, or
    /// `radio:<station id>`): the palette read from artwork handle `source`,
    /// or `None` for a cover with no usable color.
    AccentExtracted {
        owner: String,
        source: iced::advanced::image::Id,
        palette: Option<crate::theme::CoverPalette>,
    },

    // --- Collage Artwork (Genre / Playlist) ---
    LoadCollage(CollageTarget, String, String, String, Vec<String>),
    /// Mini-only variant for non-centered viewport items: skips the up-to-9
    /// collage-tile fetch since only the centered slot displays a 3×3 panel.
    /// On a typical settle this drops total request volume from ~250 to ~25.
    LoadCollageMini(CollageTarget, String, String, String, Vec<String>),
    StartCollagePrefetch(CollageTarget),
    CollageAlbumIdsLoaded(CollageTarget, Vec<CollageIds>),
    /// The tile, and the album ids it was loaded with.
    CollageMiniLoaded(CollageTarget, String, Option<image::Handle>, Vec<String>),
    CollageLoaded(
        CollageTarget,
        String,
        Option<image::Handle>,
        Vec<image::Handle>,
        Vec<String>,
    ),

    // --- Song Artwork ---
    /// `(album_id, updated_at, MiniArt)`. See [`ArtworkMessage::Loaded`] — the
    /// `updated_at` is recorded into `album_art_versions` on `MiniArt::Loaded`.
    SongMiniLoaded(String, Option<String>, MiniArt),

    // --- Radio Station Artwork ---
    /// Mini station-logo fetch finished for the Radios slot list.
    /// `(station_id, MiniArt)`. On `Loaded`, the handle goes into
    /// `artwork.radio_art`; `Missing`/`Transient` are dropped (no negative
    /// cache — radio art is requested only for stations whose `coverArt` token
    /// is present, so a miss is rare and worth re-attempting).
    RadioArtLoaded(String, MiniArt),
    /// Trigger a resolution-sized station-logo fetch for the centered station.
    /// `(station_id)`. Mirrors [`ArtworkMessage::LoadLarge`] for albums.
    LoadRadioLarge(String),
    /// Large station-logo fetch finished. `(station_id, handle)` → stored into
    /// `artwork.radio_large_art`.
    RadioLargeLoaded(String, Option<image::Handle>),
    /// Live now-playing stream (ICY) art captured for a logo-LESS radio station.
    /// `(station_id, source_url, Option<bytes>)` — `Some` on a successful fetch,
    /// `None` on any failure (both `Missing` and `Transient` are dropped here).
    /// The `source_url` is the StreamUrl the bytes came from; the handler drops
    /// the message when it no longer matches `radio_icy_captured[station_id]` (a
    /// newer track superseded it, or a "Refresh Artwork" cleared it), guarding
    /// against out-of-order completions. On a matching success it feeds both
    /// `radio_large_art` and `radio_art` (the logo-less station's identity) AND
    /// persists to the on-disk `RadioArtStore` — persistence lives in the handler
    /// (not the fetch task) so a clear/supersede also suppresses the disk write.
    RadioIcyArtLoaded(String, String, Option<Vec<u8>>),
    /// Remembered radio art loaded from the on-disk `RadioArtStore` at launch:
    /// a list of `(station_id, source_url, bytes)`. Decoded into `radio_art`
    /// and used to seed the ICY dedup map.
    RadioArtHydrated(Vec<(String, String, Vec<u8>)>),

    // --- Custom Artwork (user-uploaded, server-side) ---
    /// "Set Custom Artwork…" pick + upload finished for a radio station.
    /// Carries the station snapshotted at menu time (id for invalidation,
    /// name for the toast) and the flattened outcome.
    RadioCustomArtworkSet(
        nokkvi_data::types::radio_station::RadioStation,
        CustomArtworkOutcome,
    ),
    /// "Reset Artwork" DELETE finished for a radio station.
    RadioCustomArtworkReset(
        nokkvi_data::types::radio_station::RadioStation,
        CustomArtworkOutcome,
    ),
    /// "Set Custom Artwork…" pick + upload finished for a playlist.
    /// `(playlist_id, playlist_name, outcome)` — the name feeds the toast.
    PlaylistCustomArtworkSet(String, String, CustomArtworkOutcome),
    /// "Reset Artwork" DELETE finished for a playlist.
    PlaylistCustomArtworkReset(String, String, CustomArtworkOutcome),
    /// Mini (80px) custom playlist cover fetch finished. `(playlist_id,
    /// version, MiniArt)` — `version` is the `updated_at` cache-buster the
    /// fetch URL carried; on `Loaded` it is recorded into
    /// `playlist_custom_art_versions` so a later server-side cover change is
    /// a version-aware prefetch miss. `Missing` is negatively cached;
    /// `Transient` records nothing (the collage keeps standing and a later
    /// viewport pass re-attempts).
    PlaylistCustomMiniLoaded(String, Option<String>, MiniArt),
    /// Trigger a resolution-sized custom-cover fetch for a playlist whose
    /// `uploaded_image` is set. Mirrors [`ArtworkMessage::LoadRadioLarge`].
    LoadPlaylistCustomLarge(String),
    /// Large custom playlist cover fetch finished. `(playlist_id, handle)` →
    /// stored into `artwork.playlist_custom_large_art`.
    PlaylistCustomLargeLoaded(String, Option<image::Handle>),

    // --- Artwork Pane Drag ---
    /// Resize the artwork column via the split handle. `Change` is per-frame
    /// drag preview; `Commit` fires once on release and persists to TOML.
    /// Dispatched centrally so every view's drag handle routes through one
    /// arm instead of per-view `*Message::ArtworkColumnDrag` variants.
    ColumnDrag(crate::widgets::artwork_split_handle::DragEvent),
    /// Always-Vertical artwork drag — same semantics as `ColumnDrag` but for
    /// the vertical-height split (artwork stacked above the slot list).
    VerticalDrag(crate::widgets::artwork_split_handle::DragEvent),
}

/// All application messages
/// Slot list navigation + view-header messages, routed to current view
#[derive(Debug, Clone)]
pub enum SlotListMessage {
    NavigateUp,
    NavigateDown,
    SetOffset(usize),
    ActivateCenter,
    /// Ctrl+Enter — force a one-shot Shuffle Play of the centered item/selection.
    ActivateCenterShuffled,
    ToggleSortOrder,
    /// Timer-triggered: scrollbar fade animation complete (view, generation_id guard)
    ScrollbarFadeComplete(View, u64),
    /// Timer-triggered: scrollbar seek settled — load artwork for current viewport.
    /// Fires ~150ms after the last seek event (view, generation_id guard).
    SeekSettled(View, u64),
    /// The same for a view shown as a list; `None` is the Similar tab.
    ListRests(Option<View>, u64),
}

/// Roulette (slot-machine random pick) messages, namespaced under
/// `Message::Roulette(..)`. The animation lives entirely on the UI side —
/// no shell calls — and dispatches a normal play action on settle.
#[derive(Debug, Clone)]
pub enum RouletteMessage {
    /// User selected the "Roulette" entry from a view's sort dropdown.
    /// Snapshots item count and starts the indefinite cruise; target and
    /// decel keyframes are rolled later when `Stop` fires.
    Start(View),
    /// User pressed Enter while the wheel was cruising. Rolls the landing
    /// target, builds the decel walk anchored at the keypress instant, and
    /// transitions the spin into its decel phase. No-op if `decel` is
    /// already armed (during the decel walk itself) — the spin is
    /// committed once Stop has fired.
    Stop,
    /// Animation tick from the per-frame subscription.
    Tick(std::time::Instant),
    /// Escape / view change / explicit cancel — restore the original
    /// viewport offset, clear state, no auto-play.
    Cancel,
}

/// Cross-cutting navigation messages — view switches, navigate-and-filter,
/// and navigate-and-expand chains (both top-pane and browsing-pane variants).
/// Handled by `update/navigation.rs`.
///
/// The `Expand` and `ExpandTimeout` variants reuse `PendingExpand` as the
/// carrier — it already encodes the entity kind (Album / Artist / Genre /
/// Song) plus the `for_browsing_pane: bool` discriminator that picks between
/// the top-pane and browsing-pane variants of each chain. Genre intentionally
/// lacks a counterpart in `ItemKind` (see `data/src/types/item_kind.rs`),
/// which is why `PendingExpand` is the right shared carrier here.
#[derive(Debug, Clone)]
pub enum NavigationMessage {
    /// Switch the top pane to a new view.
    SwitchView(crate::View),
    /// A nav item (a tab, or Harbour) was dragged to index `to` among the
    /// items the navigation draws (a bar or a Navigation pane); persists
    /// `nav_tab_order`.
    MoveNavItem {
        item: crate::widgets::nav_bar::NavFocus,
        to: usize,
    },
    /// The Escape being pressed dropped a dragged tab back.
    TabDragCancelled,
    /// A nav item's right-click menu (a tab's, Harbour's): hide
    /// the item wherever the navigation is drawn (persists
    /// `nav_hidden_items`).
    HideNavItem(crate::widgets::nav_bar::NavItem),
    /// The app menu button's right-click menu: move it to its bar's other end.
    MoveMenuButton,
    /// A play just replaced the queue: show the Queue view, as a switch to
    /// it does. With the queue already on screen in a pane of the layout,
    /// the keyboard stays where the play was started and the queue reloads.
    QueueAfterPlay,
    /// Navigate to a view and populate its active filter. `for_browsing_pane`
    /// routes the change into the browsing panel's internal tab instead of
    /// the top pane (Queue stays put in split-view).
    NavigateAndFilter {
        view: crate::View,
        filter: nokkvi_data::types::filter::LibraryFilter,
        for_browsing_pane: bool,
    },
    /// Navigate to the entity's host view, clear any active search/filter, and
    /// page through the unfiltered list until the target id appears, then
    /// auto-expand it inline. `for_browsing_pane` on the inner `PendingExpand`
    /// chooses between the top-pane and browsing-pane variant of the chain.
    Expand(crate::state::PendingExpand),
    /// Internal: 2s after a find-and-expand chain starts, this checks whether
    /// the carried target is still pending and shows a "Finding {entity}…"
    /// toast if so. No-op when the find resolved within the threshold.
    /// Songs only enter the chain via the CenterOnPlaying (Shift+C) fallback.
    ExpandTimeout(crate::state::PendingExpand),
}

/// Cross-cutting Find/Similar lookup messages — triggered from any view to
/// query similar/top songs.
///
/// Distinct from `Message::Similar(SimilarMessage)`, which is the Similar
/// VIEW's per-view message. `FindMessage` covers the cross-view triggers and
/// the API response that populates the Similar tab.
#[derive(Debug, Clone)]
pub enum FindMessage {
    /// Trigger "Find Similar" from any view — opens browsing panel, fires
    /// getSimilarSongs2. `seed_name` is the song/album/artist's display name.
    Similar { id: String, seed_name: String },
    /// Trigger "Top Songs" for an artist — opens browsing panel, fires getTopSongs.
    /// `artist_id` is sent instead of the name when the server supports it;
    /// `None` where the caller has no id (a radio track's ICY artist).
    TopSongs {
        artist_name: String,
        artist_id: Option<String>,
    },
    /// API response for similar/top songs (generation counter, result, source).
    Loaded(
        u64,
        Result<Vec<nokkvi_data::types::song::Song>, String>,
        crate::state::SimilarSource,
    ),
}

/// What an Instant Mix is asked to be like: the rows the user picked, and
/// the words a toast names them with.
#[derive(Debug, Clone)]
pub struct MixRequest {
    pub seeds: MixSeeds,
    /// What follows "like" in a toast: one row by its quoted name
    /// (`'Blue Train'`), several by count (`3 albums`).
    pub like: String,
    /// Whether a lone song seed plays first, ahead of its mix. True for a
    /// song the user pointed at; false for Harbour's pre-drawn picks, which
    /// only say what the mix is like (a single pick is a song just heard).
    pub lead_with_seed: bool,
}

/// The rows an Instant Mix is built from.
#[derive(Debug, Clone)]
pub enum MixSeeds {
    /// Library rows of any kind: songs, albums, artists, genres, playlists.
    Items(Vec<nokkvi_data::types::batch::BatchItem>),
    /// Queue songs by id. The UI holds only projected queue rows; the
    /// backend reads each full `Song` from the queue's pool when the mix is
    /// resolved (`AppService::queue_song`).
    QueueSongs(Vec<String>),
}

impl MixSeeds {
    pub(crate) fn is_empty(&self) -> bool {
        match self {
            Self::Items(items) => items.is_empty(),
            Self::QueueSongs(ids) => ids.is_empty(),
        }
    }

    /// Whether the seeds are exactly one song, the one with `song_id`.
    pub(crate) fn is_only_song(&self, song_id: &str) -> bool {
        use nokkvi_data::types::batch::BatchItem;
        match self {
            Self::Items(items) => {
                matches!(&items[..], [BatchItem::Song(song)] if song.id == song_id)
            }
            Self::QueueSongs(ids) => matches!(&ids[..], [id] if id == song_id),
        }
    }
}

impl MixRequest {
    /// A request for the rows a library menu resolved, each with the label
    /// its Trawl chip would carry. No rows, no request.
    pub(crate) fn from_seeds(seeds: Vec<nokkvi_data::types::trawl::TrawlSeed>) -> Option<Self> {
        use nokkvi_data::{types::trawl::TrawlSeedKind, utils::noun::Noun};
        let like = match &seeds[..] {
            [] => return None,
            [one] => format!("'{}'", one.label),
            [first, rest @ ..] => {
                let kind = first.key().0;
                let noun = if rest.iter().all(|seed| seed.key().0 == kind) {
                    match kind {
                        TrawlSeedKind::Song => Noun::SONG,
                        TrawlSeedKind::Album => Noun::ALBUM,
                        TrawlSeedKind::Artist => Noun::ARTIST,
                        TrawlSeedKind::Genre => Noun::GENRE,
                        TrawlSeedKind::Playlist => Noun::PLAYLIST,
                    }
                } else {
                    Noun::ITEM
                };
                noun.count(seeds.len())
            }
        };
        Some(Self {
            seeds: MixSeeds::Items(seeds.into_iter().map(|seed| seed.item).collect()),
            like,
            lead_with_seed: true,
        })
    }

    /// A request for one queue song, named by its title.
    pub(crate) fn for_queue_song(song_id: String, title: &str) -> Self {
        Self {
            seeds: MixSeeds::QueueSongs(vec![song_id]),
            like: format!("'{title}'"),
            lead_with_seed: true,
        }
    }

    /// A request for the queue rows a menu resolved, as `(song id, title)`.
    /// No rows, no request.
    pub(crate) fn for_queue_rows(rows: Vec<(String, String)>) -> Option<Self> {
        let like = match &rows[..] {
            [] => return None,
            [(_, title)] => format!("'{title}'"),
            _ => nokkvi_data::utils::noun::Noun::SONG.count(rows.len()),
        };
        Some(Self {
            seeds: MixSeeds::QueueSongs(rows.into_iter().map(|(id, _)| id).collect()),
            like,
            lead_with_seed: true,
        })
    }
}

/// What a mix's landing needs to know about its ask
/// (`Nokkvi::mix_ticket`).
#[derive(Debug, Clone)]
pub struct MixTicket {
    /// The seeds' name ([`MixRequest::like`]).
    pub like: String,
    /// The one seed is the queue's current song at the ask, playing or
    /// paused: it keeps its place and the mix replaces the rest of the queue.
    pub keeps_playing: bool,
    /// That song was paused at the ask: the landing resumes it, since the
    /// ask means "play". Playing at the ask and paused since, it stays
    /// paused: the pause is the newer word.
    pub resume: bool,
    /// The view the user asked from. Still there when the mix lands, they
    /// go to the Queue as after any play; gone elsewhere, they stay.
    pub asked_from: View,
    /// `PlaybackState::play_attempt` at the ask: a play started since has
    /// outrun the mix.
    pub play_attempt: u64,
    /// The station tuned in at the ask (stream URL): another one since has
    /// outrun the mix.
    pub station: Option<String>,
}

/// How a mix's resolve ended.
#[derive(Debug, Clone)]
pub enum MixOutcome {
    /// The mix, and the song that leads it: a mix asked for one song plays
    /// that song first (unless it is the one playing, which stays).
    Songs {
        lead: Option<Box<nokkvi_data::types::song::Song>>,
        songs: Vec<nokkvi_data::types::song::Song>,
    },
    /// The server answered and nothing was similar.
    NothingFound,
    /// The server rejected the session.
    SessionExpired,
    /// Anything else, as text for the toast.
    Failed(String),
}

/// The songs a resolved mix plays: its lead, when it has one, then the mix.
pub(crate) type ResolvedMixSongs = (
    Option<nokkvi_data::types::song::Song>,
    Vec<nokkvi_data::types::song::Song>,
);

impl MixOutcome {
    pub(crate) fn of(result: anyhow::Result<ResolvedMixSongs>) -> Self {
        use nokkvi_data::{backend::instant_mix::NOTHING_SIMILAR_ERROR, types::error::NokkviError};
        match result {
            Ok((lead, songs)) => Self::Songs {
                lead: lead.map(Box::new),
                songs,
            },
            Err(e) if NokkviError::is_unauthorized(&e) => Self::SessionExpired,
            Err(e) if e.root_cause().to_string() == NOTHING_SIMILAR_ERROR => Self::NothingFound,
            Err(e) => Self::Failed(e.to_string()),
        }
    }
}

/// Instant Mix messages, namespaced under `Message::InstantMix(..)`
/// (`update/instant_mix.rs`).
#[derive(Debug, Clone)]
pub enum InstantMixMessage {
    /// A mix's resolve landed. Session-scoped through `shell_task`.
    Resolved {
        ticket: MixTicket,
        outcome: MixOutcome,
    },
}

/// The pane layout and its editor (`update/layout.rs`): the `pane_grid`'s own
/// events, the editor's controls on each pane's title bar and in the banner,
/// and focus moves between panes.
#[derive(Debug, Clone)]
pub enum LayoutMessage {
    /// A press landed in a pane: its view takes the keyboard.
    PaneClicked(iced::widget::pane_grid::Pane),
    /// A divider drag step.
    Resized(iced::widget::pane_grid::ResizeEvent),
    /// The settle timer of the divider drag step with this generation ran
    /// out: save the layout unless a later step came.
    ResizeSettled(u64),
    /// A pane picked up, dropped or let go by its title bar.
    Dragged(iced::widget::pane_grid::DragEvent),
    /// Split a pane in two; the new half starts empty.
    Split(
        iced::widget::pane_grid::Pane,
        nokkvi_data::types::pane_layout::SplitAxis,
    ),
    /// Close a pane; its neighbour takes the room.
    Close(iced::widget::pane_grid::Pane),
    /// Split the docked player bar: the bar becomes a pane of its own where
    /// it was docked, with an empty pane beside it (`Row`) or under it
    /// (`Column`).
    SplitPlayerBar(nokkvi_data::types::pane_layout::SplitAxis),
    /// Put a panel into a pane (`Empty` clears it).
    SetPanel(
        iced::widget::pane_grid::Pane,
        nokkvi_data::types::pane_layout::PanelKind,
    ),
    /// Bring a tab of a pane that holds several panels up.
    ShowTab(
        iced::widget::pane_grid::Pane,
        nokkvi_data::types::pane_layout::PanelKind,
    ),
    /// Step to the next (`true`) or previous tab of the pane the keyboard
    /// is in, or of the pane whose tabs were used last.
    CycleTab(bool),
    /// Open or close the "add a tab" picker in a pane (the editor).
    PickTab(iced::widget::pane_grid::Pane),
    /// Open or close the "choose another panel" picker in a pane (the
    /// editor): the pane keeps its panel, and the bars docked on it, until
    /// one is picked.
    PickPanel(iced::widget::pane_grid::Pane),
    /// Add a panel to a pane as a new tab, and bring it up.
    AddTab(
        iced::widget::pane_grid::Pane,
        nokkvi_data::types::pane_layout::PanelKind,
    ),
    /// Take a tab out of a pane.
    RemoveTab(
        iced::widget::pane_grid::Pane,
        nokkvi_data::types::pane_layout::PanelKind,
    ),
    /// A row of a pane's right-click menu set one of the settings the menu
    /// lists (`update/pane_settings.rs`): the cover's fit, the lyrics' look,
    /// the visualizer's mode, the strip's fields.
    SetPaneSetting(
        crate::update::pane_settings::PaneSetting,
        crate::update::pane_settings::PaneSettingValue,
    ),
    /// A pane menu's "Reset to Defaults": every setting that panel's menu
    /// lists goes back to its default.
    ResetPaneSettings(nokkvi_data::types::pane_layout::PanelKind),
    /// The Now Playing card's Reset to Defaults: every setting its menu
    /// lists back to its default.
    ResetCoverCardSettings,
    /// Replace the layout with a built-in one, by its key.
    ApplyPreset(&'static str),
    /// Replace the layout with one the user saved, by its name.
    ApplySaved(String),
    /// Ask for a name to save the layout on screen under (the editor's Save
    /// chip): opens the text-input dialog.
    SaveAs,
    /// Save the layout on screen under this name, in place of the layout
    /// the name already holds.
    SaveNamed(String),
    /// Forget the layout saved under this name.
    DeleteSaved(String),
    /// A pane's Keep Size toggle in the editor: keep its width (in a row) or
    /// height (in a column) in pixels whatever the window's size, or let it
    /// follow its share again.
    ToggleFixed(iced::widget::pane_grid::Pane),
    /// A cover pane's Keep Square toggle in the editor: keep the pane the
    /// cover's own shape (as wide as it is tall beside its sibling, as tall
    /// as it is wide above or below it), stepping aside where that leaves
    /// the sibling too little room, or let it follow its share again.
    ToggleSquare(iced::widget::pane_grid::Pane),
    /// The dot on a gap between two panes, in the editor: draw a hairline
    /// in that gap, or stop drawing it.
    ToggleLine(iced::widget::pane_grid::Split),
    /// A saved layout's size toggle in the editor: use it while the window
    /// is as narrow as it is now or narrower, or stop doing so.
    ToggleAutoWidth(String),
    /// The window's size has been still for a moment since this resize
    /// (its number): let the layout rules pick the layout for it.
    AutoLayoutSettled(u64),
    /// Open or close the layout editor.
    ToggleEdit,
    /// The focus ring's timer ran out: hide the ring unless it was extended
    /// meanwhile.
    FocusRingTick,
    /// The Track Info panel's rows for a song landed (`None`: the fetch
    /// failed).
    TrackInfoLoaded(String, Option<Vec<(String, String)>>),
    /// A bar picked up by its handle in the editor. The release that follows
    /// (the window-level one the cross-pane drag listens to) docks it on the
    /// edge under the cursor.
    ChromeGrabbed(nokkvi_data::types::pane_layout::Chrome),
    /// The sidebar picked up by its handle in the editor, as a bar is.
    SideNavGrabbed,
    /// Dock the sidebar somewhere.
    DockSideNav(nokkvi_data::types::pane_layout::SideDock),
    /// Dock a bar somewhere (`ChromeDock::Default` puts it back).
    DockChrome(
        nokkvi_data::types::pane_layout::Chrome,
        nokkvi_data::types::pane_layout::ChromeDock,
    ),
    /// Move the keyboard to the pane next to the focused one.
    FocusNeighbour(iced::widget::pane_grid::Direction),
}

/// Cross-cutting split-view shell control messages — playlist edit mode,
/// browsing-panel toggle, pane focus, and save flow. Handled by
/// `update/browsing_panel.rs`.
#[derive(Debug, Clone)]
pub enum SplitViewMessage {
    /// Enter split-view playlist editing mode.
    EnterEditMode {
        playlist_id: String,
        playlist_name: String,
        playlist_comment: String,
        playlist_public: bool,
    },
    /// Exit split-view playlist editing mode.
    ExitEditMode,
    /// Toggle browsing panel alongside queue (Ctrl+E).
    ToggleBrowsingPanel,
    /// Toggle keyboard focus between queue and browser panes.
    SwitchPaneFocus,
    /// A press landed in this half: the keyboard follows it.
    PanePressed(crate::state::PaneFocus),
    /// Save current queue as the edited playlist's tracks.
    SavePlaylistEdits,
    /// Playlist edits saved successfully. Carries the server's new `updatedAt`
    /// token (empty when unavailable) so the editor's optimistic-concurrency
    /// guard can advance for a subsequent save in the same still-mounted session.
    PlaylistEditsSaved(String),
    /// A deferred-create session's first Save minted the playlist. The session
    /// adopts the new `id` (becoming an edit session) and seeds its concurrency
    /// guard from `updated_at`.
    PlaylistCreated { id: String, updated_at: String },
    /// A deferred-create Save failed or was refused — clears the in-flight
    /// flag (so a retry is possible) and surfaces the error.
    PlaylistCreateFailed(String),
    /// Enter the smart-playlist RULES editor session (the one-screen create
    /// flow dispatches this directly — no pre-dialog; the session's edit-bar
    /// collects name/comment/public).
    EnterRulesMode { target: RulesEntryTarget },
}

/// Light dispatch payload for `EnterRulesMode` — the handler resolves the
/// full `RulesTarget` (file-backed/sync/updatedAt/rules) from library data
/// or a fetch at open time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RulesEntryTarget {
    Create,
    Edit { playlist_id: String },
}

/// Messages for the rules-editor session (`EditorSessionKind::Rules`).
/// The edit-bar name/comment/public inputs reuse `EditorMessage` (they
/// mutate the shared `PlaylistEditState`); everything rule-form-specific
/// lands here.
#[derive(Debug, Clone)]
pub enum RulesEditorMessage {
    // --- cursor-mode grammar (view-gated keys, not hotkey rows) ---
    CursorMove {
        down: bool,
    },
    /// Tab: step the focused cell within the cursor row (wrapping).
    StepCell,
    /// Left/Right: cycle the focused enum cell's value (conjunction /
    /// field / operator / direction / limit-mode); steps columns on the
    /// edit-bar band.
    CycleCell {
        forward: bool,
    },
    /// Enter in cursor mode — per-cell action (Editing / sub-picker /
    /// toggle / add-row append / JSON-mode entry).
    EnterOnCursor,
    /// Delete/`x` in cursor mode: remove the cursor row (rule / group
    /// header / sort key).
    DeleteCursorRow,
    /// Shift+↑/↓: reorder within reorderable families (sort keys).
    MoveCursorRow {
        up: bool,
    },
    /// Shift+Tab: hop form↔results (a DELIBERATE divergence from Trawl's
    /// control-ring Shift+Tab — a tall 2D form wants Up/Down for control
    /// stepping and Shift+Tab for the pane hop; taught side-by-side in the
    /// docs).
    SwitchPane,
    /// Escape in cursor mode: Discard with dirty-confirm.
    EscapePressed,
    ConfirmDiscard,
    CancelDiscard,
    /// A mouse click on a form cell — moves the cursor there and performs
    /// the same per-cell action as Enter (one write path).
    ClickCell {
        row: usize,
        cell: crate::state::FormCell,
    },

    // --- editing mode ---
    EditingInput(String),
    /// Enter/Tab: commit the buffer into the rules and return to cursor.
    CommitEditing,
    /// Escape: revert the CELL and defocus only — never discards.
    RevertEditing,

    // --- sub-pickers (modal overlays; join the outer hotkey gate) ---
    SubPickerQuery(String),
    SubPickerMove {
        down: bool,
    },
    SubPickerCommit,
    SubPickerCancel,
    /// A mouse click on a sub-picker row — moves the picker cursor there
    /// and commits (the keyboard path's one write path).
    ClickPickerRow(usize),

    // --- date picker (a sub-picker kind with a calendar grid, no list) ---
    /// Step the displayed month one forward/back (‹ › arrows, PageUp/PageDown).
    DatePickerShiftMonth {
        forward: bool,
    },
    /// Keyboard day nav: move the focused day by `by` days, rolling across
    /// month boundaries (Left/Right = ±1, Up/Down = ∓7).
    DatePickerMoveDay {
        by: i64,
    },
    /// A mouse click on a specific day in the displayed month — commits it.
    DatePickerPickDay(u32),
    /// Enter — commit the focused day.
    DatePickerCommit,

    // --- JSON mode ---
    JsonEdited(iced::widget::text_editor::Action),
    /// Escape in JSON mode: clean parse applies + exits; parse error
    /// surfaces the keep-editing / revert two-choice line.
    JsonEscape,
    JsonRevertToLastGood,
    JsonKeepEditing,

    // --- preview / save ---
    /// Ctrl+Enter. M4 interim: create sessions no-op with a hint (no
    /// server object exists); edit sessions run the read-only re-GET of
    /// the SAVED rules. M5 swaps in the true pre-save draft preview.
    Preview,
    /// The read-only tracks+meta re-GET of an edit session's saved rules
    /// (the M4 "Re-evaluate" control).
    ReEvaluate,
    Save,
    /// Fork: finalize under a fresh name, leaving the original untouched.
    SaveAsNew,
    /// Resolve a Save conflict (stale updatedAt) by overwriting anyway.
    ConfirmOverwrite,
    /// Resolve a Save conflict by reloading the server's rules.
    ReloadServerRules,

    /// Edit-bar cover clicked — Set custom artwork (edit sessions open the
    /// file picker; create sessions toast "save first").
    SetCover,
    /// Reset the playlist's custom cover back to the derived quad (edit
    /// sessions with a custom cover only).
    ResetCover,

    // --- create empty state ---
    PresetChosen(usize),
    StartEmpty,
    /// Move the keyboard cursor through the blank-create empty-state list
    /// (Start empty / Import / presets).
    EmptyStateMove {
        down: bool,
    },
    /// Activate the empty-state entry under the keyboard cursor.
    EmptyStateActivate,
    /// Empty-state "Import from .nsp file…" — pick + parse, then load the
    /// criteria into the OPEN session (a disk-backed preset; no server
    /// write happens here, unlike the header-dropdown import flow).
    ImportNsp,
    /// The in-session pick+parse resolved.
    NspParsed(crate::update::nsp_import::NspPickResult),

    // --- async carriers ---
    /// The session-open playlists-list fetch resolved (feeds the
    /// inPlaylist sub-picker + the list-gated diagnostics).
    SessionPlaylistsLoaded(Vec<(String, String)>),
    /// Tag discovery resolved (Err ⇒ hedged validation copy; the picker
    /// degrades to static fields).
    TagsDiscovered(Result<Vec<(String, String, u64)>, String>),
    /// An evaluation read landed (draft preview / observe / re-evaluate).
    /// Stale generations are dropped. `source_id` names the playlist the
    /// rows were read from (the paging source).
    PreviewLoaded {
        generation: u64,
        source_id: String,
        rows: Vec<nokkvi_data::types::song::Song>,
        total: Option<u32>,
        evaluated_at: Option<String>,
    },
    /// A draft write + read completed: the draft now exists (or was
    /// recreated) and `written_rules` is what the server holds.
    DraftPreviewLoaded {
        generation: u64,
        draft: nokkvi_data::types::rules_session::DraftInfo,
        written_rules: serde_json::Value,
        rows: Vec<nokkvi_data::types::song::Song>,
        total: Option<u32>,
        evaluated_at: Option<String>,
    },
    /// The draft CREATE failed — authoring-only mode with a Retry
    /// affordance (the form stays fully usable; validation is client-side).
    DraftUnavailable {
        generation: u64,
        error: String,
    },
    /// A `_start > 0` page of the SAME completed evaluation landed —
    /// appended to the pane.
    PreviewPageLoaded {
        generation: u64,
        rows: Vec<nokkvi_data::types::song::Song>,
    },
    /// Enter on the centered preview row: play it (SongSource::Preloaded
    /// through the guarded play path).
    PlayPreviewRow,
    PreviewFailed {
        generation: u64,
        error: String,
    },
    /// The banner pencil's just-in-time meta fetch resolved — routes to
    /// Rules (owned smart) / Tracks (regular) / toast (unowned smart).
    PlaylistKindResolved {
        playlist_id: String,
        result: Result<Box<nokkvi_data::types::playlist::Playlist>, String>,
    },
    /// The rules PUT/POST settled. `playlist_id` lets a create session
    /// morph into an edit session of the new playlist; `detached` drives
    /// the one-time sync-detach toast. `spun_off` marks a "Save as new"
    /// fork FROM an edit session: the copy is a side effect, so the
    /// original session keeps its target, token, draft, and dirty state.
    SaveCompleted {
        playlist_id: String,
        name: String,
        /// What the server holds after the save (the session's new baseline).
        saved: Box<nokkvi_data::types::rules_session::RulesBaseline>,
        detached: bool,
        spun_off: bool,
    },
    SaveFailed(String),
    /// The server's playlist is not what the session loaded or last saved.
    SaveConflict,
    /// The save target vanished (404) — single recovery: Save as new.
    SaveTargetGone,
    /// Toggle a preview/results-pane column's visibility from the header cog
    /// dropdown. The handler flips the session's `column_visibility` and
    /// persists via `persist_column_visibility`.
    ToggleColumnVisible(crate::state::PreviewColumn),
}

/// Playlist-editor messages, namespaced under `Message::Editor(..)`.
///
/// The editor operates on its OWN in-memory track buffer
/// (`Nokkvi.playlist_editor`), decoupled from the live play queue. These
/// mirror the *edit-mode* subset of [`views::QueueMessage`] (reorder, remove,
/// metadata edits, save) and deliberately omit the playback subset — the
/// editor has no "now playing" concept.
///
/// Phase 1 only defines the enum + a no-op routing stub. Real handling lands
/// in Phase 3+, when the split-view edit variants currently living on
/// `QueueMessage` / `SplitViewMessage` migrate here.
#[derive(Debug, Clone)]
pub enum EditorMessage {
    /// Async resolve result — the playlist's tracks, ready to fill the editor
    /// buffer. The TESTABLE entry point (dispatch with a fabricated payload).
    SongsLoaded(Vec<nokkvi_data::backend::queue::QueueSongUIViewData>),
    /// Async resolve FAILED — marks the editor session `Failed` so save and
    /// track mutations are gated off (the empty buffer is not the real
    /// playlist). The editor stays mounted; the user can reload or discard.
    SongsLoadFailed,
    /// Async result of a cross-pane drag drop into the editor: the resolved
    /// rows for the dragged browser item(s), to splice into the buffer at the
    /// `at` slot index (relative to the editor's current — possibly filtered —
    /// view). Fresh sequential `entry_id`s are assigned on insert so they
    /// never collide with existing buffer rows.
    SongsInserted {
        rows: Vec<nokkvi_data::backend::queue::QueueSongUIViewData>,
        at: usize,
    },
    /// Shared slot-list navigation/activation/selection/search carrier.
    SlotList(widgets::SlotListPageMessage),
    /// A step key for the songs shown as a list, and the text field that has
    /// the caret (`None`: none has).
    StepKey {
        down: bool,
        field: Option<iced::widget::Id>,
    },
    /// Drag-and-drop reorder within the editor buffer.
    DragReorder(widgets::drag_column::DragEvent),
    /// Remove a single row at the given buffer index.
    RemoveAt(usize),
    /// Drop every later copy of a song from the WHOLE buffer (an active
    /// search does not narrow it). Staged until Save, like every edit.
    RemoveDuplicates,
    /// Context-menu action against the row at the given index.
    ContextMenuAction(usize, views::queue::QueueContextEntry),
    /// Edit-bar: playlist name changed (per keystroke).
    NameChanged(String),
    /// Edit-bar: playlist comment changed (per keystroke).
    CommentChanged(String),
    /// Edit-bar: public/private toggled.
    PublicToggled(bool),
    /// Edit-bar cover: upload a custom playlist cover (native file picker).
    /// On an unsaved create session (no id yet) it toasts "save first".
    SetCover,
    /// Edit-bar cover: clear the custom cover back to the derived quad.
    ResetCover,
    /// Persist the editor buffer back to the playlist.
    Save,
    /// Edit-bar discard / exit control — forwards to the shared
    /// `SplitViewMessage::ExitEditMode` handler.
    ExitEditMode,
    /// Open/close a per-row context menu (editor rows live in the split-view
    /// left pane). Forwards to the root `SetOpenMenu` so the single overlay
    /// stack is preserved.
    SetOpenMenu(Option<OpenMenu>),
}

/// Cross-pane drag state machine messages — drag from browsing panel into
/// queue. Handled by `update/cross_pane_drag.rs`.
#[derive(Debug, Clone)]
pub enum CrossPaneDragMessage {
    /// Mouse pressed in browser pane — record origin for threshold detection.
    Pressed,
    /// Cursor moved while mouse button held — check for drag threshold / update position.
    Moved(iced::Point),
    /// Mouse released — finalize drop or cancel.
    Released,
    /// Cancel active drag (e.g. pressing Escape).
    Cancel,
}

/// MilkDrop mode: the off-thread preset pipeline's results plus the preset
/// controls. Handled by `update/milkdrop.rs`; every control is a no-op outside
/// MilkDrop mode.
#[derive(Debug, Clone)]
pub enum MilkdropMessage {
    /// A preset finished parsing + shader translation for load `generation`.
    Compiled {
        generation: u64,
        result:
            Result<std::sync::Arc<crate::widgets::visualizer::milkdrop::CompiledPreset>, String>,
    },
    /// The renderer for load `generation` finished building (it rides in
    /// `MilkdropShared`, not here: a renderer is neither `Clone` nor `Debug`).
    Built {
        generation: u64,
        result: Result<(), String>,
    },
    /// A preset control from a key, a panel menu row or the CLI.
    Control(MilkdropControl),
    /// The playing cover decoded for presets that sample `cover` (`None` =
    /// the bytes did not decode).
    CoverDecoded {
        source: iced::advanced::image::Id,
        result: Option<std::sync::Arc<crate::widgets::visualizer::milkdrop::CoverImage>>,
    },
}

/// The MilkDrop preset controls, shared by the hotkeys, the Queue and Theater
/// panel menus and the `preset` CLI verb so they all reach one handler.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MilkdropControl {
    /// Jump to another preset (the `n` key).
    Next,
    /// Go back to the preset before this one (the `p` key).
    Previous,
    /// Keep the current preset until unlocked (Shift+M).
    ToggleLock,
    /// Open the preset picker (the `m` key).
    ChoosePreset,
    /// Mark the preset on screen as a favorite, or clear the mark.
    ToggleFavorite,
    /// Never show the preset on screen again, and move on.
    Hide,
}

/// Theater Mode messages — the now-playing layout with a transient player
/// bar. Handled by `update/theater.rs`; every entry path lands on
/// `Nokkvi::enter_theater`.
#[derive(Debug, Clone)]
pub enum TheaterMessage {
    /// Enter when off, leave when on (the F11 hotkey).
    Toggle,
    /// Leave Theater Mode (the theater panel's menu row).
    Exit,
    /// A mouse move or press while active: keeps the player (and the
    /// cursor) on screen for another hold.
    Activity,
    /// The wheel turned while active (`Nokkvi::handle_theater_wheel`).
    Wheel,
    /// The cursor entered (`true`) or left (`false`) the bar.
    BarHover(bool),
    /// The cursor entered (`true`) or left (`false`) the corner exit icon
    /// above the bar (a separate flag: two `mouse_area`s updated in tree
    /// order would otherwise let one's exit overwrite the other's enter).
    CornerHover(bool),
    /// The window's mode before entering (Theater Fills the Screen): stored
    /// for the exit, then fullscreen is requested, only while theater is
    /// still active on that same window.
    PriorModeKnown(iced::window::Id, iced::window::Mode),
}

/// Toast notification messages, namespaced under `Message::Toast(..)`
#[derive(Debug, Clone)]
pub enum ToastMessage {
    /// Push a new toast notification
    Push(nokkvi_data::types::toast::Toast),
    /// Push a toast and then dispatch a follow-up message
    PushThen(nokkvi_data::types::toast::Toast, Box<Message>),
    /// Dismiss the current (most recent) toast
    Dismiss,
    /// Dismiss a keyed/sticky toast by key
    DismissKey(String),
}

/// Library filter messages, namespaced under `Message::Library(..)`.
///
/// Drives the nav-bar library selector popover and the active-library
/// filter state on `AppService`. Handler bodies live in
/// `update/library_filter.rs` ([`crate::Nokkvi::handle_library_message`]).
#[derive(Debug, Clone)]
pub enum LibraryMessage {
    /// Open or close the library selector popover. `trigger_bounds` is
    /// captured at click time so the overlay anchors below the trigger.
    OpenChange {
        open: bool,
        trigger_bounds: Option<iced::Rectangle>,
    },
    /// Toggle a single library in the active set. Empty set = "all libraries".
    Toggle(i32),
    /// Library list fetched from server (Subsonic `getMusicFolders`).
    Loaded(Vec<nokkvi_data::types::library::Library>),
    /// Library list fetch failed; surface as a toast.
    LoadFailed(String),
}

// ============================================================================
// Loader Result Messages — backend data-loading results, namespaced per domain.
// ============================================================================
//
// Each per-view `*Message` enum (in `views/*/mod.rs`) carries view-interaction
// variants only; backend data-load results live in their own `*LoaderMessage`
// so the dispatcher in `update/mod.rs` can route them with a single arm and
// the per-view `update()` doesn't need to carry no-op exhaustiveness arms.
//
// Variant shape per the plan §2.4:
//   - Paged domains: `Loaded { result, total_count, background, anchor_id }`
//                  + `PageLoaded { slot, result, total_count }`
//   - Single-shot domains: `Loaded(result, total_count)` (or `Loaded(result)`
//                          for Queue, which has no separate `total_count`).
//
// Each enum is in its own block with a comment header so Phase 2 implementers
// (one per domain) can edit disjoint regions without conflict.

// --- Albums Loader ---------------------------------------------------------

/// Albums loader results — paged backend responses for the Albums view.
///
/// `Loaded` is the first-page response (or background reload via SSE);
/// `background` and `anchor_id` drive the SSE-refresh re-anchor path.
/// `PageLoaded` is a subsequent paged-scroll response and is appended to the
/// existing `PagedBuffer<AlbumUIViewData>`, only where it was asked for.
#[derive(Debug, Clone)]
pub enum AlbumsLoaderMessage {
    Loaded {
        result: Result<Vec<nokkvi_data::backend::albums::AlbumUIViewData>, String>,
        total_count: usize,
        background: bool,
        anchor_id: Option<String>,
        /// The load's place in line among the list-replacing loads: a newer
        /// one makes this answer stale (`PagedBuffer::replace_is_current`).
        /// `None` (tests) is never stale.
        replace: Option<nokkvi_data::types::paged_buffer::ReplaceTicket>,
    },
    PageLoaded {
        /// Where the page was asked for: it lands only there
        /// (`PagedBuffer::append_page_at`).
        slot: nokkvi_data::types::paged_buffer::PageSlot,
        result: Result<Vec<nokkvi_data::backend::albums::AlbumUIViewData>, String>,
        total_count: usize,
    },
    /// A `getAlbumInfo2` answer for `album_id`, fetched when the album was
    /// centred. `generation` is the session counter it was dispatched under
    /// (see `AlbumInfoState`). A rejected session never arrives here: it is
    /// routed to `Message::SessionExpired`.
    InfoLoaded {
        generation: u64,
        album_id: String,
        result: Result<nokkvi_data::types::album::AlbumInfo, String>,
    },
    /// An album's settle timer fired; its info is asked for only if it is
    /// still the album centred last.
    InfoSettled(String),
}

// --- Artists Loader --------------------------------------------------------

/// Artists loader results — paged backend responses for the Artists view.
/// Mirrors `AlbumsLoaderMessage`; same `background` / `anchor_id` semantics.
#[derive(Debug, Clone)]
pub enum ArtistsLoaderMessage {
    Loaded {
        result: Result<Vec<nokkvi_data::backend::artists::ArtistUIViewData>, String>,
        total_count: usize,
        background: bool,
        anchor_id: Option<String>,
        /// See `AlbumsLoaderMessage::Loaded::replace`.
        replace: Option<nokkvi_data::types::paged_buffer::ReplaceTicket>,
    },
    PageLoaded {
        /// Where the page was asked for: it lands only there
        /// (`PagedBuffer::append_page_at`).
        slot: nokkvi_data::types::paged_buffer::PageSlot,
        result: Result<Vec<nokkvi_data::backend::artists::ArtistUIViewData>, String>,
        total_count: usize,
    },
    /// A `getArtistInfo2` answer for `artist_id`, fetched when the artist was
    /// centred. `generation` is the session counter it was dispatched under
    /// (see `ArtistInfoState`). A rejected session never arrives here: it is
    /// routed to `Message::SessionExpired`.
    InfoLoaded {
        generation: u64,
        artist_id: String,
        result: Result<nokkvi_data::types::artist::ArtistInfo, String>,
    },
    /// The similar artists ListenBrainz and Deezer list for `artist_id`, each checked
    /// against the library, fetched when the artist was centred. Same
    /// `generation` rule as `InfoLoaded`; a rejected session is routed to
    /// `Message::SessionExpired` before it gets here.
    RecsLoaded {
        generation: u64,
        artist_id: String,
        result: Result<Vec<nokkvi_data::types::artist_recs::ArtistRec>, String>,
    },
    /// An artist's settle timer fired; its info and similar artists are
    /// asked for only if it is still the artist centred last.
    InfoSettled(String),
}

// --- Songs Loader ----------------------------------------------------------

/// Songs loader results — paged backend responses for the Songs view.
/// Mirrors `AlbumsLoaderMessage`; same `background` / `anchor_id` semantics.
#[derive(Debug, Clone)]
pub enum SongsLoaderMessage {
    Loaded {
        result: Result<Vec<nokkvi_data::backend::songs::SongUIViewData>, String>,
        total_count: usize,
        background: bool,
        anchor_id: Option<String>,
        /// See `AlbumsLoaderMessage::Loaded::replace`.
        replace: Option<nokkvi_data::types::paged_buffer::ReplaceTicket>,
    },
    PageLoaded {
        /// Where the page was asked for: it lands only there
        /// (`PagedBuffer::append_page_at`).
        slot: nokkvi_data::types::paged_buffer::PageSlot,
        result: Result<Vec<nokkvi_data::backend::songs::SongUIViewData>, String>,
        total_count: usize,
    },
}

// --- Genres Loader ---------------------------------------------------------

/// Genres loader results — single-shot full-list response (genres are not
/// paged). `(result, total_count, replace, background)`, the last two as on
/// `PlaylistsLoaderMessage::Loaded`.
#[derive(Debug, Clone)]
pub enum GenresLoaderMessage {
    Loaded(
        Result<Vec<nokkvi_data::backend::genres::GenreUIViewData>, String>,
        usize,
        Option<nokkvi_data::types::paged_buffer::ReplaceTicket>,
        bool,
    ),
}

// --- Playlists Loader ------------------------------------------------------

/// Playlists loader results — single-shot full-list response (playlists are
/// not paged). `(result, total_count, replace, background)`; `replace` as on
/// `AlbumsLoaderMessage::Loaded`; `background` marks a reload the user
/// didn't ask for, which keeps the viewport and the highlight on their row.
#[derive(Debug, Clone)]
pub enum PlaylistsLoaderMessage {
    Loaded(
        Result<Vec<nokkvi_data::backend::playlists::PlaylistUIViewData>, String>,
        usize,
        Option<nokkvi_data::types::paged_buffer::ReplaceTicket>,
        bool,
    ),
}

// --- Queue Loader ----------------------------------------------------------

/// Queue loader results — single-shot full-queue response. No `total_count`
/// because the queue *is* the entire dataset (not paged); the caller consumes
/// `Vec::len()` directly.
#[derive(Debug, Clone)]
pub enum QueueLoaderMessage {
    Loaded(Result<Vec<nokkvi_data::backend::queue::QueueSongUIViewData>, String>),
    /// The Random sort finished: the queue in its new order, to be shown
    /// around the playing song as the other sorts are.
    Shuffled(Vec<nokkvi_data::backend::queue::QueueSongUIViewData>),
    /// Remove Duplicates finished: the `entry_id`s the backend dropped
    /// (decided from the live play cursor), for the UI to mirror. Empty
    /// when the queue held no duplicates.
    DuplicatesRemoved(Vec<u64>),
    /// Clear Queue finished: whether the backend stopped the engine or left
    /// a playing station alone, for the UI to follow the same verdict.
    Cleared(nokkvi_data::services::playback::ClearQueueOutcome),
    /// Songs dropped from another pane at `at` failed to come, or there were
    /// none: no load brings them, so none may scroll to that place.
    DropBroughtNothing {
        at: usize,
        then: Box<Message>,
    },
}

/// All Harbour shelves, delivered by one joined fetch. Boxed inside
/// [`HarbourLoaderMessage::ShelvesLoaded`] to keep the `Message` enum small.
#[derive(Debug, Clone)]
pub struct HarbourShelvesData {
    pub recently_played: Vec<nokkvi_data::types::song::Song>,
    pub recently_added: Vec<nokkvi_data::backend::albums::AlbumUIViewData>,
    pub most_played_songs: Vec<nokkvi_data::types::song::Song>,
    pub most_played_albums: Vec<nokkvi_data::backend::albums::AlbumUIViewData>,
    pub most_played_artists: Vec<nokkvi_data::types::artist::Artist>,
    pub most_played_genres: Vec<nokkvi_data::backend::genres::GenreUIViewData>,
    pub random_album: Option<nokkvi_data::backend::albums::AlbumUIViewData>,
    pub random_artist: Option<nokkvi_data::types::artist::Artist>,
    pub random_songs: Vec<nokkvi_data::types::song::Song>,
    pub random_genre: Option<nokkvi_data::backend::genres::GenreUIViewData>,
    pub random_playlist: Option<nokkvi_data::backend::playlists::PlaylistUIViewData>,
}

/// Backend results for the Harbour home view. Each load carries the
/// `generation` captured when its fetch was dispatched; the handler drops any
/// result whose generation no longer matches `HarbourState::shelves_generation`
/// (stale-load rejection, Similar-view precedent). `InstantMixSettled` is the
/// one ungated variant (its doc says why).
#[derive(Debug, Clone)]
pub enum HarbourLoaderMessage {
    /// The joined shelf fetch completed.
    ShelvesLoaded {
        generation: u64,
        result: Result<Box<HarbourShelvesData>, String>,
    },
    /// The Random Playlist pick's album-id list for its 2×2 quad cover arrived
    /// (`(playlist_id, album_ids)` pairs).
    PlaylistQuadIdsLoaded {
        generation: u64,
        results: Vec<(String, Vec<String>)>,
    },
    /// Per-genre album-id lists for the Most Played Genres / Random Genre 2×2
    /// quad covers arrived (`(genre_id, album_ids)` pairs).
    GenreQuadIdsLoaded {
        generation: u64,
        results: Vec<(String, Vec<String>)>,
    },
    /// The whole-library search fan-out completed for a keystroke.
    SearchLoaded {
        generation: u64,
        result: Result<Box<nokkvi_data::types::library_search::LibrarySearchResults>, String>,
    },
    /// Per-entity album-id lists for search-result genre/playlist quad covers
    /// arrived (`(entity_id, album_ids)` pairs). `target` selects the genre or
    /// playlist side-map; gated on `search_generation`.
    SearchCollageIdsLoaded {
        generation: u64,
        target: CollageTarget,
        results: Vec<(String, Vec<String>)>,
    },
    /// An Instant Mix build ended, whatever its outcome (the play's or the
    /// add's own message: a view switch, a toast, `SessionExpired`). Clears
    /// the row's busy flag (`HarbourState::instant_mix_building`), then
    /// handles the outcome. Not generation-gated: one build runs at a time
    /// and `shell_task` already drops a settle from an ended session.
    InstantMixSettled(Box<Message>),
}

/// Identifies the single overlay menu that may be open across the app.
///
/// Only one of these can be active at a time; opening any new menu replaces the
/// previous value via `Message::SetOpenMenu`. This is what enforces mutual
/// exclusion between the hamburger menu, the player-bar kebab, view-header
/// checkbox dropdowns, and right-click context menus.
#[derive(Debug, Clone, PartialEq)]
pub enum OpenMenu {
    /// Application hamburger menu. Only one is rendered per layout (top nav vs
    /// player bar), so no disambiguator is needed.
    Hamburger,
    /// The application menu opened from a Navigation pane's own button
    /// (`PanelKind::Navigation`). Its own variant: the pane's button can be
    /// on screen beside a bar's, and one open flag would open both menus.
    NavPaneMenu,
    /// Player-bar kebab "modes" menu.
    PlayerModes,
    /// View-header checkbox dropdown (column visibility toggles). The
    /// `trigger_bounds` are captured at click time so the overlay can anchor
    /// below the trigger without re-reading layout each frame.
    CheckboxDropdown {
        view: View,
        trigger_bounds: iced::Rectangle,
    },
    /// Similar's columns dropdown lives in the browsing panel only and lacks a
    /// matching `View` variant, so it gets its own discriminator instead of
    /// shoehorning a synthetic `View::Similar` through the rest of the app.
    CheckboxDropdownSimilar { trigger_bounds: iced::Rectangle },
    /// The smart-playlist rules editor's preview/results-pane columns dropdown.
    /// Like Similar, the preview surface has no matching `View` variant, so it
    /// gets its own discriminator.
    CheckboxDropdownPreview { trigger_bounds: iced::Rectangle },
    /// The Playlists header's create dropdown (New Playlist / New Smart
    /// Playlist / Import .nsp…), an action menu like `QueueSync`'s.
    PlaylistsCreate { trigger_bounds: iced::Rectangle },
    /// Queue view's server-sync action menu (push / pull the server-saved
    /// queue). A close-on-click action dropdown anchored below its header
    /// trigger; `trigger_bounds` are captured at click time exactly like
    /// `CheckboxDropdown`. Queue-only, so it gets its own discriminator rather
    /// than a synthetic `View`. Only appears when the server advertises the
    /// `indexBasedQueue` extension and radio is inactive.
    QueueSync { trigger_bounds: iced::Rectangle },
    /// The menu under the playing playlist's name on the queue's Compact
    /// toolbar: save, edit, and the server's push / pull
    /// (`views::queue::playlist_menu`).
    QueuePlaylist { trigger_bounds: iced::Rectangle },
    /// The "more" menu of `view`'s toolbar on a line it shares with the tabs
    /// (One Strip), holding the buttons the line has no room for. A row of a
    /// button that opens a menu of its own opens that menu at these bounds.
    ToolbarMore {
        view: View,
        trigger_bounds: iced::Rectangle,
    },
    /// Right-click context menu, anchored to the screen-space cursor position
    /// captured at click time. `id` disambiguates between widget instances
    /// (slot rows, browsing-panel rows, the now-playing strip), which matters
    /// when split-view shows two slot lists at once.
    Context {
        id: ContextMenuId,
        position: iced::Point,
    },
    /// Library filter popover, anchored below the trigger of the `host` that
    /// draws it. The bounds are captured at click time so the overlay
    /// positioning matches the other dropdown overlays (column dropdown,
    /// similar columns).
    LibrarySelector {
        host: LibraryHost,
        trigger_bounds: iced::Rectangle,
    },
    /// The menu of the views under One Strip's one view button (Single View
    /// Button), anchored at the button's bounds.
    NavViews { trigger_bounds: iced::Rectangle },
}

impl OpenMenu {
    /// The surface this menu hangs from. Sites that close or hold menus by
    /// surface (focus loss, Theater Mode's sliding bar, the auto-hide header)
    /// match on this instead of listing variants, so a new menu is placed
    /// once, here, by the compiler-checked match.
    pub fn anchor(&self) -> MenuAnchor {
        match self {
            // A view's own dropdown, and its "more" menu
            Self::CheckboxDropdown { view, .. } | Self::ToolbarMore { view, .. } => {
                MenuAnchor::Header(MenuHeader::View(*view))
            }
            Self::CheckboxDropdownSimilar { .. } => MenuAnchor::Header(MenuHeader::Similar),
            Self::CheckboxDropdownPreview { .. } => MenuAnchor::Header(MenuHeader::RulesPreview),
            Self::PlaylistsCreate { .. } => MenuAnchor::Header(MenuHeader::View(View::Playlists)),
            Self::QueueSync { .. } | Self::QueuePlaylist { .. } => {
                MenuAnchor::Header(MenuHeader::View(View::Queue))
            }
            Self::LibrarySelector { host, .. } => match host {
                LibraryHost::Bar => MenuAnchor::Chrome,
                LibraryHost::Toolbar(view) => MenuAnchor::Header(MenuHeader::View(*view)),
            },
            Self::Hamburger | Self::PlayerModes | Self::NavViews { .. } => MenuAnchor::Chrome,
            // In a pane of the content area, like a panel's own menu.
            Self::NavPaneMenu => MenuAnchor::Content,
            Self::Context { id, .. } => match id {
                // The nav bars are chrome, like the strip they can carry.
                ContextMenuId::Strip
                | ContextMenuId::PlayerBar
                | ContextMenuId::CoverCard
                | ContextMenuId::CoverCardSong
                | ContextMenuId::NavTab(_)
                | ContextMenuId::NavMenuButton => MenuAnchor::Chrome,
                ContextMenuId::LibraryRow { .. }
                | ContextMenuId::QueueRow(_)
                | ContextMenuId::QueueAlbum(_)
                | ContextMenuId::SongsAlbum(_)
                | ContextMenuId::EditorRow(_)
                | ContextMenuId::RadioRow(_)
                | ContextMenuId::SimilarRow(_)
                | ContextMenuId::ArtworkPanel(_)
                | ContextMenuId::TheaterPanel
                | ContextMenuId::LayoutPanel(_)
                // In a pane of the content area, like the pane's app menu.
                | ContextMenuId::NavPaneItem(_) => MenuAnchor::Content,
            },
        }
    }

    /// Whether this menu hangs from a button at `bounds` (a toolbar's "more"
    /// button opens the menus folded into it there).
    pub fn hangs_from(&self, bounds: iced::Rectangle) -> bool {
        match self {
            Self::CheckboxDropdown { trigger_bounds, .. }
            | Self::PlaylistsCreate { trigger_bounds }
            | Self::QueueSync { trigger_bounds }
            | Self::QueuePlaylist { trigger_bounds } => *trigger_bounds == bounds,
            Self::Hamburger
            | Self::NavPaneMenu
            | Self::PlayerModes
            | Self::CheckboxDropdownSimilar { .. }
            | Self::CheckboxDropdownPreview { .. }
            | Self::ToolbarMore { .. }
            | Self::Context { .. }
            | Self::NavViews { .. }
            | Self::LibrarySelector { .. } => false,
        }
    }

    /// Whether this menu hangs from `header`'s toolbar.
    pub fn is_on_header(&self, header: MenuHeader) -> bool {
        self.anchor() == MenuAnchor::Header(header)
    }
}

/// What draws the library picker's trigger. One place at a time: they share
/// one popover and its open flag.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LibraryHost {
    /// The top bar or the sidebar.
    Bar,
    /// A view's toolbar, while a Navigation pane draws the navigation
    /// (`Nokkvi::library_toolbar_view`).
    Toolbar(View),
}

/// What an [`OpenMenu`] hangs from; see [`OpenMenu::anchor`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuAnchor {
    /// A slot-list header's toolbar: the columns cog, the Playlists create
    /// menu, the queue's server-sync and playlist menus, the library picker
    /// while a toolbar carries it. The overlay renders from trigger
    /// bounds stored at click time, so it outlives a collapsed header.
    Header(MenuHeader),
    /// The app chrome bars: the hamburger (top nav, side nav or player bar),
    /// the player-bar modes menu, a bar's library picker and the now-playing
    /// strip's context menu. Theater Mode shows only the player bar, so any
    /// Chrome menu open there rides its sliding bar.
    Chrome,
    /// A context menu over content: a slot-list row, an artwork panel, or
    /// Theater Mode's now-playing panel.
    Content,
}

/// Which header a [`MenuAnchor::Header`] menu belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuHeader {
    View(View),
    /// Similar lives only in the browsing panel and has no `View`.
    Similar,
    /// The smart-playlist rules editor's preview pane.
    RulesPreview,
}

/// Identifies a specific `context_menu` widget instance for `OpenMenu::Context`.
#[derive(Debug, Clone, PartialEq)]
pub enum ContextMenuId {
    /// Now-playing track info strip (player bar / top bar — only one visible
    /// at a time, so no further disambiguation required).
    Strip,
    /// The player bar itself (one on screen): the settings that shape it.
    PlayerBar,
    /// The Now Playing card (Over the Cover's Card style, drawn in the bar's
    /// place): the settings that shape the card.
    CoverCard,
    /// The card's song row: the strip's song menu, under an id of its own,
    /// since a top strip can be on screen beside the card and one id would
    /// open both.
    CoverCardSong,
    /// A row in the main library slot list.
    LibraryRow { view: View, item_index: usize },
    /// A row in the queue view.
    QueueRow(usize),
    /// An album header in the queue's Albums layout, by its first row.
    QueueAlbum(usize),
    /// The same over the Songs view's list.
    SongsAlbum(usize),
    /// A row in the playlist-editor view (split-view left pane while editing).
    EditorRow(usize),
    /// A row in the radios view.
    RadioRow(usize),
    /// A row in the Similar/Top Songs results (Similar lives only in the
    /// browsing panel, so a single discriminator is enough).
    SimilarRow(usize),
    /// The single "Refresh Artwork" right-click menu on a view's main artwork
    /// panel (one per view at most).
    ArtworkPanel(View),
    /// The now-playing panel shown by Theater Mode (one at most; it replaces
    /// every view's panel while active).
    TheaterPanel,
    /// A pane-layout panel that shows the playing song (Now Playing, Cover,
    /// Visualizer, Lyrics): each at most once, so its kind names it.
    LayoutPanel(nokkvi_data::types::pane_layout::PanelKind),
    /// A nav item (top bar or sidebar, one bar on screen at a time): its
    /// one-entry menu hides the tab or Harbour.
    NavTab(crate::widgets::nav_bar::NavFocus),
    /// The app menu button on a bar: its one-entry menu moves it to the bar's
    /// other end.
    NavMenuButton,
    /// An item of a Navigation pane (a tab, Harbour, the app
    /// menu's): the menu its bar twin has, under an id of its own, since a
    /// bar can be on screen beside the pane and one id would open both.
    NavPaneItem(crate::widgets::nav_pane::NavPaneTarget),
}

impl ContextMenuId {
    /// The hideable nav item this menu hangs from (a bar's or a Navigation
    /// pane's), so the menu goes when the item is hidden.
    pub(crate) fn nav_item(&self) -> Option<crate::widgets::nav_bar::NavItem> {
        use crate::widgets::nav_pane::NavPaneTarget;
        match self {
            Self::NavTab(item) | Self::NavPaneItem(NavPaneTarget::Item(item)) => Some(item.item()),
            // The app menu's button always stays.
            Self::NavMenuButton
            | Self::NavPaneItem(NavPaneTarget::Menu)
            | Self::Strip
            | Self::PlayerBar
            | Self::CoverCard
            | Self::CoverCardSong
            | Self::LibraryRow { .. }
            | Self::QueueRow(_)
            | Self::QueueAlbum(_)
            | Self::SongsAlbum(_)
            | Self::EditorRow(_)
            | Self::RadioRow(_)
            | Self::SimilarRow(_)
            | Self::ArtworkPanel(_)
            | Self::TheaterPanel
            | Self::LayoutPanel(_) => None,
        }
    }
}

///
/// Messages are organized by domain:
/// - Navigation & Login
/// - Data Loading
/// - Playback Control
/// - Slot List Navigation (namespaced)
/// - Window Events
/// - Component Bubbling
#[derive(Debug, Clone)]
pub enum Message {
    // --- Navigation (namespaced) ---
    Navigation(NavigationMessage),
    /// Track info strip was clicked — dispatch depends on strip_click_action setting
    StripClicked,
    /// Track info strip right-click context menu action
    StripContextAction(crate::widgets::context_menu::StripContextEntry),
    /// Toggle settings view: open if not in settings, return to Queue if already there
    ToggleSettings,
    /// Set the currently open overlay menu (or `None` to close any open menu).
    /// Sole entry point for menu state changes — guarantees mutual exclusion
    /// between the hamburger menu, player-bar kebab, checkbox dropdowns, and
    /// context menus.
    SetOpenMenu(Option<OpenMenu>),

    // --- Login Result (handled at app level since it transitions screens) ---
    /// Boxed: `LoginSuccess` (AppService + URLs + user id) dwarfs every
    /// other variant and would bloat the whole `Message` enum
    /// (`large_enum_variant`) — same treatment as `Ipc(Box<..>)`.
    LoginResult(Box<Result<LoginSuccess, LoginFailure>>),
    /// A login in flight has something to show on the form.
    LoginProgress(LoginProgress),
    /// Resume session from stored JWT (no password needed)
    ResumeSession,
    /// Saved accounts: the list, switching, adding and removing.
    Accounts(AccountsMessage),
    /// Response from pinging the server to fetch its native application version
    ServerVersionFetched(Option<String>),
    /// What nokkvi's own player row on the server forces on its streams
    /// (`AppService::server_player_override`); `None` when it forces
    /// nothing, or the read failed (the Settings row then stays hidden).
    PlayerOverrideFetched(Option<nokkvi_data::types::player_override::PlayerOverride>),
    /// Response from probing the server's advertised OpenSubsonic extensions
    /// (`getOpenSubsonicExtensions`); `None` when the probe failed —
    /// extension-gated features stay hidden (fail-safe).
    OpenSubsonicExtensionsFetched(Option<Vec<String>>),
    /// The lyrics-store index finished building (boot-time background task).
    LyricsIndexReady(std::sync::Arc<nokkvi_data::types::lyrics::LyricsIndex>),
    /// Carrier for the async lyrics resolve pipeline (debounce + results).
    LyricsLoader(LyricsLoaderMessage),
    /// Carrier for the Waveform seek bar's lookups and scans.
    Waveform(WaveformMessage),
    /// Session was terminated (e.g. 401 Unauthorized) — logout and notify
    SessionExpired,
    /// A `shell_task` result, stamped with `Nokkvi::session_generation` as it
    /// stood when the task was dispatched. The root dispatcher hands `message`
    /// on while that session is current and drops it once the session has
    /// ended: iced Tasks outlive a logout, so a late result (a rejection that
    /// would log the next session out, a reload, a toast) must not act on the
    /// session that replaced the one it belongs to.
    SessionScoped {
        generation: u64,
        message: Box<Message>,
    },

    // --- Data Loading ---
    /// SSE: Navidrome library scan completed with changes.
    ///
    /// Structured payload enumerating each resource kind the server reports
    /// as changed (album / artist / song / playlist / genre + wildcard flag).
    /// `handle_library_changed` branches on `affects_*` so only the caches
    /// that received SSE notifications reload. Wildcard (full-scan) payloads
    /// reload every kind but still skip per-album artwork eviction to avoid
    /// mass re-downloads.
    LibraryChanged(crate::services::navidrome_sse::LibraryChange),
    /// What the server said about an album's public cover link, for the
    /// Discord presence.
    DiscordCover {
        album_id: String,
        answer: crate::state::CoverAnswer,
    },
    LoadAlbums,
    LoadQueue,
    LoadArtists,
    LoadGenres,
    LoadPlaylists,
    /// Load internet radio stations from Subsonic API
    LoadRadioStations,
    /// Load the Harbour home view's shelves (one joined fetch)
    LoadHarbour,
    /// Harbour backend results (shelves + hero pool, playlist quad ids)
    HarbourLoader(HarbourLoaderMessage),
    /// Playlist was mutated (created/deleted/renamed/overwritten/appended) — toast and reload
    PlaylistMutated(PlaylistMutation),
    /// The header-dropdown .nsp import's pick+parse resolved — route into
    /// the collision dialog / direct create (M6).
    NspImportPicked(crate::update::nsp_import::NspPickResult),
    /// Playlists fetched on-demand for Save Queue as Playlist dialog.
    /// Producers pre-filter smart rows via `non_smart_name_pairs` — an
    /// overwrite target must be track-editable (D4).
    PlaylistsFetchedForDialog(Vec<(String, String)>), // (id, name) pairs
    /// Playlists fetched for Add to Playlist dialog (PRE-filter
    /// `(id, name, is_smart)` triples + pre-resolved song_ids). The
    /// quick-add bypass must SEE smart rows to refuse a smart default with
    /// the right toast; the dialog rows are the filtered projection.
    PlaylistsFetchedForAddToPlaylist(Vec<(String, String, bool)>, Vec<String>),
    /// An add to a playlist found some of the batch already there, so
    /// nothing was written: open the confirm that asks whether to skip them.
    /// `present` = the batch's ids the playlist already holds, each once.
    PlaylistAppendConflict {
        playlist_id: String,
        playlist_name: String,
        song_ids: Vec<String>,
        present: Vec<String>,
    },
    /// An add to a playlist finished, whatever its outcome (`then`: the
    /// outcome's own message, `PlaylistMutated` / `PlaylistAppendConflict` /
    /// `SessionExpired` / a toast). Frees the playlist for the next add
    /// waiting on it (`Nokkvi::playlist_appends`), then handles `then`.
    PlaylistAppendFinished {
        playlist_id: String,
        ticket: u64,
        then: Box<Message>,
    },
    LoadSongs,
    /// Fetch one page of songs and append to queue, then chain next page if needed.
    /// Enables per-page UI refresh during progressive queue building.
    ProgressiveQueueAppendPage {
        sort_mode: String,
        sort_order: String,
        search_query: Option<String>,
        /// Active library filter (e.g. arrived via `NavigateAndFilter`) so the
        /// background-appended pages match the filtered population the user is
        /// viewing, not the whole library.
        filter: Option<nokkvi_data::types::filter::LibraryFilter>,
        offset: usize,
        total_count: usize,
        generation: u64,
    },
    /// All pages of a progressive queue chain have been loaded (or a page
    /// failed). Clears the loading target so the header shows the actual
    /// count.
    ProgressiveQueueDone {
        generation: u64,
    },

    // --- Loader Results (per-domain *LoaderMessage) ---
    // Backend data-load responses are routed via `dispatch_<domain>_loader`
    // helpers in `update/<domain>.rs`. The corresponding *trigger* messages
    // (`LoadAlbums`, `LoadGenres`, …) live in the Data Loading block above.
    AlbumsLoader(AlbumsLoaderMessage),
    ArtistsLoader(ArtistsLoaderMessage),
    SongsLoader(SongsLoaderMessage),
    GenresLoader(GenresLoaderMessage),
    PlaylistsLoader(PlaylistsLoaderMessage),
    QueueLoader(QueueLoaderMessage),

    // --- Artwork Pipeline (namespaced) ---
    Artwork(ArtworkMessage),

    // --- Playback Control (namespaced) ---
    Playback(PlaybackMessage),
    // --- Scrobbling (namespaced) ---
    Scrobble(ScrobbleMessage),
    // --- Hotkey Actions (namespaced) ---
    Hotkey(HotkeyMessage),
    /// Hotkey config updated after async persistence (hot-reload)
    HotkeyConfigUpdated(nokkvi_data::types::hotkey_config::HotkeyConfig),
    // --- Library Filter (namespaced) ---
    Library(LibraryMessage),
    NoOp,
    /// Quit application (from hamburger menu or tray)
    QuitApp,
    /// Close the window to the tray (the hamburger's "Close to Tray").
    CloseToTray,
    /// Async shutdown sequence completed — proceed to iced::exit().
    ///
    /// Dispatched by every quit (`handle_quit_app`) after the bounded
    /// `request_shutdown` future resolves (or times out). The message exists
    /// so the shutdown async work can be wrapped in `Task::perform` and have
    /// a typed completion callback, keeping `iced::exit()` in the normal
    /// message-dispatch path.
    ShutdownComplete,
    /// Toggle light/dark mode (from hamburger menu)
    ToggleLightMode,
    /// View sort preferences loaded from app.redb
    ViewPreferencesLoaded(AllViewPreferences),

    // --- Slot List Navigation (namespaced, routed to current page) ---
    SlotList(SlotListMessage),

    // --- Window Events ---
    WindowResized(f32, f32),
    ScaleFactorChanged(f32),
    /// The OS window lost focus (e.g. the user Alt+Tabbed away). Marks every
    /// slot-list page unfocused (which collapses the auto-hide toolbar's
    /// transient reveals at render time), clears any stranded reveal-locks,
    /// drops search-input focus, and closes any open header menu so the toolbar
    /// can't sit expanded behind another app's window (or re-reveal on refocus).
    /// A non-empty search filter (query) is preserved.
    WindowUnfocused,
    /// The OS window regained focus. Re-enables the auto-hide toolbar's
    /// transient reveals; the toolbar stays collapsed until a genuine cursor
    /// move re-fires the header hover (no auto-reveal on focus).
    WindowFocused,
    /// The pointer left the window: the player bar lifted over a cover
    /// (Over the Cover) is no longer under it.
    CursorLeftWindow,
    /// The widget that holds the keyboard after a left press (`None`: none
    /// with an id). iced's text input takes the focus on a click and gives it
    /// up to a press anywhere else without a message of ours, so each page's
    /// `search_input_focused` is set from this
    /// (`Nokkvi::settle_search_focus`).
    SearchFocusSettled(Option<iced::widget::Id>),
    /// A click outside the open number box in Settings is over, and what it hit
    /// has had its message: the box saves and closes
    /// (`Nokkvi::leave_number_box_for`). Carries the widget that holds the
    /// keyboard since.
    NumberBoxLeft(Option<iced::widget::Id>),
    /// The pointer moved while a widget held the moves (a slider or a seek
    /// handle dragging), which the cursor stream skips for the cross-pane
    /// drag: the player bar lifted over a cover notes where the pointer
    /// went, and its release runs the hover test there.
    CursorMovedCaptured(iced::Point),
    /// A mouse move, wheel, click or key press heard by the ambient-input
    /// listener, which runs only while an idle-gated animation (the Harbour
    /// scene with nothing playing) could hold still. Stamps
    /// `Nokkvi.idle.last_input`.
    UserActivity,

    /// Play sound effect
    PlaySfx(nokkvi_data::audio::SfxType),

    // --- Component Message Bubbling ---
    Login(views::LoginMessage),
    PlayerBar(widgets::PlayerBarMessage),
    Albums(views::AlbumsMessage),
    Artists(views::ArtistsMessage),
    Queue(views::QueueMessage),
    Songs(views::SongsMessage),
    Genres(views::GenresMessage),
    Playlists(views::PlaylistsMessage),
    Settings(views::SettingsMessage),
    /// Similar Songs page messages
    Similar(views::SimilarMessage),
    /// Internet Radio page messages
    Radios(views::RadiosMessage),
    /// Harbour home view messages
    Harbour(views::HarbourMessage),

    // --- MPRIS D-Bus Integration ---
    Mpris(services::mpris::MprisEvent),

    // --- Desktop notifications ---
    Notification(services::notifications::NotificationEvent),

    // --- System Tray (StatusNotifierItem) ---
    Tray(services::tray::TrayEvent),
    /// First (or only) window opened — capture its id so the tray handler can
    /// later issue `window::set_mode` against it.
    WindowOpened(iced::window::Id),
    /// Window close button (X) was pressed. Branches on close_to_tray + tray
    /// availability to either hide the window or quit the app.
    WindowCloseRequested(iced::window::Id),

    // --- Per-Frame Tick ---
    /// Per-frame tick from `iced::window::frames()`, driving everything that
    /// animates at display refresh (`update::frame::handle_frame_tick`): Theater
    /// Mode's chrome, the now-playing glow, the Harbour Trawl scene, the lyrics
    /// column and the Lines boat. Each step is cheap while its feature is idle.
    FrameTick(std::time::Instant),

    // --- Settings Hot-Reload ---
    SettingsConfigReloaded,
    SettingsReloadDataLoaded(
        nokkvi_data::types::view_preferences::AllViewPreferences,
        nokkvi_data::types::hotkey_config::HotkeyConfig,
        Box<nokkvi_data::types::player_settings::LivePlayerSettings>,
    ),

    // --- Theme Hot-Reload ---
    /// Config file changed, reload theme colors
    ThemeConfigReloaded,

    // --- Raw Keyboard Event ---
    // --- Raw Keyboard Event ---
    /// Raw key press forwarded from subscription; dispatched via HotkeyConfig in update()
    /// The `Status` field indicates whether a widget (e.g. text_input) has already
    /// captured this event. Used to suppress hotkeys while typing in search fields.
    ///
    /// The `Option<u32>` is the Linux input-event code of a key iced has no
    /// name for (`hotkeys::unnamed_key_code`), so it can still be bound. The
    /// `bool` is winit's key-repeat flag (a held key). The trailing `char` is
    /// what the press types (`hotkeys::typed_char`), for a box that takes text:
    /// the key itself is read without NumLock and Shift.
    RawKeyEvent(
        iced::keyboard::Key,
        Option<u32>,
        iced::keyboard::Modifiers,
        iced::event::Status,
        bool,
        Option<char>,
    ),
    /// Tracks global keyboard modifiers (shift/ctrl/alt/logo) for mouse interaction (e.g. shift+click)
    ModifiersChanged(iced::keyboard::Modifiers),
    /// A key was released. A held key's run of navigation steps is over, so
    /// the big panel fetches the row it stopped on now instead of waiting
    /// out that row's timer (`Nokkvi::handle_key_released`).
    KeyReleased,

    // --- Toast Notifications ---
    Toast(ToastMessage),

    // --- Roulette (slot-machine random pick) ---
    Roulette(RouletteMessage),

    // --- Task Manager Notifications ---
    TaskStatusChanged(
        nokkvi_data::services::task_manager::TaskHandle,
        nokkvi_data::services::task_manager::TaskStatus,
    ),

    // --- Text Input Dialog ---
    TextInputDialog(crate::widgets::text_input_dialog::TextInputDialogMessage),

    // -------------------------------------------------------------------------
    // Modals
    // -------------------------------------------------------------------------
    InfoModal(crate::widgets::info_modal::InfoModalMessage),
    AboutModal(crate::widgets::about_modal::AboutModalMessage),
    EqModal(crate::widgets::EqModalMessage),
    /// Default-playlist picker (modal overlay opened from the header chip)
    DefaultPlaylistPicker(crate::widgets::default_playlist_picker::DefaultPlaylistPickerMessage),
    /// Account switcher (modal overlay opened from the hamburger's "Switch
    /// Account…")
    AccountPicker(crate::widgets::account_picker::AccountPickerMessage),
    /// Trawl mix-builder (modal overlay opened from the Harbour row)
    TrawlModal(crate::widgets::trawl_modal::TrawlModalMessage),
    /// Similar Artists (modal overlay opened from a queue row's menu)
    SimilarArtistsModal(crate::widgets::similar_artists_modal::SimilarArtistsModalMessage),

    // --- Playlist Edit Mode (split-view) ---
    BrowsingPanel(views::BrowsingPanelMessage),
    SplitView(SplitViewMessage),
    /// The pane layout and its editor.
    Layout(LayoutMessage),
    /// Rules-editor session messages (`EditorSessionKind::Rules`).
    RulesEditor(RulesEditorMessage),
    /// Playlist editor (owns its own buffer; decoupled from the live queue).
    /// Phase 1 routes to a no-op stub; real handling lands in Phase 3+.
    Editor(EditorMessage),

    // --- Cross-Pane Drag (browsing panel → queue) ---
    CrossPaneDrag(CrossPaneDragMessage),

    // --- Theater Mode (now-playing layout) ---
    Theater(TheaterMessage),

    // --- MilkDrop visualizer mode (preset loading + switching) ---
    Milkdrop(MilkdropMessage),
    /// MilkDrop preset picker (modal overlay over the running visualizer)
    MilkdropPicker(crate::widgets::milkdrop_picker::MilkdropPickerMessage),

    /// Open a song's containing folder in the file manager (relative path from Navidrome)
    ShowInFolder(String),

    // --- Similar Songs (cross-cutting find/load — distinct from Message::Similar per-view) ---
    Find(FindMessage),

    // --- Instant Mix (a mix like the picked rows, resolved and then played) ---
    InstantMix(InstantMixMessage),

    // --- IPC (nokkvi-ipc workspace crate; see services::ipc + update::ipc) ---
    /// A request arrived over the Unix-socket IPC channel. The wrapper
    /// carries the parsed `IpcRequest` plus a cloneable
    /// [`services::ipc::IpcResponder`] handle; the dispatcher builds an
    /// `IpcResponse` and calls `incoming.responder.send(resp)`.
    Ipc(Box<services::ipc::IpcIncoming>),
}

impl Message {
    /// The add a drag from the browsing panel or a library pane sends when it
    /// is let go (`handle_cross_pane_drag_released`).
    pub fn adds_dropped_rows(&self) -> bool {
        use crate::widgets::SlotListPageMessage::AddCenterToQueue;
        matches!(
            self,
            Self::Albums(views::AlbumsMessage::SlotList(AddCenterToQueue))
                | Self::Artists(views::ArtistsMessage::SlotList(AddCenterToQueue))
                | Self::Genres(views::GenresMessage::SlotList(AddCenterToQueue))
                | Self::Songs(views::SongsMessage::SlotList(AddCenterToQueue))
                | Self::Similar(views::SimilarMessage::SlotList(AddCenterToQueue))
        )
    }

    /// The app's own polling while it idles: the position tick, a frame, and
    /// the tick's engine snapshot coming back. Every other message is
    /// activity that keeps the tick fast (`Nokkvi::tick_interval`).
    pub fn is_idle_poll(&self) -> bool {
        match self {
            Self::Playback(PlaybackMessage::Tick | PlaybackMessage::PlaybackStateUpdated(_))
            | Self::FrameTick(_) => true,
            Self::SessionScoped { message, .. } => message.is_idle_poll(),
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The surfaces the menu-closing sites key on: every header dropdown
    /// (Playlists create and queue sync included) is `Header`, the bar menus
    /// and the strip's context menu are `Chrome`, other context menus are
    /// `Content`.
    #[test]
    fn open_menu_anchor_places_each_menu_on_its_surface() {
        let bounds = iced::Rectangle::default();
        let at = |id| OpenMenu::Context {
            id,
            position: iced::Point::ORIGIN,
        };
        for (menu, expected) in [
            (
                OpenMenu::CheckboxDropdown {
                    view: View::Songs,
                    trigger_bounds: bounds,
                },
                MenuAnchor::Header(MenuHeader::View(View::Songs)),
            ),
            (
                OpenMenu::CheckboxDropdownSimilar {
                    trigger_bounds: bounds,
                },
                MenuAnchor::Header(MenuHeader::Similar),
            ),
            (
                OpenMenu::CheckboxDropdownPreview {
                    trigger_bounds: bounds,
                },
                MenuAnchor::Header(MenuHeader::RulesPreview),
            ),
            (
                OpenMenu::PlaylistsCreate {
                    trigger_bounds: bounds,
                },
                MenuAnchor::Header(MenuHeader::View(View::Playlists)),
            ),
            (
                OpenMenu::QueueSync {
                    trigger_bounds: bounds,
                },
                MenuAnchor::Header(MenuHeader::View(View::Queue)),
            ),
            (
                OpenMenu::QueuePlaylist {
                    trigger_bounds: bounds,
                },
                MenuAnchor::Header(MenuHeader::View(View::Queue)),
            ),
            (OpenMenu::Hamburger, MenuAnchor::Chrome),
            (OpenMenu::NavPaneMenu, MenuAnchor::Content),
            (OpenMenu::PlayerModes, MenuAnchor::Chrome),
            (
                OpenMenu::NavViews {
                    trigger_bounds: bounds,
                },
                MenuAnchor::Chrome,
            ),
            (
                OpenMenu::LibrarySelector {
                    host: LibraryHost::Bar,
                    trigger_bounds: bounds,
                },
                MenuAnchor::Chrome,
            ),
            (
                OpenMenu::LibrarySelector {
                    host: LibraryHost::Toolbar(View::Radios),
                    trigger_bounds: bounds,
                },
                MenuAnchor::Header(MenuHeader::View(View::Radios)),
            ),
            (at(ContextMenuId::Strip), MenuAnchor::Chrome),
            (
                at(ContextMenuId::NavTab(
                    crate::widgets::nav_bar::NavFocus::Harbour,
                )),
                MenuAnchor::Chrome,
            ),
            (at(ContextMenuId::QueueRow(0)), MenuAnchor::Content),
            (at(ContextMenuId::TheaterPanel), MenuAnchor::Content),
            (
                at(ContextMenuId::NavPaneItem(
                    crate::widgets::nav_pane::NavPaneTarget::Menu,
                )),
                MenuAnchor::Content,
            ),
        ] {
            assert_eq!(menu.anchor(), expected, "{menu:?}");
        }
    }

    /// `FindMessage` sub-enum routing — the three flat root variants
    /// (`FindSimilar` / `FindTopSongs` / `SimilarSongsLoaded`) collapsed
    /// onto `Message::Find(FindMessage)`. This pins the carrier shape and
    /// the variant payload for each of the three.
    #[test]
    fn find_message_sub_enum_routing() {
        // Similar trigger
        let msg = Message::Find(FindMessage::Similar {
            id: "song-42".into(),
            seed_name: "Lorem".into(),
        });
        match msg {
            Message::Find(FindMessage::Similar { id, seed_name }) => {
                assert_eq!(id, "song-42");
                assert_eq!(seed_name, "Lorem");
            }
            _ => panic!("expected Message::Find(FindMessage::Similar)"),
        }

        // TopSongs trigger
        let msg = Message::Find(FindMessage::TopSongs {
            artist_name: "Artist X".into(),
            artist_id: Some("ar-x".into()),
        });
        match msg {
            Message::Find(FindMessage::TopSongs {
                artist_name,
                artist_id,
            }) => {
                assert_eq!(artist_name, "Artist X");
                assert_eq!(artist_id.as_deref(), Some("ar-x"));
            }
            _ => panic!("expected Message::Find(FindMessage::TopSongs)"),
        }

        // Loaded API response (success path)
        let source = crate::state::SimilarSource::SimilarTo("Lorem".into());
        let msg = Message::Find(FindMessage::Loaded(7, Ok(Vec::new()), source.clone()));
        match msg {
            Message::Find(FindMessage::Loaded(generation, result, loaded_source)) => {
                assert_eq!(generation, 7);
                assert!(result.is_ok());
                assert_eq!(loaded_source, source);
            }
            _ => panic!("expected Message::Find(FindMessage::Loaded)"),
        }
    }

    /// `FindMessage::Loaded` carries the error string through the sub-enum
    /// boundary unmodified — the renamed shape preserves the previous
    /// `(generation, Result<_, String>, source)` payload of the old flat
    /// `Message::SimilarSongsLoaded` variant.
    #[test]
    fn find_message_loaded_carries_error_string() {
        let source = crate::state::SimilarSource::TopSongs {
            artist: "Artist X".into(),
            lookup: nokkvi_data::services::api::similar::TopSongsArtist::Name("Artist X".into()),
        };
        let msg = Message::Find(FindMessage::Loaded(42, Err("boom".into()), source.clone()));
        match msg {
            Message::Find(FindMessage::Loaded(generation, Err(err), loaded_source)) => {
                assert_eq!(generation, 42);
                assert_eq!(err, "boom");
                assert_eq!(loaded_source, source);
            }
            _ => panic!("expected Message::Find(FindMessage::Loaded(_, Err(_), _))"),
        }
    }

    /// `SplitViewMessage` sub-enum routing — the six flat root variants
    /// (`EnterPlaylistEditMode` / `ExitPlaylistEditMode` / `ToggleBrowsingPanel`
    /// / `SwitchPaneFocus` / `SavePlaylistEdits` / `PlaylistEditsSaved`)
    /// collapsed onto `Message::SplitView(SplitViewMessage)`. This pins the
    /// carrier shape and the variant payload for each of the six.
    #[test]
    fn split_view_message_sub_enum_routing() {
        // EnterEditMode carries all four struct fields through the boundary.
        let msg = Message::SplitView(SplitViewMessage::EnterEditMode {
            playlist_id: "p1".into(),
            playlist_name: "Mix".into(),
            playlist_comment: "Notes".into(),
            playlist_public: true,
        });
        match msg {
            Message::SplitView(SplitViewMessage::EnterEditMode {
                playlist_id,
                playlist_name,
                playlist_comment,
                playlist_public,
            }) => {
                assert_eq!(playlist_id, "p1");
                assert_eq!(playlist_name, "Mix");
                assert_eq!(playlist_comment, "Notes");
                assert!(playlist_public);
            }
            _ => panic!("expected Message::SplitView(SplitViewMessage::EnterEditMode)"),
        }

        // ExitEditMode
        let msg = Message::SplitView(SplitViewMessage::ExitEditMode);
        assert!(matches!(
            msg,
            Message::SplitView(SplitViewMessage::ExitEditMode)
        ));

        // ToggleBrowsingPanel
        let msg = Message::SplitView(SplitViewMessage::ToggleBrowsingPanel);
        assert!(matches!(
            msg,
            Message::SplitView(SplitViewMessage::ToggleBrowsingPanel)
        ));

        // SwitchPaneFocus
        let msg = Message::SplitView(SplitViewMessage::SwitchPaneFocus);
        assert!(matches!(
            msg,
            Message::SplitView(SplitViewMessage::SwitchPaneFocus)
        ));

        // SavePlaylistEdits
        let msg = Message::SplitView(SplitViewMessage::SavePlaylistEdits);
        assert!(matches!(
            msg,
            Message::SplitView(SplitViewMessage::SavePlaylistEdits)
        ));

        // PlaylistEditsSaved carries the new server updatedAt token.
        let msg = Message::SplitView(SplitViewMessage::PlaylistEditsSaved("T1".into()));
        assert!(matches!(
            msg,
            Message::SplitView(SplitViewMessage::PlaylistEditsSaved(_))
        ));
    }

    /// `CrossPaneDragMessage` sub-enum routing — the four flat root variants
    /// (`CrossPaneDragPressed` / `Moved` / `Released` / `Cancel`) collapsed
    /// onto `Message::CrossPaneDrag(CrossPaneDragMessage)`. The `Moved`
    /// variant uses a non-default `Point` so the test pins that both
    /// coordinates survive the boundary.
    #[test]
    fn cross_pane_drag_message_sub_enum_routing() {
        // Pressed
        let msg = Message::CrossPaneDrag(CrossPaneDragMessage::Pressed);
        assert!(matches!(
            msg,
            Message::CrossPaneDrag(CrossPaneDragMessage::Pressed)
        ));

        // Moved carries the iced::Point payload.
        let msg =
            Message::CrossPaneDrag(CrossPaneDragMessage::Moved(iced::Point::new(123.0, 456.0)));
        match msg {
            Message::CrossPaneDrag(CrossPaneDragMessage::Moved(point)) => {
                assert!((point.x - 123.0).abs() < f32::EPSILON);
                assert!((point.y - 456.0).abs() < f32::EPSILON);
            }
            _ => panic!("expected Message::CrossPaneDrag(CrossPaneDragMessage::Moved)"),
        }

        // Released
        let msg = Message::CrossPaneDrag(CrossPaneDragMessage::Released);
        assert!(matches!(
            msg,
            Message::CrossPaneDrag(CrossPaneDragMessage::Released)
        ));

        // Cancel
        let msg = Message::CrossPaneDrag(CrossPaneDragMessage::Cancel);
        assert!(matches!(
            msg,
            Message::CrossPaneDrag(CrossPaneDragMessage::Cancel)
        ));
    }

    /// `NavigationMessage` sub-enum routing — the ten flat root variants
    /// (`SwitchView` / `NavigateAndFilter` / `BrowserPaneNavigateAndFilter` /
    /// `NavigateAndExpand{Album,Artist,Genre}` /
    /// `BrowserPaneNavigateAndExpand{Album,Artist,Genre}` /
    /// `PendingExpandTimeout`) collapsed onto
    /// `Message::Navigation(NavigationMessage)`. The `Expand` and
    /// `ExpandTimeout` variants reuse `PendingExpand` as the carrier —
    /// `for_browsing_pane: bool` on the inner enum discriminates the
    /// top-pane vs browsing-pane variant.
    #[test]
    fn navigation_message_sub_enum_routing() {
        use nokkvi_data::types::filter::LibraryFilter;

        use crate::state::PendingExpand;

        // SwitchView carries the View payload.
        let msg = Message::Navigation(NavigationMessage::SwitchView(View::Albums));
        assert!(matches!(
            msg,
            Message::Navigation(NavigationMessage::SwitchView(View::Albums))
        ));

        // NavigateAndFilter (top pane).
        let msg = Message::Navigation(NavigationMessage::NavigateAndFilter {
            view: View::Albums,
            filter: LibraryFilter::GenreId {
                id: "Rock".into(),
                name: "Rock".into(),
            },
            for_browsing_pane: false,
        });
        match msg {
            Message::Navigation(NavigationMessage::NavigateAndFilter {
                view,
                filter,
                for_browsing_pane,
            }) => {
                assert_eq!(view, View::Albums);
                assert!(
                    matches!(filter, LibraryFilter::GenreId { ref name, .. } if name == "Rock")
                );
                assert!(!for_browsing_pane);
            }
            _ => panic!("expected Message::Navigation(NavigationMessage::NavigateAndFilter)"),
        }

        // NavigateAndFilter (browsing pane) pins the `for_browsing_pane: true`
        // discriminator that consolidates the old
        // `BrowserPaneNavigateAndFilter` variant.
        let msg = Message::Navigation(NavigationMessage::NavigateAndFilter {
            view: View::Songs,
            filter: LibraryFilter::ArtistId {
                id: "ar-1".into(),
                name: "Artist".into(),
            },
            for_browsing_pane: true,
        });
        match msg {
            Message::Navigation(NavigationMessage::NavigateAndFilter {
                for_browsing_pane: true,
                ..
            }) => {}
            _ => panic!(
                "expected Message::Navigation(NavigationMessage::NavigateAndFilter \
                 with for_browsing_pane: true)"
            ),
        }

        // Expand(Album, browsing-pane) — the browsing-pane discriminator now
        // rides on `PendingExpand::Album.for_browsing_pane` rather than a
        // separate root `BrowserPaneNavigateAndExpandAlbum` variant.
        let msg = Message::Navigation(NavigationMessage::Expand(PendingExpand::Album {
            album_id: "alb-9".into(),
            for_browsing_pane: true,
        }));
        match msg {
            Message::Navigation(NavigationMessage::Expand(PendingExpand::Album {
                album_id,
                for_browsing_pane,
            })) => {
                assert_eq!(album_id, "alb-9");
                assert!(for_browsing_pane);
            }
            _ => panic!(
                "expected Message::Navigation(NavigationMessage::Expand(PendingExpand::Album))"
            ),
        }

        // Expand(Artist, top-pane).
        let msg = Message::Navigation(NavigationMessage::Expand(PendingExpand::Artist {
            artist_id: "ar-1".into(),
            for_browsing_pane: false,
        }));
        assert!(matches!(
            msg,
            Message::Navigation(NavigationMessage::Expand(PendingExpand::Artist {
                for_browsing_pane: false,
                ..
            }))
        ));

        // Expand(Genre, browsing-pane) — the carrier doubles for the genre
        // path even though `ItemKind` (in `data/src/types/item_kind.rs`)
        // intentionally lacks a Genre variant. Reusing `PendingExpand` is
        // why the namespace doesn't need a parallel `ItemKind`-shaped enum.
        let msg = Message::Navigation(NavigationMessage::Expand(PendingExpand::Genre {
            genre_name: "Rock".into(),
            for_browsing_pane: true,
        }));
        match msg {
            Message::Navigation(NavigationMessage::Expand(PendingExpand::Genre {
                genre_name,
                for_browsing_pane,
            })) => {
                assert_eq!(genre_name, "Rock");
                assert!(for_browsing_pane);
            }
            _ => panic!(
                "expected Message::Navigation(NavigationMessage::Expand(PendingExpand::Genre))"
            ),
        }
    }

    /// `NavigationMessage::ExpandTimeout` is the renamed
    /// `Message::PendingExpandTimeout(PendingExpand)` and routes through the
    /// new namespaced carrier. This pins that all four `PendingExpand`
    /// variants (Album / Artist / Genre / Song) survive the boundary —
    /// Song lives here because `handle_pending_expand_timeout` already
    /// encounters it via the CenterOnPlaying (Shift+C) fallback chain.
    #[test]
    fn navigation_message_expand_timeout_carries_pending_expand() {
        use crate::state::PendingExpand;

        // Album variant.
        let msg = Message::Navigation(NavigationMessage::ExpandTimeout(PendingExpand::Album {
            album_id: "alb-7".into(),
            for_browsing_pane: false,
        }));
        match msg {
            Message::Navigation(NavigationMessage::ExpandTimeout(PendingExpand::Album {
                album_id,
                for_browsing_pane,
            })) => {
                assert_eq!(album_id, "alb-7");
                assert!(!for_browsing_pane);
            }
            _ => panic!(
                "expected Message::Navigation(NavigationMessage::ExpandTimeout(\
                 PendingExpand::Album))"
            ),
        }

        // Song variant — only enters the chain via Shift+C, but the
        // sub-enum carries it through the boundary unchanged.
        let msg = Message::Navigation(NavigationMessage::ExpandTimeout(PendingExpand::Song {
            song_id: "s-3".into(),
            for_browsing_pane: true,
        }));
        match msg {
            Message::Navigation(NavigationMessage::ExpandTimeout(PendingExpand::Song {
                song_id,
                for_browsing_pane,
            })) => {
                assert_eq!(song_id, "s-3");
                assert!(for_browsing_pane);
            }
            _ => panic!(
                "expected Message::Navigation(NavigationMessage::ExpandTimeout(\
                 PendingExpand::Song))"
            ),
        }
    }
}
