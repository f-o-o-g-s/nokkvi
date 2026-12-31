//! Playback control handlers

use iced::Task;
use nokkvi_data::{
    audio::StreamFacts,
    services::playback::StreamSession,
    types::{library_lists::LibraryList, queue::RepeatMode},
    utils::noun::Noun,
};
use tracing::{debug, trace, warn};

use crate::{
    Nokkvi, View,
    app_message::{Message, PlaybackMessage, ScrobbleMessage, ToastMessage},
    services::mpris_art_writer::{self, MprisArtItem},
    state::StreamOrigin,
    update::components::Playing,
    views,
};

/// Elapsed seconds at or past which "Previous" restarts the current track
/// instead of stepping to the previous one, when the `rewind_on_previous`
/// setting is enabled — matching fooyin's opt-in "Rewind track on previous"
/// behavior (5-second threshold). Compared against `playback.position` (whole
/// seconds), so restart engages once the clock reaches 0:05.
const PREV_RESTART_THRESHOLD_SECS: u32 = 5;

/// Rows the viewport advances per 100 ms tick while a within-list drag cursor is
/// held at a top/bottom edge (≈10 rows/sec at 1). Modest so overshoot is easy to
/// correct; the move is bounded by the slot list's own end clamps.
const AUTOSCROLL_ROWS_PER_TICK: usize = 1;

/// The toast a repeat-mode change shows, for the button cycle and an MPRIS
/// `SetLoopStatus` alike.
fn repeat_toast_label(mode: RepeatMode) -> &'static str {
    match mode {
        RepeatMode::None => "Repeat: Off",
        RepeatMode::Track => "Repeat: One",
        RepeatMode::Playlist => "Repeat: Queue",
    }
}

/// Map a backend seek result to [`PlaybackMessage::SeekApplied`].
///
/// This is where a failed seek is finally handled, so the `warn!` belongs here
/// rather than at the controller (the old call site swallowed the `Result`
/// with `let _ =` and reported nothing at all).
fn seek_applied_message(epoch: u64, result: anyhow::Result<u64>) -> Message {
    let landed = match result {
        Ok(position_ms) => Some(position_ms as f32 / 1000.0),
        Err(e) => {
            tracing::warn!("Seek failed: {e}");
            None
        }
    };
    Message::Playback(PlaybackMessage::SeekApplied { epoch, landed })
}

/// Resolve which of the open ALSA playback rates is the OUTPUT DEVICE's — for
/// the honest bit-perfect indicator — given the track's rate. The device-rate
/// READ lives in the data crate ([`nokkvi_data::audio::active_alsa_playback_rates`]);
/// this is the pure policy on top of it. Pure for testing.
///
/// - Prefer `track_rate` when it's among the open rates: the DAC the track
///   feeds is then clocked at the track rate (genuine bit-perfect) even if a
///   SECOND app holds another card open at a different rate — the multi-device
///   desktop case that previously read as a false "UNVERIFIED".
/// - Otherwise, when exactly one rate is open, that's the device (resampled to
///   it).
/// - Otherwise `None`: the tree was unreadable (idle / Bluetooth — no ALSA PCM)
///   or several rates are open with NONE matching the track — genuinely
///   ambiguous, so we don't guess which is the DAC.
fn resolve_device_rate(open_rates: &[u32], track_rate: u32) -> Option<u32> {
    if open_rates.contains(&track_rate) {
        Some(track_rate)
    } else if let [only] = open_rates {
        Some(*only)
    } else {
        None
    }
}

/// Re-probe the real device rate at most this often (in 100ms playback ticks ≈
/// 1s) while a bit-perfect track plays steadily — the device re-clock settles
/// asynchronously after a sink rebuild, so the badge must keep checking to
/// self-heal, but not on every tick (the `/proc/asound` walk blocks the UI).
const BIT_PERFECT_PROBE_INTERVAL_TICKS: u8 = 10;

/// Consecutive unreadable device-rate probes required after a transition before
/// the badge commits to the settled "UNVERIFIED" verdict. PipeWire opens the
/// hardware PCM asynchronously after a per-track sink rebuild, so the first
/// probe(s) can read nothing even on a wired DAC about to verify; holding at the
/// hidden `Unknown` for one grace probe (≈1s, one re-probe interval) avoids a
/// false "UNVERIFIED" flash at the start of every hi-res track, while a truly
/// unreadable sink (Bluetooth / idle) still settles to `Unverifiable`.
const BIT_PERFECT_UNVERIFIABLE_GRACE_PROBES: u8 = 2;

/// Re-derive the resampled HOLDER name (the expensive full PipeWire-graph walk)
/// at most once per this many device-rate probes (≈ this many seconds, since the
/// rate probe runs ~1/s). Between re-derives the cached name is reused, so a
/// steadily-resampled track doesn't open a fresh PipeWire client every second;
/// bounding it (rather than caching for the whole episode) means a holder that
/// closes or is replaced at the same device rate self-corrects within a few
/// seconds instead of showing a stale "Close X" for the rest of the track.
const BIT_PERFECT_HOLDER_REPROBE_PROBES: u8 = 5;

/// Map the probed device clock to an honest bit-perfect status. The caller has
/// already confirmed bit-perfect is engaged and a track is playing, and resolved
/// the device rate from the open-rate set via [`resolve_device_rate`]; this only
/// compares the track rate to that REAL device rate: equal → `Verified` (no
/// resampler), different → `Resampled` (PipeWire is converting), `None` →
/// `Unverifiable` (no readable ALSA hardware PCM — Bluetooth or idle).
/// `Unverifiable` is the SETTLED can't-read state and surfaces an "UNVERIFIED"
/// hint; the separate `Unknown` state is only the transient pre-probe
/// placeholder the gate resets to (and the unverifiable-grace window holds),
/// which stays hidden.
fn bit_perfect_status_for(
    track_rate: u32,
    device_rate: Option<u32>,
) -> crate::state::BitPerfectStatus {
    use crate::state::BitPerfectStatus;
    match device_rate {
        Some(dev) if dev == track_rate => BitPerfectStatus::Verified,
        Some(dev) => BitPerfectStatus::Resampled { device_rate: dev },
        None => BitPerfectStatus::Unverifiable,
    }
}

/// Whether the honest bit-perfect badge should be live for the playing track.
/// Pure for testing.
///
/// Keys off the build-time fact `current_stream_bit_perfect` (whether the
/// CURRENTLY-PLAYING stream was actually constructed bit-perfect) rather than
/// the live setting: a mid-track toggle only takes effect on the next track, so
/// reading the setting would let the badge claim BIT-PERFECT for a stream still
/// on the DSP path. `current_stream_bit_perfect` already encodes the
/// native-PipeWire-volume requirement (the cpal fallback can't be bit-perfect),
/// so no separate native-volume check is needed. A source not proven to be the
/// song's own file is excluded outright (a radio stream, a transcode, or a
/// stream whose origin can't be told, see [`StreamOrigin`]): it can't claim
/// bit-perfect regardless of the device clock.
fn bit_perfect_badge_engaged(
    current_stream_bit_perfect: bool,
    playing: bool,
    unproven_source: bool,
) -> bool {
    current_stream_bit_perfect && playing && !unproven_source
}

/// The format label for a queue song: its file's extension for the file
/// itself, the codec the server actually sends for a transcode. When the
/// origin can't be told, the extension stays only while the decoded codec is
/// one a file of that extension holds ([`codec_fits_suffix`]); any other
/// codec can only be a transcode's. With no codec known yet, the extension.
pub(crate) fn song_format_label(path: &str, codec: Option<&str>, origin: StreamOrigin) -> String {
    let suffix = path
        .rsplit('.')
        .next()
        .map(|ext| ext.to_lowercase())
        .unwrap_or_default();
    match (origin, codec) {
        (StreamOrigin::Transcode, Some(codec)) => codec.to_string(),
        (StreamOrigin::Unknown, Some(codec)) if !codec_fits_suffix(&suffix, codec) => {
            codec.to_string()
        }
        // The file itself, a codec its extension holds, no codec yet, or a
        // stream that does not describe this song yet.
        (
            StreamOrigin::OriginalFile
            | StreamOrigin::Transcode
            | StreamOrigin::Unknown
            | StreamOrigin::Pending,
            _,
        ) => suffix,
    }
}

/// Whether a file with extension `suffix` can hold audio Symphonia decodes
/// as `codec` (its short codec name). The container families, after what
/// Symphonia 0.6's readers map: WAV and AIFF carry PCM (A-law and µ-law
/// included, all `pcm_*`) or ADPCM; MP4 carries AAC, ALAC, MP3, FLAC, Opus
/// or PCM; Ogg carries Vorbis, Opus or FLAC; Matroska and WebM carry
/// anything. Every other extension names its codec (`flac`, `mp3`, `opus`,
/// `aac`, ...).
fn codec_fits_suffix(suffix: &str, codec: &str) -> bool {
    let pcm = codec.starts_with("pcm_");
    match suffix {
        "wav" | "wave" | "aif" | "aiff" | "aifc" => pcm || codec.starts_with("adpcm_"),
        "m4a" | "m4b" | "mp4" => pcm || matches!(codec, "aac" | "alac" | "mp3" | "flac" | "opus"),
        "ogg" | "oga" => matches!(codec, "vorbis" | "opus" | "flac"),
        "mka" | "mkv" | "webm" => true,
        _ => suffix == codec,
    }
}

/// The format label and stream origin the tick reports for `song`, from
/// the stream the engine reports for the queue's track and that track's
/// source URL.
pub(crate) fn queue_song_format(
    song: &nokkvi_data::types::song::Song,
    queue_source: Option<&str>,
    stream: Option<&StreamFacts>,
) -> (String, StreamOrigin) {
    // A stream whose source names another song (the engine moved on before
    // the queue did) describes nothing about this one yet.
    let names_song = queue_source.and_then(StreamSession::song_id_of) == Some(song.id.as_str());
    let stream = stream.filter(|_| names_song);
    let origin = StreamOrigin::of(stream, song.size);
    let codec = stream.and_then(|stream| stream.codec.as_deref());
    (song_format_label(&song.path, codec, origin), origin)
}

/// Resolve the next radio-station index when cycling.
///
/// `current_pos` is the position of the currently-playing station in the list,
/// or `None` if it has vanished (deleted mid-playback, or dropped/re-IDed by a
/// refresh). When present, cycle with wraparound. When absent, fall back to a
/// deliberate edge: the head on `forward`, the tail otherwise — keeping
/// Next/Previous functional after a delete instead of fabricating index 0.
///
/// Returns `None` only for an empty list (`stations_len == 0`); callers guard
/// against that, so the modulo/`len - 1` math can never underflow.
fn resolve_cycle_index(
    stations_len: usize,
    current_pos: Option<usize>,
    forward: bool,
) -> Option<usize> {
    if stations_len == 0 {
        return None;
    }
    Some(match current_pos {
        Some(i) => {
            if forward {
                (i + 1) % stations_len
            } else {
                (i + stations_len - 1) % stations_len
            }
        }
        None => {
            if forward {
                0
            } else {
                stations_len - 1
            }
        }
    })
}

/// Whether a tick describes the item that is playing NOW. `tick_station` is
/// the station the tick was built for (`PlaybackStateUpdate::station_id`,
/// `None` for a queue tick). A tick dispatched before a queue/radio switch, or
/// a station change, lands after it and still carries the old item's art and
/// title; publishing those would show the old cover beside the new item for
/// one tick.
pub(crate) fn tick_matches_active_item(
    tick_station: Option<&str>,
    active: &crate::state::ActivePlayback,
) -> bool {
    match active {
        crate::state::ActivePlayback::Queue => tick_station.is_none(),
        crate::state::ActivePlayback::Radio(state) => {
            tick_station == Some(state.station.id.as_str())
        }
    }
}

/// A station and its stream's art URL, as a tick carries them.
type TickStation = (
    nokkvi_data::types::radio_station::RadioStation,
    Option<String>,
);

/// The station a tick describes: the active one, or the one a play just left
/// while the engine still streams it. `guard_play_action` switches to queue
/// mode at once and the station sounds on until the play reaches the engine
/// (its songs are looked up first), so a tick built as a queue tick meanwhile
/// would name the queue's resting song as playing.
fn tick_station(
    active: Option<TickStation>,
    left: Option<TickStation>,
    engine_streams: impl Fn(&str) -> bool,
) -> Option<TickStation> {
    active.or_else(|| left.filter(|(station, _)| engine_streams(&station.stream_url)))
}

/// Bundled MPRIS state pushed to D-Bus on each playback tick.
struct MprisUpdate<'a> {
    playing: bool,
    paused: bool,
    album: &'a str,
    duration: u32,
    /// `None` when this tick's position is stale (a seek moved the playhead
    /// after the tick read the engine). Everything else in the push still
    /// applies; only the position and the `Seeked` signal stand down.
    position: Option<u32>,
    /// `false` when the tick was built for another item than the one playing
    /// now ([`tick_matches_active_item`]): the metadata (art, title) stands
    /// down for this tick and the next one publishes the right item. Status,
    /// loop, shuffle and position still apply.
    metadata_current: bool,
    /// The item this tick describes, for `mpris:trackid` and `CanSeek`.
    item: crate::services::mpris::MprisItem<'a>,
    /// Whether the engine can seek it (false for a live transcode).
    seekable: bool,
    art_url: Option<&'a str>,
    repeat: bool,
    repeat_queue: bool,
    random: bool,
}

/// Why a song failed to play, in plain words for a toast: a busy server
/// and one that didn't answer read as such, anything else as its error.
/// What a Play from stopped starts ([`Nokkvi::start_plan`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum StartFrom {
    /// The stopped station, from the top (radio mode stays on).
    Station(nokkvi_data::types::radio_station::RadioStation),
    /// What the engine holds: the stopped song, from its top, or a song cued
    /// for the next Play (a pulled queue, a removal while stopped).
    Held,
    /// The highlighted queue row (`cold_start_entry_id`): nothing played
    /// this session.
    Row(u64),
    /// Nothing to start: no station and an empty queue.
    Nothing,
}

/// The answer to a start from stopped: a tick on success, else the failure
/// toast, with `what` in the log line.
fn play_start_result(result: anyhow::Result<()>, what: &str) -> Message {
    match result {
        Ok(()) => Message::Playback(PlaybackMessage::Tick),
        Err(e) => {
            tracing::error!(" Starting {what} from stopped failed: {e}");
            Message::Toast(crate::app_message::ToastMessage::Push(
                nokkvi_data::types::toast::Toast::new(
                    format!("Failed to start playback: {}", play_failure_text(&e)),
                    nokkvi_data::types::toast::ToastLevel::Error,
                ),
            ))
        }
    }
}

pub(crate) fn play_failure_text(error: &anyhow::Error) -> String {
    use nokkvi_data::audio::{NoAnswer, ServerBusy, error_is};
    if error_is::<ServerBusy>(error) {
        "the server is busy. Try again in a few seconds.".to_owned()
    } else if error_is::<NoAnswer>(error) {
        "the server didn't answer.".to_owned()
    } else {
        format!("{error}")
    }
}

/// The toast for a song that failed to play: Enter, Next and Previous say
/// it the same way.
pub(crate) fn play_failed_message(error: &anyhow::Error) -> Message {
    Message::Toast(ToastMessage::Push(nokkvi_data::types::toast::Toast::new(
        format!("Failed to play song: {}", play_failure_text(error)),
        nokkvi_data::types::toast::ToastLevel::Error,
    )))
}

/// What a Next answered becomes on the UI: a moved queue refreshes
/// (reloaded under consume, which removed a row, the last one too), the end of
/// the queue says so (button and MPRIS alike), and a song that failed to load says why
/// (the server's transcode limit, live): the queue moved onto it, so a Play
/// tries it again.
/// `refills`: Consume let the Next empty the queue and Autoplay is about to
/// play on, so the queue reloads and nothing says there is no next track.
pub(crate) fn next_track_result_message(
    result: anyhow::Result<bool>,
    consume: bool,
    refills: bool,
) -> Message {
    match result {
        Err(e) => {
            warn!(" Next failed to play its song: {e:#}");
            play_failed_message(&e)
        }
        Ok(false) if refills => Message::LoadQueue,
        Ok(false) if consume => Message::Playback(PlaybackMessage::QueueRanOut),
        Ok(false) => Message::Toast(ToastMessage::Push(nokkvi_data::types::toast::Toast::new(
            "No next track",
            nokkvi_data::types::toast::ToastLevel::Info,
        ))),
        Ok(true) if consume => Message::LoadQueue,
        Ok(true) => Message::Playback(PlaybackMessage::Tick),
    }
}

/// What a Previous answered becomes on the UI. `BlockedConsumeShuffle`
/// means the step-back was refused because it would land on a consumed
/// track under shuffle (re-inserting would strand a surviving track):
/// nothing changed, so it says why instead of reloading the queue.
pub(crate) fn prev_track_result_message(
    result: anyhow::Result<nokkvi_data::services::queue::PreviousOutcome>,
    consume: bool,
) -> Message {
    match result {
        Ok(nokkvi_data::services::queue::PreviousOutcome::BlockedConsumeShuffle) => {
            Message::Toast(ToastMessage::Push(nokkvi_data::types::toast::Toast::new(
                "Can't step back while Shuffle and Consume are both on",
                nokkvi_data::types::toast::ToastLevel::Warning,
            )))
        }
        Err(e) => {
            warn!(" Previous failed to play its song: {e:#}");
            play_failed_message(&e)
        }
        Ok(nokkvi_data::services::queue::PreviousOutcome::Stepped) if consume => Message::LoadQueue,
        Ok(nokkvi_data::services::queue::PreviousOutcome::Stepped) => {
            Message::Playback(PlaybackMessage::Tick)
        }
    }
}

/// What a seek whose reopen failed says (the old stream played on): one
/// plain sentence per kind of failure, never the decoder's or the server's
/// own text (the log has that).
pub(crate) fn seek_failure_text(failure: nokkvi_data::audio::engine::SeekFailure) -> &'static str {
    match failure {
        nokkvi_data::audio::engine::SeekFailure::Busy => {
            "Couldn't seek: the server is busy. Try again in a few seconds."
        }
        nokkvi_data::audio::engine::SeekFailure::NoAnswer => {
            "Couldn't seek: the server didn't answer."
        }
        nokkvi_data::audio::engine::SeekFailure::Other => "Couldn't seek in this song.",
    }
}

/// [`Nokkvi::tick_within_list_autoscroll`]'s step where the view is a list
/// (false where it is slots): the list scrolls and its cursor stays.
fn scroll_dragged_list(
    slot_list: &mut crate::widgets::SlotListView,
    edge: crate::widgets::drag_column::EdgeZone,
) -> bool {
    use crate::widgets::drag_column::EdgeZone;

    let Some(list) = slot_list.list() else {
        return false;
    };
    let step = AUTOSCROLL_ROWS_PER_TICK as f32 * list.viewport().layout().metrics().grouped_song;
    let pixels = match edge {
        EdgeZone::Top => -step,
        EdgeZone::Bottom => step,
        EdgeZone::None => return true,
    };
    slot_list.scroll_list_by(pixels);
    true
}

impl Nokkvi {
    /// One edge-hold auto-scroll step for an in-progress within-list reorder
    /// drag: nudge the active surface's viewport toward the edge the cursor sits
    /// in. Gating mirrors [`Self::active_within_list_drag`] (a cross-pane drag
    /// owns the gesture; editor precedence; an accepted pick; no active search).
    /// Bounded by the slot list's `move_up`/`move_down` end clamps, so it stops
    /// at the list ends rather than running away.
    ///
    /// Returns the artwork prefetch for the rows a moved viewport brings in.
    /// Drag motion returns before any prefetch (it fires per `CursorMoved`),
    /// so on both surfaces this tick is the only source of thumbnails for
    /// auto-scrolled rows. A tick that leaves the viewport in place returns
    /// `Task::none()`, and so does one that scrolls a list: the end of the
    /// update fetches for the rows it shows (`list_shows_more`).
    pub(crate) fn tick_within_list_autoscroll(&mut self) -> Task<Message> {
        use crate::widgets::drag_column::EdgeZone;

        // A cross-pane drag owns the gesture — never auto-scroll under it.
        if self.cross_pane_drag.active.is_some() {
            return Task::none();
        }

        // Editor precedence: while mounted it owns the left pane, so a queue drag
        // can't be active. Gate on an accepted pick + no active search.
        if let Some(editor) = self.playlist_editor.as_mut() {
            let mut moved = false;
            if editor.drag_source.is_some()
                && editor.common.search_query.is_empty()
                && !scroll_dragged_list(&mut editor.common.slot_list, editor.drag_edge)
            {
                let total = editor.songs.len();
                let before = editor.common.slot_list.viewport_offset;
                match editor.drag_edge {
                    EdgeZone::Top => {
                        for _ in 0..AUTOSCROLL_ROWS_PER_TICK {
                            editor.common.slot_list.move_up(total);
                        }
                    }
                    EdgeZone::Bottom => {
                        for _ in 0..AUTOSCROLL_ROWS_PER_TICK {
                            editor.common.slot_list.move_down(total);
                        }
                    }
                    EdgeZone::None => {}
                }
                moved = editor.common.slot_list.viewport_offset != before;
            }
            return if moved {
                self.editor_artwork_prefetch_tasks()
            } else {
                Task::none()
            };
        }

        let queue = &mut self.queue_page;
        if queue.drag_source.is_some()
            && queue.common.search_query.is_empty()
            && !scroll_dragged_list(&mut queue.common.slot_list, queue.drag_edge)
        {
            let total = self.library.queue_songs.len();
            let before = self.queue_page.common.slot_list.viewport_offset;
            match self.queue_page.drag_edge {
                EdgeZone::Top => {
                    for _ in 0..AUTOSCROLL_ROWS_PER_TICK {
                        self.queue_page.common.slot_list.move_up(total);
                    }
                }
                EdgeZone::Bottom => {
                    for _ in 0..AUTOSCROLL_ROWS_PER_TICK {
                        self.queue_page.common.slot_list.move_down(total);
                    }
                }
                EdgeZone::None => {}
            }
            // A drag implies no search, so this borrows the queue (no clone).
            if self.queue_page.common.slot_list.viewport_offset != before {
                return self.load_queue_viewport_artwork();
            }
        }
        Task::none()
    }

    pub(crate) fn handle_tick(&self) -> Task<Message> {
        // Pre-login: nothing to poll. Returning early avoids `shell_task`
        // logging a "called before app_service initialized" warning every
        // 100ms while session resume is in flight at boot.
        if self.app_service.is_none() {
            return Task::none();
        }

        // Snapshot the seek epoch SYNCHRONOUSLY, before the async body reads
        // the engine. Whatever this tick is about to observe belongs to this
        // epoch; a seek landing in the gap bumps it and the update is dropped.
        let seek_epoch = self.seek.epoch.current();
        let track_artwork = self.settings.track_artwork;
        let announced_row = self.song_notifier.announced_row();
        // The station this tick may describe: the active one, or in queue
        // mode the one a play just left (`tick_station` picks, under the
        // engine lock).
        let active_station = match &self.active_playback {
            crate::state::ActivePlayback::Radio(state) => {
                Some((state.station.clone(), state.icy_url.clone()))
            }
            crate::state::ActivePlayback::Queue => None,
        };
        let left_station = self
            .playback
            .station_left_for_play
            .as_ref()
            .filter(|_| active_station.is_none())
            .map(|left| (left.radio.station.clone(), left.radio.icy_url.clone()));

        self.shell_task(
            move |shell| async move {
                let engine_arc = shell.audio_engine();
                let mut engine = engine_arc.lock().await;
                let (radio_station, icy_url) = tick_station(active_station, left_station, |url| {
                    engine.is_playing_source(url)
                })
                .unzip();
                let icy_url = icy_url.flatten();
                let station_id = radio_station.as_ref().map(|s| s.id.clone());
                let pos = engine.position();
                let dur = engine.duration();
                let playing = engine.playing();
                let paused = engine.immediate_paused();
                let engine_loaded = !engine.source().is_empty();
                let sample_rate = engine.sample_rate();
                // Build-time bit-perfect fact for the honest badge: whether the
                // CURRENTLY-PLAYING stream was actually built bit-perfect, not
                // the live setting (a mid-track toggle only takes effect next
                // track). Read here under the same engine lock as the rest.
                let current_stream_bit_perfect = engine.current_stream_bit_perfect();
                // Live compressed bitrate from decoder (0 if not yet decoding)
                let engine_live_bitrate = engine.live_bitrate();
                // Suppress ICY metadata that belongs to a PREVIOUS stream:
                // during a station switch `active_playback` is already the new
                // station, but `set_source` runs async after `stop()`, so the
                // engine is briefly still on the old source and its live ICY is
                // the old station's. Pairing that with the new station
                // misattributes now-playing art (the wrong-thumbnail bug) and
                // title. Gate on the engine actually streaming this station's URL.
                let engine_live_icy_metadata = match &radio_station {
                    Some(station) if !engine.is_playing_source(&station.stream_url) => None,
                    _ => engine.live_icy_metadata(),
                };
                // The stream of the track the QUEUE names (a skip blend's
                // incoming, not the outgoing still sounding), paired below
                // with the queue's current song.
                let queue_stream = engine.queue_track_stream().cloned();
                let queue_source = engine.queue_track_source().map(str::to_owned);
                let next_track_epoch = engine.next_track_epoch();
                let seekable = engine.seekable();
                let live_transcode = engine.is_live_transcode();
                let seek_failure = engine.take_seek_failure();
                let stream_lost = engine.take_stream_lost();
                let station_lost = engine.take_station_lost();
                let seek_kind = engine.seek_kind();
                let on_station = radio_station
                    .as_ref()
                    .is_some_and(|station| engine.is_playing_source(&station.stream_url));
                drop(engine);
                // A stream that opened has a codec; the facts of one that
                // never did (nothing loaded, a load that failed) are blank.
                let opened = queue_stream
                    .as_ref()
                    .filter(|stream| stream.codec.is_some());
                let stream_status = crate::state::StreamStatus {
                    codec: opened.and_then(|stream| stream.codec.clone()),
                    live_bitrate: engine_live_bitrate,
                    delivery: opened.map(|stream| stream.delivery),
                    origin: StreamOrigin::Unknown,
                    seek_kind,
                    requested_transcode: queue_source
                        .as_deref()
                        .is_some_and(nokkvi_data::utils::artwork_url::requests_transcode),
                };

                let qm_arc = shell.queue().queue_manager();
                let qm = qm_arc.lock().await;
                let read_at = std::time::Instant::now();
                let song = qm.get_current_song();
                let current_index = qm.current_index();
                let current_entry_id = current_index.and_then(|i| qm.entry_id_at(i));
                let announced_row_gone =
                    announced_row.filter(|entry_id| qm.index_of_entry(*entry_id).is_none());
                let autoplay_runway = qm.runway();
                let queue_ran_out_epoch = shell.queue_ran_out_epoch();
                let went_on_epoch = shell.went_on_epoch();
                let last_cut_end = shell.last_cut_end();
                let (
                    title,
                    artist,
                    album,
                    art_item,
                    song_id,
                    format_suffix,
                    bitrate,
                    stream_origin,
                ) = if let Some(station) = &radio_station {
                    (
                        station.name.clone(),
                        String::new(), // Artist handles name sometimes? No, artist is empty
                        String::new(),
                        MprisArtItem::for_radio(station, icy_url),
                        Some(station.id.clone()),
                        queue_stream
                            .and_then(|stream| stream.codec)
                            .unwrap_or_else(|| "radio".to_string()),
                        engine_live_bitrate,
                        StreamOrigin::Unknown,
                    )
                } else if let Some(s) = &song {
                    // The file's extension (e.g. "flac"), or the codec a
                    // transcode actually sends.
                    let (suffix, origin) =
                        queue_song_format(s, queue_source.as_deref(), queue_stream.as_ref());
                    // Prefer live decoder bitrate over static Navidrome API value
                    let br = if engine_live_bitrate > 0 {
                        engine_live_bitrate
                    } else {
                        s.bitrate.unwrap_or(0)
                    };
                    (
                        s.title.clone(),
                        s.artist.clone(),
                        s.album.clone(),
                        MprisArtItem::for_song(s, track_artwork),
                        Some(s.id.clone()),
                        suffix,
                        br,
                        origin,
                    )
                } else {
                    (
                        "Not Playing".to_string(),
                        String::new(),
                        String::new(),
                        MprisArtItem::Nothing,
                        None,
                        String::new(),
                        0,
                        StreamOrigin::Unknown,
                    )
                };
                drop(qm);
                let engine_on_item = match &radio_station {
                    Some(_) => on_station,
                    None => stream_origin != StreamOrigin::Pending,
                };

                // MPRIS art: `mpris_art_writer` owns the rules. A current song
                // or station always gets an artUrl (cover or logo as a
                // `file://` cache path, else http(s) stream art, else the app
                // icon), and no credentialed getCoverArt URL reaches D-Bus.
                // A cover that takes longer than the writer's bounded wait
                // lands on a later tick; this update is never held for it.
                let art = {
                    let (server_url, _credential) = shell.queue().get_server_config().await;
                    let albums = shell.albums().clone();
                    mpris_art_writer::resolve_art_for_mpris(
                        &server_url,
                        art_item,
                        |cover_id| async move {
                            albums
                                .fetch_album_artwork_with_retry(&cover_id, None, None)
                                .await
                        },
                    )
                    .await
                };

                let (random, repeat, repeat_queue, consume) = shell.get_modes().await;

                // Convert from milliseconds to seconds for UI display.
                // Lock the queue manager once and pull both the
                // metadata-fallback duration AND the current song's
                // tagged BPM (when present) — the boat handler reads
                // BPM every tick to drive beat-locked sail thrust.
                let (dur_seconds, bpm) = {
                    let qm = shell.queue().queue_manager();
                    let qm_guard = qm.lock().await;
                    let current = qm_guard.get_current_song();
                    let dur = tick_duration_secs(
                        dur,
                        radio_station.is_some(),
                        current.as_ref().map(|s| s.duration),
                    );
                    let song_id_for_log = current.as_ref().map(|s| s.id.clone());
                    let title_for_log = current.as_ref().map(|s| s.title.clone());
                    let bpm = current.and_then(|s| s.bpm);
                    tracing::trace!(
                        target: "nokkvi::boat::music",
                        song_id = ?song_id_for_log,
                        title = ?title_for_log,
                        bpm = ?bpm,
                        "queue current_song bpm read"
                    );
                    (dur, bpm)
                };

                crate::app_message::PlaybackStateUpdate {
                    position: (pos / 1000) as u32,
                    position_ms: pos as u32,
                    duration: dur_seconds,
                    playing,
                    paused,
                    title,
                    artist,
                    album,
                    art_url: art.uri,
                    cover: art.cover,
                    engine_on_item,
                    engine_loaded,
                    announced_row_gone,
                    read_at,
                    random,
                    repeat,
                    repeat_queue,
                    consume,
                    current_index,
                    current_entry_id,
                    song_id,
                    station_id,
                    format_suffix,
                    sample_rate,
                    current_stream_bit_perfect,
                    bitrate,
                    seekable,
                    live_transcode,
                    stream_origin,
                    live_icy_metadata: engine_live_icy_metadata,
                    bpm,
                    seek_epoch,
                    next_track_epoch,
                    seek_failure,
                    stream_lost,
                    station_lost,
                    stream_status,
                    autoplay_runway,
                    queue_ran_out_epoch,
                    went_on_epoch,
                    last_cut_end,
                }
            },
            |update| Message::Playback(PlaybackMessage::PlaybackStateUpdated(Box::new(update))),
        )
    }

    pub(crate) fn handle_playback_state_updated(
        &mut self,
        update: crate::app_message::PlaybackStateUpdate,
    ) -> Task<Message> {
        // Destructure the update struct for cleaner access
        let crate::app_message::PlaybackStateUpdate {
            position: pos,
            position_ms,
            duration: dur,
            playing,
            paused,
            title,
            artist,
            album,
            art_url,
            cover,
            engine_on_item,
            engine_loaded,
            announced_row_gone,
            read_at,
            random,
            repeat,
            repeat_queue,
            consume,
            current_index,
            current_entry_id,
            song_id,
            station_id,
            format_suffix,
            sample_rate,
            current_stream_bit_perfect,
            bitrate,
            seekable,
            live_transcode,
            stream_origin,
            live_icy_metadata,
            bpm,
            seek_epoch,
            next_track_epoch,
            seek_failure,
            stream_lost,
            station_lost,
            stream_status,
            autoplay_runway,
            queue_ran_out_epoch,
            went_on_epoch,
            last_cut_end,
        } = update;

        // Whether this tick was built for the item that is active now. One
        // built for a station can land in queue mode: after a play left the
        // station, and for as long as the station still sounds
        // (`tick_station`). It says nothing about a queue song.
        let tick_current = tick_matches_active_item(station_id.as_deref(), &self.active_playback);
        let queue_tick = tick_current && self.active_playback.is_queue();
        self.playback.engine_elsewhere = !(tick_current && engine_on_item);
        self.playback.engine_loaded = engine_loaded;

        // A seek that reopened the stream failed (a busy server, the
        // network); the old stream played on. The engine hands it over once.
        if let Some(failure) = seek_failure {
            self.toast_warn(seek_failure_text(failure));
        }
        // A requested transcode's stream dropped and could not be resumed:
        // its song ended early. The engine hands it over once.
        if stream_lost {
            self.toast_warn("The server stopped sending this song.");
        }
        if station_lost {
            self.toast_warn("The station stopped answering.");
        }

        // Before the song change below asks how the play before it ended.
        self.play_recorder.saw(went_on_epoch, last_cut_end);

        let is_stopped = !playing && !paused;
        let song_changed = self.scrobble.tracked_song_id != song_id;

        // Whether the clock still rests at the target of a seek (see
        // `SeekState::target`). It was aimed at the song and the row the UI
        // showed, so it is over once either has moved on; a stop leaves
        // nothing to land on, though the answer can take seconds yet. The
        // part of a second a landing left goes too: the clock can read the
        // same second there.
        let row_changed =
            queue_tick && (song_changed || self.queue_current.entry_id != current_entry_id);
        if row_changed || is_stopped {
            self.playback.sought = None;
        }
        let hold_ended = if is_stopped {
            self.seek.stopped()
        } else {
            row_changed && self.seek.song_changed()
        };
        let seek_out = self.seek.target().is_some();

        // Whether this update's POSITION is still current. A different seek
        // epoch means a seek was requested or landed between the tick's engine
        // read and now, so `pos` names a place the playhead has already left;
        // under a seek still out, one the user has asked to leave (the epoch
        // can't tell: a tick dispatched after the seek carries it, and reads
        // the engine before it lands). The tick that ends the hold is newer
        // than a clock left at the old song's target, whatever its epoch.
        //
        // Only the four position-derived effects are gated on it — the clock
        // write, the listening-time delta, the MPRIS position push and
        // Discord's timestamps. The rest of the update MUST still apply: a
        // held seek key bumps the epoch ~25 times a second while ticks arrive
        // 10 times a second, so a gate on the whole update would starve it
        // completely. Every effect here is level-triggered, but "the next
        // tick repeats it" is only true if some tick gets through, and under
        // a sustained hold none would: the title, duration, artwork, queue
        // highlight, lyrics and MPRIS metadata would freeze on the old track
        // while the audio ran on, and — worse — the 80% gapless-prep trigger
        // and the `gapless_preparing` latch reset would never fire, turning
        // every boundary crossed during the hold into a hard cut.
        let position_is_current = hold_ended || (self.seek.epoch.accepts(seek_epoch) && !seek_out);

        // Detect transition from playing to stopped (not paused)
        // This happens when the last track in the queue finishes naturally
        let was_playing = self.playback.playing && !self.playback.paused;
        let playback_stopped = was_playing && is_stopped;

        // Process radio metadata updates. Holds the now-playing (ICY) art
        // capture task, folded into the return batch below (mirrors
        // `bit_perfect_probe_task`).
        let mut radio_icy_capture_task: Option<Task<Message>> = None;
        // The ICY was validated against the engine source for the station that
        // was active WHEN THIS TICK WAS BUILT (`song_id`, set to the station id
        // in `handle_tick`). If the user switched stations in the gap before
        // this update was processed, the now-active station differs — applying
        // this ICY to it would re-introduce the misattribution the engine-source
        // gate closes. Drop the stale tick; the next tick handles the new station.
        if let Some(icy_meta) = live_icy_metadata
            && self.active_playback.is_radio()
            && self.active_playback.radio_station().map(|s| s.id.as_str()) == song_id.as_deref()
        {
            let mut extracted_title = String::new();
            let mut extracted_url = None;

            // Parse StreamTitle and StreamUrl from the raw ICY payload.
            // Example format: "StreamTitle='Artist - Song';StreamUrl='https://...';"
            for part in icy_meta.split("';") {
                let part = part.trim_end_matches('\0');
                if let Some(idx) = part.find("='") {
                    let key = &part[..idx];
                    let val = &part[idx + 2..];
                    if key == "StreamTitle" && !val.is_empty() {
                        extracted_title = val.to_string();
                    } else if key == "StreamUrl" && !val.is_empty() {
                        extracted_url = Some(val.to_string());
                    }
                }
            }

            // Split icy meta "Artist - Title" format. Not all stations follow this exactly,
            // but it's the standard convention used by majority of SHOUTcast/Icecast stations.
            let mut parts = extracted_title.splitn(2, " - ");
            let (artist, title) = if let (Some(artist), Some(title)) = (parts.next(), parts.next())
            {
                // It had a dash, treat as Artist - Title
                (
                    Some(artist.trim().to_string()),
                    Some(title.trim().to_string()),
                )
            } else {
                // No dash found, fallback: put everything in title
                (None, Some(extracted_title.trim().to_string()))
            };

            self.set_radio_metadata(artist, title, extracted_url.clone());
            // Capture the now-playing stream art when the StreamUrl changes
            // (deduped per-station inside the helper).
            radio_icy_capture_task = self.maybe_capture_radio_icy_art(extracted_url);
        }

        // Update playback and mode fields
        let prev_rate = self.playback.sample_rate;
        let prev_playing = self.playback.playing;
        // Whether the transport was live (playing or paused) before this
        // tick: only then was the lyrics layer drawn for the song before.
        let transport_was_live = prev_playing || self.playback.paused;
        self.playback.playing = playing;
        self.playback.paused = paused;
        // While a station and a song change places, a tick can still carry
        // the one before (its name, its time, its format). The bar has moved
        // on to the other's cover and stars, so it keeps that one's text.
        if tick_current && (station_id.is_none() || engine_on_item) {
            if position_is_current {
                self.playback.tick_to(pos);
            }
            self.playback.duration = dur;
            self.playback.title = title;
            self.playback.artist = artist;
            self.playback.album = album.clone();
            self.playback.format_suffix = format_suffix;
            self.playback.sample_rate = sample_rate;
            self.playback.bitrate = bitrate;
        } else {
            self.show_item_before_its_tick();
        }
        self.playback.seekable = seekable;
        self.playback.live_transcode = live_transcode;
        // A `Pending` tick (the engine does not describe the song yet) keeps
        // the origin the last tick found, as the badge does.
        let origin = match stream_origin {
            StreamOrigin::Pending => self.playback.stream.origin,
            origin => origin,
        };
        self.playback.stream = crate::state::StreamStatus {
            origin,
            ..stream_status
        };
        // Honest bit-perfect badge. Engaged only when the CURRENTLY-PLAYING
        // stream was actually built bit-perfect (build-time fact from the
        // renderer — NOT the live setting, which a mid-track toggle flips before
        // the running stream changes), playback is active, and this is queue
        // playback of the song's own file (a radio stream or anything the
        // server made from the file can't be bit-perfect, and a stream whose
        // origin can't be told never claims it). The renderer's build-time fact
        // already encodes the native-PipeWire-volume requirement
        // (`bit_perfect_active`), so the cpal fallback reports false here.
        let mut bit_perfect_probe_task: Option<Task<Message>> = None;
        let is_radio = self.active_playback.is_radio();
        // A `Pending` stream (a skip's decoder building, or the engine on the
        // next track before the queue) holds the verdict an earlier tick
        // earned: what sounds is still the track that earned it, and the next
        // one is judged once the engine describes it. It never turns the
        // badge on, and a stop still turns it off. The status and the probe
        // below run as on any engaged tick, so a rate change seen on a
        // pending tick still resets the verdict and re-probes at once.
        let pending = stream_origin == StreamOrigin::Pending;
        let bit_perfect_engaged = if pending {
            self.playback.bit_perfect_engaged
                && bit_perfect_badge_engaged(current_stream_bit_perfect, playing, is_radio)
        } else {
            bit_perfect_badge_engaged(
                current_stream_bit_perfect,
                playing,
                is_radio || stream_origin != StreamOrigin::OriginalFile,
            )
        };
        self.playback.bit_perfect_engaged = bit_perfect_engaged;
        // A genuine track / play-state change (vs a same-track periodic
        // re-probe) — bound once so the probe-dispatch gate and the
        // verdict-reset below can't drift (they MUST agree, or a stale verdict
        // lingers).
        let is_transition = prev_rate != sample_rate || !prev_playing;
        if !bit_perfect_engaged {
            self.playback.bit_perfect_status = crate::state::BitPerfectStatus::Off;
            self.playback.bit_perfect_probe_ticks = 0;
        } else if is_transition || self.playback.bit_perfect_probe_ticks == 0 {
            // Re-probe the REAL device clock immediately on a rate/play-state
            // change, and otherwise at most once every ~1s
            // (BIT_PERFECT_PROBE_INTERVAL_TICKS) — not on every 100ms tick. The
            // blocking /proc/asound walk runs OFF the update/render thread via
            // Task::perform; its result lands as `BitPerfectDeviceRateProbed`.
            // On a genuine track/play-state CHANGE, clear the prior track's
            // verdict to Unknown (badge hidden) so the honest badge shows nothing
            // — rather than the previous track's stale claim — until the fresh
            // probe lands, and reset the unverifiable-grace streak so the new
            // track's settling window is judged from scratch. The periodic
            // same-track re-probe keeps the current verdict to avoid a ~1s flicker.
            if is_transition {
                self.playback.bit_perfect_status = crate::state::BitPerfectStatus::Unknown;
                self.playback.bit_perfect_unverifiable_streak = 0;
                // Fresh episode: re-derive the holder on this probe, then cache
                // it for the next few cycles.
                self.playback.bit_perfect_holder_reprobe_ticks = 0;
            }
            self.playback.bit_perfect_probe_ticks = BIT_PERFECT_PROBE_INTERVAL_TICKS;
            // Tag this probe so a stale, out-of-order result can't clobber a
            // fresher one (the blocking pool gives no completion ordering).
            let generation = self.playback.bit_perfect_probe_generation.bump();
            let track_rate = sample_rate;
            // The expensive part is the resampled HOLDER walk (a fresh PipeWire
            // client + full graph enumeration). Re-derive it only when the device
            // rate changed, we have no name yet, or this re-probe tick is due
            // (BIT_PERFECT_HOLDER_REPROBE_PROBES); otherwise reuse the cached
            // name. The cheap /proc/asound rate read still runs every cycle to
            // self-heal the Verified/Resampled verdict. Bounding the reuse (vs
            // caching for the whole episode) means a holder that closes or is
            // replaced at the same rate self-corrects within a few seconds.
            let force_holder_reprobe = self.playback.bit_perfect_holder_reprobe_ticks == 0;
            self.playback.bit_perfect_holder_reprobe_ticks = if force_holder_reprobe {
                BIT_PERFECT_HOLDER_REPROBE_PROBES
            } else {
                self.playback.bit_perfect_holder_reprobe_ticks - 1
            };
            let prior_holder = self.playback.bit_perfect_holder.clone();
            let prior_device_rate = match self.playback.bit_perfect_status {
                crate::state::BitPerfectStatus::Resampled { device_rate } => Some(device_rate),
                _ => None,
            };
            bit_perfect_probe_task = Some(Task::perform(
                // Run the blocking /proc/asound walk on tokio's dedicated
                // blocking pool so it ties up neither the update/render thread
                // nor an async worker. `unwrap_or_default()` swallows a JoinError
                // (e.g. a panic in the walk) as "no rates read". When the device
                // rate differs from the track (resampled), reuse the cached
                // holder name unless a re-derive is due, else probe the PipeWire
                // graph off-thread to name the app holding the device.
                async move {
                    let open_rates =
                        tokio::task::spawn_blocking(nokkvi_data::audio::active_alsa_playback_rates)
                            .await
                            .unwrap_or_default();
                    let device_rate = resolve_device_rate(&open_rates, track_rate);
                    let holder = if device_rate.is_some_and(|d| d != track_rate) {
                        if !force_holder_reprobe
                            && prior_device_rate == device_rate
                            && prior_holder.is_some()
                        {
                            prior_holder
                        } else {
                            tokio::task::spawn_blocking(|| {
                                nokkvi_data::audio::probe_sink_holder("Nokkvi")
                            })
                            .await
                            .unwrap_or(None)
                        }
                    } else {
                        None
                    };
                    (device_rate, holder)
                },
                move |(device_rate, holder)| {
                    Message::Playback(PlaybackMessage::BitPerfectDeviceRateProbed {
                        generation,
                        track_rate,
                        device_rate,
                        holder,
                    })
                },
            ));
        } else {
            self.playback.bit_perfect_probe_ticks =
                self.playback.bit_perfect_probe_ticks.saturating_sub(1);
        }
        self.playback.bpm = bpm;
        // Reconcile mode flags from the backend snapshot — but ONLY when no
        // toggle commit is outstanding. A tick can carry a snapshot taken
        // BEFORE an in-flight toggle's commit ran, which would briefly revert
        // the optimistic flip; the gate suppresses that until the authoritative
        // *Toggled result lands and decrements the counter.
        if self.pending_mode_commits == 0 {
            self.modes.random = random;
            self.modes.repeat = repeat;
            self.modes.repeat_queue = repeat_queue;
            self.modes.consume = consume;
        }

        // Reset visualizer when playback stops (clears bars instead of freezing)
        if playback_stopped && let Some(ref viz) = self.visualizer {
            viz.reset();
        }
        // Stopped: MilkDrop gives the panel back to the cover.
        if playback_stopped && self.milkdrop_mode_active() {
            self.milkdrop_release();
        }

        let mut tasks: Vec<Task<Message>> = Vec::new();

        // PipeWire stream description update
        let pw_title = if is_stopped || self.playback.title.is_empty() {
            "Nokkvi".to_string()
        } else if self.playback.artist.is_empty() {
            format!("Nokkvi ({})", self.playback.title)
        } else {
            format!(
                "Nokkvi ({} - {})",
                self.playback.title, self.playback.artist
            )
        };

        // PipeWire stream description update - detect title transitions to catch late-arriving metadata
        let emit_title_update = if playback_stopped {
            true
        } else {
            match &self.playback.pw_last_title {
                Some(last) => last != &pw_title,
                None => true,
            }
        };

        if emit_title_update {
            self.playback.pw_last_title = Some(pw_title.clone());
            self.sfx_engine.set_output_title(pw_title);
        }

        // A queue song starts being heard (a resume by any control, a Play
        // from stopped, a load that took its time): announce it. A
        // now-playing that came due while nothing played was not sent
        // (`handle_scrobble_now_playing`), and the heartbeat ends at a
        // pause, so this edge is what brings both back. A song change arms
        // its own below.
        let heard = queue_tick && engine_on_item && playing && !paused && song_id.is_some();
        if heard
            && !self.scrobble.heard
            && !song_changed
            && let Some(sid) = &song_id
        {
            tasks.push(self.arm_now_playing(sid.clone()));
        }
        self.scrobble.heard = heard;

        if queue_tick {
            // The playing row's mirror names this tick's row before anything
            // below reads the playing row (`queue_song`, the cover key).
            // Refreshed after the song-change block, it still named the row
            // before at a song change, so the landed song's full-size cover
            // and thumbnail were looked up under the previous song's cover
            // (a cached one asked for nothing, and the panel kept the
            // thumbnail). Refreshed on EVERY queue tick, index change or
            // not: a same-index queue swap (a genre played at index 0 over a
            // queue parked at index 0) stamps a fresh entry id at that row,
            // and a mirror gated on the index left `entry_id` stale, failing
            // the entry-id half of the queue view's `is_current` test (the
            // playing row's glow and sheen never armed).
            let prev = self.queue_current;
            self.queue_current.index = current_index;
            self.queue_current.entry_id = current_entry_id;

            if song_changed {
                // Reset gapless flag BEFORE scrobble updates tracked_song_id.
                // Must happen here because consume mode can cause the queue index
                // to round-trip (0→1→0), making the index-based reset in
                // handle_queue_focus_change miss the song transition.
                self.engine.gapless_preparing = false;
                self.handle_scrobble_on_song_change(&song_id, pos, &mut tasks);

                // Warm the now-playing track's artwork independent of the
                // slot-list viewport. The MiniPlayer thumbnail (and the queue
                // view's now-playing artwork tier) read the current album from
                // the artwork LRUs, which are warmed ONLY by the viewport —
                // so skipping to a track that's filtered out of / scrolled away
                // from the view leaves its album cold and the thumbnail gray
                // until the row is scrolled in. `now_playing_artwork_to_warm`
                // (resolved after `reset_for_new_song` updated tracked_song_id
                // above, so it names the LANDED track) returns the cold album;
                // fetch its 80px mini into `album_art`, the LRU the mini-player
                // fallback reads. Deduped (Some only when neither LRU is warm
                // and no viewport pass has it on its way) and marker-free:
                // routes through SongMiniLoaded, which releases the in-flight
                // claim, never touching the centered-view
                // `loading_large_artwork` marker.
                if let Some(task) = self.now_playing_warm_task() {
                    tasks.push(task);
                }

                // Every surface that draws the playing cover needs the landed
                // song's at full size. The queue's reload loads its centred
                // row's, which is the playing one only once auto-follow has
                // moved the centre there first: never with auto-follow off,
                // and not when a click left the follow suppressed.
                if self.playing_cover_drawn_full_size()
                    && let Some(task) = self.theater_large_art_task()
                {
                    tasks.push(task);
                }

                // MilkDrop: each new track brings a new preset.
                tasks.push(self.milkdrop_on_track_change());

                // Lyrics: promote the prefetched next-track doc into
                // place synchronously (no blank gap on sequential/gapless
                // transitions), else clear and — only while the Queue view is
                // showing (no off-surface network) — schedule the debounced
                // resolve. A skip storm re-clears per skip, so only the track
                // still current when a window elapses actually dispatches.
                if self.settings.lyrics_mode.is_active() {
                    // Crossfade-coupled dissolve: while the audio blends the
                    // outgoing track into the next, the old sheet fades out in
                    // place over the same duration as the new one resolves in.
                    // UI-timed off the crossfade duration (the engine's blend
                    // phase isn't surfaced to the UI); a hard swap when
                    // crossfade is off. Only a sheet on screen dissolves: in
                    // Auto one hidden by Toggle Lyrics stays hidden, and so
                    // does the sheet of a song that was not playing (a queue
                    // restored at launch resolves its song's sheet while
                    // stopped; parked, it faded over the next cover).
                    //
                    // Theater Mode's split is there to read from: the old words
                    // go in a moment (`SHEET_OUT_MS`), never seconds of two
                    // sheets on one another.
                    let duration_ms = if self.theater_split_open() {
                        crate::state::SHEET_OUT_MS
                    } else if self.settings.crossfade_enabled {
                        self.settings.crossfade_duration_secs.saturating_mul(1000)
                    } else {
                        0
                    };
                    if duration_ms > 0 && transport_was_live && self.lyrics_sheet_on_screen() {
                        let center = crate::widgets::lyrics_viewport::lyrics_center_pos();
                        self.lyrics.park_outgoing(center, duration_ms);
                    }
                    match song_id.as_deref() {
                        Some(new_id) => {
                            if !self.lyrics.promote_next(new_id) {
                                self.lyrics.clear();
                                if self.lyrics_surface_visible() {
                                    tasks.push(Self::lyrics_debounce_task(
                                        new_id.to_string(),
                                        self.lyrics.load_epoch.current(),
                                    ));
                                }
                            }
                        }
                        None => self.lyrics.clear(),
                    }
                    // Auto keeps the next song's cover plain until its lyrics
                    // are known; a sheet parked to dissolve would surface
                    // mid-fade once they land. Theater Mode's split waits for
                    // them open, and there the old sheet fades out meanwhile.
                    if !self.lyrics_layer_wanted() && !self.theater_split_open() {
                        self.lyrics.outgoing = None;
                    }
                }
            }

            // Lyrics: advance the clock a sheet reads from — the active-line
            // cursor for a synced sheet, the drift for a plain one — off the
            // authoritative ms position (the whole-second `position` is too
            // coarse for line sync). Runs AFTER the song-change block so a
            // just-cleared doc can't be scanned against the new track's clock;
            // the matched-id guard skips foreign docs entirely. Pre-roll
            // (before the first timestamp) is honestly `None` — no highlight.
            // Drop a finished lyric dissolve (10 Hz cleanup; the render reads
            // its progress continuously between these ticks).
            if self.lyrics.outgoing.is_some() {
                self.lyrics.expire_outgoing(std::time::Instant::now());
            }

            // Frost the cover behind the lyrics when the blur setting asks for
            // it (idempotent — gates out in one compare when fresh/pending).
            if let Some(task) = self.lyrics_blur_task() {
                tasks.push(task);
            }

            if self.settings.lyrics_mode.is_active()
                && self.lyrics.matched_song_id == song_id
                && !self.lyrics.doc.lines.is_empty()
            {
                // BOTH kinds of sheet follow the clock. A synced one needs it
                // to find its current line; a plain one because the per-frame
                // tick reads it back through `drift_center`. This block
                // keeps `position_ms` current (the lyrics apply path only
                // seeds it, from whole seconds, while it is still 0), and it
                // anchors the lyric clock the frame tick runs on between ticks.
                self.lyrics.position_ms = position_ms;
                let now = std::time::Instant::now();
                self.lyrics.clock_anchor = Some(now);
                self.lyrics.clock_running = playing && !paused;
                // Bring the clock in line now rather than a frame later, so
                // the active line this tick names never draws against a
                // pre-seek reading.
                self.lyrics.clock_ms = crate::state::lyric_clock_ms(
                    self.lyrics.clock_ms,
                    position_ms,
                    self.lyrics.clock_anchor,
                    self.lyrics.clock_running,
                    now,
                );

                // The line cursor belongs to SYNCED sheets alone: a plain
                // sheet's `active_line_at` is always `None`, so its
                // `active_index` stays `None` and nothing retargets.
                let new_active = self.lyrics.doc.active_line_at(position_ms);
                if new_active != self.lyrics.active_index {
                    // Retarget the glide: snap on seek-sized jumps (or when
                    // entering/leaving pre-roll), else ease over an adaptive
                    // duration capped below the gap to the next line.
                    let snap = match (self.lyrics.active_index, new_active) {
                        (Some(prev), Some(next)) => {
                            prev.abs_diff(next) > crate::update::lyrics::LYRICS_SNAP_INDEX_DELTA
                        }
                        _ => true,
                    };
                    self.lyrics.active_index = new_active;
                    if let Some(next) = new_active {
                        let duration = if snap {
                            0
                        } else {
                            crate::update::lyrics::lyrics_glide_duration(
                                &self.lyrics.doc.lines,
                                next,
                            )
                        };
                        let current = crate::widgets::lyrics_viewport::lyrics_center_pos();
                        self.lyrics.retarget_scroll(next, current, duration);
                    }
                }
            }

            // Scrobble: track listening time (anti-seek-fraud). Skipped
            // outright on a stale position — its delta would be measured from
            // a base the playhead has left, which on a small BACKWARD seek
            // reads as honest forward progress under the 10 s backstop.
            if position_is_current {
                if engine_on_item {
                    self.track_listening_time(playing, paused, &song_id, pos, dur, &mut tasks);
                } else {
                    // The engine is not on this song yet (a skip's decoder
                    // still building): its position is another song's, so
                    // only the base follows it.
                    self.scrobble.last_position = pos as f32;
                }
            }

            // Queue focus tracking + gapless preparation
            self.handle_queue_focus_change(prev, &mut tasks);
            // The engine threw its prepared next track away since the last
            // tick (a queue edit, a mode toggle, a transition-shaping
            // setting, a skip plan): reopen the latch so the 80% trigger
            // below prepares the transition again instead of leaving it to
            // a hard cut.
            if self.engine.next_track_epoch != next_track_epoch {
                self.engine.next_track_epoch = next_track_epoch;
                self.engine.gapless_preparing = false;
            }
            if playing && !paused && dur > 0 {
                let threshold = (f64::from(dur) * 0.8) as u32;
                // A lap began: this tick reads the new lap (below the prep
                // point), so its next lap may be prepared in its turn.
                if self.engine.lap_reopens_prep && pos < threshold {
                    self.engine.lap_reopens_prep = false;
                    self.engine.gapless_preparing = false;
                }
                if pos >= threshold {
                    tasks.push(Task::done(Message::Playback(
                        PlaybackMessage::PrepareNextForGapless,
                    )));
                }
                // NOTE: crossfade triggering has moved to the renderer
                // (render_buffers queue-size check). The tick handler only
                // handles gapless preparation now.

                // Rating reminder (percentage-played trigger): fire once the
                // configured fraction of the track has elapsed. Integer compare
                // (pos·100 ≥ pct·dur) avoids float. `maybe_fire_rating_reminder`
                // applies all suppression and the once-per-track latch.
                if self.settings.rating_reminder_enabled
                    && self.settings.rating_reminder_trigger.is_percentage()
                {
                    let pct = self.settings.rating_reminder_percent;
                    if pos.saturating_mul(100) >= pct.saturating_mul(dur)
                        && let Some(song_id) = self.scrobble.tracked_song_id.clone()
                    {
                        self.maybe_fire_rating_reminder(&song_id);
                    }
                }
            }
        }

        // Private mode: mark or let go of what plays. Radio scrobbling and
        // Discord below read what is hidden from here on.
        self.observe_private_play();

        // nokkvi's own record: a pause, a stop, a station's clock. After
        // private mode, which it asks. The song's seconds are in already.
        if tick_current {
            self.record_tick(playing, paused, engine_on_item, position_ms);
        }
        self.write_play_record();

        // Desktop notification on a song change. After private mode, which it
        // asks. A tick built for the item before a station or queue/radio
        // switch says nothing about what plays.
        if tick_current {
            let now_playing = self.now_playing(song_id.as_deref(), current_entry_id, cover);
            let heard = playing && !paused && engine_on_item;
            self.observe_song_change(read_at, now_playing, heard, announced_row_gone);
        }

        // Autoplay: the run-out edge, the pending resume, and the fill trigger.
        // After the mode reconcile above, so Repeat is this tick's.
        if let Some(task) = self.autoplay_tick(
            autoplay_runway,
            queue_ran_out_epoch,
            song_changed && tick_current,
            std::time::Instant::now(),
        ) {
            tasks.push(task);
        }

        // Harbour's Instant Mix row previews what it mixes from, and that
        // follows the transport and the play cursor this tick just applied:
        // warm the centred row's cover when it changed under it.
        if let Some(task) = self.instant_mix_cover_tick() {
            tasks.push(task);
        }

        // The Track Info panel lists the playing song's details: ask for
        // them when the song changed under it or the panel just got room.
        if let Some(task) = self.track_info_tick() {
            tasks.push(task);
        }

        // Radio scrobbling (direct to ListenBrainz; bypasses Navidrome). Runs
        // unconditionally and self-gates: clears tracking off-radio, otherwise
        // drives now-playing + the wall-clock listen-time scrobble gate.
        self.handle_radio_scrobble_tick(playing, paused, &mut tasks);

        // MPRIS: push state to D-Bus
        self.push_mpris_state(MprisUpdate {
            playing,
            paused,
            album: &album,
            duration: dur,
            position: position_is_current.then_some(pos),
            metadata_current: tick_current,
            item: match (station_id.as_deref(), song_id.as_deref()) {
                (Some(station), _) => crate::services::mpris::MprisItem::Station(station),
                (None, Some(song)) => crate::services::mpris::MprisItem::Song(song),
                (None, None) => crate::services::mpris::MprisItem::Nothing,
            },
            seekable,
            art_url: art_url.as_deref(),
            repeat,
            repeat_queue,
            random,
        });
        // A seek the server takes seconds over: MPRIS hears of it now, not
        // at the landing, so a desktop's own seek slider stays where it was
        // let go too.
        if seek_out {
            self.announce_playhead();
        }

        if let Some(task) = self.sync_discord_presence(
            song_id.as_deref(),
            &album,
            dur,
            position_is_current.then_some(pos),
            tick_current,
            playing,
            paused,
        ) {
            tasks.push(task);
        }

        // Fold in the off-thread device-rate probe (when one was dispatched for
        // the honest bit-perfect badge this tick).
        if let Some(probe) = bit_perfect_probe_task {
            tasks.push(probe);
        }

        // Fold in the now-playing (ICY) radio-art capture, if a new StreamUrl
        // was seen this tick.
        if let Some(task) = radio_icy_capture_task {
            tasks.push(task);
        }

        if tasks.is_empty() {
            Task::none()
        } else {
            Task::batch(tasks)
        }
    }

    /// Handle scrobble logic when a song change is detected.
    ///
    /// Submits the previous song if scrobble conditions were met, resets scrobble
    /// state for the new song, and starts the "now playing" debounce timer.
    /// Queue UI refresh for consume mode is handled separately by the
    /// queue_changed_subscription channel.
    fn handle_scrobble_on_song_change(
        &mut self,
        song_id: &Option<String>,
        pos: u32,
        tasks: &mut Vec<Task<Message>>,
    ) {
        // Scrobble previous song if conditions were met but not yet scrobbled.
        let owed = self.finished_song_to_submit();
        if let Some(prev_song_id) = &owed {
            debug!(
                "📊 [SCROBBLE] Submitting previous song on change: {} (listened {:.0}s)",
                prev_song_id, self.scrobble.listening_time
            );
        }

        // Reset scrobble state for new song. `self.playback.duration` was
        // overwritten with the incoming song's duration earlier in
        // handle_playback_state_updated, so it is the correct duration for the
        // NEW song we are now tracking.
        if let Some(submit) =
            self.track_new_play(owed, song_id.clone(), pos as f32, self.playback.duration)
        {
            tasks.push(Task::done(Message::Scrobble(submit)));
        }

        // Start the debounce timer for "now playing" via the shared helper.
        if let Some(sid) = song_id {
            tasks.push(self.arm_now_playing(sid.clone()));
        }

        // CONSUME MODE: Queue UI refresh is handled by the queue_changed_subscription
        // channel, which fires AFTER the completion callback finishes consuming and
        // refreshing queue state. This eliminates the race where LoadQueue reads
        // stale pre-consume data.
    }

    /// The tracked song, when a change away from it should submit it: heard
    /// past its threshold and not submitted yet.
    ///
    /// Judges the FINISHED song against ITS OWN duration
    /// (`current_song_duration`, captured at the last `reset_for_new_song`),
    /// never `self.playback.duration`, which by then holds the successor's.
    pub(crate) fn finished_song_to_submit(&self) -> Option<String> {
        let song_id = self.scrobble.tracked_song_id.as_ref()?;
        if self.hides_song(song_id) {
            return None;
        }
        self.scrobble
            .should_scrobble(
                self.scrobble.current_song_duration,
                self.settings.scrobble_threshold,
            )
            .then(|| song_id.clone())
    }

    /// Track listening time for scrobble anti-seek-fraud detection.
    ///
    /// Only counts forward progress in 0-10 second range (excludes seeks).
    /// Submits a scrobble when conditions are met mid-playback.
    ///
    /// The same song starting again (a lap, a start by hand) is handled by
    /// the backend's `SongStartedAgain` signal (the loop receiver
    /// `PlaybackController::new` returns), not here.
    fn track_listening_time(
        &mut self,
        playing: bool,
        paused: bool,
        song_id: &Option<String>,
        pos: u32,
        dur: u32,
        tasks: &mut Vec<Task<Message>>,
    ) {
        if !playing || paused || song_id.is_none() {
            return;
        }

        // The tracked play's own length, where it started without one: a
        // song restored at login is seeded before anything names its
        // length, and a play that starts from stopped can be told ahead of
        // the first tick. Left at 0, the song-change fallback
        // (`finished_song_to_submit`) never submitted that play.
        if self.scrobble.current_song_duration == 0 {
            self.scrobble.current_song_duration = dur;
        }

        let current_pos = pos as f32;
        let delta = current_pos - self.scrobble.last_position;

        // Only count forward progress in a reasonable range (0-10 seconds);
        // this excludes backward seeks (delta < 0) and large discontinuities
        // from late MPRIS sync. handle_seek writes the seek target to
        // last_position so the post-seek tick computes ~0 delta — both small
        // and large seeks credit nothing — making this magnitude clamp only a
        // defensive backstop rather than the primary anti-seek-fraud guard.
        // A RELATIVE seek cannot write the target ahead of time, so the
        // in-flight gate below covers it.
        // A step is outstanding (no tick gets here while the clock is held at
        // a place): this tick read the engine before it landed (or between the
        // engine finishing it and `SeekApplied` arriving), so its delta is
        // measured against a base the playhead has left. Resync the base,
        // credit nothing. `SeekApplied` writes the real landing point when it
        // comes back.
        if !self.seek.in_flight() && delta > 0.0 && delta < 10.0 {
            self.scrobble.listening_time += delta;
            // The same step for nokkvi's own record, scrobbled or not.
            if let Some(sid) = song_id {
                let step = crate::state::Step {
                    seconds: delta,
                    position: pos,
                    length: dur,
                };
                self.record_song_step(sid, step);
            }
        }
        self.scrobble.last_position = current_pos;

        // Check scrobble conditions (once per song)
        if self
            .scrobble
            .should_scrobble(dur, self.settings.scrobble_threshold)
            && let Some(sid) = song_id
            && !self.hides_song(sid)
        {
            debug!(
                "📊 [SCROBBLE] Conditions met! Submitting: {} (listened {:.0}s / {} total)",
                sid, self.scrobble.listening_time, dur
            );
            // Latch the in-flight guard (NOT `submitted`) so ticks stop
            // re-dispatching while the GET is pending; `submitted` is set only
            // when the server confirms in handle_scrobble_submission_result.
            self.scrobble.submission_in_flight = true;
            tasks.push(Task::done(Message::Scrobble(ScrobbleMessage::Submit {
                song_id: sid.clone(),
                play: self.scrobble.play.current(),
            })));
        }
    }

    /// Handle queue focus changes when the current queue row changes (`prev`,
    /// the row before this tick; the tick has already put its own in
    /// `queue_current`). The row is its index and its entry: Consume takes the
    /// played song out, so the next one can land on the index the last had,
    /// and a tick that missed the moment between saw no change by index alone.
    ///
    /// Resets the gapless preparation flag and focuses the queue view on
    /// the currently playing song (by queue index for correct duplicate handling).
    ///
    /// Note: the primary gapless_preparing reset for consume mode lives in
    /// handle_playback_state_updated (song_changed block) because the consume
    /// index adjustment can cause the index to round-trip and appear unchanged.
    fn handle_queue_focus_change(
        &mut self,
        prev: crate::state::QueueCurrent,
        tasks: &mut Vec<Task<Message>>,
    ) {
        let current = self.queue_current;
        if prev == current {
            return;
        }

        trace!("🎯 [FOCUS] Row changed: {:?} -> {:?}", prev, current);

        // Reset gapless preparation flag for the new track
        self.engine.gapless_preparing = false;
        self.queue_page.hold_follow_on(current.entry_id);

        // Focus by per-row entry_id (drift-immune across the
        // optimistic-mutation window — see QueueAction::FocusOnSong).
        if let Some(entry_id) = current.entry_id
            && self.view_on_screen(View::Queue)
            && self.settings.auto_follow_playing
        {
            trace!(
                "🎯 [FOCUS] Triggering FocusCurrentPlaying(entry_id={}) with queue reload",
                entry_id
            );
            tasks.push(Task::done(Message::LoadQueue));
            // Suppress auto-scroll if this track change was triggered by a click-play
            // (the flag was set by the click handler). Otherwise, auto-follow the track.
            // Enter plays the cursor's row, which a list can have scrolled out
            // of sight: that one is followed like any other.
            let clicked = std::mem::take(&mut self.suppress_next_auto_center);
            if clicked && !self.queue_list_hides(entry_id) {
                debug!("🎯 [FOCUS] Suppressing auto-center (click-initiated play)");
                self.queue_page.followed_entry = Some(entry_id);
            } else if self.queue_page.follow_due(entry_id) {
                tasks.push(Task::done(Message::Queue(
                    views::QueueMessage::FocusCurrentPlaying(entry_id, true),
                )));
            }
        }
    }

    /// Push playback state to MPRIS D-Bus interface.
    fn push_mpris_state(&mut self, u: MprisUpdate<'_>) {
        // Record what this tick describes before the connection check, so
        // `SetPosition` is judged against it (and tests can read it). A stale
        // tick leaves the record on the item it last described.
        if u.metadata_current {
            self.mpris_track = crate::services::mpris::PublishedTrack::for_item(
                u.item,
                i64::from(u.duration) * 1_000_000,
                u.playing || u.paused,
                u.seekable,
            );
        }

        let Some(ref conn) = self.mpris_connection else {
            return;
        };

        // One projection of the transport and of the repeat pair, shared with
        // the `status` verb (`TransportState`, `repeat_mode_of`).
        let status = crate::state::TransportState::from_flags(u.playing, u.paused).mpris();
        let loop_status =
            crate::state::mpris_loop_status(crate::state::repeat_mode_of(u.repeat, u.repeat_queue));

        let duration_us = i64::from(u.duration) * 1_000_000;

        // Push state via channel (synchronous, non-blocking)
        conn.set_playback_status(status);
        // CanSeek rides along with every current tick, like the metadata:
        // mpris-server drops an unchanged value, so a fresh player or a failed
        // emit is corrected on the next tick with no bookkeeping here.
        if u.metadata_current {
            // A station's stream names its track in its ICY metadata, so MPRIS
            // consumers see the actual artist/track instead of the station name.
            let text = self.playing_text();
            conn.set_metadata(
                &self.mpris_track.track_id,
                text.title,
                text.artist,
                u.album,
                duration_us,
                u.art_url,
            );
            conn.set_can_seek(self.mpris_track.can_seek);
        }
        conn.set_loop_status(loop_status);
        conn.set_shuffle(u.random);

        // The position half stands down on a stale tick — `handle_seek_applied`
        // owns the clock while a seek is outstanding and pushes the exact
        // landing point itself.
        if let Some(position) = u.position {
            let position_us = i64::from(position) * 1_000_000;
            // Detect position discontinuities (seeks, song changes).
            // The tick interval is 100ms, so normal forward progress at 1x
            // speed produces ~100ms deltas. A jump of > 2 seconds indicates a
            // seek or song change — emit the Seeked D-Bus signal so desktop
            // shells immediately re-sync their progress bars.
            let delta_us = position_us - self.last_mpris_position_us;
            let discontinuity = delta_us.abs() > 2_000_000 || delta_us < -100_000;
            self.last_mpris_position_us = position_us;
            conn.set_position(position_us);
            if discontinuity && (u.playing || u.paused) {
                conn.seeked(position_us);
            }
        }

        // Mirror Play/Pause label + tooltip title to the system tray.
        if self.tray_connection.is_some() {
            let text = self.playing_text();
            let title = tray_title(text.title, text.artist);
            self.tell_tray(|tray| tray.set_playing_state(u.playing && !u.paused, title));
        }
    }
}

/// The tray's tooltip for a track: "title — artist", the title alone without
/// an artist, the app name with no track. The tick's mirror and the logout
/// push (`reset_session_state`) share it.
pub(crate) fn tray_title(title: &str, artist: &str) -> String {
    if title.is_empty() {
        "Nokkvi".to_string()
    } else if artist.is_empty() {
        title.to_string()
    } else {
        format!("{title} — {artist}")
    }
}

impl Nokkvi {
    pub(crate) fn handle_toggle_play(&mut self) -> Task<Message> {
        self.forget_autoplay_resume();
        // Currently playing → pause. Optimistic flip is safe: a loaded source
        // is guaranteed, so the engine cannot no-op.
        if self.playback.playing && !self.playback.paused {
            self.playback.paused = true;
            return self.shell_task(
                |shell| async move {
                    if let Err(e) = shell.play_pause().await {
                        warn!(" Play/pause failed: {e:#}");
                    }
                },
                |_| Message::Playback(PlaybackMessage::Tick),
            );
        }

        // Paused → resume. A loaded source is guaranteed here too, so keep the
        // instant optimistic feedback. The now-playing heartbeat ended with
        // the pause: the first tick that hears the song again re-arms it
        // (`handle_playback_state_updated`), for this control and for Play
        // alike.
        if self.playback.paused {
            self.playback.playing = true;
            self.playback.paused = false;
            return self.shell_task(
                |shell| async move {
                    if let Err(e) = shell.play_pause().await {
                        warn!(" Play/pause failed: {e:#}");
                    }
                },
                |_| Message::Playback(PlaybackMessage::Tick),
            );
        }

        // Stopped: the same start every control makes.
        self.start_from_stopped()
    }

    /// The queue row a cold-start Play starts: the highlighted row of the
    /// rows the Queue shows (filtered under a search), else the first row.
    pub(crate) fn cold_start_entry_id(&self) -> Option<u64> {
        let rows = self.filter_queue_songs();
        self.queue_page
            .common
            .get_center_item_index(rows.len())
            .and_then(|row| rows.get(row))
            .or_else(|| self.library.queue_songs.first())
            .map(|song| song.entry_id)
    }

    pub(crate) fn handle_play(&mut self) -> Task<Message> {
        self.forget_autoplay_resume();
        // If a track is already loaded (playing or paused), just resume via play().
        // This covers the pause→play case.
        if self.playback.has_track() {
            self.playback.playing = true;
            self.playback.paused = false;
            // Propagate rather than discarding the Result. Scope, honestly:
            // `has_track()` is `playing || paused` (pure UI state), and both
            // states resume inside the engine without re-running `decoder.init`,
            // so they return `Ok`. A dead/unresolvable track id is NOT surfaced
            // here — it can't be, because nothing seeds `playing`/`paused` on
            // session restore, so that case lands in the cold-start branch below
            // (which already toasts). The reachable Err is the narrow window
            // where a source was staged on a silenced engine and the UI's
            // `paused` flag is briefly stale; `handle_tick` re-reads
            // `engine.playing()` unconditionally, so the optimistic flag
            // self-corrects within 100ms either way.
            //
            // Reuses the sibling cold-start string deliberately — this is the
            // same user-visible failure, and "resume" is already taken by
            // session resume.
            return self.shell_task(
                |shell| async move { shell.play().await },
                |result| match result {
                    Ok(()) => Message::Playback(PlaybackMessage::Tick),
                    Err(e) => {
                        tracing::error!(" Play resume failed: {}", e);
                        Message::Toast(crate::app_message::ToastMessage::Push(
                            nokkvi_data::types::toast::Toast::new(
                                format!("Failed to start playback: {}", play_failure_text(&e)),
                                nokkvi_data::types::toast::ToastLevel::Error,
                            ),
                        ))
                    }
                },
            );
        }

        // Stopped: the same start every control makes.
        self.start_from_stopped()
    }

    /// What a Play from stopped starts, the same for every control (the
    /// player bar's Play, Space, the media key, MPRIS Play and PlayPause, the
    /// `play` and `play-pause` verbs, the tray): the stopped item, and the
    /// highlighted queue row only when nothing played this session (the
    /// owner's call, 2026-12-12). Pure, so the rule is testable.
    pub(crate) fn start_plan(&self) -> StartFrom {
        if let Playing::Station(radio) = self.playing() {
            return StartFrom::Station(radio.station.clone());
        }
        if self.library.queue_songs.is_empty() {
            return StartFrom::Nothing;
        }
        if self.playback.engine_loaded {
            return StartFrom::Held;
        }
        self.cold_start_entry_id()
            .map_or(StartFrom::Nothing, StartFrom::Row)
    }

    /// Start playback from stopped by [`Self::start_plan`]. Until
    /// 2026-12-12 the Play button, `nokkvi play` and MPRIS Play started the
    /// highlighted row while Space, the tray and `play-pause` started the
    /// stopped song again, and after a station was stopped the Play button
    /// started a queue song with radio mode left on.
    pub(crate) fn start_from_stopped(&mut self) -> Task<Message> {
        let plan = self.start_plan();
        if plan == StartFrom::Nothing {
            self.toast_info("Queue is empty");
            return Task::none();
        }
        // Not shown as playing up front: a start can come to nothing (a
        // station's stream gone, a row since removed), and the bar flips with
        // the tick that follows the start (I15, 6888de52).
        match plan {
            // Again from the top: a station has no position to resume, and
            // its stream may be gone since the Stop.
            StartFrom::Station(station) => self.start_station(station, "start radio station"),
            // What the engine holds: the stopped song from its top (told to
            // the scrobbler as a new play, `play_loaded`), or the song cued
            // for the next Play, at its offset.
            StartFrom::Held => self.shell_task(
                |shell| async move { shell.play().await },
                |result| play_start_result(result, "the held song"),
            ),
            // The row the user sees, by its entry id (drift-immune across
            // optimistic queue edits), as Enter plays it.
            StartFrom::Row(entry_id) => {
                self.queue_page.common.slot_list.flash_center();
                self.suppress_next_auto_center = true;
                self.shell_task(
                    move |shell| async move { shell.play_entry_from_queue(entry_id).await },
                    |result| play_start_result(result, "the highlighted row"),
                )
            }
            StartFrom::Nothing => Task::none(),
        }
    }

    /// The bar's text for an item no tick describes yet: a station that still
    /// connects, or the queue's song after a play left a station. A slow
    /// server leaves seconds between the switch and that tick, and the bar
    /// draws the new item's cover and stars at once, so the name, the time and
    /// the format of the item before must not stay beside them.
    pub(crate) fn show_item_before_its_tick(&mut self) {
        if self.active_playback.is_queue() {
            let (title, artist, album, duration) = self
                .queue_song()
                .and_then(|song| self.queue_row(song))
                .map_or_else(
                    || ("Not Playing".to_owned(), String::new(), String::new(), 0),
                    |row| {
                        (
                            row.title.clone(),
                            row.artist.clone(),
                            row.album.clone(),
                            row.duration_seconds,
                        )
                    },
                );
            self.playback.title = title;
            self.playback.artist = artist;
            self.playback.album = album;
            self.playback.duration = duration;
        } else {
            // A station's name comes from `active_playback`, not from here.
            self.playback.duration = 0;
        }
        // A seek still out was aimed at the item before.
        self.seek.song_changed();
        self.playback.reset_clock();
        self.playback.format_suffix.clear();
        self.playback.sample_rate = 0;
        self.playback.bitrate = 0;
    }

    /// Start `station` from the top: radio mode on with no stream track yet,
    /// its logo warmed for the mini player (a logo-less station takes its art
    /// from the stream instead), and the engine on its stream after a
    /// radio-switch stop (a fade out and a fade-in armed when Fade Radio
    /// Switches is on, a plain stop otherwise). The one station start: a
    /// station click, Next / Previous between stations, a Play after a
    /// station was stopped.
    pub(crate) fn start_station(
        &mut self,
        station: nokkvi_data::types::radio_station::RadioStation,
        label: &'static str,
    ) -> Task<Message> {
        self.forget_waiting_plays();
        let stream_url = station.stream_url.clone();
        self.active_playback =
            crate::state::ActivePlayback::Radio(crate::state::RadioPlaybackState {
                station,
                icy_artist: None,
                icy_title: None,
                icy_url: None,
            });
        self.show_item_before_its_tick();
        let logo_task = self.ensure_playing_radio_logo_task();
        Task::batch([
            logo_task,
            self.shell_action_task(
                move |shell| async move {
                    let engine_arc = shell.playback().audio_engine();
                    let mut engine = engine_arc.lock().await;
                    engine.stop_for_radio_switch().await;
                    // Radio: infinite stream with no ReplayGain tags.
                    engine.load_radio_stream(&stream_url).await;
                    engine.play().await?;
                    Ok(())
                },
                Message::Playback(PlaybackMessage::Tick),
                label,
            ),
        ])
    }

    pub(crate) fn handle_pause(&mut self) -> Task<Message> {
        // Optimistic UI update: show "paused" immediately
        self.playback.paused = true;
        self.shell_task(
            |shell| async move {
                if let Err(e) = shell.pause().await {
                    warn!(" Pause failed: {e:#}");
                }
            },
            |_| Message::Playback(PlaybackMessage::Tick),
        )
    }

    pub(crate) fn handle_stop(&mut self) -> Task<Message> {
        self.forget_autoplay_resume();
        // Optimistic UI update: show "stopped" immediately
        self.playback.playing = false;
        self.playback.paused = false;
        // Now, not at the stopped tick: a seek still reading from a slow
        // server holds the engine, and a Play pressed before it lets go would
        // get the place waiting behind it.
        self.seek.stopped();
        // Reset visualizer to clear bars (stop should clear, not freeze like pause)
        if let Some(ref viz) = self.visualizer {
            viz.reset();
        }
        if self.milkdrop_mode_active() {
            self.milkdrop_release();
        }
        self.shell_task(
            |shell| async move {
                if let Err(e) = shell.stop().await {
                    warn!(" Stop failed: {e:#}");
                }
            },
            |_| Message::Playback(PlaybackMessage::Tick),
        )
    }

    pub(crate) fn handle_next_track(&mut self) -> Task<Message> {
        // A skip from any route shows the lifted bar, which may name no song.
        self.stamp_lifted_bar_activity();
        if self.active_playback.is_radio() {
            return self.cycle_radio_station(true);
        }
        // NOTE: We intentionally do NOT reset the visualizer here.
        // The auto-sensitivity naturally adapts between tracks. Resetting it
        // causes a 2-4 second delay while it recalibrates to the new track's volume.
        // Only reset visualizer on stop/queue clear, not on track changes.
        let is_consume = self.modes.consume;
        let refills = is_consume && self.settings.autoplay_enabled;
        self.shell_task(
            move |shell| async move { shell.next().await },
            move |result| next_track_result_message(result, is_consume, refills),
        )
    }

    pub(crate) fn handle_prev_track(&mut self) -> Task<Message> {
        // As Next: a skip shows the lifted bar.
        self.stamp_lifted_bar_activity();
        if self.active_playback.is_radio() {
            return self.cycle_radio_station(false);
        }
        // With "rewind on previous" enabled, Previous restarts the current
        // track once it has played past the threshold rather than stepping
        // back — fooyin's opt-in convention (off by default). Route through
        // `handle_seek` so the anti-seek-fraud guard (advancing
        // `scrobble.last_position` to the target) and the radio gate both apply
        // unchanged, and no queue navigation / consume-removal is reached.
        // A song the server transcodes on the fly that the engine can't
        // reopen at an offset can't rewind (no seeking), so Previous steps
        // back instead, as it does within the threshold.
        if self.settings.rewind_on_previous
            && self.playback.position >= PREV_RESTART_THRESHOLD_SECS
            && self.seek_available()
        {
            return self.handle_seek(0.0);
        }
        // NOTE: We intentionally do NOT reset the visualizer here.
        // The auto-sensitivity naturally adapts between tracks. Resetting it
        // causes a 2-4 second delay while it recalibrates to the new track's volume.
        // Only reset visualizer on stop/queue clear, not on track changes.
        let is_consume = self.modes.consume;
        self.shell_task(
            move |shell| async move { (shell.previous().await, is_consume) },
            |(result, consume)| prev_track_result_message(result, consume),
        )
    }

    /// Cycles through the library's radio stations in order and begins playback.
    fn cycle_radio_station(&mut self, forward: bool) -> Task<Message> {
        if let crate::state::ActivePlayback::Radio(ref state) = self.active_playback {
            if self.library.radio_stations.is_empty() {
                return Task::none();
            }

            let current_id = &state.station.id;
            let len = self.library.radio_stations.len();
            let current_pos = self
                .library
                .radio_stations
                .iter()
                .position(|s| s.id == *current_id);

            // `len >= 1` is guaranteed by the is_empty early-return above, so
            // resolve_cycle_index always returns Some on a non-empty list.
            let Some(new_idx) = resolve_cycle_index(len, current_pos, forward) else {
                return Task::none();
            };

            let next_station = self.library.radio_stations[new_idx].clone();
            let station_id = next_station.id.clone();

            // Optimistic UI toggle immediately
            self.playback.playing = true;
            self.playback.paused = false;

            let mut tasks = vec![];

            // Auto follow for Radios page
            if self.view_on_screen(crate::View::Radios) && self.settings.auto_follow_playing {
                tasks.push(Task::done(Message::Radios(
                    crate::views::RadiosMessage::FocusCurrentPlaying(station_id),
                )));
            }

            tasks.push(self.start_station(next_station, "cycle radio station"));

            return Task::batch(tasks);
        }
        Task::none()
    }

    /// Start a Shuffle / Repeat / Consume change: raise the gate that keeps the
    /// tick from putting the old mode back until the commit lands (the
    /// `*Toggled` handlers lower it). `false`, with nothing raised, when there
    /// is nothing to commit to:
    ///
    /// - radio playback has no queue for a mode to act on (the toggle would
    ///   silently reorder the dormant library queue);
    /// - with nobody logged in `shell_task` drops the commit, so no result
    ///   would come back to lower the gate, and the mode buttons would stay
    ///   off the backend's modes for the whole next session.
    #[must_use]
    fn begin_mode_commit(&mut self) -> bool {
        if self.active_playback.is_radio() || self.screen != crate::Screen::Home {
            return false;
        }
        self.pending_mode_commits += 1;
        true
    }

    pub(crate) fn handle_toggle_random(&mut self) -> Task<Message> {
        if !self.begin_mode_commit() {
            return Task::none();
        }
        // Optimistic UI update: toggle immediately so the button doesn't flicker
        // while waiting for the async API response. The tick handler reconciles
        // with server groundtruth every cycle.
        self.modes.random = !self.modes.random;
        let label = if self.modes.random {
            "Shuffle: On"
        } else {
            "Shuffle: Off"
        };
        self.toast_info(label);
        self.shell_task(
            |shell| async move { shell.toggle_random().await },
            |r| Message::Playback(PlaybackMessage::RandomToggled(r)),
        )
    }

    pub(crate) fn handle_random_toggled(&mut self, random: bool) -> Task<Message> {
        self.modes.random = random;
        // Commit landed — release the tick-reconcile gate.
        self.pending_mode_commits = self.pending_mode_commits.saturating_sub(1);
        // Allow gapless prep to re-trigger with the new shuffled/unshuffled order
        self.engine.gapless_preparing = false;
        Task::none()
    }

    pub(crate) fn handle_toggle_repeat(&mut self) -> Task<Message> {
        if !self.begin_mode_commit() {
            return Task::none();
        }
        // Optimistic UI update: cycle through repeat modes immediately so the
        // button doesn't flicker while waiting for the async API response.
        // The same `RepeatMode::next` the backend's `cycle_repeat` steps.
        let mode = self.modes.repeat_mode().next();
        self.modes.set_repeat_mode(mode);
        self.toast_info(repeat_toast_label(mode));
        self.shell_task(
            |shell| async move { shell.cycle_repeat().await },
            |(r, rq)| Message::Playback(PlaybackMessage::RepeatToggled(r, rq)),
        )
    }

    /// Set repeat mode to a specific target — dispatched by MPRIS
    /// `SetLoopStatus`. Unlike `handle_toggle_repeat`, this does not cycle:
    /// `playerctl loop Track` lands on `Track` regardless of the prior state.
    /// The optimistic UI update mirrors the request so the button settles
    /// before the shell round-trip completes; the follow-up `Tick` re-reads
    /// modes from the backend as a reconciliation step.
    pub(crate) fn handle_set_repeat_mode(&mut self, mode: RepeatMode) -> Task<Message> {
        if !self.begin_mode_commit() {
            return Task::none();
        }
        self.modes.set_repeat_mode(mode);
        self.toast_info(repeat_toast_label(mode));

        let set_task = self.shell_task(
            move |shell| async move { shell.playback().set_repeat_mode(mode).await },
            |(r, rq)| Message::Playback(PlaybackMessage::RepeatToggled(r, rq)),
        );
        Task::batch([
            set_task,
            Task::done(Message::Playback(PlaybackMessage::Tick)),
        ])
    }

    pub(crate) fn handle_repeat_toggled(
        &mut self,
        repeat: bool,
        repeat_queue: bool,
    ) -> Task<Message> {
        self.modes.repeat = repeat;
        self.modes.repeat_queue = repeat_queue;
        // Commit landed (from handle_toggle_repeat OR handle_set_repeat_mode) —
        // release the tick-reconcile gate.
        self.pending_mode_commits = self.pending_mode_commits.saturating_sub(1);
        // Allow gapless prep to re-trigger with the new repeat mode
        self.engine.gapless_preparing = false;
        Task::none()
    }

    pub(crate) fn handle_toggle_consume(&mut self) -> Task<Message> {
        if !self.begin_mode_commit() {
            return Task::none();
        }
        // Optimistic UI update: toggle immediately so the button doesn't flicker
        // while waiting for the async API response. The tick handler reconciles
        // with server groundtruth every cycle.
        self.modes.consume = !self.modes.consume;
        let label = if self.modes.consume {
            "Consume: On"
        } else {
            "Consume: Off"
        };
        self.toast_info(label);
        self.shell_task(
            |shell| async move { shell.toggle_consume().await },
            |c| Message::Playback(PlaybackMessage::ConsumeToggled(c)),
        )
    }

    pub(crate) fn handle_consume_toggled(&mut self, consume: bool) -> Task<Message> {
        self.modes.consume = consume;
        // Commit landed — release the tick-reconcile gate.
        self.pending_mode_commits = self.pending_mode_commits.saturating_sub(1);
        // Allow gapless prep to re-trigger with the new consume setting
        self.engine.gapless_preparing = false;
        Task::none()
    }

    /// Toggle Autoplay from the player-bar mode, its kebab row, the hotkey
    /// and the `autoplay` CLI verb: optimistic flip, toast, persist, settings
    /// refresh. Inert during radio like the other queue-flow modes. Turning
    /// it on needs nothing more (the tick's level trigger asks for a batch
    /// on its next pass); turning it off runs [`Self::autoplay_went_off`].
    pub(crate) fn handle_toggle_autoplay(&mut self) -> Task<Message> {
        if self.active_playback.is_radio() {
            return Task::none();
        }
        let enabled = !self.settings.autoplay_enabled;
        self.settings.autoplay_enabled = enabled;
        self.toast_info(if enabled {
            "Autoplay: On"
        } else {
            "Autoplay: Off"
        });
        debug!("Autoplay: turned {}", if enabled { "on" } else { "off" });
        let task = if enabled {
            self.shell_spawn("persist_autoplay_toggle", |shell| async move {
                shell.settings().set_autoplay_enabled(true).await
            });
            Task::none()
        } else {
            self.autoplay_went_off(true)
        };
        // The Playback tab's Autoplay row reads the setting, and the kebab
        // reaches this while Settings is open.
        self.settings_page.config_dirty = true;
        self.refresh_settings_entries_if_dirty();
        task
    }

    /// Everything Autoplay going off does, whichever surface turned it off
    /// (the toggle, its hotkey and CLI verb, the Settings row): the UI state
    /// starts over and the Autoplay rows that have not played yet leave the
    /// queue (`AppService::clear_pending_autoplay`), whose count lands as
    /// [`PlaybackMessage::AutoplayCleared`]. `persist` writes the setting
    /// first (the Settings row's setter already did), so a fill resolving
    /// meanwhile reads it off before it appends. A config.toml hand edit
    /// does not come through here.
    pub(crate) fn autoplay_went_off(&mut self, persist: bool) -> Task<Message> {
        self.autoplay.reset_for_mode_off();
        self.shell_task(
            move |shell| async move {
                if persist && let Err(e) = shell.settings().set_autoplay_enabled(false).await {
                    warn!(" Saving Autoplay off failed: {e:#}");
                }
                shell.clear_pending_autoplay().await.len()
            },
            |removed| Message::Playback(PlaybackMessage::AutoplayCleared { removed }),
        )
    }

    /// The unplayed Autoplay rows are gone: reload the queue and say how
    /// many, in place of the toggle's "Autoplay: Off" (one toast). Nothing
    /// is said when Autoplay is on again by now.
    pub(crate) fn handle_autoplay_cleared(&mut self, removed: usize) -> Task<Message> {
        debug!("Autoplay: off, removed {removed} queued Autoplay songs");
        if removed == 0 {
            return Task::none();
        }
        if !self.settings.autoplay_enabled {
            let noun = Noun::SONG.word(removed);
            self.toast.supersede(
                "Autoplay: Off",
                nokkvi_data::types::toast::Toast::new(
                    format!("Autoplay: Off, removed {removed} queued {noun}"),
                    nokkvi_data::types::toast::ToastLevel::Info,
                ),
            );
        }
        Task::done(Message::LoadQueue)
    }

    /// Autoplay's part of a playback tick, after the tick's state is applied:
    /// note the ran-out count (a move is the queue ending; the first value
    /// of a session is only adopted), drop a pending resume once playback
    /// runs, reset the retry state on a song change, then ask for a batch
    /// when [`crate::state::AutoplayState::ask`] says so. Level-triggered:
    /// every way the queue can get short reaches it on the next tick.
    fn autoplay_tick(
        &mut self,
        runway: Option<usize>,
        ran_out_epoch: u64,
        song_changed: bool,
        now: std::time::Instant,
    ) -> Option<Task<Message>> {
        let transport_active = self.playback.playing || self.playback.paused;
        if song_changed {
            self.autoplay.song_changed();
        }
        // Playback running means the resume is moot (the user started
        // something, or the resume played). Checked before this tick's own
        // run-out, whose engine read can predate the queue's end.
        if self.autoplay.resume_pending && transport_active {
            debug!("Autoplay: playback runs again, the pending resume is dropped");
            self.autoplay.resume_pending = false;
        }
        let gate = crate::state::AutoplayGate {
            enabled: self.settings.autoplay_enabled,
            queue_mode: self.active_playback.is_queue(),
            repeat_off: self.modes.repeat_in_effect() == RepeatMode::None,
            runway,
            transport_active,
            progressive_load: self.library.queue_loading_total().is_some(),
        };
        if self.autoplay.observe_ran_out_epoch(ran_out_epoch) {
            debug!("Autoplay: the queue ran out (epoch {ran_out_epoch})");
            if gate.enabled && gate.queue_mode && gate.repeat_off {
                self.autoplay.resume_pending = true;
                if self.autoplay.in_flight {
                    debug!("Autoplay: resume pending, the fill in flight carries it");
                    return None;
                }
                debug!("Autoplay: resume pending, asking for a batch now");
                return Some(self.autoplay_fill_task(crate::state::AutoplayAsk::AfterRunOut));
            }
        }
        self.autoplay
            .ask(&gate, now)
            .map(|ask| self.autoplay_fill_task(ask))
    }

    /// Ask the backend for one Autoplay batch; its answer lands as
    /// [`PlaybackMessage::AutoplayFilled`].
    fn autoplay_fill_task(&mut self, ask: crate::state::AutoplayAsk) -> Task<Message> {
        let after_run_out = ask.after_run_out();
        self.autoplay.in_flight = true;
        debug!(
            "Autoplay: fill asked (after_run_out={after_run_out}, failures={})",
            self.autoplay.failures
        );
        self.shell_task(
            move |shell| async move { shell.autoplay_top_up(after_run_out).await },
            move |result| {
                Message::Playback(PlaybackMessage::AutoplayFilled {
                    after_run_out,
                    fill: crate::state::AutoplayFill::from_result(result),
                })
            },
        )
    }

    /// A fill answered. `Added` reloads the queue (the rows carry the
    /// mark, no toast) and plays the batch's first row when a resume is
    /// pending; `NothingFound` and a failure count toward the retry limit
    /// and wait [`crate::state::AUTOPLAY_RETRY_WAIT`] (only `NothingFound`
    /// toasts, once per song); `NotNeeded` waits briefly and counts nothing,
    /// and after a run-out drops the resume (the backend saw no batch to
    /// wait for). A rejected session drops to login. `now` is a parameter
    /// so tests pass explicit instants.
    pub(crate) fn handle_autoplay_filled(
        &mut self,
        after_run_out: bool,
        fill: crate::state::AutoplayFill,
        now: std::time::Instant,
    ) -> Task<Message> {
        use nokkvi_data::types::autoplay::AutoplayOutcome;

        use crate::state::AutoplayFill;

        self.autoplay.in_flight = false;
        match fill {
            AutoplayFill::Outcome(AutoplayOutcome::Added {
                count,
                first_entry_id,
                ran_out,
            }) => {
                debug!(
                    "Autoplay: added {count} songs (after_run_out={after_run_out}, first entry {first_entry_id})"
                );
                self.autoplay.clear_retries();
                if !self.settings.autoplay_enabled {
                    // Turned off while this batch resolved, and it landed
                    // after the off's clear: clear again.
                    debug!("Autoplay: the batch landed after Autoplay went off, clearing it");
                    return self.autoplay_went_off(false);
                }
                let mut tasks = vec![Task::done(Message::LoadQueue)];
                if self.autoplay.takes_resume(ran_out) {
                    if self.active_playback.is_queue() {
                        tasks.push(self.autoplay_resume_task(first_entry_id));
                    } else {
                        debug!("Autoplay: a station plays now, the resume is dropped");
                    }
                }
                Task::batch(tasks)
            }
            AutoplayFill::Outcome(AutoplayOutcome::NothingFound) => {
                self.autoplay.count_failure(now);
                debug!(
                    "Autoplay: nothing found (after_run_out={after_run_out}), failure {} of {}, next ask in {}s",
                    self.autoplay.failures,
                    nokkvi_data::types::autoplay::AUTOPLAY_MAX_RETRIES + 1,
                    crate::state::AUTOPLAY_RETRY_WAIT.as_secs()
                );
                if !self.autoplay.nothing_toasted {
                    self.autoplay.nothing_toasted = true;
                    self.toast_info("Autoplay found nothing new to add");
                }
                Task::none()
            }
            AutoplayFill::Outcome(AutoplayOutcome::NotNeeded) => {
                self.autoplay.wait_briefly(now);
                if after_run_out && std::mem::take(&mut self.autoplay.resume_pending) {
                    debug!("Autoplay: not needed after the run-out, the resume is dropped");
                } else {
                    debug!("Autoplay: not needed (after_run_out={after_run_out})");
                }
                Task::none()
            }
            AutoplayFill::Failed(error) => {
                self.autoplay.count_failure(now);
                warn!(
                    " Autoplay fill failed (after_run_out={after_run_out}), failure {}, next ask in {}s: {error}",
                    self.autoplay.failures,
                    crate::state::AUTOPLAY_RETRY_WAIT.as_secs()
                );
                Task::none()
            }
            AutoplayFill::SessionRejected => Task::done(Message::SessionExpired),
        }
    }

    /// After the queue ran out, play the first row of the batch that just
    /// landed (`AppService::resume_into_autoplay`, which plays only while no
    /// row is current and the engine is stopped, so a song or station the
    /// user started meanwhile wins). Runs only in queue mode, so there is no
    /// station for `guard_play_action` to leave: it would only bump the play
    /// attempt, and the resume is no queue replace.
    fn autoplay_resume_task(&self, entry_id: u64) -> Task<Message> {
        debug!("Autoplay: resume asked (entry {entry_id})");
        self.shell_task(
            move |shell| async move { shell.resume_into_autoplay(entry_id).await },
            |result| match result {
                Ok(played) => Message::Playback(PlaybackMessage::AutoplayResumed { played }),
                Err(e) => {
                    crate::update::components::session_expired_message(&e).unwrap_or_else(|| {
                        warn!(" Autoplay resume failed to play: {e:#}");
                        play_failed_message(&e)
                    })
                }
            },
        )
    }

    /// The resume answered: a play shows on the next tick.
    pub(crate) fn handle_autoplay_resumed(played: bool) -> Task<Message> {
        if played {
            debug!("Autoplay: resume played the batch's first song");
            Task::done(Message::Playback(PlaybackMessage::Tick))
        } else {
            debug!("Autoplay: resume did nothing (something else plays or the row is gone)");
            Task::none()
        }
    }

    /// Drop a resume waiting for an Autoplay batch: the user started or
    /// stopped playback themselves.
    pub(crate) fn forget_autoplay_resume(&mut self) {
        if std::mem::take(&mut self.autoplay.resume_pending) {
            debug!(
                "Autoplay: the pending resume is dropped (the user started or stopped playback)"
            );
        }
    }

    pub(crate) fn handle_toggle_sound_effects(&mut self) -> Task<Message> {
        self.settings.sound_effects_enabled = !self.settings.sound_effects_enabled;
        let label = if self.settings.sound_effects_enabled {
            "UI SFX: On"
        } else {
            "UI SFX: Off"
        };
        self.toast_info(label);
        self.sfx_engine
            .set_enabled(self.settings.sound_effects_enabled);

        // Persist to storage
        let enabled = self.settings.sound_effects_enabled;
        self.shell_spawn("persist_sfx_enabled", move |shell| async move {
            shell.settings().set_sound_effects_enabled(enabled).await
        });
        Task::none()
    }

    pub(crate) fn handle_sfx_volume_changed(&mut self, vol: f32) -> Task<Message> {
        self.settings.sfx_volume = vol.clamp(0.0, 1.0);
        self.sfx_engine.set_volume(self.settings.sfx_volume);
        Self::push_volume_toast(&mut self.toast, "SFX Volume", self.settings.sfx_volume);

        // Persist to storage
        let vol = self.settings.sfx_volume;
        self.shell_spawn("persist_sfx_volume", move |shell| async move {
            shell.settings().set_sfx_volume(vol).await
        });
        // The Playback tab's UI Sounds Volume row shows it, and Settings can
        // be open beside the bar or the card that changed it.
        self.settings_page.config_dirty = true;
        self.refresh_settings_entries_if_dirty();
        Task::none()
    }

    /// Hand the visualizer the mode the settings name: the feed gate (Off
    /// idles the FFT worker and drops incoming audio batches) and the mode the
    /// worker processes for. The one writer of both, called on every mode
    /// change and when login builds the visualizer, so either order of login
    /// and settings load lands on the right mode. Off leaves the worker's mode
    /// as it was: the closed gate idles it, and the next mode change writes.
    pub(crate) fn sync_visualizer_mode(&self) {
        let Some(viz) = &self.visualizer else {
            return;
        };
        let mode = self.settings.visualization_mode;
        viz.set_feed_active(self.visualizer_feed_wanted());
        if let Some(worker_mode) = crate::widgets::visualizer::VisualizationMode::from_setting(mode)
        {
            viz.set_mode(worker_mode);
        }
    }

    /// Whether the audio analysis should run: a visualizer is on, or the
    /// Harbour Trawl scene is on screen (its night light follows the music
    /// with the visualizer Off too). The one predicate behind both the
    /// UI-side FFT feed and the engine's audio tap.
    pub(crate) fn visualizer_feed_wanted(&self) -> bool {
        self.settings.visualization_mode
            != nokkvi_data::types::player_settings::VisualizationMode::Off
            || self.harbour_scene_on_screen()
    }

    /// Push [`Self::visualizer_feed_wanted`] to the UI-side feed now and to
    /// the engine's audio tap (async).
    pub(crate) fn sync_visualizer_feed(&self) {
        self.sync_visualizer_mode();
        let active = self.visualizer_feed_wanted();
        self.shell_spawn("sync_visualizer_tap", move |shell| async move {
            let engine_arc = shell.audio_engine();
            let engine = engine_arc.lock().await;
            engine.set_visualizer_enabled(active);
            Ok(())
        });
    }

    pub(crate) fn handle_cycle_visualization(&mut self) -> Task<Message> {
        self.set_visualization_mode(self.settings.visualization_mode.next())
    }

    /// Switch the visualizer to `mode`, on this frame, and save it: the one
    /// writer behind the player bar's button, its key and the Visualizer
    /// pane's menu. Nothing for the mode already in force.
    pub(crate) fn set_visualization_mode(
        &mut self,
        mode: nokkvi_data::types::player_settings::VisualizationMode,
    ) -> Task<Message> {
        let prev = self.settings.visualization_mode;
        if prev == mode {
            return Task::none();
        }
        self.settings.visualization_mode = mode;
        self.milkdrop_mode_edge(prev, mode);
        let active = self.visualizer_feed_wanted();

        // Synchronously gate the UI-side FFT worker + sample-buffering callback
        // so the 60 Hz DSP pipeline idles the instant the visualizer is turned
        // off — ahead of (and independent of) the async engine round-trip below.
        // Gate semantics are pinned at the unit layer (the `feed_inactive_*`
        // tests in visualizer/state.rs and the `viz_*_tap` tests in
        // streaming_source.rs); `update/tests/visualizer.rs` pins this wiring.
        self.sync_visualizer_mode();

        // Persist the mode and gate the real-time audio tap on the engine (skips
        // the per-sample S16 push + RwLock read when off). Mirrors
        // handle_toggle_crossfade's settings-then-engine sync.
        self.shell_spawn("persist_vis_mode", move |shell| async move {
            shell.settings().set_visualization_mode(mode).await?;
            let engine_arc = shell.audio_engine();
            let engine = engine_arc.lock().await;
            engine.set_visualizer_enabled(active);
            Ok(())
        });
        Task::none()
    }

    /// Apply the result of the off-thread `/proc/asound` device-rate probe to
    /// the honest bit-perfect badge. Guarded against staleness three ways: the
    /// probe is dropped if it is not the latest one dispatched (an out-of-order
    /// result must not clobber a fresher one), if bit-perfect is no longer
    /// engaged (the 100ms tick has already set the badge `Off`), or if the track
    /// rate changed out from under it (a 96k probe must not relabel a now-playing
    /// 44.1k track).
    pub(crate) fn handle_bit_perfect_device_rate_probed(
        &mut self,
        generation: u64,
        track_rate: u32,
        device_rate: Option<u32>,
        holder: Option<String>,
    ) -> Task<Message> {
        if self
            .playback
            .bit_perfect_probe_generation
            .accepts(generation)
            && self.playback.bit_perfect_engaged
            && self.playback.sample_rate == track_rate
        {
            let status = match device_rate {
                // Got a device-clock reading — commit the verdict and reset the
                // grace streak.
                Some(_) => {
                    self.playback.bit_perfect_unverifiable_streak = 0;
                    bit_perfect_status_for(track_rate, device_rate)
                }
                // No readable device rate. Right after a transition PipeWire may
                // still be opening the hardware PCM, so hold at the hidden
                // `Unknown` for a grace probe before committing the settled
                // "UNVERIFIED"; only a persistently unreadable sink (Bluetooth /
                // idle) reaches the threshold.
                None => {
                    self.playback.bit_perfect_unverifiable_streak = self
                        .playback
                        .bit_perfect_unverifiable_streak
                        .saturating_add(1);
                    if self.playback.bit_perfect_unverifiable_streak
                        >= BIT_PERFECT_UNVERIFIABLE_GRACE_PROBES
                    {
                        crate::state::BitPerfectStatus::Unverifiable
                    } else {
                        crate::state::BitPerfectStatus::Unknown
                    }
                }
            };
            // The holder name is only meaningful while resampled; clear it
            // otherwise so a stale name never lingers on a Verified/BT badge.
            self.playback.bit_perfect_holder =
                matches!(status, crate::state::BitPerfectStatus::Resampled { .. })
                    .then_some(holder)
                    .flatten();
            self.playback.bit_perfect_status = status;
        }
        Task::none()
    }

    /// Toggle crossfade from the player-bar mode toggle / kebab / hotkey:
    /// optimistic flip, toast, persist + engine sync, settings refresh.
    ///
    /// Crossfade and bit-perfect are MUTUALLY EXCLUSIVE modes: enabling crossfade
    /// forces bit-perfect Off. (Disabling crossfade leaves bit-perfect alone.)
    pub(crate) fn handle_toggle_crossfade(&mut self) -> Task<Message> {
        use nokkvi_data::types::player_settings::BitPerfectMode;

        self.settings.crossfade_enabled = !self.settings.crossfade_enabled;
        let enabled = self.settings.crossfade_enabled;
        // Enabling crossfade turns bit-perfect off (a blend can't be bit-perfect).
        let cleared_bit_perfect = enabled && self.settings.bit_perfect != BitPerfectMode::Off;
        if cleared_bit_perfect {
            self.settings.bit_perfect = BitPerfectMode::Off;
        }
        self.toast_info(if cleared_bit_perfect {
            "Crossfade on, Bit-Perfect off"
        } else if enabled {
            "Crossfade: On"
        } else {
            "Crossfade: Off"
        });
        let bit_perfect = self.settings.bit_perfect;
        self.shell_spawn("persist_crossfade_toggle", move |shell| async move {
            shell.settings().set_crossfade_enabled(enabled).await?;
            let engine_arc = shell.audio_engine();
            let mut engine = engine_arc.lock().await;
            engine.set_crossfade_enabled(enabled).await;
            if cleared_bit_perfect {
                shell.settings().set_bit_perfect(bit_perfect).await?;
                engine.set_bit_perfect(bit_perfect).await;
            }
            Ok(())
        });
        // The Playback tab's Crossfade + Bit-Perfect rows read these
        // settings — reachable from the player-bar mode menu while Settings
        // is open, so refresh the cached entries (no-op off-Settings).
        self.settings_page.config_dirty = true;
        self.refresh_settings_entries_if_dirty();
        Task::none()
    }

    /// Cycle the bit-perfect output mode from the player-bar mode toggle /
    /// kebab / hotkey: Off → Strict → Relaxed → Off (modeled on
    /// [`Self::handle_toggle_repeat`]). Optimistic UI update, toast, persist +
    /// engine sync.
    ///
    /// Mutually exclusive with crossfade: switching to a non-Off mode forces the
    /// Crossfade toggle off. Relaxed then runs its OWN same-rate crossfade (the
    /// engine self-arms it), so the user gets a same-rate crossfade without the
    /// Crossfade toggle. (Cycling back to Off leaves crossfade off — the user can
    /// re-enable it.)
    pub(crate) fn handle_toggle_bit_perfect(&mut self) -> Task<Message> {
        use nokkvi_data::types::player_settings::BitPerfectMode;

        let mode = self.settings.bit_perfect.next();
        self.settings.bit_perfect = mode;
        // A non-Off mode turns crossfade off (they're exclusive modes).
        let cleared_crossfade = mode != BitPerfectMode::Off && self.settings.crossfade_enabled;
        if cleared_crossfade {
            self.settings.crossfade_enabled = false;
        }
        let label = match mode {
            BitPerfectMode::Off => "Bit-Perfect: Off",
            BitPerfectMode::Strict => "Bit-Perfect: Strict",
            BitPerfectMode::Relaxed => "Bit-Perfect: Relaxed",
        };
        if cleared_crossfade {
            self.toast_info(format!("{label} (Crossfade off)"));
        } else {
            self.toast_info(label);
        }
        let crossfade = self.settings.crossfade_enabled;
        self.shell_spawn("persist_bit_perfect_cycle", move |shell| async move {
            shell.settings().set_bit_perfect(mode).await?;
            let engine_arc = shell.audio_engine();
            let mut engine = engine_arc.lock().await;
            engine.set_bit_perfect(mode).await;
            if cleared_crossfade {
                shell.settings().set_crossfade_enabled(crossfade).await?;
                engine.set_crossfade_enabled(crossfade).await;
            }
            Ok(())
        });
        self.settings_page.config_dirty = true;
        self.refresh_settings_entries_if_dirty();
        Task::none()
    }

    pub(crate) fn handle_seek(&mut self, val: f32) -> Task<Message> {
        if self.active_playback.is_radio() {
            return Task::none();
        }
        // A song the server transcodes on the fly, and the engine can't
        // reopen at an offset, can only play front to back (the engine
        // refuses the seek too). The slider, MPRIS, the IPC
        // verb and Previous's rewind check first, so this backstop fires on a
        // deliberate act that beat the tick (never a held key): say why.
        if !self.seek_available() {
            self.toast_info(self.playback.stream.seek_refusal());
            return Task::none();
        }
        // Mark the seek explicitly: advance last_position to the seek target so
        // the next position tick computes a ~0 delta and credits NO listening
        // time for the jump (forward OR backward, any magnitude). This is the
        // real anti-seek-fraud guard; the 10s clamp in track_listening_time is
        // only a backstop now. (Queue-only: this handler is radio-gated above.)
        //
        // Stays AHEAD of the dispatch, and of the no-shell early return inside
        // it, because the target is known here and this write is the guard —
        // it must land whether or not the seek itself can be sent.
        //
        // A place past the end is the end (the `seek` verb takes any number):
        // sent as it is, the engine would take it for a place in another
        // song and drop it.
        let val = match self.playback.duration {
            0 => val,
            secs => val.min(secs as f32),
        };
        self.scrobble.last_position = val;
        self.dispatch_seek(crate::state::SeekRequest::Absolute(val))
    }

    /// Move the playhead by `delta` seconds (negative rewinds).
    ///
    /// Unlike [`Self::handle_seek`] this cannot write `scrobble.last_position`
    /// ahead of time — the target is not known until the engine answers. The
    /// in-flight flag carries the anti-seek-fraud guard instead (see
    /// [`Self::track_listening_time`]), and `SeekApplied` writes the landed
    /// position when it comes back.
    ///
    /// Radio, and a song the server transcodes on the fly, are a silent
    /// no-op: these are the arrow keys, which a held finger repeats ~25 times
    /// a second, so a toast would be a flood.
    pub(crate) fn handle_seek_relative(&mut self, delta: f32) -> Task<Message> {
        if !self.seek_available() {
            return Task::none();
        }
        self.dispatch_seek(crate::state::SeekRequest::Relative(delta))
    }

    /// The single funnel every seek producer goes through — slider, capsule,
    /// MPRIS, the IPC verb, the seek keys and Previous's rewind.
    fn dispatch_seek(&mut self, req: crate::state::SeekRequest) -> Task<Message> {
        // Every seek producer comes through here: the lifted bar shows it.
        self.stamp_lifted_bar_activity();
        // Without a shell `shell_task` drops the task, so no `SeekApplied`
        // would ever come back to clear the flag. Return before touching the
        // cluster rather than wedging it for the rest of the session.
        if self.app_service.is_none() {
            return Task::none();
        }
        let send = self.seek.request(req);
        // Now, whether the seek goes out or waits: the engine's answer is 30
        // to 150 ms away (seconds when it has to read the music there from a
        // slow server first), and a seek bar just let go would jump back to
        // the old time until then.
        self.rest_clock_at_target();
        let Some(req) = send else {
            return Task::none();
        };
        self.seek.epoch.bump();
        self.send_seek(req)
    }

    /// Hand one already-arbitrated request to the backend. Every exit maps to
    /// `SeekApplied`, which is what clears the in-flight flag.
    ///
    /// Callers MUST bump `seek.epoch` before calling: the result is stamped
    /// with the epoch read here, and `handle_seek_applied` drops a result
    /// whose stamp no longer matches.
    fn send_seek(&self, req: crate::state::SeekRequest) -> Task<Message> {
        let epoch = self.seek.epoch.current();
        match req {
            crate::state::SeekRequest::Absolute(pos) => {
                let pos = f64::from(pos);
                self.shell_task(
                    move |shell| async move { shell.seek(pos).await },
                    move |result| seek_applied_message(epoch, result),
                )
            }
            crate::state::SeekRequest::Relative(delta) => {
                let delta = f64::from(delta);
                self.shell_task(
                    move |shell| async move { shell.seek_relative(delta).await },
                    move |result| seek_applied_message(epoch, result),
                )
            }
        }
    }

    /// A seek landed. Publish the landed position to every surface that reads
    /// a clock, then dispatch whatever merged behind it.
    ///
    /// `landed` is the engine's position after the seek, so one it refused or
    /// dropped (a stopped engine, a server that didn't answer) hands the
    /// clock its real place back here.
    ///
    /// It can also be a place in a song that is gone. A seek within the file
    /// reads it under the engine lock, and may then open the next track (it
    /// cancelled a crossfade) before the answer gets here; a station can be
    /// started meanwhile. The clock no longer waits for such a landing
    /// ([`SeekState::awaited`]), and the tick at the end shows what plays.
    ///
    /// [`SeekState::awaited`]: crate::state::SeekState::awaited
    pub(crate) fn handle_seek_applied(&mut self, epoch: u64, landed: Option<f32>) -> Task<Message> {
        // A result from a seek the app has moved on from — the only producer
        // is a logout / session expiry clearing the cluster mid-flight. It
        // must touch nothing: clearing `in_flight` here would release a gate a
        // LATER seek is holding (two concurrent seek tasks, and
        // `track_listening_time` crediting the ground that later seek skips).
        if !self.seek.epoch.accepts(epoch) {
            tracing::debug!("Dropping a seek result from a cleared session (epoch {epoch})");
            return Task::none();
        }

        let waited_for = self.seek.awaited().is_some();
        let next = self.seek.applied();
        // Bump before the writes below so a tick still in flight — one that
        // read the engine mid-seek — cannot overwrite them, and so the queued
        // request `send_seek` dispatches carries the new stamp.
        self.seek.epoch.bump();

        if self.rest_clock_at_target() {
            // The user has asked for another place since (the styles without
            // a handle seek on the press and again on the release), so this
            // landing is news to nobody.
        } else if !waited_for {
            tracing::debug!("A seek landed after its song was gone ({landed:?})");
        } else if let Some(landed) = landed {
            let landed = landed.max(0.0);
            // The anti-seek-fraud base: the next tick's delta is measured from
            // where the seek actually put us.
            self.scrobble.last_position = landed;
            self.play_recorder.seek_landed(landed as u32);
            // Jump the bar at once rather than waiting up to 100 ms for a
            // tick; its interpolation restarts from this value.
            self.playback.seek_to(landed);
            self.announce_playhead();
        } else {
            // The seek errored, and the engine's place is not known until the
            // tick below: its second must not keep the target's part of one.
            self.playback.sought = None;
        }

        match next {
            Some(req) => self.send_seek(req),
            // Nothing merged behind it: resync the clock from the engine.
            None => Task::done(Message::Playback(PlaybackMessage::Tick)),
        }
    }

    /// Put the clock at the target of the seek that is out or waiting, within
    /// the song as the engine will clamp it. Returns whether there is one.
    fn rest_clock_at_target(&mut self) -> bool {
        let Some(target) = self.seek.target() else {
            return false;
        };
        let target = match self.playback.duration {
            0 => target,
            length => target.min(length as f32),
        };
        self.playback.seek_to(target.max(0.0));
        // A desktop that asks for `Position` gets the same place, though no
        // tick may come until the seek lands. The signal waits for the
        // landing, or for a tick that comes first (`announce_playhead`).
        if let Some(ref conn) = self.mpris_connection
            && (self.playback.playing || self.playback.paused)
        {
            conn.set_position(self.playhead_us());
        }
        true
    }

    /// The clock as MPRIS counts it, in microseconds.
    fn playhead_us(&self) -> i64 {
        (f64::from(self.playback.playhead_secs()) * 1_000_000.0) as i64
    }

    /// Tell MPRIS where a seek put the clock.
    ///
    /// MPRIS infers `Seeked` from whole-second tick jumps over 2 s, so a 1 s
    /// or 5 s step would emit nothing. Emit it here with the exact
    /// microseconds instead — but only when the second hand actually moved. A
    /// seek that landed where MPRIS already thinks we are is every repeat of
    /// a rewind held at 0:00, every repeat after the last queue track has
    /// stopped, and the landing of a seek announced while it was out;
    /// announcing those would put ~25 `Seeked` signals a second on the bus.
    fn announce_playhead(&mut self) {
        let floor_us = i64::from(self.playback.position) * 1_000_000;
        if floor_us == self.last_mpris_position_us {
            return;
        }
        let exact_us = self.playhead_us();
        if let Some(ref conn) = self.mpris_connection
            && (self.playback.playing || self.playback.paused)
        {
            conn.set_position(exact_us);
            conn.seeked(exact_us);
        }
        // Store the whole-second floor the tick heuristic compares against,
        // so the next tick sees no jump and stays quiet.
        self.last_mpris_position_us = floor_us;
    }

    /// Sync the immediate-feedback surfaces for a volume change (UI state,
    /// toast, MPRIS, PipeWire mixer mirror). Shared by [`Self::handle_volume_changed`]
    /// and [`Self::handle_volume_committed`] so the two paths can never drift on
    /// what "applying" a volume value means.
    fn apply_volume_immediate(&mut self, val: f32) {
        self.settings.volume = val;
        Self::push_volume_toast(&mut self.toast, "Volume", val);
        if let Some(ref conn) = self.mpris_connection {
            conn.set_volume(f64::from(val));
        }
        // Mirror volume to PipeWire stream (updates shell mixer display).
        // Non-blocking: sends via pw::channel, processed on the PW thread.
        self.sfx_engine.set_output_volume(val);
    }

    pub(crate) fn handle_volume_changed(&mut self, val: f32) -> Task<Message> {
        use std::time::Instant;

        // Minimum interval between storage persistence (500ms) - longer than volume updates.
        // Volume changes go directly to PipeWire, but storage persists less frequently to
        // avoid hammering redb during a slider drag. The trailing edge is captured by
        // VolumeCommitted — see [`Self::handle_volume_committed`].
        const MIN_PERSIST_INTERVAL_MS: u128 = 500;

        self.apply_volume_immediate(val);

        // Set volume on the audio engine (atomic via rodio stream handle).
        // With rodio, set_volume() is non-blocking — no channel needed.
        // Throttle the async persist to storage (engine volume is instant regardless).
        let should_persist = {
            let now = Instant::now();
            match self.playback.volume_persist_throttle {
                Some(t) if now.duration_since(t).as_millis() < MIN_PERSIST_INTERVAL_MS => false,
                _ => {
                    self.playback.volume_persist_throttle = Some(now);
                    true
                }
            }
        };

        if should_persist {
            self.persist_volume_task(val)
        } else {
            // Still set engine volume even when not persisting
            self.shell_task(
                move |shell| async move {
                    let engine = shell.audio_engine();
                    let mut eng = engine.lock().await;
                    eng.set_volume(val as f64);
                },
                |_| Message::NoOp,
            )
        }
    }

    /// User-committed volume value (slider drag-release or wheel notch): a
    /// discrete, complete gesture whose final value MUST reach disk regardless
    /// of the [`Self::handle_volume_changed`] throttle. Without this,
    /// commits that fit inside the 500ms throttle window leave the earlier
    /// throttle-open value persisted and silently drop the committed value
    /// on next launch.
    pub(crate) fn handle_volume_committed(&mut self, val: f32) -> Task<Message> {
        use std::time::Instant;

        self.apply_volume_immediate(val);
        // Force-advance the throttle so subsequent rapid VolumeChanged events
        // observe the standard 500ms cooldown from this final value.
        self.playback.volume_persist_throttle = Some(Instant::now());
        self.persist_volume_task(val)
    }

    /// Apply `val` to the engine and save it; the result comes back as
    /// `VolumeSaved`. The one persist path for both volume handlers.
    fn persist_volume_task(&self, val: f32) -> Task<Message> {
        self.shell_task(
            move |shell| async move { shell.set_volume(val).await },
            |result| {
                Message::Playback(PlaybackMessage::VolumeSaved(
                    result.map_err(|e| format!("{e:#}")),
                ))
            },
        )
    }

    /// The boundary that handles a failed volume save: log every failure,
    /// warn on the first of a run (see `PlaybackState::volume_save_failing`).
    pub(crate) fn handle_volume_saved(&mut self, result: Result<(), String>) -> Task<Message> {
        match result {
            Ok(()) => self.playback.volume_save_failing = false,
            Err(e) => {
                tracing::warn!(" Failed to save volume: {e}");
                if !self.playback.volume_save_failing {
                    self.playback.volume_save_failing = true;
                    self.toast_warn(format!("Failed to save volume: {e}"));
                }
            }
        }
        Task::none()
    }

    /// A queue play failed before it reached the engine, so the station it
    /// switched away from is still streaming: hand radio mode back, unless a
    /// newer play has started (it decides), the station was left by another
    /// play, or a station is already on.
    pub(crate) fn handle_queue_play_failed_on_station(&mut self, attempt: u64) -> Task<Message> {
        let left_by_this_play = self
            .playback
            .station_left_for_play
            .as_ref()
            .is_some_and(|left| left.attempt == attempt);
        if self.playback.play_attempt.accepts(attempt)
            && left_by_this_play
            && self.active_playback.is_queue()
            && let Some(left) = self.playback.station_left_for_play.take()
        {
            debug!(
                " Queue play failed before the engine; radio mode handed back to '{}'",
                left.radio.station.name
            );
            self.active_playback = crate::state::ActivePlayback::Radio(left.radio);
        }
        Task::none()
    }

    /// Fetch the playing song's 80px cover when neither LRU holds it
    /// ([`Self::now_playing_artwork_to_warm`]): on a song change, and when
    /// the Track Artwork setting switches which cover that is.
    pub(crate) fn now_playing_warm_task(&mut self) -> Option<Task<Message>> {
        let key = self.now_playing_artwork_to_warm()?;
        let vm = self.app_service.as_ref()?.albums().clone();
        self.claim_minis([key.clone()]);
        Some(Task::perform(
            async move {
                let art = crate::app_message::MiniArt::from_fetch(
                    vm.fetch_album_artwork(
                        &key,
                        Some(nokkvi_data::utils::artwork_url::THUMBNAIL_SIZE),
                        None,
                    )
                    .await,
                );
                (key, art)
            },
            |(id, art)| {
                Message::Artwork(crate::app_message::ArtworkMessage::SongMiniLoaded(
                    id, None, art,
                ))
            },
        ))
    }

    /// Track Artwork switched which cover a song shows: warm the new covers
    /// on screen (the viewport's thumbnails and centered panel, the playing
    /// song's, Theater's large one). The accent, MilkDrop and the lyrics
    /// frost follow on the tick, through the new cover key.
    pub(crate) fn track_artwork_changed(&mut self) -> Task<Message> {
        let mut tasks = vec![self.prefetch_on_screen_artwork()];
        tasks.extend(self.now_playing_warm_task());
        if self.playing_cover_drawn_full_size() {
            tasks.extend(self.theater_large_art_task());
        }
        Task::batch(tasks)
    }

    pub(crate) fn handle_prepare_next_for_gapless(&mut self) -> Task<Message> {
        if self.engine.gapless_preparing {
            return Task::none();
        }
        self.engine.gapless_preparing = true;

        // Piggyback the lyrics next-track prefetch on the same once-per-
        // transition edge, so the upcoming song's doc is parked in
        // `pending_next` before the transition promotes it (no blank gap).
        let lyrics_prefetch = self.lyrics_prefetch_next_task();

        Task::batch([
            self.shell_task(
                |shell| async move {
                    let _ = shell.prepare_next_for_gapless().await;
                },
                |_| Message::NoOp,
            ),
            lyrics_prefetch,
        ])
    }

    /// Push a visualizer behavior config onto the shared render-path state,
    /// gated on an actual change (PartialEq — validate() guarantees no NaN)
    /// so unrelated settings writes don't force an FFT-engine reinit.
    /// Shared by the full settings-loaded path and the slim
    /// `apply_visualizer_settings` path.
    pub(crate) fn push_visualizer_to_shared(
        &self,
        visualizer: &nokkvi_data::types::visualizer_config::VisualizerConfig,
    ) {
        use crate::visualizer_config::SharedVisualizerConfigExt;
        if self.visualizer_config.snapshot() != *visualizer {
            self.visualizer_config.apply(visualizer.clone());
            if let Some(ref vis) = self.visualizer {
                vis.apply_config();
            }
        }
    }

    /// Put the columns `settings` names on every view. Each `restore_from` is
    /// generated by `define_view_columns!` in lockstep with the WRITE path
    /// (`ColumnPersist::apply_to_settings`), so the read and write directions
    /// can never drift: adding a column emits both.
    pub(crate) fn restore_columns(&mut self, settings: &crate::app_message::LivePlayerSettings) {
        self.queue_page.column_visibility =
            views::queue::QueueColumnVisibility::restore_from(settings);
        self.queue_page.list_columns = settings.queue_list_columns.clone();
        self.artists_page.column_visibility =
            views::artists::ArtistsColumnVisibility::restore_from(settings);
        self.artists_page.list_columns = settings.artists_list_columns.clone();
        self.genres_page.column_visibility =
            views::genres::GenresColumnVisibility::restore_from(settings);
        self.genres_page.list_columns = settings.genres_list_columns.clone();
        self.playlists_page.column_visibility =
            views::playlists::PlaylistsColumnVisibility::restore_from(settings);
        self.playlists_page.list_columns = settings.playlists_list_columns.clone();
        self.albums_page.column_visibility =
            views::albums::AlbumsColumnVisibility::restore_from(settings);
        self.albums_page.list_columns = settings.albums_list_columns.clone();
        self.songs_page.column_visibility =
            views::songs::SongsColumnVisibility::restore_from(settings);
        self.songs_page.list_columns = settings.songs_list_columns.clone();
        self.history_page.column_visibility =
            views::history::HistoryColumnVisibility::restore_from(settings);
        self.history_page.list_columns = settings.history_list_columns.clone();
        self.similar_page.column_visibility =
            views::similar::SimilarColumnVisibility::restore_from(settings);
        self.similar_page.list_columns = settings.similar_list_columns.clone();
        // The rules preview has no persistent page; its column state lives here.
        self.rules_editor.preview_column_visibility =
            crate::state::PreviewColumnVisibility::restore_from(settings);
    }

    pub(crate) fn handle_player_settings_loaded(
        &mut self,
        mut settings: crate::app_message::LivePlayerSettings,
    ) -> Task<Message> {
        // Also runs on every config hot reload: the edge compares against the
        // previous mode, so re-delivering the same one fires nothing. The mode
        // is written ahead of the wholesale `self.settings` replacement below
        // so the edge's MilkDrop teardown already reads the new mode.
        let prev_mode = self.settings.visualization_mode;
        self.settings.visualization_mode = settings.visualization_mode;
        self.milkdrop_mode_edge(prev_mode, settings.visualization_mode);
        // Sync the visualizer to the loaded mode so a persisted "Off" doesn't
        // leave the FFT worker + audio tap running after login. The synchronous
        // half idles the UI-side worker now; the engine-side tap gate is pushed
        // alongside crossfade below.
        self.sync_visualizer_mode();
        let viz_active = self.visualizer_feed_wanted();

        // Crossfade and bit-perfect are mutually-exclusive modes. The toggle /
        // checkbox paths persist the cleared sibling so disk never holds both,
        // but a hand-edited or pre-migration config could — reconcile on load so
        // the engine, renderer, and player-bar agree. Bit-perfect wins (the
        // non-default opt-in; crossfade defaults on). Reconcile on `settings`
        // itself so the async engine push below sees the corrected value, and
        // persist the fix so the invalid both-on state self-heals.
        if settings.crossfade_enabled
            && settings.bit_perfect != nokkvi_data::types::player_settings::BitPerfectMode::Off
        {
            tracing::warn!(
                "⚙️ Settings had both crossfade and bit-perfect enabled; disabling crossfade \
                 (mutually exclusive — bit-perfect wins)"
            );
            settings.crossfade_enabled = false;
            self.shell_spawn("persist_crossfade_reconcile", |shell| async move {
                shell.settings().set_crossfade_enabled(false).await?;
                Ok(())
            });
        }
        // Apply EQ settings: both layouts' values first, then the layout that
        // plays and the master switch, so a stream reading `eq_state` midway
        // never runs a new mode on the old values.
        self.playback.eq_state.set_all_gains(&settings.eq_gains);
        self.playback
            .eq_state
            .set_parametric_bands(&settings.eq_bands);
        self.playback.eq_state.set_mode(settings.eq_mode);
        self.playback.eq_state.set_enabled(settings.eq_enabled);

        // Load custom EQ presets and the saved Parametric profiles into the
        // modal.
        self.eq_modal.custom_presets = settings.custom_eq_presets.clone();
        self.eq_modal.profiles = settings.eq_profiles.clone();

        debug!(
            "⚙️ [SETTINGS LOADED] crossfade_enabled={}, crossfade_duration_secs={}, volume_normalization={}, normalization_level={:?}",
            settings.crossfade_enabled,
            settings.crossfade_duration_secs,
            settings.volume_normalization,
            settings.normalization_level
        );

        // Push the engine settings and the Streaming Quality to the backend
        // (accumulated, not early-returned). Every step is a no-op when its
        // value didn't change, which matters because every settings save
        // lands here.
        let crossfade_task = if let Some(shell) = &self.app_service {
            let shell = shell.clone();
            let engine_settings = settings.clone();
            let eq_state = self.playback.eq_state.clone();
            Task::perform(
                async move {
                    shell
                        .playback()
                        .apply_player_settings(&engine_settings, viz_active, eq_state)
                        .await;
                },
                |()| Message::NoOp,
            )
        } else {
            Task::none()
        };

        // Persisted player settings — single substruct replacement collapses
        // the per-field mirror writes that previously fanned out 1:1 with
        // `LivePlayerSettings`. Local `settings` binding remains available
        // for the subsequent column-visibility / theme-atomic / engine-push
        // steps that read individual fields.
        let previous_lyrics_mode = self.settings.lyrics_mode;
        let previous_shelf_style = self.harbour_shelf_style();
        let previous_track_artwork = self.settings.track_artwork;
        let previous_rec_sources = self.rec_sources();
        let previous_ui_scale = self.ui_scale();
        let genres_were_a_list = self.settings.library_lists.has(LibraryList::Genres);
        let previous_lines = std::mem::take(&mut self.settings.saved_layouts);
        self.player_keys_loaded(&settings);
        self.settings = settings.clone();
        // A hand edit of `nav_hidden_items` can hide an item mid-use.
        self.settle_hidden_nav_items();
        let rec_sources_task = self.rec_sources_changed(previous_rec_sources);
        self.artists_page
            .set_grouping(self.settings.group_artist_albums, &self.library.artists);
        let shelf_task = if previous_shelf_style == self.harbour_shelf_style() {
            Task::none()
        } else {
            self.harbour_shelf_style_changed()
        };
        // The views read the mirror atomic; set it before the planners below
        // and the next render, so a row draws the key just fetched.
        crate::theme::set_track_artwork(self.settings.track_artwork);
        let track_artwork_task = if previous_track_artwork == self.settings.track_artwork {
            Task::none()
        } else {
            self.track_artwork_changed()
        };
        // A hand edit can put Genres back in slots, as its layout button does.
        let slot_covers_task = if genres_were_a_list {
            self.covers_for_slots(LibraryList::Genres)
        } else {
            Task::none()
        };
        // Lyrics switched from the Settings row or config.toml take the
        // player-bar toggle's edges (clear on off, resolve on on). The first
        // load after login only arms them: the restored track's lyrics
        // resolve when the store index and the extensions probe land, and an
        // earlier resolve could settle on a lower-ranked channel.
        let lyrics_task = if previous_lyrics_mode != self.settings.lyrics_mode
            && (self.start_view_applied || !self.settings.lyrics_mode.is_active())
        {
            self.lyrics_mode_changed()
        } else {
            Task::none()
        };

        // Push the visualizer behavior config onto the shared render-path
        // state — gated on an actual change so unrelated settings writes
        // don't force an FFT-engine reinit. This is the unified replacement
        // for the legacy standalone VisualizerConfigChanged reload.
        self.push_visualizer_to_shared(&settings.visualizer);

        self.restore_columns(&settings);
        let slot_covers_task = Task::batch([
            slot_covers_task,
            self.sync_history_runs(),
            // config.toml has the token too.
            self.read_listens_token(),
        ]);

        // Restore active playlist context from persisted settings. The full
        // metadata (count/duration/public/updated) is persisted, so the
        // restored banner is complete and shows the correct visibility right
        // away; `handle_playlists_loaded` later re-syncs it against fresh
        // server metadata.
        self.active_playlist_info = settings
            .active_playlist()
            .map(crate::state::ActivePlaylistContext::from_persisted);
        // Freeze the strip quad identity in case the restored queue landed
        // before this context restore (the usual ordering — context first,
        // queue later — leaves the snapshot empty here and
        // `handle_queue_loaded` freezes it instead).
        if self.active_playlist_info.is_some() && self.strip_quad_album_ids.is_empty() {
            self.snapshot_strip_quad_ids();
        }
        // The collage cache is empty on a fresh launch, so fetch the restored
        // playlist's strip cover up front instead of leaving it blank until the
        // Playlists view is visited.
        let active_playlist_cover_task = self.prefetch_active_playlist_cover();

        // Apply start_view on first load (one-shot: only before first application)
        let mut start_view_task = Task::none();
        let session_start = !self.start_view_applied;
        if !self.start_view_applied {
            self.start_view_applied = true;
            // Unknown / ineligible names fall back to Queue.
            self.current_view = crate::View::from_start_view_name(&settings.start_view)
                .unwrap_or(crate::View::Queue);
            // Trigger data load for the start view.
            // Albums + Artists are also loaded by ViewPreferencesLoaded with persisted
            // sort prefs, but start_view may render before prefs arrive — trigger load
            // here to avoid an empty-state flash. The second load from ViewPreferencesLoaded
            // harmlessly replaces the buffer with correctly-sorted data.
            start_view_task = match self.current_view {
                crate::View::Albums => Task::done(Message::LoadAlbums),
                crate::View::Artists => Task::done(Message::LoadArtists),
                crate::View::Songs => Task::done(Message::LoadSongs),
                crate::View::Genres => Task::done(Message::LoadGenres),
                crate::View::Playlists => Task::done(Message::LoadPlaylists),
                crate::View::History | crate::View::Stats => Task::done(Message::LoadHistory),
                crate::View::Harbour => Task::done(Message::LoadHarbour),
                // Queue always loaded in handle_login_result. The editor is
                // never a start view (an edit session can't be restored).
                crate::View::Queue
                | crate::View::Radios
                | crate::View::Settings
                | crate::View::PlaylistEditor => Task::none(),
            };
            // A restored "Playing From" banner needs its playlist's library row:
            // only the row says whether the playlist has an uploaded cover (it
            // isn't stored with the context), and `handle_playlists_loaded`
            // refreshes the banner's metadata from it. The Playlists start view
            // loads the list already.
            if self.active_playlist_info.is_some() && self.current_view != crate::View::Playlists {
                start_view_task =
                    Task::batch([start_view_task, Task::done(Message::LoadPlaylists)]);
            }
        }
        // Apply settings to engines
        self.sfx_engine
            .set_enabled(self.settings.sound_effects_enabled);
        self.sfx_engine.set_volume(self.settings.sfx_volume);

        // Send initial volume to PipeWire so the shell mixer shows the
        // correct percentage from startup (before user drags the slider).
        self.sfx_engine.set_output_volume(self.settings.volume);

        // Apply theme mode from config.toml (single source of truth)
        let config_light_mode = crate::theme_config::load_light_mode_from_config();
        crate::theme::set_light_mode(config_light_mode);

        // Every look flag the settings hold (rounded corners, nav, strip,
        // artwork column, fonts, ...), the one writer the launch uses too.
        crate::theme::apply_settings_look(&settings);
        self.sync_player_style();

        // Vertical artwork modes (and Auto's portrait fallback) stack the
        // artwork above the slot list, shrinking the available height and
        // therefore the rendered slot count. Every page's stored slot_count
        // must follow — otherwise `pending_expand_resolve`'s center math
        // uses a slot count that doesn't match what's visible and the
        // auto-expanded row lands above the viewport.
        self.resync_slot_counts();
        // The pane layout, after the start view: a start view the layout pins
        // takes the keyboard in its own pane, and the main pane shows (and
        // loads) another. And after the look: the nav layout, the strip and
        // rounded corners size the panes it measures. Whatever the load put
        // on screen loads in the settle after it. Also runs on a config hot
        // reload. The saved layouts first: the panes on screen can be one, and
        // are saved into its line.
        let saved_layouts_task = self.saved_layouts_loaded(previous_lines);
        let pane_layout_task =
            self.pane_layout_setting_loaded(&settings.pane_layout, session_start);
        self.sync_main_view();
        // The Interface Scale row or a hand edit of config.toml: the window's
        // logical size follows the new factor (`ui_scale_changed`).
        let zoom_task = self.ui_scale_changed(previous_ui_scale);

        // Sync volume to MPRIS D-Bus (prevents initial 100% jump on first playerctl command)
        if let Some(ref conn) = self.mpris_connection {
            conn.set_volume(f64::from(settings.volume));
        }

        // Apply volume to audio engine
        let vol = self.settings.volume;
        self.shell_spawn("apply_volume", move |shell| async move {
            shell.set_volume(vol).await
        });

        // Settings-visible state changed wholesale above (self.settings,
        // the theme atomics) — refresh the cached entries
        // when the Settings view is showing. This also fixes the
        // settings-TOML reload chain ordering: HotkeyConfigUpdated used to
        // refresh BEFORE this handler mutated the state it renders. One
        // rebuild per general-setting write; idempotent (dirty clears).
        self.settings_page.config_dirty = true;
        self.refresh_settings_entries_if_dirty();

        Task::batch([
            start_view_task,
            saved_layouts_task,
            pane_layout_task,
            crossfade_task,
            active_playlist_cover_task,
            lyrics_task,
            shelf_task,
            track_artwork_task,
            slot_covers_task,
            rec_sources_task,
            zoom_task,
        ])
    }

    pub(crate) fn handle_initialize_scrobble_state(
        &mut self,
        song_id: Option<String>,
    ) -> Task<Message> {
        // Initialize scrobble state with the current song from the persisted queue
        // This prevents false "song change" detection on app startup
        if let Some(id) = song_id {
            debug!(" [SCROBBLE] Initializing scrobble state with song: {}", id);
            // The same song after a re-login keeps its seconds; another one
            // (an account switch) starts on its own.
            if self.scrobble.tracked_song_id.as_deref() != Some(id.as_str()) {
                self.scrobble.reset_for_new_song(Some(id), 0.0, 0);
            }
        } else {
            debug!(" [SCROBBLE] No current song in queue, scrobble state remains None");
        }
        Task::none()
    }

    pub(crate) fn handle_view_preferences_loaded(
        &mut self,
        prefs: crate::app_message::AllViewPreferences,
    ) -> Task<Message> {
        debug!(" Loading saved view preferences...");

        // Apply albums preferences
        self.albums_page.common.current_sort_mode = prefs.albums.sort_mode;
        self.albums_page.common.sort_ascending = prefs.albums.sort_ascending;
        debug!(
            "Albums: {:?}, asc={}",
            prefs.albums.sort_mode, prefs.albums.sort_ascending
        );

        // Apply artists preferences
        self.artists_page.common.current_sort_mode = prefs.artists.sort_mode;
        self.artists_page.common.sort_ascending = prefs.artists.sort_ascending;
        debug!(
            "Artists: {:?}, asc={}",
            prefs.artists.sort_mode, prefs.artists.sort_ascending
        );

        // Apply songs preferences
        self.songs_page.common.current_sort_mode = prefs.songs.sort_mode;
        self.songs_page.common.sort_ascending = prefs.songs.sort_ascending;
        debug!(
            "Songs: {:?}, asc={}",
            prefs.songs.sort_mode, prefs.songs.sort_ascending
        );

        // Apply genres preferences
        self.genres_page.common.current_sort_mode = prefs.genres.sort_mode;
        self.genres_page.common.sort_ascending = prefs.genres.sort_ascending;
        debug!(
            "Genres: {:?}, asc={}",
            prefs.genres.sort_mode, prefs.genres.sort_ascending
        );

        // Apply playlists preferences
        self.playlists_page.common.current_sort_mode = prefs.playlists.sort_mode;
        self.playlists_page.common.sort_ascending = prefs.playlists.sort_ascending;
        debug!(
            "Playlists: {:?}, asc={}",
            prefs.playlists.sort_mode, prefs.playlists.sort_ascending
        );

        // Apply queue preferences
        self.queue_page.queue_sort_mode = prefs.queue.sort_mode;
        self.queue_page.common.sort_ascending = prefs.queue.sort_ascending;
        debug!(
            "Queue: {:?}, asc={}",
            prefs.queue.sort_mode, prefs.queue.sort_ascending
        );

        // Reload views with the correct (persisted) sort preferences applied.
        // These loads are deferred from login to avoid racing with default sort.
        Task::batch([
            Task::done(Message::LoadAlbums),
            Task::done(Message::LoadArtists), // Needed for artist artwork prefetch
            Task::done(Message::LoadQueue),
        ])
    }

    /// Push a right-aligned, short-duration "Volume: NN%" / "SFX Volume: NN%" toast.
    /// Single source of truth for volume-change feedback across slider drag,
    /// scroll-wheel, and MPRIS — replaces the old hover-tooltip percentage.
    fn push_volume_toast(toast: &mut crate::state::ToastState, label: &str, vol: f32) {
        let pct = (vol.clamp(0.0, 1.0) * 100.0).round() as u32;
        toast.push(
            nokkvi_data::types::toast::Toast::info_short(format!("{label}: {pct}%"))
                .right_aligned(),
        );
    }

    /// Store a playing station's ICY metadata (no-op off radio). A blank
    /// artist or title is stored as `None`: stations send `StreamTitle='';`
    /// (talk, an ad break, one that never names its tracks) and half titles
    /// (`Artist - `), and a reader falls back to the station's name only on a
    /// `None`. Kept as `Some("")`, MPRIS published a blank title and the
    /// Discord status went away while the stream played.
    pub(crate) fn set_radio_metadata(
        &mut self,
        icy_artist: Option<String>,
        icy_title: Option<String>,
        icy_url: Option<String>,
    ) {
        let named = |text: Option<String>| text.filter(|t| !t.trim().is_empty());
        if let crate::state::ActivePlayback::Radio(state) = &mut self.active_playback {
            state.icy_artist = named(icy_artist);
            state.icy_title = named(icy_title);
            state.icy_url = icy_url;
        }
    }

    /// Dispatch a `PlaybackMessage` to its handler.
    ///
    /// `PlaybackMessage::Tick` carries pre-handler housekeeping (stale-loading
    /// watchdog + active-progress toast polling) inline because it is
    /// strictly per-tick state-poll work that has no other natural home.
    pub(super) fn dispatch_playback(&mut self, msg: PlaybackMessage) -> Task<Message> {
        match msg {
            PlaybackMessage::Tick => {
                self.stamp_transport(std::time::Instant::now());
                // ── Stale-loading watchdog ──────────────────────────────
                // Safety net: if a buffer has been in "loading" state for
                // more than 30 seconds, something went wrong (network
                // timeout, dropped task, etc). Auto-clear so the view is
                // usable and warn so the root cause can be investigated.
                let stale_timeout = std::time::Duration::from_secs(30);
                let stale_views: Vec<&str> = [
                    (
                        "albums",
                        self.library.albums.is_stale_loading(stale_timeout),
                    ),
                    (
                        "artists",
                        self.library.artists.is_stale_loading(stale_timeout),
                    ),
                    ("songs", self.library.songs.is_stale_loading(stale_timeout)),
                    (
                        "genres",
                        self.library.genres.is_stale_loading(stale_timeout),
                    ),
                    (
                        "playlists",
                        self.library.playlists.is_stale_loading(stale_timeout),
                    ),
                ]
                .iter()
                .filter(|(_, stale)| *stale)
                .map(|(name, _)| *name)
                .collect();

                for view_name in &stale_views {
                    tracing::warn!(
                        "⚠️ Stale loading state detected for {} (loading for >30s), auto-clearing",
                        view_name
                    );
                }
                if !stale_views.is_empty() {
                    self.list_rows_timed_out(stale_timeout);
                    // Clear all stale buffers
                    self.library.albums.set_loading(false);
                    self.library.artists.set_loading(false);
                    self.library.songs.set_loading(false);
                    self.library.genres.set_loading(false);
                    self.library.playlists.set_loading(false);
                    self.toast_warn(format!(
                        "Loading timed out for: {}. Please retry.",
                        stale_views.join(", ")
                    ));
                }

                // ── Within-list drag edge auto-scroll ───────────────────
                // Advance the dragged surface's viewport while the cursor is
                // held at a top/bottom edge. Inline here (not in handle_tick,
                // which early-returns without an app_service) so it runs in
                // tests and without a live session, and as a direct viewport
                // mutation (NOT a dispatched Navigate message) so it never
                // fires the navigation SFX at 10 Hz. Returns the artwork
                // prefetch for rows it scrolls in.
                let autoscroll = self.tick_within_list_autoscroll();

                // ── MilkDrop: running flag, GPU poll, preset loading ────
                let milkdrop = self.milkdrop_tick();

                // ── Dynamic accent: follow the playing cover ────────────
                let accent = self.dynamic_accent_tick();

                // ── Waveform seek bar: envelope for the playing song ────
                let waveform = self.waveform_tick();

                // ── The Now Playing card: the playing cover's colour, and the
                // cover small and frosted (a station's logo too, so not in
                // the queue tick) ─────────────────────────────────────────
                let card = self.cover_card_ground_task();

                Task::batch([
                    autoscroll,
                    milkdrop,
                    accent,
                    waveform,
                    card,
                    self.handle_tick(),
                ])
            }
            PlaybackMessage::PlaybackStateUpdated(update) => {
                self.handle_playback_state_updated(*update)
            }
            PlaybackMessage::TogglePlay => self.handle_toggle_play(),
            PlaybackMessage::Play => self.handle_play(),
            PlaybackMessage::Pause => self.handle_pause(),
            PlaybackMessage::Stop => self.handle_stop(),
            PlaybackMessage::NextTrack => self.handle_next_track(),
            PlaybackMessage::QueueRanOut => {
                self.toast_info("No next track");
                Task::done(Message::LoadQueue)
            }
            PlaybackMessage::PrevTrack => self.handle_prev_track(),
            PlaybackMessage::ToggleRandom => self.handle_toggle_random(),
            PlaybackMessage::RandomToggled(random) => self.handle_random_toggled(random),
            PlaybackMessage::ToggleRepeat => self.handle_toggle_repeat(),
            PlaybackMessage::SetRepeatMode(mode) => self.handle_set_repeat_mode(mode),
            PlaybackMessage::RepeatToggled(repeat, repeat_queue) => {
                self.handle_repeat_toggled(repeat, repeat_queue)
            }
            PlaybackMessage::ToggleConsume => self.handle_toggle_consume(),
            PlaybackMessage::ConsumeToggled(consume) => self.handle_consume_toggled(consume),
            PlaybackMessage::ToggleAutoplay => self.handle_toggle_autoplay(),
            PlaybackMessage::TogglePrivateMode => self.handle_toggle_private_mode(),
            PlaybackMessage::AutoplayFilled {
                after_run_out,
                fill,
            } => self.handle_autoplay_filled(after_run_out, fill, std::time::Instant::now()),
            PlaybackMessage::AutoplayCleared { removed } => self.handle_autoplay_cleared(removed),
            PlaybackMessage::AutoplayResumed { played } => Self::handle_autoplay_resumed(played),
            PlaybackMessage::ToggleSoundEffects => self.handle_toggle_sound_effects(),
            PlaybackMessage::SfxVolumeChanged(vol) => self.handle_sfx_volume_changed(vol),
            PlaybackMessage::CycleVisualization => self.handle_cycle_visualization(),
            PlaybackMessage::ToggleCrossfade => self.handle_toggle_crossfade(),
            PlaybackMessage::ToggleBitPerfect => self.handle_toggle_bit_perfect(),
            PlaybackMessage::BitPerfectDeviceRateProbed {
                generation,
                track_rate,
                device_rate,
                holder,
            } => self.handle_bit_perfect_device_rate_probed(
                generation,
                track_rate,
                device_rate,
                holder,
            ),
            PlaybackMessage::SeekRelative(delta) => self.handle_seek_relative(delta),
            PlaybackMessage::SeekApplied { epoch, landed } => {
                self.handle_seek_applied(epoch, landed)
            }
            PlaybackMessage::VolumeChanged(val) => self.handle_volume_changed(val),
            PlaybackMessage::VolumeCommitted(val) => self.handle_volume_committed(val),
            PlaybackMessage::VolumeSaved(result) => self.handle_volume_saved(result),
            PlaybackMessage::QueuePlayFailedOnStation { attempt } => {
                self.handle_queue_play_failed_on_station(attempt)
            }
            PlaybackMessage::PrepareNextForGapless => self.handle_prepare_next_for_gapless(),
            PlaybackMessage::PlayerSettingsLoaded(settings) => {
                self.handle_player_settings_loaded(*settings)
            }
            PlaybackMessage::InitializeScrobbleState(song_id) => {
                self.handle_initialize_scrobble_state(song_id)
            }
            PlaybackMessage::RadioMetadataUpdate(artist, title) => {
                self.set_radio_metadata(artist, title, None);
                Task::none()
            }
        }
    }
}

/// A tick's duration in whole seconds, from the engine's (`engine_ms`).
///
/// The engine reports 0 while it does not describe the queue's track (a
/// skip's decoder building, a skip blend), and the queue's current song then
/// supplies its tagged length. A station has no length, and the queue still
/// rests on a song while one plays: given that song's length, MPRIS and
/// `nokkvi status` reported a live stream as, say, six minutes long.
fn tick_duration_secs(engine_ms: u64, on_station: bool, current_song_secs: Option<u32>) -> u32 {
    if on_station {
        return 0;
    }
    if engine_ms == 0 {
        current_song_secs.unwrap_or(0)
    } else {
        (engine_ms / 1000) as u32
    }
}

#[cfg(test)]
mod tick_duration_tests {
    use super::tick_duration_secs;

    #[test]
    fn a_tick_describes_the_left_station_while_the_engine_streams_it() {
        let station = |id: &str| -> super::TickStation {
            (
                nokkvi_data::types::radio_station::RadioStation {
                    id: id.into(),
                    name: id.into(),
                    stream_url: format!("http://{id}"),
                    home_page_url: None,
                    cover_art: None,
                },
                Some(format!("http://{id}/art")),
            )
        };
        let id = |picked: Option<super::TickStation>| picked.map(|(station, _)| station.id);
        // The active station, whatever the engine is on (it may still be starting).
        let picked = super::tick_station(Some(station("a")), Some(station("b")), |_| false);
        assert_eq!(id(picked).as_deref(), Some("a"));
        // Queue mode, and the station a play left still streams.
        let picked = super::tick_station(None, Some(station("b")), |url| url == "http://b");
        assert_eq!(
            picked.as_ref().and_then(|(_, art)| art.as_deref()),
            Some("http://b/art")
        );
        assert_eq!(id(picked).as_deref(), Some("b"));
        // The play reached the engine: the queue's song is described.
        let picked = super::tick_station(None, Some(station("b")), |url| url == "http://song");
        assert_eq!(id(picked), None);
        assert_eq!(id(super::tick_station(None, None, |_| true)), None);
    }

    #[test]
    fn a_song_takes_the_engines_length_or_its_own_tag() {
        assert_eq!(tick_duration_secs(215_900, false, Some(216)), 215);
        assert_eq!(
            tick_duration_secs(0, false, Some(216)),
            216,
            "a skip's build window reports 0: the song's tagged length stands in"
        );
        assert_eq!(tick_duration_secs(0, false, None), 0);
    }

    /// A station has no length. Given the queue's current song's, MPRIS and
    /// `nokkvi status` reported a live stream as that song's length.
    #[test]
    fn a_station_has_no_length_whatever_the_queue_rests_on() {
        assert_eq!(tick_duration_secs(0, true, Some(360)), 0);
        assert_eq!(tick_duration_secs(0, true, None), 0);
        assert_eq!(
            tick_duration_secs(215_900, true, Some(216)),
            0,
            "nor the song the engine still plays for a moment after a switch to radio"
        );
    }
}

#[cfg(test)]
mod cycle_index_tests {
    use super::resolve_cycle_index;

    #[test]
    fn resolve_cycle_index_handles_missing_station() {
        // Vanished station: forward lands on the head, backward on the tail.
        assert_eq!(resolve_cycle_index(3, None, true), Some(0));
        assert_eq!(resolve_cycle_index(3, None, false), Some(2));
    }

    #[test]
    fn resolve_cycle_index_wraps_present_station() {
        // Forward from the middle.
        assert_eq!(resolve_cycle_index(3, Some(1), true), Some(2));
        // Forward wraps off the end to the head.
        assert_eq!(resolve_cycle_index(3, Some(2), true), Some(0));
        // Backward from the head wraps to the tail.
        assert_eq!(resolve_cycle_index(3, Some(0), false), Some(2));
        // Backward from the middle.
        assert_eq!(resolve_cycle_index(3, Some(2), false), Some(1));
    }

    #[test]
    fn resolve_cycle_index_single_station_stays_put() {
        assert_eq!(resolve_cycle_index(1, Some(0), true), Some(0));
        assert_eq!(resolve_cycle_index(1, Some(0), false), Some(0));
    }

    #[test]
    fn resolve_cycle_index_empty_is_none() {
        assert_eq!(resolve_cycle_index(0, None, true), None);
        assert_eq!(resolve_cycle_index(0, Some(0), false), None);
    }
}

#[cfg(test)]
mod bit_perfect_badge_engaged_tests {
    use super::bit_perfect_badge_engaged;

    #[test]
    fn engaged_only_when_stream_is_bit_perfect_playing_and_not_radio() {
        // The happy path: a bit-perfect-built stream, playing, queue (not radio).
        assert!(bit_perfect_badge_engaged(true, true, false));
    }

    #[test]
    fn not_engaged_when_running_stream_is_not_bit_perfect() {
        // A mid-track toggle flips the SETTING, but the running stream stays on
        // the DSP path until the next track — the badge must read the build-time
        // fact (false here), not the setting, so it does not falsely light up.
        assert!(!bit_perfect_badge_engaged(false, true, false));
    }

    #[test]
    fn not_engaged_when_paused_or_stopped() {
        assert!(!bit_perfect_badge_engaged(true, false, false));
    }

    #[test]
    fn not_engaged_for_radio_even_if_stream_built_bit_perfect() {
        // A lossy network radio stream can't be bit-perfect regardless of the
        // device clock, so the badge is suppressed for radio.
        assert!(!bit_perfect_badge_engaged(true, true, true));
    }
}

#[cfg(test)]
mod bit_perfect_status_tests {
    use super::bit_perfect_status_for;
    use crate::state::BitPerfectStatus;

    #[test]
    fn device_rate_equal_to_track_is_verified() {
        assert_eq!(
            bit_perfect_status_for(96_000, Some(96_000)),
            BitPerfectStatus::Verified
        );
    }

    #[test]
    fn device_rate_differs_is_resampled_with_real_device_rate() {
        // The textbook live down-switch: track 44.1k, device held at 96k.
        assert_eq!(
            bit_perfect_status_for(44_100, Some(96_000)),
            BitPerfectStatus::Resampled {
                device_rate: 96_000
            }
        );
    }

    #[test]
    fn unreadable_device_rate_is_unverifiable() {
        // A probe that found no ALSA hardware clock (Bluetooth / idle) is the
        // SETTLED can't-read state — Unverifiable (surfaces the UNVERIFIED hint),
        // not the transient Unknown placeholder the gate resets to.
        assert_eq!(
            bit_perfect_status_for(44_100, None),
            BitPerfectStatus::Unverifiable
        );
    }
}

#[cfg(test)]
mod resolve_device_rate_tests {
    use super::resolve_device_rate;

    #[test]
    fn empty_rates_is_none() {
        // Nothing open (idle / Bluetooth — no ALSA PCM) → can't determine.
        assert_eq!(resolve_device_rate(&[], 96_000), None);
    }

    #[test]
    fn single_non_matching_rate_is_resampled_to_it() {
        // One device open at 48k while the track is 96k → resampled to 48k.
        assert_eq!(resolve_device_rate(&[48_000], 96_000), Some(48_000));
    }

    #[test]
    fn track_rate_present_among_several_wins() {
        // The multi-device desktop case that used to read as a false UNVERIFIED:
        // the DAC the track feeds is at the track rate (96k) while a second app
        // holds another card at 48k. Preferring the track rate confirms
        // bit-perfect instead of bailing to None.
        assert_eq!(resolve_device_rate(&[48_000, 96_000], 96_000), Some(96_000));
    }

    #[test]
    fn several_rates_none_matching_is_ambiguous_none() {
        // Multiple devices open, none at the track rate → we can't tell which is
        // the DAC, so don't guess.
        assert_eq!(resolve_device_rate(&[44_100, 48_000], 96_000), None);
    }
}
