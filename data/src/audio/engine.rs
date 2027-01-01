use std::sync::{
    Arc, Weak,
    atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering},
};

use anyhow::Result;
use parking_lot::Mutex as PlMutex;
use tokio::sync::Notify;
use tracing::{debug, error, info, trace, warn};

use crate::{
    audio::{
        AudioDecoder, AudioFormat, AudioRenderer, DecodeLoopHandle, SourceGeneration,
        decoder::{
            NoAnswer, NoAudioFromOffset, PAST_END_SLACK_MS, ReopenHints, SeekLanding, ServerBusy,
            SourceKind, StreamDelivery, StreamFacts, StreamPastEnd, error_is,
        },
        format::samples_for_duration,
    },
    utils::url_redaction::redact_subsonic_url,
};

/// Reinterpret the decoder's interleaved f32 (native-endian) PCM bytes as f32
/// samples. The decoder emits full-precision f32 via `RawSampleBuffer::<f32>`,
/// so this is a lossless reinterpret — no quantization. It replaces the former
/// S16 path that truncated 24-bit / float sources to 16-bit before widening,
/// which made hi-res content impossible to play back bit-perfectly.
///
/// `from_ne_bytes` over `chunks_exact(4)` is alignment-free (a `Vec<u8>` is not
/// guaranteed f32-aligned) and matches Symphonia's native-endian raw output;
/// `output_data` is always a whole number of f32 frames so no bytes are dropped.
fn decoded_bytes_to_f32(bytes: &[u8]) -> Vec<f32> {
    // `as_chunks` silently drops a trailing 1–3 byte remainder. Every caller
    // feeds whole f32 frames today (see the module doc), so this never fires;
    // the assert pins that invariant so a future decode/silence path that ever
    // leaks a partial sample trips loudly in debug/tests instead of silently
    // shifting the channel interleave for the rest of the buffer.
    debug_assert_eq!(
        bytes.len() % std::mem::size_of::<f32>(),
        0,
        "decoded byte count must be a whole number of f32 samples"
    );
    bytes
        .as_chunks::<{ std::mem::size_of::<f32>() }>()
        .0
        .iter()
        .map(|b| f32::from_ne_bytes(*b))
        .collect()
}

/// Playback state
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaybackState {
    Stopped,
    Playing,
    Paused,
}

/// Crossfade transition phase.
///
/// Variants carry the crossfade decoder + incoming source URL — these
/// fields used to live as parallel `Arc<Mutex<Option<AudioDecoder>>>` /
/// `String` on `CustomAudioEngine`, where every transition reset them
/// in lockstep with the phase flag. Now the data lives WITH the phase
/// so transitions are one `mem::replace` and impossible states are
/// unrepresentable (e.g. `Idle` carries no decoder; `Active` has it).
pub enum CrossfadePhase {
    /// Normal single-track playback.
    Idle,
    /// Two decoders active, blending audio in renderer.
    Active {
        decoder: Arc<tokio::sync::Mutex<Option<AudioDecoder>>>,
        incoming_source: String,
    },
    /// Outgoing decoder finished, incoming still draining.
    OutgoingFinished {
        decoder: Arc<tokio::sync::Mutex<Option<AudioDecoder>>>,
        incoming_source: String,
    },
}

impl CrossfadePhase {
    pub(crate) fn is_idle(&self) -> bool {
        matches!(self, CrossfadePhase::Idle)
    }

    /// Short label for diagnostic logs (the variants' inner `Mutex`
    /// makes a derived `Debug` impl impractical).
    fn label(&self) -> &'static str {
        match self {
            CrossfadePhase::Idle => "idle",
            CrossfadePhase::Active { .. } => "active",
            CrossfadePhase::OutgoingFinished { .. } => "outgoing_finished",
        }
    }
}

/// What a [`CustomAudioEngine::seek`] did to a live blend, for the caller's
/// follow-up.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SeekOutcome {
    /// Nothing for the caller to redo.
    Settled,
    /// The seek cancelled a live AUTO crossfade back to its outgoing. The
    /// blend took the prepared next-track decoder out of the gapless slot and
    /// the cancel dropped it, so the next transition has nothing prepared:
    /// the caller re-prepares it.
    AbandonedAutoCrossfade,
}

/// How [`CustomAudioEngine::end_crossfade_on_queue_track`] ended a blend.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BlendEnding {
    /// Nothing was live.
    NoneLive,
    /// A skip blend's incoming (the queue's track) was promoted.
    PromotedSkipTarget,
    /// An auto blend was cancelled back to its outgoing.
    CancelledAutoBlend,
}

/// How long a relative seek that reopens the stream waits for the next
/// repeat of a held seek key before it goes to the server
/// ([`CustomAudioEngine::defer_seek`]): every reopen is a new transcode on the
/// server, so a held key must not start one per repeat (~25 a second).
pub const SEEK_SETTLE: std::time::Duration = std::time::Duration::from_millis(300);

/// A relative seek waiting out [`SEEK_SETTLE`] before it reopens the stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct SettlingSeek {
    /// Where the seek lands; [`CustomAudioEngine::position`] reports it
    /// meanwhile, so the clock shows the pending target.
    target_ms: u64,
    /// The source generation it was aimed under: a track change (a hard
    /// load, an inline gapless swap, a skip plan) drops it.
    generation: u64,
    /// When it goes to the server, unless another repeat moves it later.
    due: tokio::time::Instant,
}

/// What [`CustomAudioEngine::take_settled_seek`] found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettleStep {
    /// A repeat moved the seek later: wait until then.
    Wait(tokio::time::Instant),
    /// Its time came: seek here now.
    Fire(u64),
    /// Nothing is settling any more (another seek, a track change or a stop
    /// replaced it).
    Gone,
}

/// Why a seek that reopens the stream failed (the old stream played on), as
/// the UI says it: a busy server is worth another try in a moment; one that
/// didn't answer may be down or far away; anything else is this song.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SeekFailure {
    /// The server refused: too many transcodes at once (HTTP 429).
    Busy,
    /// No answer: the request didn't reach the server, or its answer didn't
    /// come in time.
    NoAnswer,
    /// Anything else (an error answer, no audio from that point, a stream
    /// that could not move to the target).
    Other,
}

impl SeekFailure {
    /// The kind of failure `error` (a failed open) is.
    pub fn of(error: &anyhow::Error) -> Self {
        if error_is::<ServerBusy>(error) {
            Self::Busy
        } else if error_is::<NoAnswer>(error) {
            Self::NoAnswer
        } else {
            Self::Other
        }
    }
}

/// How long a seek's reopen may take as a whole (the wait for the decoder's
/// lock, the request, the answer, the format probe and the landing) before
/// it gives up and leaves the old stream playing: shorter than the stream
/// client's own read timeout, since the reopen runs under the engine lock.
/// A dropped stream's resume takes the same bound per attempt.
pub const REOPEN_ANSWER_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);

/// How a seek on the track the queue names would move, for the outside
/// (`nokkvi status`): within the stream's bytes, by opening the stream again
/// at an offset, or not at all ([`CustomAudioEngine::seek_kind`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SeekKind {
    /// Within its bytes (HTTP ranges, or a local file).
    Range,
    /// By opening the track again at `timeOffset` (a transcode nokkvi asked
    /// for, on a server that honours the offset).
    Reopen,
    /// Not at all (a live transcode it can't reopen, a station, nothing
    /// loaded).
    #[default]
    None,
}

/// How the playing decoder reaches a seek target.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DecoderSeek {
    /// Within its own bytes: a sized stream from the song's start (a file,
    /// or a transcode the server's cache holds whole).
    Range,
    /// By opening the track again at a `timeOffset`: a transcode nokkvi
    /// asked for, on a server that honours the offset.
    Reopen,
    /// Not at all (a live transcode nokkvi did not ask for, a station).
    Unavailable,
}

/// The decoder a seek would open again, picked by the engine's facts
/// ([`CustomAudioEngine::reopen_candidate`]) before its lock is waited for.
enum ReopenCandidate {
    /// A skip blend's incoming, which the seek promotes.
    SkipIncoming(Arc<tokio::sync::Mutex<Option<AudioDecoder>>>),
    /// The playing decoder.
    Playing(Arc<tokio::sync::Mutex<AudioDecoder>>),
}

/// What [`CustomAudioEngine::begin_seek`] leaves to do.
pub enum SeekBegun {
    /// The seek ran to its end under the engine lock (a range seek, a
    /// refusal, a deferral).
    Done(SeekOutcome),
    /// The track seeks by reopening its stream: open it with the engine
    /// lock RELEASED ([`ReopenTicket::open`]), then hand the answer to
    /// [`CustomAudioEngine::finish_seek`].
    Reopen(ReopenTicket),
}

/// A seek's reopen, taken under the engine lock and opened without it: the
/// server may take seconds to answer, and the engine lock held that long
/// stalls everything else the engine does (a blend's finalize, the tick,
/// MPRIS). Meanwhile the old stream plays on and the engine reports the
/// target as its position.
pub struct ReopenTicket {
    /// Which reopen this is; a newer seek's replaces it.
    serial: u64,
    /// The seek's target (ms), unclamped.
    position_ms: u64,
    candidate: ReopenCandidate,
    /// How long the whole open may take ([`REOPEN_ANSWER_TIMEOUT`]).
    timeout: std::time::Duration,
    /// Whether the server honours `timeOffset`, as the engine knew it.
    offset_supported: bool,
    /// The engine's own length for the track, when its decoder has none.
    engine_duration_ms: u64,
    /// The render thread's signal count when the ticket was taken.
    signals_before: u64,
}

/// What a [`ReopenTicket`] came to, for [`CustomAudioEngine::finish_seek`].
pub struct ReopenAnswer {
    serial: u64,
    position_ms: u64,
    signals_before: u64,
    /// `Ok(None)`: the decoder turned out to seek in ranges after all.
    result: Result<Option<(ReopenPlan, ReopenOpened)>, SeekFailure>,
}

impl ReopenTicket {
    /// Open the track again at the seek's target. Holds no engine state:
    /// call it with the engine lock released. The whole of it is bounded by
    /// the reopen's time: the wait for the decoder's lock (the decode loop
    /// may be blocked in a read) and the open itself
    /// ([`ReopenHints::open_within`]).
    pub async fn open(self) -> ReopenAnswer {
        let deadline = tokio::time::Instant::now() + self.timeout;
        let planned = tokio::time::timeout_at(deadline, self.plan()).await;
        let result = match planned {
            Ok(Some(plan)) => open_for_seek(&plan, self.position_ms, deadline)
                .await
                .map(|opened| Some((plan, opened))),
            Ok(None) => Ok(None),
            Err(_) => {
                warn!(
                    "🔍 [SEEK] The track's decoder stayed busy past the reopen's time; the old \
                     stream plays on"
                );
                Err(SeekFailure::NoAnswer)
            }
        };
        ReopenAnswer {
            serial: self.serial,
            position_ms: self.position_ms,
            signals_before: self.signals_before,
            result,
        }
    }

    /// The stream this seek would open again, read off the decoder itself
    /// (its lock is waited for): its hints and the whole song's length, when
    /// it seeks by reopening ([`DecoderSeek::Reopen`]).
    async fn plan(&self) -> Option<ReopenPlan> {
        match &self.candidate {
            ReopenCandidate::SkipIncoming(decoder) => {
                let incoming = decoder.lock().await;
                self.plan_for(incoming.as_ref()?)
            }
            ReopenCandidate::Playing(decoder) => {
                let decoder = decoder.lock().await;
                self.plan_for(&decoder)
            }
        }
    }

    fn plan_for(&self, decoder: &AudioDecoder) -> Option<ReopenPlan> {
        (decoder_seek_kind(self.offset_supported, decoder) == DecoderSeek::Reopen).then(|| {
            ReopenPlan {
                hints: decoder.reopen_hints(),
                // The whole song's length, as the decoder has it (an offset
                // stream's is the whole song too).
                whole_ms: if decoder.duration() > 0 {
                    decoder.duration()
                } else {
                    self.engine_duration_ms
                },
            }
        })
    }
}

/// A reopen that is out with the server ([`ReopenTicket`]).
#[derive(Clone, Copy)]
struct Reopening {
    serial: u64,
    /// Where the seek will land (ms): the engine's position meanwhile.
    target_ms: u64,
    /// The source generation it was aimed at.
    generation: u64,
}

/// A seek's reopen that has landed.
#[derive(Clone, Copy)]
struct LandedReopen {
    /// The position it landed on (ms).
    pos: u64,
    at: std::time::Instant,
    /// The source generation it landed under.
    generation: u64,
}

/// How long after a seek's reopen landed a seek to the same spot counts as
/// its repeat (a drag let go where it was pressed sends two): the stream
/// already stands there, and a second reopen would be a second transcode on
/// the server.
const REPEAT_SEEK_WINDOW: std::time::Duration = std::time::Duration::from_secs(1);

/// Whether a track at `url` can seek by opening it again at an offset
/// ([`CustomAudioEngine::reopens_by_offset`]).
fn reopens_by_offset_with(offset_supported: bool, delivery: StreamDelivery, url: &str) -> bool {
    offset_supported
        && delivery != StreamDelivery::Live
        && crate::utils::artwork_url::requests_transcode(url)
}

/// How `decoder` reaches a seek target ([`CustomAudioEngine::decoder_seek`]).
fn decoder_seek_kind(offset_supported: bool, decoder: &AudioDecoder) -> DecoderSeek {
    if decoder.delivery() == StreamDelivery::Sized && decoder.offset_secs() == 0 {
        DecoderSeek::Range
    } else if reopens_by_offset_with(offset_supported, decoder.delivery(), decoder.url()) {
        DecoderSeek::Reopen
    } else {
        DecoderSeek::Unavailable
    }
}

/// Open the track again at `position_ms` for a seek, with nothing stopped
/// yet: the track's own URL and params (a setting changed since applies from
/// the next song) and `timeOffset` at the target's whole second, the
/// milliseconds past it dropped by the new decoder's preroll so audio
/// resumes exactly at the target. Gives up at `deadline`
/// ([`ReopenHints::open_within`]). An answer past the song's end is
/// [`ReopenOpened::PastEnd`]; any other failure is told as a
/// [`SeekFailure`].
async fn open_for_seek(
    plan: &ReopenPlan,
    position_ms: u64,
    deadline: tokio::time::Instant,
) -> Result<ReopenOpened, SeekFailure> {
    let pos = position_ms.min(plan.whole_ms);
    debug!(
        "🔍 [SEEK] Reopening the stream at {}s for {pos}ms",
        split_seek_target(pos).0
    );
    let time_left = deadline.saturating_duration_since(tokio::time::Instant::now());
    match plan.hints.open_within(pos, time_left).await {
        Ok(decoder) => Ok(ReopenOpened::Ready {
            decoder: Box::new(decoder),
            pos,
        }),
        Err(e) if e.is::<StreamPastEnd>() => {
            debug!("🔍 [SEEK] {pos}ms is past what the server can send: the track ends");
            Ok(ReopenOpened::PastEnd)
        }
        Err(e) => {
            warn!(
                "🔍 [SEEK] Reopening the stream for {pos}ms failed; the old stream plays \
                 on: {e:#}"
            );
            Err(SeekFailure::of(&e))
        }
    }
}

/// What a seek that reopens the stream opens ([`ReopenTicket::plan`]).
struct ReopenPlan {
    /// The track's URL and what was said of it, read off its decoder.
    hints: ReopenHints,
    /// The whole song's length (ms): the seek's high clamp.
    whole_ms: u64,
}

/// A seek's reopened stream, opened while the old one still plays.
enum ReopenOpened {
    /// Open at `pos` (ms, the clamped target), ready to replace the old one.
    /// Boxed: a decoder is large beside the empty variant.
    Ready {
        decoder: Box<AudioDecoder>,
        pos: u64,
    },
    /// The target is past what the server can send: the track ends.
    PastEnd,
}

/// The whole seconds a reopen asks the server for (`timeOffset`) and the
/// milliseconds left over, which the decoder drops from the front of the
/// new stream ([`AudioDecoder::skip_ms`]) so audio resumes at `target_ms`.
fn split_seek_target(target_ms: u64) -> (u64, u64) {
    (target_ms / 1000, target_ms % 1000)
}

/// A seek aimed at a planned skip's target while its decoder builds
/// ([`CustomAudioEngine::apply_deferred_skip_seek`],
/// [`CustomAudioEngine::take_deferred_skip_seek`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct DeferredSkipSeek {
    /// The plan's generation: the `skip_fade_pending` latch value, which is
    /// the source generation while the plan's window is open.
    plan_generation: u64,
    /// Where the user asked the skip target to play from.
    position_ms: u64,
}

/// How a user-driven track change honors "Fade on Skip" right now
/// ([`CustomAudioEngine::skip_transition`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SkipTransition {
    /// Blend the outgoing into the target (M7's three-phase skip fade).
    Crossfade,
    /// Ease the outgoing out, then hard-load the target.
    BoundaryFade,
    /// Hard-load the target at once.
    Cut,
}

/// What the engine tells the completion callback when a track change
/// reaches the queue's side. The callback's task runs later, once it has the
/// engine lock, so each one carries what it takes to tell whether a user
/// action overtook it meanwhile ([`CustomAudioEngine::completion_stands`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrackCompletion {
    /// The engine is already on the next track (an inline gapless swap, an
    /// auto crossfade's finalize, a prepared track loaded at the song's
    /// end): the queue only has to follow. The transport is left as it is,
    /// so a join that lands while paused stays paused.
    Advanced {
        /// The source generation when the engine moved on.
        generation: u64,
        /// See [`Self::cut_short`].
        cut_short: bool,
    },
    /// The track ended with nothing to move on to and the engine stopped
    /// itself: the queue picks the next song and it is loaded and played.
    Ended {
        /// The source generation when the track ended.
        generation: u64,
        /// [`CustomAudioEngine::stop`] calls so far, the engine's own
        /// end-of-track stop included.
        stops: u64,
        /// See [`Self::cut_short`].
        cut_short: bool,
    },
}

impl TrackCompletion {
    /// Whether the audio of the track that ended stopped short of its length:
    /// the server went away, a file is cut off ([`ended_early`]). It rides with
    /// the end it is about, because a flag beside it could reach the next
    /// track: the next load can be over before the UI's tick comes to look.
    pub fn cut_short(&self) -> bool {
        match *self {
            Self::Advanced { cut_short, .. } | Self::Ended { cut_short, .. } => cut_short,
        }
    }
}

/// The engine's completion callback.
type CompletionCallback = Arc<dyn Fn(TrackCompletion) + Send + Sync>;

/// Outcome of a manual-skip crossfade attempt
/// ([`CustomAudioEngine::crossfade_to_next`], M7).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SkipFadeOutcome {
    /// The blend started — the incoming is fading in; finalize promotes it.
    Fired,
    /// A gate refused (format / durations / min-track floor / not audibly
    /// playing a finite stream). The caller should fall back to the boundary
    /// fade + hard load so the skip still lands.
    Blocked,
    /// A competing user action superseded this skip while its decoder was
    /// building (source generation moved). The caller must do NOTHING — the
    /// competing action owns the engine state.
    Stale,
}

/// Effective duration for a manual-skip crossfade, or `None` when the
/// duration gates refuse (M7). Pure — the direct-`Active` fire bypasses
/// `arm_crossfade`, so it applies the same length rules
/// ([`crate::audio::renderer::crossfade_length_ms`]: known durations, the
/// minimum-track floor, the `shorter/2` clamp) plus the skip-specific
/// remaining-audio clamp: the position trigger fires exactly `fade` before
/// the end, but a manual skip can land anywhere — a fade longer than the
/// outgoing's remaining audio would EOF mid-blend, drain the ring, and cut
/// to silence. `position_ms` is the outgoing's audible position.
fn skip_fade_duration_ms(
    lengths: crate::audio::renderer::CrossfadeLengths,
    position_ms: u64,
) -> Option<u64> {
    let length = crate::audio::renderer::crossfade_length_ms(lengths).ok()?;
    let remaining = lengths.outgoing_ms.saturating_sub(position_ms);
    let effective = length.min(remaining);
    (effective > 0).then_some(effective)
}

/// Owns the engine-side crossfade cluster: the live phase + the crossfade
/// config fields that gate arming/triggering. Bundling them keeps the
/// eligibility predicate (`crossfade_eligible`) and the renderer↔engine
/// liveness reconciliation (`is_crossfade_live`) next to the state they read,
/// instead of as free functions reaching across `CustomAudioEngine`'s fields.
///
/// `bit_perfect_mode` is the engine-side mirror of the renderer's bit-perfect
/// mode — read by `crossfade_eligible` (Relaxed self-arms a same-rate
/// crossfade even with the Crossfade toggle off) and by `transition_prep_cfg`
/// (the silence-trim stand-down), so it lives here with the predicate. `set_bit_perfect` keeps it in sync.
///
/// This struct does NOT own the renderer-side `CrossfadeState` machine — the
/// engine `CrossfadePhase` and renderer `CrossfadeState` are deliberately split
/// and load-bearing (the renderer goes Active strictly BEFORE the engine phase;
/// `is_crossfade_live` reconciles that exact window). It also does NOT own the
/// lock-free `crossfade_duration_shared` atomic, which is a decode-loop channel
/// living in `DecodeLoopChannels`.
pub(crate) struct CrossfadeCoordinator {
    /// Current crossfade phase + per-phase data (decoder + incoming source
    /// live inside `Active` / `OutgoingFinished` variants).
    phase: CrossfadePhase,
    /// Whether crossfade is enabled (from settings).
    enabled: bool,
    /// Crossfade duration in milliseconds (from settings).
    duration_ms: u64,
    /// Engine-side mirror of the bit-perfect mode (the renderer owns the
    /// canonical copy for the DSP path; this copy lets the arm gate decide
    /// whether to self-arm a crossfade under Relaxed without taking the renderer
    /// lock). Kept in sync by `set_bit_perfect`.
    bit_perfect_mode: crate::types::player_settings::BitPerfectMode,
    /// The minimum-track-length floor, in seconds: the only copy of the
    /// setting. It feeds `crossfade_policy_cfg()` (the controller's prep-time
    /// policy decision) and, via [`Self::min_track_ms`], the renderer's
    /// `arm_crossfade` gate and the manual-skip fire. Set by
    /// `set_crossfade_min_track_secs`.
    min_track_secs: u32,
    /// The opt-in album-continuity gate (M4): sequential same-album tracks
    /// transition gapless instead of crossfading. Consumed controller-side
    /// via `crossfade_policy_cfg()`; kept in sync by
    /// `set_crossfade_album_gapless`.
    album_continuity: bool,
    /// Per-transition policy verdict for the CURRENTLY-PREPARED next track:
    /// `true` suppresses the crossfade arm/trigger so the transition falls
    /// through to the gapless path. Set by `store_prepared_decoder` (AFTER
    /// its internal reset (`discard_next_track`), BEFORE the arm), cleared by
    /// `reset_next_track`, and gated at BOTH trigger sites
    /// (`arm_renderer_crossfade` — which also covers the rearm-after-seek
    /// path — and `try_start_crossfade_transition`), mirroring the
    /// `crossfade_blocked` dual-site pairing.
    suppress_this_transition: bool,
    /// M7: whether the live phase is a MANUAL-SKIP fade
    /// ([`CustomAudioEngine::crossfade_to_next`]) rather than an
    /// auto-advance blend. A skip already advanced the queue cursor /
    /// history / consume at skip time, so `finalize_crossfade_engine` must
    /// NOT fire the completion callback for it (the callback's
    /// `decide_transition` would advance the queue a second time, silently
    /// skipping a track) and must not stamp `last_transition_was_crossfade`
    /// (nothing consumes it — it would leak into the next transition's
    /// label). Set by `crossfade_to_next`, cleared by `cancel_crossfade`,
    /// read-and-cleared by `finalize_crossfade_engine`, and read (BEFORE
    /// the cancel clears it) by `recover_stalled_crossfade`, whose
    /// skip-aware branch hard-loads the skip target instead of routing
    /// through the end-of-track machinery (which would advance the
    /// already-advanced cursor past the target). `reset_next_track` reads
    /// it to spare a live skip blend: its incoming is the queue's current
    /// track, not a next track.
    skip_fade: bool,
    /// The live skip blend's incoming (the track the queue names), as the
    /// fire found its stream. Read only while `skip_fade` holds: `seekable()`
    /// and `seek` judge the target by its delivery, not the outgoing's, and
    /// [`CustomAudioEngine::queue_track_stream`] reports it, so the label and
    /// the badge describe the target, not the outgoing still sounding.
    skip_target: StreamFacts,
    /// M8 "Gap / Overlap Trim" in seconds (−2..+2, default 0). Negative =
    /// extra overlap: the renderer's Armed trigger fires |offset| early
    /// (mirrored to `renderer.crossfade_lead_ms` by `set_crossfade_offset`).
    /// Positive = gap: `transition_prep_cfg()` hands it to the controller,
    /// which threads it down per-transition for the decode loop's EOF
    /// silence injection (`inject_transition_gap`).
    offset_secs: i32,
    /// M8 "Snap Crossfade to Musical Bars" (default off — opt-in). Consumed
    /// controller-side via `transition_prep_cfg()`; the snapped value rides
    /// back down as `duration_override_ms`. Kept in sync by
    /// `set_crossfade_bar_snap`.
    bar_snap: bool,
    /// M8 "Skip Silence Between Tracks" engine mirror (default off —
    /// opt-in). Feeds `transition_prep_cfg()`'s leading-trim verdict (gated
    /// off under bit-perfect modes: dropping samples is a content change);
    /// the renderer holds its own mirror for the trailing trigger. Kept in
    /// sync by `set_skip_silence`.
    skip_silence: bool,
    /// M8 per-transition crossfade-duration override (bar-snap), following
    /// the `suppress_this_transition` lifecycle EXACTLY: set by
    /// `store_prepared_decoder` (AFTER its internal reset (`discard_next_track`),
    /// BEFORE the arm), cleared by `reset_next_track`. Every duration read
    /// on the arm/trigger/fire paths goes through
    /// [`Self::effective_duration_ms`]; the `crossfade_duration_shared`
    /// decode-loop mirror is stored/restored in lockstep so the watermark
    /// cushion always covers the duration that will actually play
    /// (invariant 9).
    duration_override_ms: Option<u64>,
}

impl CrossfadeCoordinator {
    fn new() -> Self {
        Self {
            phase: CrossfadePhase::Idle,
            enabled: false,
            duration_ms: DEFAULT_CROSSFADE_DURATION_MS,
            bit_perfect_mode: crate::types::player_settings::BitPerfectMode::Off,
            min_track_secs: crate::types::player_settings::CROSSFADE_MIN_TRACK_DEFAULT_SECS,
            album_continuity: false,
            suppress_this_transition: false,
            skip_fade: false,
            skip_target: StreamFacts::default(),
            offset_secs: 0,
            bar_snap: false,
            skip_silence: false,
            duration_override_ms: None,
        }
    }

    /// The crossfade duration that applies to the CURRENTLY-PREPARED
    /// transition: the per-transition bar-snap override when one is staged,
    /// else the user's global setting. Every arm/trigger/fire duration read
    /// (`arm_renderer_crossfade`, `rearm_crossfade_if_prepared`,
    /// `try_start_crossfade_transition`, engine `start_crossfade`, and the
    /// store's own eligibility check) goes through this accessor — reading
    /// `duration_ms` directly would silently miss the override on the
    /// seek-rearm / EOF-fallback paths.
    fn effective_duration_ms(&self) -> u64 {
        self.duration_override_ms.unwrap_or(self.duration_ms)
    }

    /// The minimum-track-length floor in ms, as both blend starts (the
    /// renderer's `arm_crossfade` and the manual-skip fire) read it.
    fn min_track_ms(&self) -> u64 {
        u64::from(self.min_track_secs) * 1000
    }

    /// Whether crossfade arming is eligible at all: the user's Crossfade toggle
    /// is on, OR bit-perfect Relaxed (which runs its own same-rate crossfade even
    /// though its mutually-exclusive Crossfade toggle is off). This is only the
    /// coarse eligibility core shared by the three trigger sites; per-transition
    /// vetoes (duration, idle phase, `crossfade_blocked` format gate) stay at
    /// their respective call sites.
    fn crossfade_eligible(&self) -> bool {
        self.enabled
            || self.bit_perfect_mode == crate::types::player_settings::BitPerfectMode::Relaxed
    }

    /// Whether a crossfade is live from EITHER side: the engine phase is not
    /// Idle OR the renderer is mid-fade. Centralizes the reconciliation that
    /// `reset_next_track` (and any future cancel site) needs: `render_tick`
    /// swaps the renderer Armed → Active synchronously and creates the live
    /// incoming stream a tick BEFORE the spawned `on_renderer_finished` task
    /// sets the engine phase, so checking the engine phase alone would miss
    /// that window and orphan the renderer's live incoming stream.
    ///
    /// DISTINCT from `try_finalize_crossfade`'s `renderer_fade_active` input,
    /// which is renderer-Active-ONLY: routing that input through here would
    /// re-create the torn-state next-track-instantly-skipped bug on coarse-VBR
    /// seeks (engine Active + renderer already finalized must still finalize).
    ///
    /// Locks the renderer (`parking_lot`, sync), reads, and DROPS the guard
    /// before returning a plain `bool` — never hands the guard back to a caller
    /// that then `.await`s (which would hold a `parking_lot` mutex across an
    /// await → deadlock; see the `reset_next_track` → `cancel_crossfade().await`
    /// path).
    fn is_crossfade_live(&self, renderer: &PlMutex<AudioRenderer>) -> bool {
        let renderer_active = renderer.lock().is_crossfade_active();
        !self.phase.is_idle() || renderer_active
    }
}

/// Engine-side mirror of the transport-fade settings — the "Fading"
/// section's STOP ramp knobs (M5, pushed via
/// [`CustomAudioEngine::set_transport_fades`]) plus the radio-switch flag
/// (M6, pushed via [`CustomAudioEngine::set_fade_radio_transitions`]).
///
/// Ownership split mirrors the min-track pattern: each side keeps exactly
/// the knobs it consumes. The PAUSE pair lives on the renderer (its two
/// consumers — `begin_pause_fade` and the resume fade-in in `start()` — are
/// there; `set_transport_fades` pushes it down), while the STOP pair's sole
/// consumer is `engine.stop()`, which both starts the out-ramp and bounds
/// its wait with the same duration — so it mirrors here. Values are clamped
/// to the `TRANSPORT_FADE_MS_{MIN,MAX}` bounds at the setter, so a
/// hand-edited config.toml can't stretch the stop ramp (and therefore the
/// engine-lock hold inside `stop()`) past the slider ceiling.
pub(crate) struct FadeCoordinator {
    /// Whether the stop out-ramp is enabled (default off — opt-in).
    fade_on_stop: bool,
    /// Stop ramp length in milliseconds.
    fade_stop_ms: u32,
    /// M6 "Fade Radio Switches" (default off — opt-in): radio↔queue
    /// switches run a fixed `RADIO_SWITCH_FADE_MS` out-ramp and arm the
    /// renderer's first-audio fade-in, instead of hard-cutting. Consumed by
    /// [`CustomAudioEngine::stop_for_radio_switch`] (queue→radio, the UI
    /// radio-start paths) and `set_source`'s internal stop (radio→queue,
    /// detected via `stream_is_infinite`).
    fade_radio_transitions: bool,
    /// M7/M10 "Fade on Skip" (default Off — opt-in): what a manual skip
    /// (Next/Previous, or a click that starts a track) does to the sound.
    /// Read by the manual-skip and click paths (via
    /// [`CustomAudioEngine::skip_fade_mode`]) to pick hard cut / boundary
    /// fade / skip-crossfade.
    fade_on_skip: crate::types::player_settings::FadeOnSkip,
    /// "Fade on Skip" length in milliseconds — the skip-crossfade overlap
    /// ([`CustomAudioEngine::crossfade_to_next`]) and the boundary ease-out
    /// ([`CustomAudioEngine::run_skip_out_fade`]) share it. Clamped to the
    /// `FADE_SKIP_SECS_{MIN,MAX}` bounds at the setter.
    fade_skip_ms: u32,
}

impl FadeCoordinator {
    fn new() -> Self {
        Self {
            fade_on_stop: false,
            fade_stop_ms: crate::types::player_settings::TRANSPORT_FADE_MS_DEFAULT,
            fade_radio_transitions: false,
            fade_on_skip: crate::types::player_settings::FadeOnSkip::Off,
            fade_skip_ms: crate::types::player_settings::FADE_SKIP_SECS_DEFAULT * 1000,
        }
    }
}

/// Per-transition verdicts the controller computes at gapless-prep time from
/// `Song` metadata (which never crosses the engine boundary) and threads down
/// into [`CustomAudioEngine::store_prepared_decoder`]. All three share the M4
/// suppress-flag lifecycle: applied AFTER the store's internal
/// reset (`discard_next_track`), cleared BY `reset_next_track`, re-derived on every
/// prep.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PreparedTransitionDirectives {
    /// M4 crossfade-vs-gapless policy verdict: `true` keeps the gapless slot
    /// prepared but suppresses the crossfade arm/trigger (hard-join).
    pub suppress_crossfade: bool,
    /// M8 bar-snap: the snapped crossfade duration for THIS transition, or
    /// `None` to use the global setting. Mirrored into
    /// `crossfade_duration_shared` so the decode cushion covers it
    /// (invariant 9).
    pub duration_override_ms: Option<u64>,
    /// M8 positive gap offset: milliseconds of silence to inject between the
    /// tracks at decoder EOF (0 = seamless as before). The controller zeroes
    /// it for album-continuity joins — "Keep Gapless Albums Seamless" means
    /// no gap either.
    pub gap_offset_ms: u64,
}

impl PreparedTransitionDirectives {
    /// The M4-only shape: a policy suppress verdict with no M8 facets.
    #[cfg(test)]
    pub fn from_suppress(suppress_crossfade: bool) -> Self {
        Self {
            suppress_crossfade,
            ..Self::default()
        }
    }
}

/// Snapshot of the transition-shaping settings the controller needs at
/// gapless-prep time, read under one brief engine lock via
/// [`CustomAudioEngine::transition_prep_cfg`]. Extends M4's
/// `crossfade_policy_cfg` with the M8 knobs.
#[derive(Debug, Clone, Copy)]
pub struct TransitionPrepCfg {
    /// Inputs to `crossfade_policy::crossfade_decision` (M4).
    pub policy: crate::audio::crossfade_policy::CrossfadePolicyCfg,
    /// M8 "Snap Crossfade to Musical Bars" (controller computes the snapped
    /// value from the OUTGOING song's BPM tag).
    pub bar_snap: bool,
    /// The user's global crossfade duration (ms) — the bar-snap input.
    pub crossfade_duration_ms: u64,
    /// M8 positive gap side of "Gap / Overlap Trim" in ms (0 when the offset
    /// is zero or negative — the negative side lives renderer-side).
    pub gap_offset_ms: u64,
    /// M8 leading-silence trim verdict for the prepared decoder: the
    /// skip-silence setting, gated off under bit-perfect modes (dropping
    /// samples is a content change a bit-perfect listener didn't ask for).
    pub trim_leading_silence: bool,
}

/// Info about a gapless transition that occurred in the decode loop.
/// The decode loop writes this, and the engine reads it to update its metadata.
#[derive(Debug, Clone)]
pub struct GaplessTransitionInfo {
    pub source: String,
    pub duration: u64,
    pub format: AudioFormat,
    /// The swapped-in track's stream (whether it can seek, its answer
    /// length, its codec).
    pub stream: StreamFacts,
    /// The swapped-in track's ReplayGain tags, restaged by
    /// `consume_gapless_transition` for the next rebuild of the track.
    pub replay_gain: Option<crate::types::song::ReplayGain>,
    /// The source generation the swap moved to (`bump_for_gapless`). A taker
    /// drops the info when it is older than the last source change, whose
    /// new decoder replaced the one it describes.
    pub generation: u64,
}

/// Bundled gapless-prep state for the next track. Replaces the three
/// independent tokio mutexes (`next_decoder`, `next_track_prepared`,
/// `next_source_shared`) that the audit (`backend-boundary.md` §4 IG-13)
/// flagged as enforced only by reading every site.
///
/// Lock order: this struct lives behind one `Arc<tokio::sync::Mutex<…>>`,
/// so all three fields are acquired together. The decode loop, the engine
/// async path, and `cancel_crossfade` all take the same mutex in the same
/// order — the order question disappears.
pub(crate) struct GaplessSlot {
    /// Decoder for the prepared next track. `None` when nothing is staged.
    pub decoder: Option<AudioDecoder>,
    /// Source URL of the prepared track. Empty when not staged.
    pub source: String,
    /// True when the slot is fully prepared and the renderer can use it
    /// for gapless transition. Distinct from `decoder.is_some()` because
    /// `play()` ungates a slot for a fresh start (`prepared = false`) while
    /// leaving its decoder in place, so a concurrent prep is not dropped.
    pub prepared: bool,
    /// ReplayGain tags of the prepared track, carried WITH the slot so a
    /// prep landing while a blend is live never overwrites the renderer's
    /// `pending_crossfade_replay_gain` (still owned by the LIVE blend —
    /// finalize promotes it into `current_replay_gain`). The ordinary store
    /// path also stages the renderer copy immediately; the re-arm
    /// (`rearm_crossfade_if_prepared`) re-stages it from here. The consumers
    /// that take the track ([`Self::take_prepared`]) get these tags with the
    /// decoder and apply them themselves, never the renderer's staged copy.
    pub replay_gain: Option<crate::types::song::ReplayGain>,
    /// How many prepared tracks have been taken out ([`Self::take_prepared`]):
    /// the inline gapless swap, a blend start, `load_prepared_track`. A prep
    /// snapshots it with the next-track epoch ([`PrepTicket`]); a store
    /// refuses when it moved, because the track the prep built was already
    /// consumed by an earlier prep of the same epoch and installing it again
    /// would play it twice.
    takes: u64,
}

/// A gapless prep's snapshot of the next-track state, taken under the engine
/// lock before it peeks the queue ([`CustomAudioEngine::prep_ticket`]). The
/// store ([`CustomAudioEngine::store_prepared_decoder_if_current`]) refuses
/// it once a `reset_next_track` moved the epoch (the queue changed) or a
/// prepared track was taken out of the slot since (an earlier prep of the
/// same epoch already played).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PrepTicket {
    epoch: u64,
    slot_takes: u64,
}

/// A prepared next track taken out of the [`GaplessSlot`]: its decoder with
/// the URL and ReplayGain tags it was prepared for. They travel together so
/// no consumer can promote the decoder and miss its tags.
pub(crate) struct PreparedTrack {
    pub decoder: AudioDecoder,
    pub source: String,
    pub replay_gain: Option<crate::types::song::ReplayGain>,
}

impl GaplessSlot {
    pub fn new() -> Self {
        Self {
            decoder: None,
            source: String::new(),
            prepared: false,
            replay_gain: None,
            takes: 0,
        }
    }

    pub(crate) fn is_prepared(&self) -> bool {
        self.prepared && self.decoder.is_some()
    }

    /// Take the staged track out (decoder, URL and ReplayGain together),
    /// leaving the slot empty. `None` when no decoder is staged. This does not
    /// check `prepared`; callers that need the gate check
    /// [`Self::is_prepared`] first.
    pub(crate) fn take_prepared(&mut self) -> Option<PreparedTrack> {
        let decoder = self.decoder.take()?;
        self.prepared = false;
        self.takes = self.takes.wrapping_add(1);
        Some(PreparedTrack {
            decoder,
            source: std::mem::take(&mut self.source),
            replay_gain: self.replay_gain.take(),
        })
    }

    /// Return a track taken from a PREPARED slot that went unused (the inline
    /// swap standing down), restoring the slot as it was.
    pub(crate) fn put_back(&mut self, track: PreparedTrack) {
        self.decoder = Some(track.decoder);
        self.source = track.source;
        self.replay_gain = track.replay_gain;
        self.prepared = true;
    }

    /// Stage a prepared track. With `expected_takes`, refuse (and leave the
    /// slot alone) when a track was taken out since that snapshot; the check
    /// and the write share this one slot-lock hold, so the decode loop's
    /// inline swap cannot take in between.
    fn fill(
        &mut self,
        expected_takes: Option<u64>,
        decoder: AudioDecoder,
        source: String,
        replay_gain: Option<crate::types::song::ReplayGain>,
    ) -> bool {
        if expected_takes.is_some_and(|takes| takes != self.takes) {
            return false;
        }
        self.decoder = Some(decoder);
        self.source = source;
        self.prepared = true;
        self.replay_gain = replay_gain;
        true
    }

    pub fn clear(&mut self) {
        self.decoder = None;
        self.source.clear();
        self.prepared = false;
        self.replay_gain = None;
    }
}

/// Calculate buffer size for one decode chunk (~100ms of audio).
///
/// Returns bytes for 100ms of the given format, clamped to [4096, 65_536], or
/// 8192 if the format is not yet known. With full-precision f32 output (8
/// bytes/frame stereo) the 65_536 ceiling holds a full ~100ms up to ~82k stereo
/// and ~85ms/iteration at 96k stereo; a lower ceiling would shrink hi-res reads
/// further, forcing the decode loop to run more iterations to keep pace.
///
/// Always a whole number of frames, which the clamp's bounds are not at every
/// channel count.
fn decode_buffer_size(format: &AudioFormat) -> usize {
    if format.is_valid() {
        let bytes = format.bytes_for_duration(100).clamp(4096, 65_536);
        bytes - bytes % format.bytes_per_frame()
    } else {
        8192
    }
}

/// Decode one ~100ms chunk and convert it to f32 samples — the shared
/// read→validate→convert step of the play/seek prebuffers and both decode
/// loops. Returns `None` when the decoder produced no usable data this call
/// (uninitialized → `AudioBuffer::invalid()`, EOF, or an empty read).
///
/// Synchronous: the decoder does blocking HTTP I/O, so async-runtime callers
/// wrap the call in `tokio::task::block_in_place`; the seek prebuffer calls it
/// bare from inside an existing `block_in_place` closure. Takes only
/// `&mut AudioDecoder` and acquires NO locks, so callers keep their decoder
/// guard and the lock ordering is untouched.
fn decode_one_chunk(decoder: &mut AudioDecoder) -> Option<Vec<f32>> {
    let buffer_size = decode_buffer_size(decoder.format());
    let buffer = decoder.read_buffer(buffer_size);
    if buffer.is_valid() && buffer.byte_count() > 0 {
        Some(decoded_bytes_to_f32(buffer.data()))
    } else {
        None
    }
}

/// Buffers to fill before starting playback. `play` cold-starts the decoder
/// and renderer together so it needs more buffers to absorb the worst-case
/// network latency before the first sample feeds out; `seek` runs against a
/// renderer that's already initialized so it can prime with fewer buffers.
const PLAY_PREBUFFER_COUNT: usize = 15;
const SEEK_PREBUFFER_COUNT: usize = 10;

// Load-bearing invariant: `play` must prime more buffers than `seek` (see the
// rationale above). Enforced at compile time per the `assertions_on_constants`
// convention so a future tuning can't silently invert the relationship.
const _: () = assert!(PLAY_PREBUFFER_COUNT > SEEK_PREBUFFER_COUNT);

/// Target decoded-ring cushion, in MILLISECONDS of audio — the decode-loop
/// backpressure HIGH watermark. The loop fills the ring to ~this much decoded
/// audio, then idles until it drains to the release point
/// (`CUSHION_MS / BACKPRESSURE_RELEASE_DIVISOR`). Expressed in TIME and scaled by
/// the stream's `frame_rate` (`compute_watermarks`) so the cushion holds a
/// constant ~1.1s at EVERY sample rate. The old fixed-sample floor
/// (`BASE_HIGH(120) * 800` = 96_000 samples) silently shrank to ~0.5s at 96k,
/// which — paired with the renderer's rebuffer entry watermark — caused the
/// issue-9 hi-res pause-and-rebuffer deadlock. ~1.1s mirrors mpv cache /
/// MPD `buffer_before_play` / GStreamer queue2. `pub(crate)` so the renderer
/// derives matching, also-time-based rebuffer thresholds.
pub(crate) const CUSHION_MS: u64 = 1100;

/// A finite track whose decoder reaches EOF more than [`early_end_slack`]
/// short of its length ended early ([`ended_early`]): the server went away
/// mid-song, or a truncated file.
const EARLY_END_SLACK_MS: u64 = 2_000;

/// How far short of `duration_ms` an end still counts as the real end: the
/// probe's own tolerance (`sanitize_probed_duration` keeps a probed length
/// within max(2 s, 5 %) of the server's, so a tagless VBR estimate can run
/// that much long), never less than [`EARLY_END_SLACK_MS`].
fn early_end_slack(duration_ms: u64) -> u64 {
    EARLY_END_SLACK_MS.max(duration_ms / 20)
}

/// Whether a track of `duration_ms` (0: unknown) whose sound ends at `end_ms`
/// was cut short. A trimmed intro shortens what is played by an amount nothing
/// counts, so a trimming decoder gets the most it can have dropped on top.
fn ended_early(end_ms: u64, duration_ms: u64, trims_leading_silence: bool) -> bool {
    let trimmed = if trims_leading_silence {
        crate::audio::decoder::LEADING_TRIM_MAX_MS
    } else {
        0
    };
    let reached = end_ms
        .saturating_add(early_end_slack(duration_ms))
        .saturating_add(trimmed);
    duration_ms > 0 && reached < duration_ms
}

/// The decode loop releases backpressure (resumes decoding) once the ring drains
/// to `CUSHION_MS / BACKPRESSURE_RELEASE_DIVISOR` of audio. `pub(crate)` so the
/// renderer can assert at compile time that its rebuffer entry watermark stays
/// strictly below this release point at every sample rate (the load-bearing
/// interlock that keeps the issue-9 hi-res deadlock from returning).
pub(crate) const BACKPRESSURE_RELEASE_DIVISOR: u64 = 3;

/// Legacy base cushion in buffer units (the old `BASE_HIGH`). Retained ONLY to
/// reproduce the historical crossfade-cushion crossover (~11s) now that the
/// cushion is time-based: one legacy unit == `CUSHION_MS / CUSHION_BASE_UNITS`.
const CUSHION_BASE_UNITS: u64 = 120;

/// Radio jitter prebuffer: keep output paused after (re)connect until about
/// this much audio is buffered.
const RADIO_JITTER_PREBUFFER_MS: u64 = 5000;

/// How long a ring write that found the ring full waits for the renderer to
/// consume samples before it re-checks the loop generation. A paused stream
/// consumes nothing, so this sets both the paused wake-up rate and how late a
/// superseded loop can notice it has been superseded.
const WRITE_RETRY_WAIT: std::time::Duration = std::time::Duration::from_millis(500);

/// Default crossfade duration (ms) seeded at construction, before settings
/// apply. Keeps the shared atomic (decode-loop watermarks) and the plain field
/// (arm_crossfade) in lockstep.
const DEFAULT_CROSSFADE_DURATION_MS: u64 = 5000;

/// The lock-free channels the decode loop reads/writes (and that the renderer
/// shares for crossfade/EOF gating). Bundled so the cross-thread wiring lives in
/// one place and `clone_for_decode_loop()` hands the spawned task exactly these
/// Arcs (same identity, never a freshly-allocated look-alike).
///
/// Membership is deliberately exactly the atomics cloned into the primary decode
/// task. `live_sample_rate` is intentionally NOT here: it is written purely from
/// engine self-methods (never cloned into the loop), so it is not a decode-loop
/// channel and stays a direct field on `CustomAudioEngine`.
struct DecodeLoopChannels {
    /// Incremented on every source change. Shared with the renderer so
    /// completion callbacks can detect staleness (e.g. manual skip raced
    /// with track-end) without needing the engine lock.
    source_generation: SourceGeneration,
    /// Set by the decode loop when the primary decoder reaches EOF.
    /// Shared with the renderer to gate crossfade trigger: prevents false
    /// triggers from transiently empty buffers after a seek.
    decoder_eof: Arc<AtomicBool>,
    /// Set by the decode loop to the cached stream type. Shared with the renderer
    /// so the mid-track network rebuffer only runs on FINITE streams.
    stream_is_infinite: Arc<AtomicBool>,
    /// Lock-free crossfade duration for the decode loop's dynamic backpressure.
    /// Updated by `set_crossfade_duration()`, read by the spawned decode task.
    crossfade_duration_shared: Arc<AtomicU64>,
    /// Live compressed bitrate from decoder (updated per-packet in decode loop).
    live_bitrate: Arc<AtomicU32>,
    /// M7 skip-fade plan window latch: the source generation a pending
    /// [`SkipFadePlan`](crate::services::playback::SkipFadePlan) was stamped
    /// with at plan time (`plan_skip_fade`), or `NO_SKIP_FADE_PENDING` when
    /// no plan is in flight. While `latch == source_generation.current()`
    /// the queue has ALREADY advanced for a skip whose audio transition is
    /// still building (locks released), so track-completion machinery must
    /// stand down — advancing again would double-advance the queue.
    /// Self-invalidating: every path out of the window either bumps the
    /// generation (the fire, the fallback's `set_source`, any competing
    /// source change) or closes the latch explicitly
    /// (`close_skip_fade_window` on the seq-abandon exit, whose superseding
    /// consume-drain Next only stops the engine), so a stale latch can never
    /// suppress a later completion.
    skip_fade_pending: Arc<AtomicU64>,
    /// M8 positive "Gap / Overlap Trim": milliseconds of silence to inject
    /// between the outgoing track's last sample and the next track at the
    /// NEXT decoder EOF, or 0. Per-transition, mirroring the M4 suppress-flag
    /// lifecycle: set by `store_prepared_decoder` (after its internal
    /// reset (`discard_next_track`)), cleared by `reset_next_track` (the invariant-3
    /// funnel every transition abandonment goes through), and consumed
    /// one-shot (`swap(0)`) by the decode loop's EOF branch
    /// (`inject_transition_gap`). Deliberately NOT cleared at
    /// `start_decoding_loop`: the finalize-time loop restart must preserve a
    /// gap staged by a mid-blend prep for the transition AFTER the promoted
    /// track.
    gap_offset_ms: Arc<AtomicU64>,
    /// Whether the server honours `timeOffset` on a transcode (its
    /// OpenSubsonic `transcodeOffset` extension): `seekable` reads it to seek
    /// a transcode nokkvi asked for by reopening, and the decode loop to
    /// resume one whose connection dropped (`resume_dropped_stream`). Off
    /// until the login's extension probe says so; every session builds a new
    /// engine, so a logout or another server starts without it.
    transcode_offset: Arc<AtomicBool>,
    /// Set by the decode loop when a requested transcode's connection
    /// dropped and resuming it gave up, so its song ends early; the UI tick
    /// takes it once (`take_stream_lost`).
    stream_lost: Arc<AtomicBool>,
    /// The verdict of [`ended_early`] on the decoder's end, stored by the
    /// decode loop just before `decoder_eof` and cleared where that is. The
    /// track's completion takes it (`take_cut_short`); it changes nothing
    /// about playback.
    cut_short: Arc<AtomicBool>,
    /// A seek to the song's end ended the track
    /// (`CustomAudioEngine::end_track_at`): its decoder sits at EOF and the
    /// completion is about to load the next song itself, so a gapless prep
    /// now would only race that load
    /// (`CustomAudioEngine::track_ended_by_seek`). Cleared by the next
    /// source, a promotion, a play from the start and the next seek that
    /// lands. The decode loop clears it too when it puts a resumed stream in
    /// the decoder's place: the song plays on then, and left set the flag
    /// would refuse every further seek to its end.
    track_ended_by_seek: Arc<AtomicBool>,
    /// The user's pause (`CustomAudioEngine::paused`), for the decode loop: a
    /// station that has filled its first seconds starts the output unless
    /// this is set. The renderer's own pause can't tell, as the loop pauses
    /// it while it fills. Set by `pause()` and at every start of the loop.
    user_paused: Arc<AtomicBool>,
}

/// Sentinel for `DecodeLoopChannels::skip_fade_pending`: no skip-fade plan
/// window is open. `u64::MAX` can never equal a real generation (the counter
/// starts at 0 and increments by 1 per user action).
const NO_SKIP_FADE_PENDING: u64 = u64::MAX;

/// The subset of `DecodeLoopChannels` cloned into one spawned decode task,
/// produced by `clone_for_decode_loop()`. Keeping the clone in one method
/// guarantees the task gets the SAME Arcs the engine and renderer hold — a
/// fresh `Arc::new(...)` here would lint clean yet silently break EOF/crossfade.
struct ClonedDecodeLoopChannels {
    source_generation: SourceGeneration,
    decoder_eof: Arc<AtomicBool>,
    stream_is_infinite: Arc<AtomicBool>,
    crossfade_duration_shared: Arc<AtomicU64>,
    live_bitrate: Arc<AtomicU32>,
    skip_fade_pending: Arc<AtomicU64>,
    gap_offset_ms: Arc<AtomicU64>,
    transcode_offset: Arc<AtomicBool>,
    stream_lost: Arc<AtomicBool>,
    cut_short: Arc<AtomicBool>,
    track_ended_by_seek: Arc<AtomicBool>,
    user_paused: Arc<AtomicBool>,
}

impl DecodeLoopChannels {
    fn new() -> Self {
        Self {
            source_generation: SourceGeneration::new(),
            decoder_eof: Arc::new(AtomicBool::new(false)),
            stream_is_infinite: Arc::new(AtomicBool::new(false)),
            crossfade_duration_shared: Arc::new(AtomicU64::new(DEFAULT_CROSSFADE_DURATION_MS)),
            live_bitrate: Arc::new(AtomicU32::new(0)),
            skip_fade_pending: Arc::new(AtomicU64::new(NO_SKIP_FADE_PENDING)),
            gap_offset_ms: Arc::new(AtomicU64::new(0)),
            transcode_offset: Arc::new(AtomicBool::new(false)),
            stream_lost: Arc::new(AtomicBool::new(false)),
            cut_short: Arc::new(AtomicBool::new(false)),
            track_ended_by_seek: Arc::new(AtomicBool::new(false)),
            user_paused: Arc::new(AtomicBool::new(false)),
        }
    }

    /// Clone the Arcs the primary decode loop captures. Identity-preserving by
    /// construction (`.clone()` on each Arc, never a new allocation).
    fn clone_for_decode_loop(&self) -> ClonedDecodeLoopChannels {
        ClonedDecodeLoopChannels {
            source_generation: self.source_generation.clone(),
            decoder_eof: self.decoder_eof.clone(),
            stream_is_infinite: self.stream_is_infinite.clone(),
            crossfade_duration_shared: self.crossfade_duration_shared.clone(),
            live_bitrate: self.live_bitrate.clone(),
            skip_fade_pending: self.skip_fade_pending.clone(),
            gap_offset_ms: self.gap_offset_ms.clone(),
            transcode_offset: self.transcode_offset.clone(),
            stream_lost: self.stream_lost.clone(),
            cut_short: self.cut_short.clone(),
            track_ended_by_seek: self.track_ended_by_seek.clone(),
            user_paused: self.user_paused.clone(),
        }
    }
}

/// Compute backpressure watermarks `(high, low)` in interleaved SAMPLES, scaled
/// to the stream's `frame_rate` (`sample_rate * channels`) so the cushion is a
/// constant TIME at any rate. Shared by the primary and crossfade decode loops.
/// `frame_rate == 0` (format not yet known) yields a non-triggering `high` so the
/// loop never backpressures before the first decoded buffer establishes the rate.
fn compute_watermarks(frame_rate: u32, crossfade_ms: u64) -> (usize, usize) {
    if frame_rate == 0 {
        return (usize::MAX, 0);
    }
    // Cushion in TIME. Base ~CUSHION_MS; for long crossfades grow it so the
    // outgoing stream keeps a fade-length decode lead — a faithful time port of
    // the legacy `max(BASE_HIGH, crossfade_ms/100 + 10)` buffer-unit formula
    // (crossover near ~11s), so realistic crossfades are unchanged.
    let crossfade_cushion_ms = if crossfade_ms > 0 {
        (crossfade_ms / 100 + 10) * CUSHION_MS / CUSHION_BASE_UNITS
    } else {
        0
    };
    let cushion_ms = CUSHION_MS.max(crossfade_cushion_ms);
    let high = samples_for_duration(frame_rate, cushion_ms);
    let low = high / BACKPRESSURE_RELEASE_DIVISOR as usize;
    (high, low)
}

/// Periodic stream-health observability for the primary decode loop.
/// Observability only — no control flow. Fires at most once every 5 s and
/// emits a debug line ONLY on anomaly (an underrun was recorded or at least
/// one empty/invalid buffer was seen since the last reset); silent ticks are
/// noise.
///
/// `last_heartbeat` and `empty_buffer_count` are SHARED with the decode loop
/// (the heartbeat clock is reused by the loop's 10 s liveness trace, and the
/// counter is incremented by the sibling empty-buffer branch), so both are
/// taken by `&mut`: this helper reads the heartbeat gate, then on fire resets
/// the counter to 0 and the heartbeat to now — exactly as the inlined block
/// did. Passing either by value would silently break heartbeat cadence and
/// latch the anomaly gate forever.
///
/// Takes the renderer's parking_lot mutex briefly to snapshot buffer/underrun
/// stats and drops the guard before logging — no `.await`, no lock held across
/// a suspension point.
fn log_stream_health(
    renderer: &PlMutex<AudioRenderer>,
    frame_rate: u32,
    crossfade_ms: u64,
    last_heartbeat: &mut std::time::Instant,
    empty_buffer_count: &mut u64,
) {
    if last_heartbeat.elapsed().as_secs() < 5 {
        return;
    }
    let guard = renderer.lock();
    let buffered = guard.buffer_count();
    let (ur_count, ur_peak, ur_total) = guard.underrun_stats();
    drop(guard);
    // Emit only on anomaly — silent ticks are noise.
    if ur_count > 0 || *empty_buffer_count > 0 {
        // Pure + cheap recompute (fires at most every 5s,
        // and only on anomaly).
        let (high_watermark, low_watermark) = compute_watermarks(frame_rate, crossfade_ms);
        let frame_rate_f = frame_rate.max(1) as f32;
        let sec_rem = buffered as f32 / frame_rate_f;
        let peak_ms = ur_peak as f32 * 1000.0 / frame_rate_f;
        tracing::debug!(
            "🔌 [STREAM HEALTH] Buffer: {} ({:.1}s) | Underruns: {} (peak {:.0}ms) | Silence: {} | EmptyBufs: {} | HW: {} LW: {}",
            buffered,
            sec_rem,
            ur_count,
            peak_ms,
            ur_total,
            *empty_buffer_count,
            high_watermark,
            low_watermark,
        );
    }
    *empty_buffer_count = 0;
    *last_heartbeat = std::time::Instant::now();
}

/// Radio jitter prebuffer step: on the initial (re)connect of an infinite
/// stream, keep the renderer paused until ~`RADIO_JITTER_PREBUFFER_MS` of audio
/// has accumulated, then start playback exactly once.
///
/// `radio_music_jitter_filled` is the SHARED latch the reconnect path resets to
/// `false`, so it is taken by `&mut`: the helper flips it `true` on fill, and a
/// later radio reconnect clears it to re-arm the prebuffer. Passing it by value
/// would desync the latch from the reset and leave a silent gap after a radio
/// reconnect.
///
/// Pause-continuously-until-full is preserved: this runs every decoded chunk
/// while the buffer is short of the target and re-issues `pause()` each time, so
/// a racing front-end `engine.play()` cannot unpause the stream prematurely —
/// there is no run-once guard or hoist short-circuiting that re-pause.
///
/// While `user_paused` holds, a full buffer starts nothing: the user's Play
/// starts a loop of its own, which finds the buffer full and starts it.
fn radio_jitter_prebuffer_step(
    renderer: &PlMutex<AudioRenderer>,
    frame_rate: u32,
    is_infinite: bool,
    user_paused: &AtomicBool,
    radio_music_jitter_filled: &mut bool,
) {
    // Radio jitter buffer: initial prebuffer only, then never pause.
    // SomaFM sends at exactly 1.0× realtime, so the buffer level
    // will hover near the consumption rate. Pausing playback to
    // re-buffer causes audible gaps — instead, let transient
    // underruns produce natural silence via try_pop().unwrap_or(0.0).
    if is_infinite && !*radio_music_jitter_filled {
        let buffered_samples = renderer.lock().buffer_count();
        let jitter_target = samples_for_duration(frame_rate, RADIO_JITTER_PREBUFFER_MS);
        if buffered_samples < jitter_target {
            // Enforce pause continuously until full. This prevents front-end
            // UI events (like `engine.play()`) from unpausing prematurely.
            renderer.lock().pause();
        } else {
            let mut renderer = renderer.lock();
            if user_paused.load(Ordering::Acquire) {
                return;
            }
            tracing::info!("📻 [DECODE LOOP] Pre-buffered 5+ seconds of radio, starting playback.");
            *radio_music_jitter_filled = true;
            renderer.start();
        }
    }
}

/// Outcome of the radio-reconnect loop, returned to the decode loop so the
/// caller owns the `continue 'decode_loop` / `break` control flow (the helper
/// stays a plain `async fn` with no labeled-break visibility).
///
/// None of them is a track's end, so none stores `decoder_eof`: a completion
/// would play the queue's next song after a station.
/// - `GaveUp`: the caller tells the engine
///   ([`CustomAudioEngine::on_station_lost`]), which stops.
/// - `Superseded`: a newer decode loop (user skip/stop) owns the source now,
///   and the caller must `break` without a word.
/// - `Reconnected` resumes the SAME decode loop: the caller resets the
///   stream-type / jitter latches and `continue 'decode_loop`s.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RadioReconnectOutcome {
    /// Re-init succeeded; resume decoding (caller re-arms latches + continues).
    Reconnected,
    /// A newer decode loop superseded this one.
    Superseded,
    /// Retries exhausted.
    GaveUp,
}

/// The wait before each attempt to reach a dropped station again. After the
/// last one it is given up on.
const STATION_RECONNECT_WAITS: &[std::time::Duration] = &[
    std::time::Duration::from_secs(2),
    std::time::Duration::from_secs(4),
    std::time::Duration::from_secs(8),
    std::time::Duration::from_secs(16),
    std::time::Duration::from_secs(16),
];

/// Radio reconnect loop: the infinite-stream EOF path (connection dropped /
/// server closed). Takes the live `decoder_guard` BY VALUE and drops it BEFORE
/// the first backoff sleep — holding the primary decoder lock across the sleep
/// would deadlock the UI tick (which reads position/duration via
/// `decoder.lock()`). The drop-before-sleep is therefore structural and cannot
/// be reordered by a future edit.
///
/// One attempt follows each of `waits`. Each iteration re-checks
/// `decode_gen.current() == my_gen` first and aborts (`Superseded`) if a user
/// skip/stop spawned a newer loop, BEFORE consuming a retry, and checks again
/// after the backoff, under the decoder lock, right before the
/// `reconnect_url` re-init.
async fn radio_reconnect_loop(
    decoder: &tokio::sync::Mutex<AudioDecoder>,
    decoder_guard: tokio::sync::MutexGuard<'_, AudioDecoder>,
    decode_gen: &DecodeLoopHandle,
    my_gen: u64,
    waits: &[std::time::Duration],
    reconnect_url: &str,
    output_format: &AudioFormat,
) -> RadioReconnectOutcome {
    tracing::warn!("📻 [DECODE LOOP] Radio stream dropped, attempting reconnect...");
    // The output was built in this format and keeps running in it. A decoder
    // that an earlier attempt closed has none: then it is the engine's.
    let output_format = match decoder_guard.format() {
        format if format.is_valid() => format.clone(),
        _ => output_format.clone(),
    };
    // CRITICAL: Drop decoder_guard BEFORE sleeping!
    // Holding this lock during the backoff would deadlock the UI tick
    // (which reads position/duration via decoder.lock()).
    drop(decoder_guard);

    let mut retry_count = 0;

    loop {
        // Abort reconnect if source changed (user skipped/stopped)
        if decode_gen.current() != my_gen {
            tracing::debug!("📻 [RECONNECT] Aborted — generation superseded");
            return RadioReconnectOutcome::Superseded;
        }
        let Some(&backoff) = waits.get(retry_count) else {
            tracing::error!(
                "📻 [RECONNECT] Failed after {} attempts, giving up",
                waits.len()
            );
            return RadioReconnectOutcome::GaveUp;
        };
        retry_count += 1;
        tracing::debug!(
            "📻 [RECONNECT] Attempt {}/{} in {:?}",
            retry_count,
            waits.len(),
            backoff
        );
        tokio::time::sleep(backoff).await;

        // Re-acquire decoder lock for re-init. The decoder is at EOF (or
        // closed by a failed attempt), so `init` reopens the same URL.
        let mut dec = decoder.lock().await;
        // Check AGAIN after the backoff and the lock wait, right before the
        // network I/O: a skip/stop during the sleep owns the source now, and
        // a re-init would reconnect the old station in the background.
        if decode_gen.current() != my_gen {
            drop(dec);
            tracing::debug!("📻 [RECONNECT] Aborted after backoff — generation superseded");
            return RadioReconnectOutcome::Superseded;
        }
        match dec.init(reconnect_url).await {
            Ok(()) => {
                dec.keep_output_format(&output_format);
                tracing::info!("📻 [RECONNECT] Success!");
                drop(dec);
                return RadioReconnectOutcome::Reconnected;
            }
            Err(e) => {
                tracing::debug!("📻 [RECONNECT] Failed: {}", e);
                drop(dec);
                // Continue retry loop
            }
        }
    }
}

/// How many times the decode loop opens a requested transcode again after its
/// connection dropped mid-song before it lets the song end there
/// ([`resume_dropped_stream`]).
const STREAM_RESUME_ATTEMPTS: u32 = 3;

/// The wait before each resume attempt (ms), by attempt: none for the first
/// (the ring still holds about a second of audio), then longer, so a server
/// or proxy that drops every stream is asked at most a few times, seconds
/// apart, before the song ends.
const STREAM_RESUME_BACKOFF_MS: [u64; STREAM_RESUME_ATTEMPTS as usize] = [0, 500, 1_500];

/// A resumed stream that played this much audio before it dropped again
/// earns its attempts back: an occasional drop on a long song never runs
/// them out, while a stream dropped every few seconds does.
const STREAM_RESUME_REFILL_MS: u64 = 30_000;

/// A stream dropped this near the song's end (or past it) is at its end:
/// nothing is left worth a new transcode.
const STREAM_RESUME_END_SLACK_MS: u64 = 2_000;

/// A requested transcode whose connection dropped short of the song's end,
/// and where to resume it ([`dropped_stream`]).
struct DroppedStream {
    /// Where in the song its decoded audio stopped (ms).
    at_ms: u64,
    /// Its track's URL and what was said of it.
    hints: ReopenHints,
    /// Resume attempts already spent on the track.
    attempts_used: u32,
}

/// Whether `decoder`, at the end of its stream, was a requested transcode
/// (`format` in its URL: one the server forced on its own is never reopened
/// by nokkvi) on a server that honours `timeOffset`, read once through, whose
/// body ended in an error ([`AudioDecoder::was_cut`]: a clean end of stream
/// is the song's end however early) more than
/// [`STREAM_RESUME_END_SLACK_MS`] short of the whole song's length.
fn dropped_stream(decoder: &AudioDecoder, transcode_offset: bool) -> Option<DroppedStream> {
    if !transcode_offset
        || decoder.delivery() != StreamDelivery::Unsized
        || !decoder.was_cut()
        || !crate::utils::artwork_url::requests_transcode(decoder.url())
    {
        return None;
    }
    let at_ms = decoder.stream_end_ms();
    let whole_ms = decoder.duration();
    if whole_ms == 0 || at_ms.saturating_add(STREAM_RESUME_END_SLACK_MS) >= whole_ms {
        return None;
    }
    let attempts_used = if decoder.decoded_ms() >= STREAM_RESUME_REFILL_MS {
        0
    } else {
        decoder.resume_attempts_used()
    };
    Some(DroppedStream {
        at_ms,
        hints: decoder.reopen_hints(),
        attempts_used,
    })
}

/// What [`resume_dropped_stream`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ResumeOutcome {
    /// The new stream replaced the dropped one; the loop decodes on.
    Resumed,
    /// A newer decode loop owns the source: exit WITHOUT storing EOF.
    Superseded,
    /// The attempts ran out (or the answer can't continue the stream): the
    /// caller takes the end-of-stream path, as at any end.
    GaveUp,
}

/// Open a dropped requested transcode again where its audio stopped: the
/// track's own URL at that whole second, the rest dropped through the
/// preroll, so playback continues with nothing repeated or skipped (the
/// renderer's clock counts on from the samples it has). Up to the attempts
/// left ([`STREAM_RESUME_ATTEMPTS`]), each after its wait
/// ([`STREAM_RESUME_BACKOFF_MS`]), with no decoder lock held across a wait or
/// an open (a seek or a track change supersedes the loop meanwhile, and the
/// new stream is then dropped). The dropped decoder stays in place, at its
/// end, until a new one is open, so giving up leaves the end-of-stream path
/// exactly as it was. An answer in another format can't continue the ring
/// and ends the attempts. The song goes on, so `ended_by_seek` is cleared,
/// before the decoder's lock is let go: a seek that ends the song needs that
/// lock before it sets the flag.
async fn resume_dropped_stream(
    decoder: &tokio::sync::Mutex<AudioDecoder>,
    dropped: DroppedStream,
    format: &AudioFormat,
    decode_gen: &DecodeLoopHandle,
    my_gen: u64,
    ended_by_seek: &AtomicBool,
) -> ResumeOutcome {
    warn!(
        "📡 [DECODE LOOP] The transcode's connection dropped at {} ms of {} — resuming there",
        dropped.at_ms,
        redact_subsonic_url(dropped.hints.url())
    );
    for attempt in dropped.attempts_used..STREAM_RESUME_ATTEMPTS {
        let wait = STREAM_RESUME_BACKOFF_MS[attempt as usize];
        if wait > 0 {
            tokio::time::sleep(std::time::Duration::from_millis(wait)).await;
        }
        if decode_gen.current() != my_gen {
            return ResumeOutcome::Superseded;
        }
        let mut resumed = match dropped
            .hints
            .open_within(dropped.at_ms, REOPEN_ANSWER_TIMEOUT)
            .await
        {
            Ok(resumed) => resumed,
            Err(e) => {
                warn!(
                    "📡 [DECODE LOOP] Resume {}/{} failed: {e:#}",
                    attempt + 1,
                    STREAM_RESUME_ATTEMPTS
                );
                continue;
            }
        };
        if resumed.format() != format {
            warn!(
                "📡 [DECODE LOOP] The resumed stream is {:?}, not {:?}; the song ends here",
                resumed.format(),
                format
            );
            return ResumeOutcome::GaveUp;
        }
        resumed.set_resume_attempts_used(attempt + 1);
        let mut guard = decoder.lock().await;
        if decode_gen.current() != my_gen {
            return ResumeOutcome::Superseded;
        }
        *guard = resumed;
        ended_by_seek.store(false, Ordering::Release);
        info!(
            "📡 [DECODE LOOP] Resumed at {} ms (attempt {}/{})",
            dropped.at_ms,
            attempt + 1,
            STREAM_RESUME_ATTEMPTS
        );
        return ResumeOutcome::Resumed;
    }
    warn!(
        "📡 [DECODE LOOP] Gave up resuming after {STREAM_RESUME_ATTEMPTS} attempts; the song ends \
         at {} ms",
        dropped.at_ms
    );
    ResumeOutcome::GaveUp
}

/// What a decode loop should do this iteration about ring-buffer backpressure.
/// Mirrors the renderer's `RebufferAction` pattern.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BackpressureAction {
    /// Ring is above the high watermark (or still draining toward the low
    /// watermark): sleep this long, then re-check. The caller owns the actual
    /// `sleep().await` + `continue` so the helper stays sync and lock-free.
    Sleep(std::time::Duration),
    /// Not backpressured (or just released): go decode a chunk.
    Proceed,
}

/// Shared dual-watermark backpressure step for the primary and crossfade
/// decode loops. Computes the time-based watermarks (`compute_watermarks`),
/// flips the caller's `backpressure_active` latch, and returns the action.
///
/// Synchronous, takes NO locks, never awaits: the caller snapshots
/// `buffer_count` with the renderer lock already dropped, then performs the
/// returned sleep itself.
///
/// `is_infinite` MUST be `false` for the crossfade loop (incoming crossfade
/// tracks are always finite). Radio (`is_infinite == true`) NEVER backpressures:
/// radio streams send data precisely at 1x speed, and sleeping the decode task
/// would neglect the raw TCP socket — the resulting TCP zero window makes
/// Icecast drop the connection with 1-2 second reconnect delays. Symphonia must
/// read the Icecast stream continuously to maintain network stability. Since
/// the latch can then never engage for radio, the OFF/hold branches are
/// unreachable there.
fn backpressure_step(
    label: &'static str,
    buffer_count: usize,
    frame_rate: u32,
    crossfade_ms: u64,
    is_infinite: bool,
    backpressure_active: &mut bool,
) -> BackpressureAction {
    let (high_watermark, low_watermark) = compute_watermarks(frame_rate, crossfade_ms);
    if buffer_count >= high_watermark && !is_infinite {
        if !*backpressure_active {
            tracing::trace!(
                "⏸️ [{label}] Backpressure ON: buffer count {buffer_count} >= {high_watermark} (high watermark, cf={crossfade_ms}ms)"
            );
            *backpressure_active = true;
        }
        // Sleep longer while waiting for buffers to drain
        BackpressureAction::Sleep(std::time::Duration::from_millis(100))
    } else if *backpressure_active && buffer_count <= low_watermark {
        tracing::trace!(
            "▶️ [{label}] Backpressure OFF: buffer count {buffer_count} <= {low_watermark} (low watermark)"
        );
        *backpressure_active = false;
        BackpressureAction::Proceed
    } else if *backpressure_active {
        // Still in backpressure mode, waiting for low_watermark
        BackpressureAction::Sleep(std::time::Duration::from_millis(50))
    } else {
        BackpressureAction::Proceed
    }
}

/// The inline gapless swap stands down when a crossfade is armed OR active, so
/// the renderer's position-based crossfade trigger owns the transition. This
/// decouples the decoded-cushion size (BASE_HIGH / decode_lead) from the
/// crossfade lead — without the gate, a cushion >= the crossfade duration would
/// let the EOF gapless swap win the race and strand a phantom (dead-air)
/// crossfade. BOTH predicates are required: render_tick flips Armed->Active
/// synchronously while the engine clears the prepared slot asynchronously, so a
/// gate on `armed` alone leaves a window where `armed==false` but the slot is
/// still prepared.
fn should_attempt_gapless_swap(
    renderer_crossfade_armed: bool,
    renderer_crossfade_active: bool,
) -> bool {
    !renderer_crossfade_armed && !renderer_crossfade_active
}

/// Outcome of an inline EOF gapless-swap attempt (`try_gapless_swap`). Each
/// variant is one of its mutually-exclusive exit paths; the caller branches on
/// them so each path's side effects stay explicit.
///
/// Only `Swapped` actually advanced to the next track. The caller MUST clear its
/// loop-local `backpressure_active` latch on `Swapped` ONLY (the new track's
/// freshly-emptied ring would otherwise inherit a stale "backpressured" latch and
/// take an unwarranted sleep before the next decode). Every other variant left
/// the primary decoder untouched and put any taken decoder BACK in the slot, so
/// the caller falls through to the EOF-signal path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GaplessSwapOutcome {
    /// The next decoder was installed as the primary decoder: source generation
    /// bumped (`bump_for_gapless`, the SOLE decode-loop bump), the slot cleared,
    /// transition info populated, and the completion callback fired. The caller
    /// clears `backpressure_active` and `continue`s the decode loop with no gap.
    Swapped,
    /// Nothing was staged (`!slot.is_prepared()`) — no swap possible.
    NotPrepared,
    /// The staged decoder's format didn't match the live stream's: the
    /// decoder was put BACK in the slot for a later retry / the renderer's
    /// crossfade trigger.
    FormatMismatch,
    /// The live stream can't play the staged track by switching its gain:
    /// AGC switches on, off or retargets, or the bit-perfect mode changed
    /// since the stream was built (`AudioRenderer::gapless_swap_allowed`).
    /// The track was put BACK so the end-of-track path
    /// (`load_prepared_track`) gives it a stream of its own.
    NeedsOwnStream,
    /// A crossfade is armed or active, so the renderer's position-based trigger
    /// owns the transition: the staged decoder was put BACK so that trigger can
    /// take it.
    CrossfadeActive,
    /// A planned manual skip-crossfade's build window is open (M7,
    /// `plan_skip_fade`): the queue cursor has ALREADY advanced for the skip,
    /// so an inline swap here would play the wrong track and its completion
    /// callback would advance the cursor a second time. The staged decoder
    /// was put BACK; the skip's fire (or its hard fallback) owns the
    /// transition.
    SkipFadePlanPending,
    /// The slot claimed `prepared` but its decoder was missing — the stale
    /// `prepared` flag was cleared.
    DecoderMissing,
    /// This decode loop was superseded (a source change, seek, finalize or
    /// resume), or a user action moved the source generation (a skip plan),
    /// during the awaits before the swap could land: whatever did owns the
    /// decoder, so nothing was installed, bumped or reported. Caught before
    /// the take, the track stays in the slot; caught after it (while waiting
    /// for the decoder), the track is dropped, since a stop or the skip
    /// plan's reset may already have cleared the slot it came from.
    Superseded,
}

/// Inline EOF gapless swap: when the primary decoder hits EOF on a finite
/// stream, try to swap the prepared next-track decoder straight into the primary
/// slot so the decode loop continues with NO gap. Extracted verbatim from the
/// decode loop; see `GaplessSwapOutcome` for its exit paths.
///
/// Lock discipline (preserved exactly): the caller has ALREADY dropped the
/// primary `decoder_guard` and passes `current_format` (snapshotted from it) by
/// value. This function then takes the `gapless` slot lock (OUTER) and, while
/// holding it, briefly takes the sync `renderer` lock (INNER) for the swap-allow
/// / crossfade-state read — slot-outer / renderer-inner nesting. On the success
/// path it drops the slot lock BEFORE locking the primary `decoder`, then bumps
/// `source_generation` (the SOLE decode-loop bump, made with the decoder install
/// under the decoder lock and BEFORE the renderer position reset), resets the
/// renderer, stores the
/// transition info stamped with that generation, and fires the completion
/// callback. The `renderer` lock is a `parking_lot` (sync) mutex and is always
/// scoped + dropped before any `.await`.
///
/// The swap lands only from the live decode loop (`decode_gen` still at
/// `my_gen`, checked under the slot lock and again under the decoder lock
/// right before the install) and only while the source generation is where it
/// read it under the slot lock (the bump is a compare-and-swap from there,
/// made with the install under the decoder lock): a loop superseded during
/// the awaits since its last check would otherwise write into a decoder a
/// newer path owns, and a bump past a skip plan's generation would close the
/// plan's window and leave its fire stale.
#[expect(
    clippy::too_many_arguments,
    reason = "called from the decode-loop task, which holds clones of these engine fields rather than the engine"
)]
async fn try_gapless_swap(
    decoder: &tokio::sync::Mutex<AudioDecoder>,
    renderer: &PlMutex<AudioRenderer>,
    gapless: &tokio::sync::Mutex<GaplessSlot>,
    gapless_info: &tokio::sync::Mutex<Option<GaplessTransitionInfo>>,
    source_generation: &SourceGeneration,
    completion_callback: &Option<CompletionCallback>,
    current_format: &AudioFormat,
    skip_fade_pending: &Arc<AtomicU64>,
    decode_gen: &DecodeLoopHandle,
    my_gen: u64,
    cut_short: bool,
) -> GaplessSwapOutcome {
    let mut slot = gapless.lock().await;
    // The loop's last generation check came before the gap injection and
    // this lock, both awaits: a source change, seek, finalize or resume may
    // have superseded it since. Whatever did owns the decoder now.
    if decode_gen.current() != my_gen {
        drop(slot);
        tracing::debug!("🔀 [DECODE LOOP] Superseded before the gapless swap — standing down");
        return GaplessSwapOutcome::Superseded;
    }
    // The source generation this swap acts on: the skip-window check below
    // reads it, and the bump only moves it from here (a user action that
    // moves it first wins).
    let seen = source_generation.current();
    if !slot.is_prepared() {
        drop(slot);
        GaplessSwapOutcome::NotPrepared
    } else if let Some(next) = slot.take_prepared() {
        // Hold the slot lock through the format check + ownership
        // transition so the take and any put-back are atomic.
        let next_fmt = next.decoder.format().clone();
        let formats_match = current_format.is_valid()
            && next_fmt.is_valid()
            && current_format.sample_rate() == next_fmt.sample_rate()
            && current_format.channel_count() == next_fmt.channel_count();
        // A different static gain is switched on the live stream at
        // the join (`adopt_gapless_replay_gain` below); only an AGC or
        // bit-perfect change needs the next track built a new stream.
        let (rg_allows_swap, cf_armed, cf_active) = {
            let r = renderer.lock();
            (
                r.gapless_swap_allowed(next.replay_gain.as_ref()),
                r.is_crossfade_armed(),
                r.is_crossfade_active(),
            )
        };

        // M7: a planned manual skip's build window is open (latch matches
        // the live generation) — the queue cursor ALREADY advanced for the
        // skip, so swapping here would audibly play the wrong track and the
        // completion callback below would advance the cursor a second time.
        // Stand down; the skip's fire (or its hard fallback) owns the
        // transition. Checked FIRST so the put-back happens before any
        // side effects.
        if skip_fade_pending.load(Ordering::Acquire) == seen {
            tracing::debug!(
                "🔀 [DECODE LOOP] Skip-fade plan pending — standing down (the skip owns the transition)"
            );
            slot.put_back(next);
            drop(slot);
            return GaplessSwapOutcome::SkipFadePlanPending;
        }

        // Crossfade owns the transition: when a crossfade is
        // armed or active, the inline gapless swap stands down
        // (should_attempt_gapless_swap) so the renderer's
        // position-based trigger fires the configured fade. This
        // decouples the decoded cushion (BASE_HIGH=120, ~1.1s)
        // from the crossfade lead; reverting the gate would let a
        // cushion >= the crossfade duration re-strand a phantom
        // crossfade (the dead-air bug).
        if formats_match && rg_allows_swap && should_attempt_gapless_swap(cf_armed, cf_active) {
            drop(slot); // release before locking decoder + renderer
            let PreparedTrack {
                decoder: next_dec,
                source: next_source_url,
                replay_gain: next_replay_gain,
            } = next;
            let next_duration = next_dec.duration();
            let next_stream = StreamFacts::of(&next_dec);

            // Swap into primary decoder, unless the loop was superseded while
            // waiting for it (a seek holds it) or a user action moved the
            // source generation since `seen` (a skip plan supersedes no
            // loop). The bump (stale-callback detection; the transition info
            // carries it) and the install happen together under the decoder
            // lock. The track is dropped on a stand-down, not put back: a stop
            // or the skip plan's reset may have cleared the slot meanwhile.
            let swap_generation = {
                let mut primary = decoder.lock().await;
                let bumped = if decode_gen.current() == my_gen {
                    source_generation.bump_for_gapless(seen)
                } else {
                    None
                };
                let Some(swap_generation) = bumped else {
                    drop(primary);
                    tracing::debug!(
                        "🔀 [DECODE LOOP] Superseded during the gapless swap — dropping the prepared track"
                    );
                    return GaplessSwapOutcome::Superseded;
                };
                *primary = next_dec;
                swap_generation
            };

            // Reset renderer position for the new track (from its first
            // sample, the next one written: the outgoing's tail still in
            // the ring plays first), record its own tags as "current" and
            // switch the kept stream to its gain from that sample.
            {
                let mut r = renderer.lock();
                r.reset_position_at_join();
                r.reset_finished_called();
                r.adopt_gapless_replay_gain(next_replay_gain.clone());
            }

            // Store transition info for the engine to pick up
            {
                let mut info = gapless_info.lock().await;
                *info = Some(GaplessTransitionInfo {
                    source: next_source_url,
                    duration: next_duration,
                    format: next_fmt,
                    stream: next_stream,
                    replay_gain: next_replay_gain,
                    generation: swap_generation,
                });
            }

            // Fire completion callback so the UI updates
            // (queue advances, track info refreshes)
            if let Some(cb) = completion_callback {
                cb(TrackCompletion::Advanced {
                    generation: swap_generation,
                    cut_short,
                });
            }

            tracing::info!("🎵 [DECODE LOOP] Gapless transition — continuing decode loop");
            GaplessSwapOutcome::Swapped
        } else {
            let outcome = if !should_attempt_gapless_swap(cf_armed, cf_active) {
                tracing::debug!(
                    "🔀 [DECODE LOOP] Crossfade armed/active — deferring transition to the renderer trigger (skipping inline gapless)"
                );
                GaplessSwapOutcome::CrossfadeActive
            } else if !formats_match {
                tracing::debug!(
                    "🔄 [DECODE LOOP] Format mismatch for gapless: {:?} → {:?}",
                    current_format,
                    next_fmt
                );
                GaplessSwapOutcome::FormatMismatch
            } else {
                tracing::debug!(
                    "🔄 [DECODE LOOP] Normalization can't follow on this stream (AGC or bit-perfect change) — no inline gapless swap; the next track gets its own stream"
                );
                GaplessSwapOutcome::NeedsOwnStream
            };
            // Put the track back so a future swap can retry, the
            // renderer's crossfade trigger can take it, or the
            // end-of-track load can.
            slot.put_back(next);
            drop(slot);
            outcome
        }
    } else {
        // Slot said prepared but decoder was missing — clear.
        slot.prepared = false;
        drop(slot);
        GaplessSwapOutcome::DecoderMissing
    }
}

/// The decode-loop state [`inject_transition_gap`] reads, by name.
/// `gap_offset_ms` and `skip_fade_pending` are both `&Arc<AtomicU64>`, and
/// swapping them would read the idle skip latch (`NO_SKIP_FADE_PENDING`) as a
/// gap length, so they never travel as positional arguments.
struct TransitionGap<'a> {
    renderer: &'a PlMutex<AudioRenderer>,
    /// The pending per-transition gap (ms), consumed one-shot.
    gap_offset_ms: &'a Arc<AtomicU64>,
    /// The skip-fade plan window latch; equal to the live generation while open.
    skip_fade_pending: &'a Arc<AtomicU64>,
    source_generation: &'a SourceGeneration,
    decode_gen: &'a DecodeLoopHandle,
    my_gen: u64,
    frame_rate: u32,
    consumed_notify: &'a Arc<Notify>,
}

/// M8 positive "Gap / Overlap Trim": at the outgoing decoder's EOF, write the
/// pending per-transition gap into the primary ring as silence, so exactly
/// `gap_offset_ms` of quiet sits between the outgoing's last sample and
/// whatever follows (the inline gapless swap's first samples, or — when no
/// swap happens — the ring simply drains `gap` ms later, delaying the
/// completion gate and the fresh load by the same amount).
///
/// One-shot: the pending value is consumed (`swap(0)`) whether or not the
/// injection proceeds — the transition it described is being resolved right
/// now either way. Stands down (after consuming) when:
/// - the renderer crossfade is armed/active: the blend owns this transition
///   (a crossfade and a gap are mutually exclusive; the crossfade wins), or
/// - a manual skip-fade plan window is open (the skip owns the transition), or
/// - the format is unknown (`frame_rate == 0` — nothing was ever decoded).
///
/// Lock discipline: brief renderer locks only (state read, chunked
/// `write_samples`), dropped before every await; the write-retry wait mirrors
/// the decode loop's `consumed_notify` pattern and re-checks the loop
/// generation so a superseding action aborts the injection mid-way.
async fn inject_transition_gap(gap: TransitionGap<'_>) {
    let TransitionGap {
        renderer,
        gap_offset_ms,
        skip_fade_pending,
        source_generation,
        decode_gen,
        my_gen,
        frame_rate,
        consumed_notify,
    } = gap;
    // One-shot consume FIRST: whichever way this EOF resolves, the pending
    // value described exactly this transition.
    let gap_ms = gap_offset_ms.swap(0, Ordering::AcqRel);
    if gap_ms == 0 || frame_rate == 0 {
        return;
    }
    if skip_fade_pending.load(Ordering::Acquire) == source_generation.current() {
        debug!("⏸️ [DECODE LOOP] Gap offset stands down — skip-fade plan window open");
        return;
    }
    let (cf_armed, cf_active) = {
        let r = renderer.lock();
        (r.is_crossfade_armed(), r.is_crossfade_active())
    };
    if cf_armed || cf_active {
        debug!("⏸️ [DECODE LOOP] Gap offset stands down — crossfade owns this transition");
        return;
    }

    let total = samples_for_duration(frame_rate, gap_ms);
    debug!(
        "⏸️ [DECODE LOOP] Injecting {}ms transition gap ({} silence samples)",
        gap_ms, total
    );
    // Chunked writes with the decode loop's own write-retry shape: wait on
    // consumed_notify (bounded) when the ring is full, abort if superseded.
    const GAP_CHUNK: usize = 3_360; // whole frames at 1 to 8 channels
    let zeros = [0.0f32; GAP_CHUNK];
    let mut remaining = total;
    while remaining > 0 {
        if decode_gen.current() != my_gen {
            debug!("⏸️ [DECODE LOOP] Gap injection superseded — aborting");
            return;
        }
        let n = remaining.min(GAP_CHUNK);
        let written = {
            let mut renderer_guard = renderer.lock();
            renderer_guard.write_samples(&zeros[..n])
        };
        remaining -= written;
        if written < n {
            #[expect(
                clippy::let_underscore_must_use,
                reason = "the timeout elapsing is the paused-ring wake-up, not an error"
            )]
            let _ = tokio::time::timeout(WRITE_RETRY_WAIT, consumed_notify.notified()).await;
        }
    }
}

/// Thread-safe slot holding an optional metadata string (the live ICY title)
/// with a non-blocking reset (B11 fix — `reset` must never block the audio
/// hot path). The decoder's IcyMetadataReader callback writes through the
/// cloned `Arc` ([`Self::clone_arc`]) on its own thread.
pub(super) struct LiveStringSlot {
    inner: Arc<std::sync::RwLock<Option<String>>>,
}

impl LiveStringSlot {
    pub(super) fn new() -> Self {
        Self {
            inner: Arc::new(std::sync::RwLock::new(None)),
        }
    }

    /// Clone the inner `Arc` handle. Used to pass the slot into the decoder's
    /// IcyMetadataReader callback, which writes through the cloned Arc on its
    /// own thread.
    pub(super) fn clone_arc(&self) -> Arc<std::sync::RwLock<Option<String>>> {
        self.inner.clone()
    }

    /// Non-blocking reset. Used on the audio hot path (`set_source`) — drops
    /// the write attempt silently if a reader/writer is mid-flight rather
    /// than stalling. B11 fix encoded structurally.
    pub(super) fn reset(&self) {
        if let Ok(mut guard) = self.inner.try_write() {
            *guard = None;
        }
    }

    /// Clone-on-read getter. Returns `None` on poisoned lock (same semantics
    /// as the prior bare `.read().ok().and_then(...)` pattern).
    pub(super) fn get(&self) -> Option<String> {
        self.inner.read().ok().and_then(|guard| guard.clone())
    }
}

/// Which of the engine's tracks the queue names. Once a skip or click has
/// advanced the queue cursor, the engine's own source is still the outgoing
/// until the target is promoted, so what the UI reports alongside the
/// queue's current song comes from the target.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum QueueTrack {
    /// A skip's decoder is still building: nothing is known of it yet.
    Building,
    /// A skip blend is live: its incoming, as the fire recorded it.
    SkipTarget,
    /// The now-playing track.
    NowPlaying,
}

/// Custom audio engine - main orchestrator
pub struct CustomAudioEngine {
    source: String,
    playing: bool,
    paused: bool,
    position: u64, // milliseconds
    duration: u64, // milliseconds
    /// The now-playing track's stream, recorded with `duration` whenever a
    /// decoder becomes the now-playing one (a fresh `play()` and its
    /// Stop-then-Play reopen, the three promotions, a seek's reopen);
    /// `set_source` clears it. A `Sized` track from the song's start seeks
    /// within its bytes, a transcode nokkvi asked for by reopening at an
    /// offset; `seek` refuses the others, and the UI and MPRIS read
    /// [`Self::seekable`]. The UI also reads its codec and answer length
    /// ([`Self::queue_track_stream`]).
    stream: StreamFacts,
    volume: f64, // 0.0-1.0

    // Decoder
    decoder: Arc<tokio::sync::Mutex<AudioDecoder>>,

    // Format tracking for gapless
    current_format: AudioFormat,
    next_format: AudioFormat,

    // Next track source
    next_source: String,

    /// One-shot start offset (ms) consumed by `play()`'s fresh-start branch.
    /// Armed when a pulled server queue is staged on a paused/stopped engine
    /// (`PlaybackController::cue_pulled_queue`) so the next Play resumes
    /// mid-song at the server-saved position — the decoder seeks BEFORE the
    /// renderer starts, so no position-0 audio is ever rendered. Also armed
    /// when a skip lands its target by a load instead of a blend, from
    /// [`Self::take_deferred_skip_seek`]. Cleared by `set_source` (any new
    /// load intent invalidates a stale offset).
    pending_start_ms: Option<u64>,

    /// A seek made while a planned skip's decoder was building (the
    /// `skip_fade_pending` window), aimed at the skip target. Recorded by
    /// `seek`, which leaves the outgoing untouched, and consumed once the
    /// target lands: [`Self::apply_deferred_skip_seek`] after a fire,
    /// [`Self::take_deferred_skip_seek`] for a fallback load. Keyed by the
    /// plan's generation, so a superseded or abandoned plan never applies it.
    deferred_skip_seek: Option<DeferredSkipSeek>,

    /// Counts the invalidations of the next-track slot: every
    /// [`Self::reset_next_track`] bumps it (queue edits, mode toggles, the
    /// transition-shaping settings, stop, which a `set_source` on a playing
    /// or paused engine runs too, and skip plans), and so does a seek back
    /// from the song's end ([`Self::leave_seeked_end`]).
    /// A store replacing one prep with another does not. Two readers:
    /// - a gapless prep snapshots it before it peeks the queue and stores
    ///   only if it is unchanged ([`Self::store_prepared_decoder_if_current`]),
    ///   so a build that outlived a queue edit can't install the old next
    ///   track;
    /// - the UI tick reports it, and the UI reopens its once-per-track prep
    ///   latch when it moves, so a reset after the prep gets a new one.
    next_track_epoch: u64,

    // Renderer
    renderer: Arc<PlMutex<AudioRenderer>>,

    // State
    state: PlaybackState,

    // Decoding loop cancellation: each spawned loop captures the current
    // generation at spawn time and exits when the generation no longer matches.
    // This prevents the old loop from continuing when a new loop starts.
    decode_loop: DecodeLoopHandle,

    // Gapless preloading state — bundles `decoder`, `source`, `prepared`
    // under one tokio mutex so the lock order across the decode loop,
    // engine async path, and crossfade cancel is enforced structurally.
    gapless: Arc<tokio::sync::Mutex<GaplessSlot>>,

    // Completion callback: called when a track change reaches the queue's
    // side (see `TrackCompletion`).
    completion_callback: Option<CompletionCallback>,

    // Seeking flag - prevents EOF detection during seek
    seeking: Arc<AtomicBool>,

    // Live sample rate from decoder (updated when format is set, atomic for threading consistency)
    live_sample_rate: Arc<AtomicU32>,

    // Dedicated render thread (decoupled from iced event loop)
    render_thread: Option<std::thread::JoinHandle<()>>,
    render_running: Arc<AtomicBool>,

    /// Lock-free channels the decode loop reads/writes, with the renderer-shared
    /// subset (`source_generation` / `decoder_eof` / `stream_is_infinite`)
    /// installed into the renderer by `set_engine_link`. See `DecodeLoopChannels`.
    channels: DecodeLoopChannels,

    // ---- Crossfade state ----
    /// Engine-side crossfade cluster: live phase + config (enabled / duration /
    /// bit-perfect mirror) + the `crossfade_eligible` / `is_crossfade_live`
    /// predicates. See [`CrossfadeCoordinator`].
    crossfade: CrossfadeCoordinator,
    /// Transport-fade settings mirror (M5): pause/stop ramp enables +
    /// durations. See [`FadeCoordinator`].
    fade: FadeCoordinator,
    /// Set by `finalize_crossfade_engine` so the completion path can label the
    /// "Now Playing" log line `crossfade` vs `gapless` (both reach the engine
    /// "already playing" branch). Read-and-reset via
    /// `take_last_transition_was_crossfade`.
    last_transition_was_crossfade: bool,

    // ---- Gapless transition state ----
    /// Transition info written by the decode loop, consumed by the engine.
    gapless_transition_info: Arc<tokio::sync::Mutex<Option<GaplessTransitionInfo>>>,
    /// The source generation the last `set_source` moved to. A gapless
    /// transition stamped below it describes a decoder that source change
    /// replaced (its info reached the slot after `set_source` retired it).
    source_change_generation: u64,
    /// The source generation the last user action that re-pointed the queue
    /// moved to: a new source (`set_source`) or a planned skip fade
    /// (`plan_skip_fade`). A completion stamped below it was overtaken
    /// ([`Self::completion_stands`]). A seek's own bumps leave it alone: they
    /// drop render-thread signals, never a completion.
    takeover_generation: u64,
    /// [`Self::stop`] calls so far (see [`TrackCompletion::Ended`]).
    stops: u64,

    /// Raw ICY-metadata parsed by IcyMetadataReader
    live_icy_metadata: LiveStringSlot,

    /// A relative seek waiting out [`SEEK_SETTLE`] ([`Self::defer_seek`]).
    settling_seek: Option<SettlingSeek>,

    /// A seek's reopen that is out with the server, opened with the engine
    /// lock released ([`ReopenTicket`]). Cleared wherever a settling seek
    /// is: by the next seek, a track change, a stop.
    reopening: Option<Reopening>,
    /// The last [`ReopenTicket`]'s serial.
    reopen_serial: u64,
    /// Where and when a seek's reopen last landed: a repeat of that seek
    /// right behind it is skipped ([`REPEAT_SEEK_WINDOW`]).
    landed_reopen: Option<LandedReopen>,

    /// Why the last seek that reopened the stream failed (a busy server, the
    /// network), for the UI tick to show once ([`Self::take_seek_failure`]).
    /// The old stream played on.
    seek_failure: Option<SeekFailure>,

    /// The station that played was given up on, for the UI tick to say once
    /// ([`Self::take_station_lost`]).
    station_lost: bool,

    /// The waits before a dropped station's attempts
    /// ([`STATION_RECONNECT_WAITS`]; a test shortens them).
    station_reconnect_waits: &'static [std::time::Duration],

    /// How long a seek's reopen waits for its answer
    /// ([`REOPEN_ANSWER_TIMEOUT`]; a test shortens it).
    reopen_answer_timeout: std::time::Duration,
}

impl CustomAudioEngine {
    pub fn new() -> Self {
        let live_icy_metadata = LiveStringSlot::new();
        Self {
            source: String::new(),
            playing: false,
            paused: false,
            position: 0,
            duration: 0,
            stream: StreamFacts::default(),
            volume: 1.0,
            decoder: Arc::new(tokio::sync::Mutex::new(AudioDecoder::new(
                live_icy_metadata.clone_arc(),
            ))),
            current_format: AudioFormat::invalid(),
            next_format: AudioFormat::invalid(),
            next_source: String::new(),
            pending_start_ms: None,
            deferred_skip_seek: None,
            next_track_epoch: 0,
            renderer: Arc::new(PlMutex::new(AudioRenderer::new())),
            state: PlaybackState::Stopped,
            decode_loop: DecodeLoopHandle::new(),
            gapless: Arc::new(tokio::sync::Mutex::new(GaplessSlot::new())),
            completion_callback: None,
            seeking: Arc::new(AtomicBool::new(false)),
            render_thread: None,
            render_running: Arc::new(AtomicBool::new(false)),
            live_sample_rate: Arc::new(AtomicU32::new(0)),
            channels: DecodeLoopChannels::new(),
            crossfade: CrossfadeCoordinator::new(),
            fade: FadeCoordinator::new(),
            last_transition_was_crossfade: false,
            gapless_transition_info: Arc::new(tokio::sync::Mutex::new(None)),
            source_change_generation: 0,
            takeover_generation: 0,
            stops: 0,
            live_icy_metadata,
            settling_seek: None,
            reopening: None,
            reopen_serial: 0,
            landed_reopen: None,
            seek_failure: None,
            station_lost: false,
            station_reconnect_waits: STATION_RECONNECT_WAITS,
            reopen_answer_timeout: REOPEN_ANSWER_TIMEOUT,
        }
    }

    /// Record whether the server honours `timeOffset` on a transcode (its
    /// `transcodeOffset` extension). See the field doc.
    pub fn set_transcode_offset_supported(&mut self, supported: bool) {
        self.channels
            .transcode_offset
            .store(supported, Ordering::Release);
    }

    /// Whether the server honours `timeOffset` (see
    /// [`Self::set_transcode_offset_supported`]).
    pub fn transcode_offset_supported(&self) -> bool {
        self.channels.transcode_offset.load(Ordering::Acquire)
    }

    /// Whether a seek to the song's end has just ended the track (see the
    /// field doc): the gapless prep stands down.
    pub fn track_ended_by_seek(&self) -> bool {
        self.channels.track_ended_by_seek.load(Ordering::Acquire)
    }

    fn set_track_ended_by_seek(&self, ended: bool) {
        self.channels
            .track_ended_by_seek
            .store(ended, Ordering::Release);
    }

    /// Whether a requested transcode's stream dropped and could not be
    /// resumed since the last take, so its song ended early: the UI tick
    /// takes it to say so once.
    pub fn take_stream_lost(&self) -> bool {
        self.channels.stream_lost.swap(false, Ordering::AcqRel)
    }

    /// Whether the track that just ended was cut short, for its completion.
    /// Taken before anything starts the next decode loop, which clears it.
    fn take_cut_short(&self) -> bool {
        self.channels.cut_short.swap(false, Ordering::AcqRel)
    }

    /// Why the last seek that reopened the stream failed, once: the UI tick
    /// takes it to say so. `None` when nothing failed since the last take.
    pub fn take_seek_failure(&mut self) -> Option<SeekFailure> {
        self.seek_failure.take()
    }

    /// Whether the station that played was given up on since the last take:
    /// the UI tick takes it to say so once.
    pub fn take_station_lost(&mut self) -> bool {
        std::mem::take(&mut self.station_lost)
    }

    /// The decode loop `loop_generation` gave its station up: stop, as the
    /// user would. No track ended, so no completion is sent: the queue would
    /// go on and play the song that waits behind the station.
    pub(crate) async fn on_station_lost(&mut self, loop_generation: u64) {
        if self.decode_loop.current() != loop_generation {
            return;
        }
        self.stop().await;
        self.station_lost = true;
    }

    /// Whether a seek on the track the queue names goes by reopening its
    /// stream at an offset (a transcode nokkvi asked for, on a server that
    /// honours `timeOffset`, not read from the song's start in ranges). A
    /// relative seek on such a track settles first ([`Self::defer_seek`]).
    pub fn seek_reopens(&self) -> bool {
        match (self.queue_track_stream(), self.queue_track_source()) {
            (Some(stream), Some(source)) => {
                !Self::reads_in_ranges(stream) && self.reopens_by_offset(stream.delivery, source)
            }
            _ => false,
        }
    }

    /// Whether a stream of these facts seeks within its own bytes: sized,
    /// and starting at the song's start (a file, or a transcode the server's
    /// cache holds whole from the start). A cache entry for an offset is
    /// sized too, but its bytes start at that offset.
    fn reads_in_ranges(stream: &StreamFacts) -> bool {
        stream.delivery == StreamDelivery::Sized && stream.offset_secs == 0
    }

    /// Whether the track `url` names can seek by opening it again at an
    /// offset: a queue song's transcode that nokkvi asked for (`format` in
    /// its URL; a transcode the server forces on its own was never asked
    /// for, and reopening it would change what plays), on a server that
    /// honours `timeOffset`. Never a station.
    fn reopens_by_offset(&self, delivery: StreamDelivery, url: &str) -> bool {
        reopens_by_offset_with(self.transcode_offset_supported(), delivery, url)
    }

    /// How the playing decoder itself reaches a seek target. Read from the
    /// decoder, not from the engine's now-playing fields: after an inline
    /// gapless swap whose completion has not run yet, the decoder is already
    /// the next song while the fields still name the outgoing.
    fn decoder_seek(&self, decoder: &AudioDecoder) -> DecoderSeek {
        decoder_seek_kind(self.transcode_offset_supported(), decoder)
    }

    /// Hold a relative seek to `target_ms` until [`SEEK_SETTLE`] passes with
    /// no further repeat: [`Self::position`] reports the target meanwhile,
    /// and [`Self::take_settled_seek`] hands it over when its time comes.
    /// Returns true when nothing was settling yet (the caller then starts
    /// the wait); a repeat only moves the target and the deadline.
    pub fn defer_seek(&mut self, target_ms: u64) -> bool {
        let waiting = self.settling_seek.is_some();
        self.settling_seek = Some(SettlingSeek {
            target_ms,
            generation: self.channels.source_generation.current(),
            due: tokio::time::Instant::now() + SEEK_SETTLE,
        });
        !waiting
    }

    /// When the settling seek goes to the server, if one is settling.
    pub fn settling_seek_due(&self) -> Option<tokio::time::Instant> {
        self.settling_seek.map(|settling| settling.due)
    }

    /// Hand over the settling seek once its time has come at `now`
    /// ([`SettleStep`]). A seek aimed at a track that has since changed is
    /// dropped.
    pub fn take_settled_seek(&mut self, now: tokio::time::Instant) -> SettleStep {
        match self.settling_seek {
            None => SettleStep::Gone,
            Some(settling) if settling.generation != self.channels.source_generation.current() => {
                self.settling_seek = None;
                self.reopening = None;
                SettleStep::Gone
            }
            Some(settling) if now < settling.due => SettleStep::Wait(settling.due),
            Some(settling) => {
                self.settling_seek = None;
                self.reopening = None;
                SettleStep::Fire(settling.target_ms)
            }
        }
    }

    /// The target of a settling seek still aimed at the track playing.
    fn settling_target(&self) -> Option<u64> {
        self.settling_seek
            .filter(|settling| settling.generation == self.channels.source_generation.current())
            .map(|settling| settling.target_ms)
    }

    /// Get current source URL
    pub fn source(&self) -> &str {
        &self.source
    }

    /// Set source URL. `kind` says whether it is a queue song or a radio
    /// station (it decides how a stream without a length is read, see
    /// [`SourceKind`]); `expected_duration_ms` is a song's server length and
    /// `expected_file_size` its file size on disk
    /// ([`AudioDecoder::set_expected_file_size`]).
    pub async fn set_source(
        &mut self,
        source: String,
        kind: SourceKind,
        expected_duration_ms: Option<u64>,
        expected_file_size: Option<u64>,
    ) {
        trace!(
            " AudioEngine: set_source called with: {}",
            redact_subsonic_url(&source)
        );
        // Any (re)load intent invalidates a staged start offset —
        // cleared BEFORE the same-source early return so a stale offset can
        // never survive a reload of the track it was armed for. A settling
        // seek was aimed at the track playing, which this replaces or
        // restarts.
        self.pending_start_ms = None;
        self.settling_seek = None;
        self.reopening = None;
        self.set_track_ended_by_seek(false);
        if self.source == source {
            trace!(" AudioEngine: source unchanged, returning early");
            return;
        }

        if self.playing || self.paused {
            trace!(" AudioEngine: stopping current playback before changing source");
            // M6 radio→queue edge: leaving a PLAYING radio stream (the
            // outgoing is radio iff `stream_is_infinite` — still reflecting
            // the current stream here, before the new decode loop stores its
            // own probe) is the return half of "Fade Radio Switches": fade
            // the radio out, then arm the first-audio fade-in for the stream
            // the new source will build. Everything else keeps the instant
            // internal stop: track-change fades are M7's domain (its own
            // mode + duration), not "Fade on Stop" and not this flag.
            let radio_switch_fade = self.fade.fade_radio_transitions
                && self.playing
                && !self.paused
                && self.channels.stream_is_infinite.load(Ordering::Acquire);
            if radio_switch_fade {
                self.run_bounded_out_fade(crate::audio::renderer::RADIO_SWITCH_FADE_MS)
                    .await;
            }
            self.stop_without_fade().await;
            if radio_switch_fade {
                // AFTER the teardown — renderer.stop() clears the request.
                self.renderer.lock().request_switch_fade_in();
            }
        }

        // CRITICAL FIX: Reset fields *BEFORE* creating AudioDecoder.
        // During `AudioDecoder::new`, Symphonia's probe reads the first chunk of the stream synchronously.
        // If this stream contains ICY metadata, the callback fires during `new()` and populates `live_icy_metadata`.
        // If we reset this to `None` after `new()`, we will permanently discard the first stream title!
        self.channels.live_bitrate.store(0, Ordering::Relaxed);
        self.live_sample_rate.store(0, Ordering::Relaxed);
        self.channels.decoder_eof.store(false, Ordering::Release);
        self.channels.cut_short.store(false, Ordering::Release);
        // A lost stream the UI tick has not taken yet was the old song's.
        self.channels.stream_lost.store(false, Ordering::Release);
        self.station_lost = false;
        self.live_icy_metadata.reset();

        trace!(" AudioEngine: creating fresh decoder for new source");
        let mut fresh_decoder = AudioDecoder::new(self.live_icy_metadata.clone_arc());
        fresh_decoder.set_source_kind(kind);
        fresh_decoder.set_expected_duration_ms(expected_duration_ms);
        fresh_decoder.set_expected_file_size(expected_file_size);
        self.decoder = Arc::new(tokio::sync::Mutex::new(fresh_decoder));
        // A gapless swap whose completion has not run yet described the
        // decoder just replaced: retire it, so that completion can't promote
        // the swapped-in track over the new source.
        if self.gapless_transition_info.lock().await.take().is_some() {
            debug!("🎵 [GAPLESS] New source — dropping the pending gapless transition");
        }

        self.duration = 0;
        self.position = 0;
        self.stream = StreamFacts::default();

        self.source = source;
        self.source_change_generation = self.channels.source_generation.bump_for_user_action();
        self.takeover_generation = self.source_change_generation;
        trace!(" AudioEngine: source set successfully");
    }

    /// Arm a one-shot start offset (ms) for the next fresh `play()` of the
    /// just-staged source (see the `pending_start_ms` field doc). Callers
    /// stage via `load_track_with_rg` FIRST — `set_source` clears any stale
    /// offset, so the arm is always scoped to exactly one staged track.
    pub fn set_pending_start_ms(&mut self, position_ms: u64) {
        self.pending_start_ms = Some(position_ms);
    }

    /// The still-armed start offset, if any (a pulled queue's saved position,
    /// or a build-window seek on a staged skip target). A staged-but-
    /// never-played pull keeps its server position here while `position()`
    /// reads 0 — queue PUSH prefers this so a pull→push round trip without
    /// pressing Play doesn't zero the server's saved position.
    pub fn pending_start_ms(&self) -> Option<u64> {
        self.pending_start_ms
    }

    /// Get current parsed ICY-metadata from the stream buffer
    pub fn live_icy_metadata(&self) -> Option<String> {
        self.live_icy_metadata.get()
    }

    /// True when the engine's current source is exactly `url` (the string last
    /// handed to [`Self::set_source`], set at the END of that method). Used by
    /// the UI to verify that live ICY metadata belongs to the station it thinks
    /// is playing: during a station switch `active_playback` flips to the new
    /// station synchronously, but `set_source` runs async after `stop()`, so for
    /// a window the engine is still streaming — and reporting ICY for — the
    /// PREVIOUS source. Pairing that stale ICY with the new station would
    /// misattribute its now-playing art/title.
    pub fn is_playing_source(&self, url: &str) -> bool {
        self.source == url
    }

    /// The codec of the engine's own now-playing source (the outgoing in a
    /// skip blend; the UI reads [`Self::queue_track_stream`] instead).
    pub fn live_codec(&self) -> Option<String> {
        self.stream.codec.clone()
    }

    /// Get playing state
    pub fn playing(&self) -> bool {
        self.playing
    }

    /// Position (ms) of the track the QUEUE names — what the UI, MPRIS and
    /// queue push report alongside the queue's current song. While a manual
    /// skip is loading or blending in, that is the skip target, not the
    /// still-audible outgoing: while its decoder builds, 0 (or where a seek
    /// made in the window will start it), then the blend's elapsed time (the
    /// value finalize hands the promoted track, so nothing jumps). Pairing
    /// the outgoing's clock with the new title put seeks (slider, MPRIS
    /// relative seek), scrobble timing, lyrics sync and the 80% prep trigger
    /// on the wrong track's timeline.
    ///
    /// Engine-internal decisions about the AUDIBLE stream (the skip fire's
    /// remaining-audio clamp, end-of-track detection) read
    /// [`Self::stream_position`] instead.
    pub fn position(&self) -> u64 {
        // A relative seek waiting out its settle: the clock shows where it
        // will land (the old stream still sounds until it does).
        if let Some(target_ms) = self.settling_target() {
            return target_ms;
        }
        // A seek whose reopen is out with the server: likewise.
        if let Some(reopening) = self.reopening
            && reopening.generation == self.channels.source_generation.current()
        {
            return reopening.target_ms;
        }
        if self.skip_fade_window_pending() {
            let plan_generation = self.channels.source_generation.current();
            return self
                .deferred_skip_seek
                .filter(|deferred| deferred.plan_generation == plan_generation)
                .map_or(0, |deferred| deferred.position_ms);
        }
        if self.crossfade.skip_fade
            && let Some(played_ms) = self.renderer.lock().crossfade_played_ms()
        {
            return played_ms;
        }
        self.stream_position()
    }

    /// Position (ms) of the audible primary stream: the renderer's clock
    /// while playing, else the stored position. Mid skip this is still the
    /// outgoing's.
    fn stream_position(&self) -> u64 {
        if self.playing && !self.paused {
            let renderer = self.renderer.lock();
            renderer.position()
        } else {
            self.position
        }
    }

    /// Duration (ms) of the track the queue names, or 0 when the engine does
    /// not know it. While a manual skip is loading or blending in, the target
    /// is the queue's track and its length is reported as 0 until the
    /// promotion, so callers fall back to the song's metadata length (the UI
    /// tick does) instead of showing the outgoing's. See [`Self::position`].
    pub fn duration(&self) -> u64 {
        if self.skip_landing_pending() {
            return 0;
        }
        self.duration
    }

    /// Whether the track the queue names can seek: a sized stream from the
    /// song's start seeks within its bytes, and a transcode nokkvi asked for
    /// seeks by opening it again at an offset when the server honours
    /// `timeOffset` ([`Self::reopens_by_offset`]). Any other track the
    /// server sends without a length (a live transcode it forced on its
    /// own, or one on a server without the offset) can't, and neither can a
    /// station; [`Self::seek`] refuses them. During a skip blend that is the
    /// incoming's; while a skip's decoder builds it is not known yet and
    /// reads seekable (the seek is deferred to the target, which judges it
    /// when it lands).
    pub fn seekable(&self) -> bool {
        match (self.queue_track_stream(), self.queue_track_source()) {
            (None, _) => true,
            (Some(stream), source) => {
                Self::reads_in_ranges(stream)
                    || source.is_some_and(|source| self.reopens_by_offset(stream.delivery, source))
            }
        }
    }

    /// How a seek on the track the queue names moves ([`SeekKind`]): the
    /// way [`Self::seekable`] and [`Self::seek_reopens`] judge it. While a
    /// skip's decoder builds the target is not known yet and reads `Range`,
    /// as it reads seekable; with nothing loaded, `None`.
    pub fn seek_kind(&self) -> SeekKind {
        if self.queue_track_source().is_some_and(str::is_empty) || !self.seekable() {
            SeekKind::None
        } else if self.seek_reopens() {
            SeekKind::Reopen
        } else {
            SeekKind::Range
        }
    }

    /// Whether the track the queue names is a server's live transcode
    /// ([`StreamDelivery::Unsized`]): lossy whatever the original was, and
    /// seekable only by reopening it at an offset ([`Self::seekable`]).
    pub fn is_live_transcode(&self) -> bool {
        self.queue_track_delivery() == Some(StreamDelivery::Unsized)
    }

    /// How the track the queue names delivers its bytes: the now-playing
    /// track's, the incoming's during a skip blend, and unknown (`None`)
    /// while a skip's decoder is still building.
    fn queue_track_delivery(&self) -> Option<StreamDelivery> {
        self.queue_track_stream().map(|stream| stream.delivery)
    }

    /// The stream of the track the queue names (its delivery, its answer
    /// length, its codec): the incoming's during a skip blend (the outgoing
    /// still sounds, but the queue already names the target), `None` while a
    /// skip's decoder builds. The UI compares the length with the song's
    /// file size: only the song's own file arrives at exactly that size.
    pub fn queue_track_stream(&self) -> Option<&StreamFacts> {
        match self.queue_track() {
            QueueTrack::Building => None,
            QueueTrack::SkipTarget => Some(&self.crossfade.skip_target),
            QueueTrack::NowPlaying => Some(&self.stream),
        }
    }

    /// The source URL of the track the queue names (see
    /// [`Self::queue_track_stream`] for which track that is): the skip
    /// blend's incoming during one, `None` while a skip's decoder builds.
    /// The UI checks it names the queue's current song before it pairs the
    /// stream with that song: an auto crossfade's finalize (and a seek in
    /// its finalize gap) moves the engine to the next track before the
    /// completion task moves the queue.
    pub fn queue_track_source(&self) -> Option<&str> {
        match self.queue_track() {
            QueueTrack::Building => None,
            QueueTrack::SkipTarget => match &self.crossfade.phase {
                CrossfadePhase::Active {
                    incoming_source, ..
                }
                | CrossfadePhase::OutgoingFinished {
                    incoming_source, ..
                } => Some(incoming_source.as_str()),
                CrossfadePhase::Idle => None,
            },
            QueueTrack::NowPlaying => Some(self.source.as_str()),
        }
    }

    /// Which of the engine's tracks the queue names. The one selector behind
    /// every `queue_track_*` getter, so they can't disagree.
    fn queue_track(&self) -> QueueTrack {
        if self.skip_fade_window_pending() {
            QueueTrack::Building
        } else if self.crossfade.skip_fade {
            QueueTrack::SkipTarget
        } else {
            QueueTrack::NowPlaying
        }
    }

    /// Whether a manual skip or click has moved the queue to a target the
    /// engine has not promoted yet: its decoder is building (the
    /// `skip_fade_pending` window) or it is blending in (a skip blend, until
    /// its finalize). The engine's [`Self::source`] still names the
    /// OUTGOING here, so it is behind the queue, never ahead of it.
    pub fn skip_landing_pending(&self) -> bool {
        self.skip_fade_window_pending() || self.crossfade.skip_fade
    }

    /// Whether an AUTO crossfade is blending right now, by the engine's phase
    /// or the renderer's (they flip a task hop apart). [`Self::reset_next_track`]
    /// cancels such a blend back to its outgoing; a manual-skip blend is
    /// spared by the reset and does not count here. Its prepared decoder has
    /// already left the slot: it is the blend's incoming.
    pub fn auto_crossfade_live(&self) -> bool {
        !self.crossfade.skip_fade && self.crossfade.is_crossfade_live(&self.renderer)
    }

    /// Get volume (0.0-1.0)
    pub fn volume(&self) -> f64 {
        self.volume
    }

    /// Set volume (0.0-1.0)
    pub fn set_volume(&mut self, volume: f64) {
        self.volume = volume.clamp(0.0, 1.0);

        // Apply volume to renderer
        let mut renderer = self.renderer.lock();
        renderer.set_volume(self.volume);
    }

    /// Play
    pub async fn play(&mut self) -> Result<()> {
        debug!(
            "🎵 AudioEngine: play() called, source: '{}', playing: {}, paused: {}",
            redact_subsonic_url(&self.source),
            self.playing,
            self.paused
        );
        if self.source.is_empty() {
            trace!(" AudioEngine: ERROR - cannot play, source is empty");
            anyhow::bail!("Cannot play - source is empty");
        }

        if self.playing && !self.paused {
            // Check if a gapless transition happened in the decode loop.
            // If so, consume the transition info to update engine metadata
            // (source, duration, format). The decode loop already swapped the
            // decoder and the stream is still feeding data — no restart needed.
            self.consume_gapless_transition().await;
            trace!(" AudioEngine: already playing, returning (gapless info consumed if pending)");
            return Ok(());
        }

        if self.paused {
            // Resume from pause
            self.paused = false;
            self.playing = true;
            {
                let mut renderer = self.renderer.lock();
                renderer.start();
            } // renderer guard dropped before .await
            self.state = PlaybackState::Playing;
            // Restart the decoding loop so new buffers are produced after resume
            self.start_decoding_loop();
            // Restart render thread
            self.start_render_thread();
            return Ok(());
        }

        // Start new playback
        trace!(" AudioEngine: starting new playback");
        // Ungate any prepared slot for this new track. Decoder ownership
        // stays so a concurrent prep is not silently dropped.
        self.gapless.lock().await.prepared = false;
        // One-shot start offset (see `pending_start_ms` — a pulled queue's
        // saved position, or a seek made during a skip's decoder build). Read
        // here, taken once the track started (its output built): a failed
        // open, or an output that failed to start, leaves it armed for the
        // next Play.
        let mut pending_start_ms = self.pending_start_ms.filter(|&ms| ms > 0);
        // A track that seeks by reopening takes its start offset with its
        // first request: one transcode on the server, not one from 0:00 and
        // another from the offset.
        let open_offset_secs = pending_start_ms
            .filter(|_| self.reopens_by_offset(StreamDelivery::Unsized, &self.source))
            .map_or(0, |ms| split_seek_target(ms).0);
        let mut decoder = self.decoder.lock().await;
        // A replay (Stop then Play) of a stream that can't go back to the
        // song's start within its bytes (a live transcode, a stream opened at
        // an offset, a station) opens it again, which starts a track from
        // the beginning and a station live. A seek to 0 would fail, or land
        // at the offset, and leave the decoder ahead of a clock that
        // restarts at 0.
        let replay_reopens = decoder.is_initialized()
            && (decoder.delivery() != StreamDelivery::Sized || decoder.offset_secs() > 0);
        if !decoder.is_initialized() || replay_reopens {
            if replay_reopens {
                debug!(" AudioEngine: replaying a track that can't seek back, reopening it");
                decoder.stop();
            } else {
                trace!(" AudioEngine: decoder not initialized, initializing with source");
            }
            let mut opened = decoder.open_at(&self.source, open_offset_secs).await;
            // An offset the server sends no audio from (past the song's end,
            // or a transcode that failed from there) starts the song from its
            // top: kept for the next Play, it would fail the same way. A busy
            // server or no answer keeps it, failing this Play.
            if open_offset_secs > 0
                && let Err(e) = &opened
                && (error_is::<StreamPastEnd>(e) || error_is::<NoAudioFromOffset>(e))
            {
                warn!("Start offset {open_offset_secs}s: {e}; starting at 0");
                pending_start_ms = None;
                opened = decoder.open_at(&self.source, 0).await;
            }
            if let Err(e) = opened {
                error!(" AudioEngine: decoder initialization FAILED: {:?}", e);
                return Err(e);
            }
            debug!(
                "🎵 AudioEngine: decoder initialized successfully, duration: {}",
                decoder.duration()
            );
            self.duration = decoder.duration();
            // A reopened answer may differ from the first (a transcode the
            // server finished caching meanwhile comes back sized).
            self.stream = StreamFacts::of(&decoder);
        } else {
            trace!(" AudioEngine: decoder already initialized, seeking to start");
            // Seek back to the beginning for replay. Chunk 0 may have left
            // the reader's chunk cache on a long track, so this can be a
            // blocking range request: hand the worker off like `seek()`
            // does (every `play()` caller runs on the multi-thread runtime;
            // the prebuffer below already relies on it).
            if !tokio::task::block_in_place(|| decoder.seek(0)) {
                trace!(" AudioEngine: seek to start failed");
            } else {
                trace!(" AudioEngine: seek to start completed");
            }
            // CRITICAL: Restore duration from decoder (may have been cleared by stop())
            self.duration = decoder.duration();
            trace!(" AudioEngine: duration restored: {}", self.duration);
        }

        // Land the start offset in the decoder BEFORE the renderer starts,
        // so the track starts mid-song with no position-0 audio at all:
        // within its bytes (a blocking range request on a cache miss, so the
        // worker is handed off, as `seek()` does), or, opened at the offset,
        // by dropping the milliseconds past its whole second. Clamped to the
        // real duration, mirroring `seek()`. The applied target is carried
        // into the renderer block below — the renderer's position
        // accounting must mirror the decoder seek.
        let mut start_offset: Option<u64> = None;
        if let Some(pending_ms) = pending_start_ms {
            let target = pending_ms.min(self.duration);
            match self.decoder_seek(&decoder) {
                // A live transcode that can't reopen can only be read from
                // its start (see `seek`): start there rather than read
                // through to the offset under the engine lock.
                DecoderSeek::Unavailable => {
                    warn!("Start offset {target}ms dropped: this track can't seek; starting at 0");
                }
                DecoderSeek::Range | DecoderSeek::Reopen if target > 0 => {
                    if tokio::task::block_in_place(|| decoder.land_on(target))
                        == SeekLanding::Landed
                    {
                        self.position = target;
                        start_offset = Some(target);
                        debug!("🎵 AudioEngine: start offset applied: {target}ms");
                    } else {
                        warn!("Start offset seek to {target}ms failed; starting at 0");
                    }
                }
                // Clamped to 0 by an unknown duration: nothing to move.
                DecoderSeek::Range | DecoderSeek::Reopen => {}
            }
        }

        // Initialize renderer with format (only if needed)
        self.current_format = decoder.format().clone();
        self.live_sample_rate
            .store(self.current_format.sample_rate(), Ordering::Relaxed);
        trace!(" AudioEngine: format set: {:?}", self.current_format);
        drop(decoder);

        {
            let mut renderer = self.renderer.lock();

            let needs_init = !renderer.format().is_valid()
                || renderer.format() != &self.current_format
                || !renderer.has_primary_stream();

            if needs_init {
                trace!(" AudioEngine: initializing renderer (format changed or first init)");
                let init_result = renderer.init(&self.current_format, false, None);
                match init_result {
                    Ok(_) => trace!(" AudioEngine: renderer initialized successfully"),
                    Err(e) => {
                        trace!(" AudioEngine: renderer initialization failed: {:?}", e);
                        return Err(e);
                    }
                }
            } else {
                trace!(
                    " AudioEngine: renderer already initialized with correct format, skipping init"
                );
            }

            // Start offset: `renderer.init` zeroes
            // `position_offset`, so without this the playhead under-reports
            // by the full offset for the whole track (progress bar/MPRIS
            // wrong, a subsequent queue PUSH saves the corrupted position,
            // and the position-based crossfade/gapless triggers fire late —
            // hard EOF cut). Exact mirror of the crossfade-finalize offset
            // reset; `seek()` gets the same effect via `renderer.seek`.
            if let Some(offset_ms) = start_offset {
                renderer.reset_position_with_offset(offset_ms);
            }

            // Apply current volume to renderer
            renderer.set_volume(self.volume);

            // The track started: its start offset is spent, and it plays
            // from wherever that put it, not from an end a seek reached.
            self.pending_start_ms = None;
            self.set_track_ended_by_seek(false);

            // Set playing state BEFORE starting decoding
            self.playing = true;
            trace!(" AudioEngine: set playing state to true");
            self.paused = false;
            self.state = PlaybackState::Playing;
            trace!(" AudioEngine: set paused=false, state=Playing");
        } // Drop renderer lock before acquiring decoder lock

        // PREBUFFERING: Queue initial buffers before starting renderer
        // This prevents buffer starvation at playback start
        // (`PLAY_PREBUFFER_COUNT` is module-scope — see top of file.)
        trace!(
            " AudioEngine: prebuffering {} buffers before playback",
            PLAY_PREBUFFER_COUNT
        );

        {
            let mut decoder_guard = self.decoder.lock().await;
            for i in 0..PLAY_PREBUFFER_COUNT {
                // Use block_in_place for blocking HTTP I/O
                match tokio::task::block_in_place(|| decode_one_chunk(&mut decoder_guard)) {
                    Some(samples) => {
                        let mut renderer = self.renderer.lock();
                        renderer.write_samples(&samples);
                        drop(renderer);
                        trace!(
                            " AudioEngine: queued prebuffer {}/{}",
                            i + 1,
                            PLAY_PREBUFFER_COUNT
                        );
                    }
                    None => {
                        warn!(
                            "  AudioEngine: prebuffering stopped at {}/{} (no more data)",
                            i + 1,
                            PLAY_PREBUFFER_COUNT
                        );
                        break;
                    }
                }
            }
            drop(decoder_guard);
        }

        // Start rendering with buffers already queued
        {
            trace!(" AudioEngine: starting renderer");
            let mut renderer = self.renderer.lock();
            renderer.start();
            trace!(" AudioEngine: renderer started");
            // Renderer started, starting decoding loop
        }

        // Start decoding loop
        trace!(" AudioEngine: starting decoding loop");
        self.start_decoding_loop();
        trace!(" AudioEngine: decoding loop started");

        // Start dedicated render thread (decoupled from iced event loop)
        self.start_render_thread();
        trace!(" AudioEngine: render thread started");

        debug!(" AudioEngine: play() completed successfully");
        Ok(())
    }

    /// Start the decoding loop in a background task
    fn start_decoding_loop(&self) {
        let decoder = self.decoder.clone();
        let renderer = self.renderer.clone();
        // Same-identity clone of the decode-loop channels (never a fresh Arc).
        let ClonedDecodeLoopChannels {
            source_generation,
            decoder_eof,
            stream_is_infinite: stream_is_infinite_arc,
            crossfade_duration_shared,
            live_bitrate,
            skip_fade_pending,
            gap_offset_ms,
            transcode_offset,
            stream_lost,
            cut_short,
            track_ended_by_seek,
            user_paused,
        } = self.channels.clone_for_decode_loop();

        // Gapless: pass next-track state so the decode loop can swap inline
        let gapless = self.gapless.clone();
        let completion_callback = self.completion_callback.clone();
        let gapless_info = self.gapless_transition_info.clone();
        let reconnect_url = self.source.clone();
        let reconnect_waits = self.station_reconnect_waits;
        let output_format = self.current_format.clone();

        // Capture the renderer's consume-notify so the write-retry loop can
        // await it instead of busy-sleeping. The Arc is stable across seek /
        // stream-recreation, so a single capture here is always valid.
        let consumed_notify = renderer.lock().consumed_notify().clone();

        // Clear EOF flag — this decoder is starting fresh
        self.channels.decoder_eof.store(false, Ordering::Release);
        self.channels.cut_short.store(false, Ordering::Release);
        self.channels
            .user_paused
            .store(self.paused, Ordering::Release);

        // Increment decode generation — invalidates any previous decode loop.
        // Each loop captures its generation at spawn time and exits when
        // the generation no longer matches (i.e. a newer loop superseded it).
        let my_gen = self.decode_loop.supersede();
        let decode_gen = self.decode_loop.clone();

        // Spawn decoding task
        tokio::spawn(async move {
            let mut loop_count = 0;
            let mut backpressure_active = false;
            // Cached stream frame_rate (sample_rate * channels), captured after
            // each decode so the backpressure watermarks — computed before the
            // decoder lock — stay time-based. 0 until the first decoded buffer.
            let mut frame_rate: u32 = 0;
            let mut stream_type_checked = false;
            let mut stream_is_infinite_cached = false;
            let mut radio_music_jitter_filled = false;
            let mut last_heartbeat = std::time::Instant::now();
            let mut empty_buffer_count: u64 = 0;

            'decode_loop: loop {
                loop_count += 1;

                // Heartbeat every 10 seconds to confirm loop is still running
                if last_heartbeat.elapsed() > std::time::Duration::from_secs(10) {
                    tracing::trace!(
                        "💓 [DECODE LOOP] Heartbeat: {} iterations, still running",
                        loop_count
                    );
                    last_heartbeat = std::time::Instant::now();
                }

                // Check if this loop has been superseded by a newer one.
                // Uses a lock-free atomic check instead of a mutex.
                if decode_gen.current() != my_gen {
                    tracing::trace!(
                        "🔄 [DECODE LOOP] Exiting - generation superseded (my={}, current={}) after {} iterations",
                        my_gen,
                        decode_gen.current(),
                        loop_count
                    );
                    break;
                }

                // BACKPRESSURE CHECK: If ring buffer is full, wait for it to drain
                let buffer_count = {
                    let renderer_guard = renderer.lock();
                    renderer_guard.buffer_count() // interleaved samples in the ring
                }; // renderer lock dropped here, before any .await

                // Time-based watermarks: scale with the stream's frame_rate so the
                // cushion is a constant duration at every sample rate, and grow
                // with crossfade duration so the buffer can hold a full fade-out.
                // Radio never backpressures — see `backpressure_step`.
                let cf_ms = crossfade_duration_shared.load(Ordering::Relaxed);
                match backpressure_step(
                    "DECODE LOOP",
                    buffer_count,
                    frame_rate,
                    cf_ms,
                    stream_is_infinite_cached,
                    &mut backpressure_active,
                ) {
                    BackpressureAction::Sleep(duration) => {
                        tokio::time::sleep(duration).await;
                        continue;
                    }
                    BackpressureAction::Proceed => {}
                }

                // Try to acquire decoder lock with a short timeout
                // This allows the loop to check the flag frequently even if lock is contested
                let mut decoder_guard = decoder.lock().await;

                // CRITICAL: Check generation AGAIN after acquiring lock, before doing I/O!
                // If a new loop started while we were waiting for the lock,
                // we release the lock immediately instead of starting a long HTTP read.
                if decode_gen.current() != my_gen {
                    tracing::trace!("🔄 [DECODE LOOP] Exiting after lock - generation superseded");
                    drop(decoder_guard);
                    break;
                }

                // A failed attempt to reach a dropped station closes it. A
                // loop that meets one closed was started by a Play while
                // another loop was still trying: this one tries on.
                let is_station_away = !decoder_guard.is_initialized() && decoder_guard.is_station();
                if !decoder_guard.is_initialized() && !is_station_away {
                    drop(decoder_guard);
                    tokio::time::sleep(tokio::time::Duration::from_millis(10)).await;
                    continue;
                }

                // Cache the stream frame_rate for the next iteration's (pre-lock)
                // backpressure watermark computation.
                frame_rate = decoder_guard.format().frame_rate();

                // Decode one chunk - this is where HTTP I/O happens
                // CRITICAL: Use block_in_place to prevent blocking the async runtime!
                // The decoder uses reqwest::blocking::Client for HTTP which would otherwise
                // starve the tokio runtime, causing timeouts and deadlocks.
                let chunk = tokio::task::block_in_place(|| decode_one_chunk(&mut decoder_guard));

                // Propagate live bitrate from decoder to engine atomic
                let current_bitrate = decoder_guard.live_bitrate();
                if current_bitrate > 0 {
                    live_bitrate.store(current_bitrate, Ordering::Relaxed);
                }

                // Check stream type once and cache it so we can safely disable backpressure.
                if !stream_type_checked {
                    stream_is_infinite_cached = decoder_guard.is_infinite_stream();
                    stream_type_checked = true;
                    // Publish to the renderer so its mid-track rebuffer skips radio.
                    stream_is_infinite_arc.store(stream_is_infinite_cached, Ordering::Release);
                }

                let is_eof = decoder_guard.is_eof() || is_station_away;
                let is_infinite = stream_is_infinite_cached || is_station_away;

                if let Some(samples) = chunk {
                    // Release decoder lock before acquiring renderer lock
                    drop(decoder_guard);

                    let mut samples_to_write = samples.as_slice();
                    while !samples_to_write.is_empty() {
                        if decode_gen.current() != my_gen {
                            break;
                        }

                        let written = {
                            let mut renderer_guard = renderer.lock();
                            renderer_guard.write_samples(samples_to_write)
                        };

                        if written < samples_to_write.len() {
                            samples_to_write = &samples_to_write[written..];
                            // Ring buffer is full (or partially so). Instead of busy-sleeping
                            // every 5 ms, wait for the renderer to consume samples.
                            //
                            // When playing:  StreamingSource::next() fires consumed_notify every
                            //   ~512 samples (~5 ms at 48 kHz stereo) → we wake up promptly.
                            // When paused:   renderer emits silence without consuming the ring
                            //   buffer → consumed_notify never fires → timeout elapses → we
                            //   re-check generation and sleep again. One `WRITE_RETRY_WAIT`
                            //   (500 ms) per cycle ≈ 2 wake-ups/s instead of 200 — no livelock.
                            // On supersede:  generation check fires immediately after the timeout
                            //   (or after a spurious wake), bounding exit latency to one wait.
                            #[expect(
                                clippy::let_underscore_must_use,
                                reason = "the timeout elapsing is the paused wake-up described above, not an error"
                            )]
                            let _ =
                                tokio::time::timeout(WRITE_RETRY_WAIT, consumed_notify.notified())
                                    .await;
                        } else {
                            break;
                        }
                    }

                    radio_jitter_prebuffer_step(
                        &renderer,
                        frame_rate,
                        is_infinite,
                        &user_paused,
                        &mut radio_music_jitter_filled,
                    );

                    log_stream_health(
                        &renderer,
                        frame_rate,
                        cf_ms,
                        &mut last_heartbeat,
                        &mut empty_buffer_count,
                    );
                } else if is_eof {
                    // =========================================================
                    // RADIO STREAM EOF: connection dropped or server closed.
                    // Skip gapless transition — radio has no "next track".
                    // =========================================================
                    if is_infinite {
                        match radio_reconnect_loop(
                            &decoder,
                            decoder_guard,
                            &decode_gen,
                            my_gen,
                            reconnect_waits,
                            &reconnect_url,
                            &output_format,
                        )
                        .await
                        {
                            RadioReconnectOutcome::Reconnected => {
                                // Reset stream-type check so jitter buffer and
                                // backpressure caching are re-evaluated
                                stream_type_checked = false;
                                radio_music_jitter_filled = false;
                                continue 'decode_loop;
                            }
                            RadioReconnectOutcome::GaveUp => {
                                renderer.lock().on_station_lost(my_gen);
                                break;
                            }
                            RadioReconnectOutcome::Superseded => break,
                        }
                    }

                    // =========================================================
                    // A REQUESTED TRANSCODE CUT SHORT: open it again where its
                    // audio stopped, before treating this as its end
                    // =========================================================
                    let current_format = decoder_guard.format().clone();
                    let dropped =
                        dropped_stream(&decoder_guard, transcode_offset.load(Ordering::Acquire));
                    let duration = decoder_guard.duration();
                    let trims_leading_silence = decoder_guard.trims_leading_silence();
                    let delivery = decoder_guard.delivery();
                    drop(decoder_guard); // release primary decoder lock
                    if let Some(dropped) = dropped {
                        match resume_dropped_stream(
                            &decoder,
                            dropped,
                            &current_format,
                            &decode_gen,
                            my_gen,
                            &track_ended_by_seek,
                        )
                        .await
                        {
                            ResumeOutcome::Resumed => continue 'decode_loop,
                            ResumeOutcome::Superseded => break,
                            // Told only by the loop still playing the song:
                            // a track change or a seek during the last
                            // attempt superseded this one, and the word would
                            // land on what plays now.
                            ResumeOutcome::GaveUp if decode_gen.current() == my_gen => {
                                stream_lost.store(true, Ordering::Release);
                            }
                            ResumeOutcome::GaveUp => {}
                        }
                    }

                    // Paused, the song keeps its place: joining the next one
                    // would move the queue under the pause, and a seek back
                    // would land in the next song. Play starts the loop
                    // again, which comes back here with the ring still
                    // holding the song's last second.
                    if renderer.lock().is_paused() {
                        tracing::debug!("📭 [DECODE LOOP] Decoder EOF while paused — left to Play");
                        break;
                    }

                    // Where its sound will end: what was heard plus what still
                    // waits in the ring. A dead network, a truncated file and a
                    // packet error all read as an end here, and the queue moves
                    // on as at a real one, so this line and the completion are
                    // the only trace of it.
                    let end_ms = {
                        let renderer = renderer.lock();
                        let waiting = (renderer.buffer_count() as u64).saturating_mul(1000);
                        renderer.position() + waiting / u64::from(frame_rate.max(1))
                    };
                    let is_cut_short = !track_ended_by_seek.load(Ordering::Acquire)
                        && ended_early(end_ms, duration, trims_leading_silence);
                    if is_cut_short {
                        tracing::warn!(
                            "📭 [DECODE LOOP] Track ends {}s early (at {end_ms}ms of \
                             {duration}ms, delivery={delivery:?})",
                            duration.saturating_sub(end_ms) / 1000,
                        );
                    }

                    // =========================================================
                    // GAPLESS TRANSITION: try to swap the next decoder inline
                    // =========================================================

                    // M8 positive "Gap / Overlap Trim": inject the pending
                    // per-transition silence between the outgoing's last
                    // sample and whatever follows — BEFORE the swap attempt
                    // so the gap also materializes on the no-swap path (the
                    // ring drains `gap` ms later, delaying the completion
                    // gate / fresh load by the same amount). Stands down
                    // when a crossfade or a skip-fade plan owns the
                    // transition.
                    inject_transition_gap(TransitionGap {
                        renderer: &renderer,
                        gap_offset_ms: &gap_offset_ms,
                        skip_fade_pending: &skip_fade_pending,
                        source_generation: &source_generation,
                        decode_gen: &decode_gen,
                        my_gen,
                        frame_rate,
                        consumed_notify: &consumed_notify,
                    })
                    .await;

                    let swap_outcome = try_gapless_swap(
                        &decoder,
                        &renderer,
                        &gapless,
                        &gapless_info,
                        &source_generation,
                        &completion_callback,
                        &current_format,
                        &skip_fade_pending,
                        &decode_gen,
                        my_gen,
                        is_cut_short,
                    )
                    .await;

                    if swap_outcome == GaplessSwapOutcome::Swapped {
                        // Successfully swapped — the new track's ring starts empty,
                        // so clear the loop-local backpressure latch (it would
                        // otherwise inflict an unwarranted sleep on the fresh track),
                        // then continue the decode loop with the new decoder (no gap!)
                        backpressure_active = false;
                        continue;
                    }

                    // No gapless possible — signal EOF and exit. Re-check the
                    // generation first: read_buffer can block for seconds, so
                    // this loop may have been superseded mid-iteration (e.g.
                    // crossfade finalize promoting the next track) — a stale
                    // EOF stored here would be attributed to the new track
                    // and end it moments after its transition.
                    if decode_gen.current() == my_gen {
                        cut_short.store(is_cut_short, Ordering::Release);
                        decoder_eof.store(true, Ordering::Release);
                        tracing::debug!("📭 [DECODE LOOP] Decoder EOF — signaling renderer");
                    } else {
                        tracing::debug!(
                            "📭 [DECODE LOOP] Decoder EOF after supersession — discarding signal"
                        );
                    }
                    break;
                } else {
                    // Release decoder lock before sleeping
                    drop(decoder_guard);

                    // Temporary empty buffer (network stall, seek refill, etc.)
                    empty_buffer_count += 1;
                    tracing::trace!(
                        "📭 [DECODE LOOP] Empty/invalid buffer received, waiting for decoder"
                    );
                    tokio::time::sleep(tokio::time::Duration::from_millis(10)).await;
                    continue;
                }
            }
        });
    }

    /// Pause
    pub fn pause(&mut self) {
        if !self.playing {
            return;
        }

        // Capture current position from renderer before pausing
        // This ensures position() returns the correct paused position
        {
            let renderer = self.renderer.lock();
            self.position = renderer.position();
        }

        self.paused = true;
        self.playing = false;
        // Before the renderer's lock: a station's prebuffer step reads it
        // under that lock, so it either sees the pause or is paused after.
        self.channels.user_paused.store(true, Ordering::Release);
        {
            // M5: with "Fade on Pause / Resume" on, hand the renderer the
            // out-ramp — engine state flips to Paused immediately (position
            // captured above, UI reads paused at once) while the render
            // thread ramps the stream down and applies the real stream-level
            // pause at completion. When the ramp can't engage (disabled,
            // bit-perfect stream, live crossfade, drained ring), fall back to
            // the instant pause exactly as before.
            let mut renderer = self.renderer.lock();
            if !renderer.begin_pause_fade() {
                renderer.pause();
            }
        }
        self.state = PlaybackState::Paused;
    }

    /// Run the M5 stop out-ramp, bounded, BEFORE any teardown — the render
    /// thread (still alive here) is what drives the ramp. Skipped entirely
    /// when the fade is disabled, when already paused (the stream has been
    /// silent since the pause; a ramp has nothing audible to fade and a wait
    /// would just burn its timeout), or when the renderer refuses to engage
    /// (bit-perfect stream, live crossfade, drained ring).
    ///
    /// The bounded wait polls `transport_fade_idle()` at 10 ms; the deadline
    /// is the (clamped ≤ 500 ms) ramp length + a 250 ms margin, so a stuck
    /// ramp can only delay — never wedge — teardown (the logout/redb-relock
    /// path runs through here).
    async fn run_stop_fade(&self) {
        if !self.fade.fade_on_stop || self.paused || !self.playing {
            return;
        }
        self.run_bounded_out_fade(u64::from(self.fade.fade_stop_ms))
            .await;
    }

    /// The shared bounded out-ramp body of the M5 stop fade and the M6
    /// radio-switch fade: engage the renderer's stop ramp (which may refuse
    /// — bit-perfect stream, live crossfade, drained ring — in which case
    /// this returns immediately) and poll `transport_fade_idle()` at 10 ms
    /// until it completes or the deadline (`dur_ms` + 250 ms margin) trips.
    /// Callers gate on their own enable + playing/paused state.
    async fn run_bounded_out_fade(&self, dur_ms: u64) {
        let engaged = { self.renderer.lock().begin_stop_fade(dur_ms) };
        if !engaged {
            return;
        }
        let deadline = std::time::Duration::from_millis(dur_ms + 250);
        let started = std::time::Instant::now();
        while started.elapsed() < deadline {
            tokio::time::sleep(tokio::time::Duration::from_millis(10)).await;
            if self.renderer.lock().transport_fade_idle() {
                debug!("🎚️ [ENGINE] out-ramp completed in {:?}", started.elapsed());
                return;
            }
        }
        warn!(
            "🎚️ [ENGINE] out-ramp did not complete within {:?} — proceeding with teardown",
            deadline
        );
    }

    /// Stop
    ///
    /// Runs the M5 stop out-ramp first (see [`Self::run_stop_fade`]) — the
    /// ramp needs the render thread, which the teardown below joins.
    pub async fn stop(&mut self) {
        // Counted even when already stopped: a Stop pressed just after the
        // track ended overtakes that track's completion.
        self.stops = self.stops.wrapping_add(1);
        if !self.playing && !self.paused {
            return;
        }

        self.run_stop_fade().await;
        self.stop_without_fade().await;
    }

    /// [`Self::stop`], then let go of the track. `play()` starts whatever the
    /// engine holds, so once the queue is empty a song left here would play
    /// on over what is queued next.
    pub async fn stop_and_unload(&mut self) {
        self.stop().await;
        self.set_source(String::new(), crate::audio::SourceKind::Track, None, None)
            .await;
    }

    /// Stop for a RADIO SWITCH (the UI radio-start paths: play station /
    /// cycle station). With "Fade Radio Switches" enabled and something
    /// audibly playing, runs the fixed `RADIO_SWITCH_FADE_MS` out-ramp and
    /// arms the renderer's first-audio fade-in for the stream the upcoming
    /// `load_radio_stream` + `play` will build. Otherwise delegates to
    /// [`Self::stop`] — including its "Fade on Stop" semantics — so the
    /// switched-off path is byte-identical to the historical explicit stop
    /// these call sites used.
    pub async fn stop_for_radio_switch(&mut self) {
        if self.fade.fade_radio_transitions && self.playing && !self.paused {
            self.run_bounded_out_fade(crate::audio::renderer::RADIO_SWITCH_FADE_MS)
                .await;
            self.stop_without_fade().await;
            // Armed AFTER the teardown (renderer.stop() clears it) so the
            // next fresh start() — the radio stream `load_radio_stream` + `play`
            // are about to build — fades in from its first real sample.
            self.renderer.lock().request_switch_fade_in();
        } else {
            self.stop().await;
        }
    }

    /// The teardown body of [`Self::stop`], with no transport fade. This is
    /// also the variant `set_source` uses for its internal stop on a track
    /// change: skip transitions are M7's domain ("Fade on Skip" gets its own
    /// mode + duration there), so "Fade on Stop" must not leak a ramp into
    /// every manual track switch.
    async fn stop_without_fade(&mut self) {
        self.settling_seek = None;
        self.reopening = None;
        if !self.playing && !self.paused {
            return;
        }

        // End any live blend on the queue's track: a skip blend is promoted,
        // so `self.source` names the track the queue shows and a later Play
        // starts it (not the outgoing); an auto blend is cancelled. From
        // `set_source` the promotion is wasted work before the teardown.
        self.end_crossfade_on_queue_track().await;

        // Unconditionally disarm renderer's crossfade trigger.
        // The line above skips when nothing is live, but the renderer may
        // still be armed from prepare_next_for_gapless() (or re-armed by a
        // promotion's finalize).
        {
            self.renderer.lock().disarm_crossfade();
        }

        // Stop decoding loop by advancing the generation counter.
        // Any running loop will see the mismatch and exit.
        self.decode_loop.supersede();

        // Stop render thread
        self.stop_render_thread();

        self.reset_next_track().await;
        {
            let mut renderer = self.renderer.lock();
            renderer.stop();
        }

        self.playing = false;
        self.paused = false;
        self.position = 0;
        self.duration = 0;
        self.channels.live_bitrate.store(0, Ordering::Relaxed);
        self.live_sample_rate.store(0, Ordering::Relaxed);
        self.state = PlaybackState::Stopped;
    }

    /// Seek to position (milliseconds)
    ///
    /// Stops the decoding loop temporarily, performs the seek, then restarts.
    /// This ensures the decoder lock is available for seeking. A stream
    /// sized from the song's start seeks within its bytes; a transcode
    /// nokkvi asked for, on a server that honours `timeOffset`, is opened
    /// again at the target ([`open_for_seek`]), its HTTP under the
    /// engine lock like a range seek's, but before anything stops: the old
    /// stream plays on until the new one is open ([`Self::land_reopen`]).
    /// Neither moves the source generation.
    pub async fn seek(&mut self, position_ms: u64) -> SeekOutcome {
        match self.begin_seek(position_ms).await {
            SeekBegun::Done(outcome) => outcome,
            SeekBegun::Reopen(ticket) => {
                let answer = ticket.open().await;
                self.finish_seek(answer).await
            }
        }
    }

    /// The first half of a seek, under the engine lock. A track that seeks
    /// in ranges (or can't seek, or whose seek is deferred to a skip target)
    /// is done here. One that seeks by reopening its stream hands back a
    /// [`ReopenTicket`]: the caller releases the engine lock, opens it
    /// ([`ReopenTicket::open`]) and lands the answer with
    /// [`Self::finish_seek`]. The old stream plays on meanwhile and a live
    /// blend keeps blending, so a slow server costs no silence and a failed
    /// reopen leaves playback exactly as it was; [`Self::position`] reports
    /// the target.
    pub async fn begin_seek(&mut self, position_ms: u64) -> SeekBegun {
        use tracing::debug;

        // This seek replaces a relative seek still settling.
        self.settling_seek = None;
        self.reopening = None;

        // A planned skip's decoder is still building (the queue already
        // names the target): the seek is aimed at the target, not the
        // outgoing. Record it and leave the outgoing alone — seeking it would
        // be lost at the fire, and the re-arm at the end would arm an auto
        // blend against the already-advanced cursor. The target applies it
        // when it lands (`apply_deferred_skip_seek`).
        if self.skip_fade_window_pending() {
            let plan_generation = self.channels.source_generation.current();
            debug!(
                "🔍 [SEEK] Skip-fade build window open — deferring {position_ms}ms to the skip \
                 target (plan generation {plan_generation})"
            );
            self.deferred_skip_seek = Some(DeferredSkipSeek {
                plan_generation,
                position_ms,
            });
            return SeekBegun::Done(SeekOutcome::Settled);
        }

        // A track the server sends without a length (a live transcode) that
        // can't be reopened at an offset is read once from front to back: a
        // format reader can't go back, and going forward means reading
        // through every byte up to the target under the engine lock. Refuse,
        // and leave playback untouched: an auto blend keeps running, and a
        // skip blend toward such a target is not cut short by a promotion.
        // (The build window returned above, so the target's stream is known
        // here.)
        if !self.seekable() {
            debug!("🔍 [SEEK] Refused - the track the queue names can't seek");
            return SeekBegun::Done(SeekOutcome::Settled);
        }

        let seek_start = std::time::Instant::now();
        debug!(
            "🔍 [SEEK] Starting seek to {}ms (duration={}ms)",
            position_ms, self.duration
        );

        if self.duration == 0 {
            debug!("🔍 [SEEK] Aborting - duration is 0");
            return SeekBegun::Done(SeekOutcome::Settled);
        }

        // A seek has already ended this track and the next one is on its
        // way: seeking to the end again (a held key's repeats) would only
        // start that over. Once the decode loop has joined the next track,
        // no place in this one is left to go to either.
        if self.track_ended_by_seek()
            && (position_ms >= self.duration || self.gapless_transition_info.lock().await.is_some())
        {
            debug!("🔍 [SEEK] The track is at its end already - nothing to seek");
            return SeekBegun::Done(SeekOutcome::Settled);
        }
        // Inside a skip blend the track is the incoming, judged once it is
        // promoted (`complete_seek`).
        if !self.crossfade.skip_fade && self.is_another_tracks_place(position_ms) {
            return SeekBegun::Done(SeekOutcome::Settled);
        }

        // A seek is aimed at the track the UI shows. Inside a SKIP blend that
        // is the incoming (the queue already names it), so promote it and seek
        // the promoted decoder; the clamp below then reads the promoted
        // track's duration. An AUTO blend is cancelled back to its outgoing,
        // which the UI still shows. This sits BELOW the duration guard: a
        // refused seek must leave an auto blend running, and a skip blend
        // never gets there (its fire refuses an unknown outgoing duration).
        // A blend the render thread already finished is the exception
        // (`finish_a_blend_the_renderer_ended`).
        if self.finish_a_blend_the_renderer_ended().await {
            return SeekBegun::Done(SeekOutcome::Settled);
        }

        let Some(candidate) = self.reopen_candidate().await else {
            return SeekBegun::Done(self.complete_seek(position_ms, None, seek_start).await);
        };
        // The repeat of a seek whose reopen just landed (a drag let go where
        // it was pressed sends two): the stream already stands there.
        if self.landed_reopen.is_some_and(|landed| {
            landed.pos == position_ms.min(self.duration)
                && landed.generation == self.channels.source_generation.current()
                && landed.at.elapsed() < REPEAT_SEEK_WINDOW
        }) {
            debug!("🔍 [SEEK] Repeat of the seek that just landed at {position_ms}ms — skipped");
            return SeekBegun::Done(SeekOutcome::Settled);
        }
        self.reopen_serial += 1;
        self.reopening = Some(Reopening {
            serial: self.reopen_serial,
            target_ms: position_ms.min(self.duration),
            generation: self.channels.source_generation.current(),
        });
        SeekBegun::Reopen(ReopenTicket {
            serial: self.reopen_serial,
            position_ms,
            candidate,
            timeout: self.reopen_answer_timeout,
            offset_supported: self.transcode_offset_supported(),
            engine_duration_ms: self.duration,
            signals_before: self.renderer.lock().engine_signals_sent(),
        })
    }

    /// The second half of a seek that reopened its stream: land `answer`
    /// under the engine lock. Dropped when it is no longer the newest seek
    /// or the track it was aimed at is no longer the one playing (it ended,
    /// a blend into the next song finished, the user moved on, playback
    /// stopped). A failed open leaves the old stream playing and is told
    /// once ([`Self::take_seek_failure`]).
    ///
    /// The render thread may have signalled just before this took the lock,
    /// with its callback still queued behind it: a blend it finished is
    /// finalized here ([`Self::finish_a_blend_the_renderer_ended`]) and the
    /// seek dropped; after any other signal the source generation moves, so
    /// a callback still queued (about the stream the seek replaces) is
    /// dropped instead of running against the seeked state.
    pub async fn finish_seek(&mut self, answer: ReopenAnswer) -> SeekOutcome {
        use tracing::debug;

        // A relative seek settling since (a held key) replaces this one
        // too: it goes to the server in its own time.
        let current = self.settling_target().is_none()
            && self.reopening.is_some_and(|reopening| {
                reopening.serial == answer.serial
                    && reopening.generation == self.channels.source_generation.current()
            });
        if !current {
            debug!("🔍 [SEEK] The track or the seek changed while its stream reopened — dropped");
            if self
                .reopening
                .is_some_and(|reopening| reopening.serial == answer.serial)
            {
                self.reopening = None;
            }
            return SeekOutcome::Settled;
        }
        self.reopening = None;
        let reopen = match answer.result {
            Ok(reopen) => reopen,
            Err(failure) => {
                self.seek_failure = Some(failure);
                debug!(
                    "🔍 [SEEK] Reopen failed ({failure:?}) — the old stream plays on, untouched"
                );
                return SeekOutcome::Settled;
            }
        };
        let signalled = {
            let mut renderer = self.renderer.lock();
            renderer.disarm_crossfade();
            renderer.engine_signals_sent() != answer.signals_before
        };
        if self.finish_a_blend_the_renderer_ended().await {
            return SeekOutcome::Settled;
        }
        if signalled {
            debug!(
                "🔍 [SEEK] The render thread signalled while the stream reopened — moving the \
                 source generation so a signal still queued is dropped"
            );
            self.channels.source_generation.bump_for_user_action();
        }
        self.complete_seek(answer.position_ms, reopen, std::time::Instant::now())
            .await
    }

    /// The rest of a seek once its stream is known: `reopen` is the stream
    /// a reopening seek opened, `None` for a seek in ranges.
    async fn complete_seek(
        &mut self,
        position_ms: u64,
        reopen: Option<(ReopenPlan, ReopenOpened)>,
        seek_start: std::time::Instant,
    ) -> SeekOutcome {
        use tracing::{debug, trace, warn};

        let outcome = match self.end_crossfade_on_queue_track().await {
            BlendEnding::CancelledAutoBlend => SeekOutcome::AbandonedAutoCrossfade,
            BlendEnding::NoneLive | BlendEnding::PromotedSkipTarget => SeekOutcome::Settled,
        };
        // Belt and braces: the check above already judged a skip target by
        // its stream. Had a promotion still brought in one that can't seek,
        // its decode loop is already running: refuse and leave it.
        if !Self::reads_in_ranges(&self.stream)
            && !self.reopens_by_offset(self.stream.delivery, &self.source)
        {
            debug!(
                "🔍 [SEEK] Refused - the promoted track can't seek ({:?})",
                self.stream.delivery
            );
            return outcome;
        }

        if self.is_another_tracks_place(position_ms) {
            return outcome;
        }

        // Idempotent after `end_crossfade_on_queue_track`; kept for its
        // renderer disarm (the re-arm at the end restores a prepared
        // transition's trigger against the new position).
        self.cancel_crossfade().await;

        // Clear EOF — decoder will restart from seek position
        self.channels.decoder_eof.store(false, Ordering::Release);

        self.decode_loop.supersede();

        // Give the decoding loop time to notice the flag and release the lock
        trace!("🔍 [SEEK] Waiting for decoding loop to release lock");
        tokio::time::sleep(tokio::time::Duration::from_millis(20)).await;

        // NOW we can safely acquire the lock for the init check
        let decoder_initialized = {
            trace!("🔍 [SEEK] Acquiring decoder lock for init check...");
            let lock_start = std::time::Instant::now();
            let decoder = self.decoder.lock().await;
            trace!(
                "🔍 [SEEK] Decoder lock acquired in {:?}",
                lock_start.elapsed()
            );
            decoder.is_initialized()
        };

        if !decoder_initialized {
            debug!("🔍 [SEEK] Aborting - decoder not initialized");
            // Restart the decoding loop (start_decoding_loop handles generation)
            self.start_decoding_loop();
            return outcome;
        }

        // Set seeking flag to prevent EOF detection during seek
        trace!("🔍 [SEEK] Setting seeking flag");
        self.seeking.store(true, Ordering::Release);

        let how = if let Some((plan, opened)) = reopen {
            self.land_reopen(&plan, opened).await;
            None
        } else {
            let decoder = self.decoder.lock().await;
            Some(self.decoder_seek(&decoder))
        };
        if how != Some(DecoderSeek::Range) {
            if how.is_some() {
                // The decoder that plays now can't range-seek and was not
                // reopened above: it changed under the seek.
                debug!("🔍 [SEEK] Refused - the playing decoder can't seek in ranges");
            }
            self.resume_decoding();
            self.seeking.store(false, Ordering::Release);
            self.rearm_crossfade_if_prepared().await;
            debug!(
                "🔍 [SEEK] Seek completed in {:?} total",
                seek_start.elapsed()
            );
            return outcome;
        }

        let pos = position_ms.min(self.duration);

        // Acquire the async decoder lock natively, then use block_in_place
        // for the blocking HTTP I/O (RangeHttpReader uses reqwest::blocking).
        // This matches the proven pattern in play() and the decode loop.
        trace!("🔍 [SEEK] Acquiring decoder lock...");
        let lock_start = std::time::Instant::now();
        let mut decoder = self.decoder.lock().await;
        trace!(
            "🔍 [SEEK] Decoder lock acquired in {:?}",
            lock_start.elapsed()
        );

        let blocking_start = std::time::Instant::now();
        let landing = tokio::task::block_in_place(|| {
            trace!("🔍 [SEEK] Calling decoder.seek({})", pos);
            let seek_op_start = std::time::Instant::now();
            let landing = decoder.seek_to(pos);
            let seek_ok = landing == SeekLanding::Landed;
            debug!(
                "🔍 [SEEK] decoder.seek() completed in {:?}, success={}",
                seek_op_start.elapsed(),
                seek_ok
            );

            if seek_ok {
                trace!("🔍 [SEEK] Acquiring renderer lock...");
                let mut renderer = self.renderer.lock();
                renderer.seek(pos);

                // PREBUFFERING: Queue initial buffers after seek
                // (`SEEK_PREBUFFER_COUNT` is module-scope — see top of file.)
                trace!("🔍 [SEEK] Prebuffering {} buffers", SEEK_PREBUFFER_COUNT);

                for i in 0..SEEK_PREBUFFER_COUNT {
                    // Bare call — already inside the outer block_in_place closure.
                    if let Some(samples) = decode_one_chunk(&mut decoder) {
                        renderer.write_samples(&samples);
                        trace!(
                            "🔍 [SEEK] Queued prebuffer {}/{}",
                            i + 1,
                            SEEK_PREBUFFER_COUNT
                        );
                    } else {
                        trace!(
                            "🔍 [SEEK] Prebuffering stopped at {}/{} (no more data)",
                            i + 1,
                            SEEK_PREBUFFER_COUNT
                        );
                        break;
                    }
                }
            }

            landing
        });
        drop(decoder);
        debug!(
            "🔍 [SEEK] Seek + prebuffer completed in {:?}, success={}",
            blocking_start.elapsed(),
            landing == SeekLanding::Landed
        );

        match landing {
            SeekLanding::Landed => {
                self.leave_seeked_end();
                self.position = pos;
            }
            // The decode loop joined the next track while the seek waited
            // for it: the one it was aimed at is over, and the end found is
            // the next one's.
            SeekLanding::PastEnd if self.gapless_transition_info.lock().await.is_some() => {
                debug!("🔍 [SEEK] The next track has joined - seek dropped");
            }
            SeekLanding::PastEnd => self.end_track_at(pos).await,
            SeekLanding::Failed => warn!("🔍 [SEEK] Seek operation failed!"),
        }

        // Restart the decoding loop
        trace!("🔍 [SEEK] Restarting decoding loop");
        self.resume_decoding();

        // Clear seeking flag
        trace!("🔍 [SEEK] Clearing seeking flag");
        self.seeking.store(false, Ordering::Release);

        // Re-arm the crossfade against the already-prepared next track. The seek
        // cancelled the in-flight crossfade above (its timing was stale), but the
        // prepared decoder is still valid. Without this, seeking near the track
        // end disarms the crossfade and the transition falls back to a gapless
        // hard-cut — and a drag arrives as two seeks (its press, its release), so
        // a second seek cancels the arm a fresh prep just set while no new prep
        // re-arms (the slot is already prepared). Re-arming here closes that race.
        self.rearm_crossfade_if_prepared().await;

        debug!(
            "🔍 [SEEK] Seek completed in {:?} total",
            seek_start.elapsed()
        );
        outcome
    }

    /// The render thread finalizes its half of a blend first (it promotes
    /// the incoming and leaves Active), and only the dispatched
    /// `on_renderer_finished` then finalizes the engine. A seek in between
    /// (or one whose reopen waited for the server while the blend ran out)
    /// would cancel an AUTO blend whose audio has already moved on, bringing
    /// the old song back after the next one was heard. Finish the engine
    /// half instead, exactly as `try_finalize_crossfade` would with the
    /// renderer no longer active (an auto blend's completion callback fires
    /// here, once; a skip blend's stays suppressed), and move the source
    /// generation so the already-dispatched `on_renderer_finished` fails the
    /// renderer's staleness gate instead of running against the seeked state
    /// (with a re-armed slot it would start a fresh blend from the seek
    /// position). The caller drops the seek: for an auto blend it was
    /// measured on the OUTGOING's timeline (the queue, and so the UI, still
    /// name the outgoing until the completion runs), and applied to the
    /// promoted track a target near the outgoing's end would end the
    /// incoming at once. Returns whether it finished one.
    async fn finish_a_blend_the_renderer_ended(&mut self) -> bool {
        let renderer_finalized =
            !self.crossfade.phase.is_idle() && !self.renderer.lock().is_crossfade_active();
        if renderer_finalized {
            debug!(
                "🔍 [SEEK] Blend already finished on the render thread — finalizing it; \
                 the seek aimed at the ended track is dropped"
            );
            self.finalize_crossfade_engine().await;
            self.channels.source_generation.bump_for_user_action();
        }
        renderer_finalized
    }

    /// The decoder a seek on the queue's track would open again, judged by
    /// the facts the engine keeps alone (no decoder lock, so a track that
    /// seeks in ranges never waits on one here): a skip blend's incoming,
    /// which the seek promotes, else the playing decoder, which after an
    /// inline gapless swap whose completion has not run is already the next
    /// song.
    async fn reopen_candidate(&self) -> Option<ReopenCandidate> {
        if self.crossfade.skip_fade {
            let (CrossfadePhase::Active {
                decoder,
                incoming_source,
            }
            | CrossfadePhase::OutgoingFinished {
                decoder,
                incoming_source,
            }) = &self.crossfade.phase
            else {
                return None;
            };
            return self
                .reopens_for(&self.crossfade.skip_target, incoming_source)
                .then(|| ReopenCandidate::SkipIncoming(decoder.clone()));
        }
        let pending = self.gapless_transition_info.lock().await.clone();
        let (facts, source) = match &pending {
            Some(info) => (&info.stream, info.source.as_str()),
            None => (&self.stream, self.source.as_str()),
        };
        self.reopens_for(facts, source)
            .then(|| ReopenCandidate::Playing(self.decoder.clone()))
    }

    /// Whether a track of these facts, at `url`, seeks by reopening.
    fn reopens_for(&self, facts: &StreamFacts, url: &str) -> bool {
        !Self::reads_in_ranges(facts) && self.reopens_by_offset(facts.delivery, url)
    }

    /// Put a seek's reopened stream in place of the playing one, called
    /// with the decode loop superseded and the seeking flag set (the caller
    /// restarts the loop). The playing decoder must still be the track the
    /// plan was made for: one the decode loop swapped in meanwhile (the old
    /// track reached its end while the new stream opened) is left alone,
    /// with the seek dropped, as it was aimed at a track that is over. Past
    /// the song's end the track ends ([`Self::end_track_at`]). The track's
    /// source, duration and source generation stay; its stream facts record
    /// the new offset (on the swapped-in track whose completion has not
    /// promoted it yet, they ride its pending transition). The engine's
    /// format and rate follow the new stream at once either way: they
    /// describe what the decoder and the output play, which the crossfade
    /// gate and the next load compare against.
    async fn land_reopen(&mut self, plan: &ReopenPlan, opened: ReopenOpened) {
        let mut decoder = self.decoder.lock().await;
        if decoder.url() != plan.hints.url() {
            debug!("🔍 [SEEK] The track changed while its stream reopened — seek dropped");
            return;
        }
        let (reopened, pos) = match opened {
            ReopenOpened::PastEnd => {
                drop(decoder);
                self.end_track_at(plan.whole_ms).await;
                return;
            }
            ReopenOpened::Ready { decoder, pos } => (decoder, pos),
        };
        let format = reopened.format().clone();
        let facts = StreamFacts::of(&reopened);
        *decoder = *reopened;
        tokio::task::block_in_place(|| {
            let mut renderer = self.renderer.lock();
            if let Err(e) = renderer.seek_into(pos, &format) {
                error!("🔍 [SEEK] The output could not take the reopened stream: {e:#}");
            }
            for _ in 0..SEEK_PREBUFFER_COUNT {
                let Some(samples) = decode_one_chunk(&mut decoder) else {
                    break;
                };
                renderer.write_samples(&samples);
            }
        });
        drop(decoder);
        self.leave_seeked_end();
        self.position = pos;
        self.live_sample_rate
            .store(format.sample_rate(), Ordering::Relaxed);
        self.current_format = format.clone();

        let pending_swap = self.gapless_transition_info.clone();
        let mut pending_swap = pending_swap.lock().await;
        if let Some(info) = pending_swap.as_mut() {
            info.format = format;
            info.stream = facts;
        } else {
            drop(pending_swap);
            self.stream = facts;
        }
        self.landed_reopen = Some(LandedReopen {
            pos,
            at: std::time::Instant::now(),
            generation: self.channels.source_generation.current(),
        });
        debug!("🔍 [SEEK] Reopened at {pos}ms");
    }

    /// End the playing track at `end_ms`, its end, where a seek asked it to
    /// go: its decoder reads no further and the renderer drops the old
    /// place's buffered audio, its clock at the end. The decode loop then
    /// takes the EOF path (gapless swap or completion), as at a natural end.
    /// Called with that loop superseded, so nothing else holds the decoder;
    /// [`Self::resume_decoding`] lets it go on.
    async fn end_track_at(&mut self, end_ms: u64) {
        debug!("🔍 [SEEK] {end_ms}ms is the song's end: the track ends");
        self.decoder.lock().await.end_here();
        self.renderer.lock().seek(end_ms);
        self.position = end_ms;
        self.set_track_ended_by_seek(true);
    }

    /// A seek landed in the track, which no longer sits at an end a seek had
    /// taken it to. The render thread may have signalled that end by now,
    /// with its callback waiting behind this seek for the engine lock: the
    /// source generation moves so that it is dropped. Run against the new
    /// place, it would fire the prepared track's crossfade there.
    ///
    /// The next-track epoch moves too, so that the UI's prep latch reopens:
    /// no prep was made at the end, and the seek there may have ended a blend
    /// that had taken the last one. One that is still prepared stays.
    fn leave_seeked_end(&mut self) {
        if self.track_ended_by_seek() {
            self.set_track_ended_by_seek(false);
            self.channels.source_generation.bump_for_user_action();
            self.next_track_epoch = self.next_track_epoch.wrapping_add(1);
        }
    }

    /// Let the decode loop go on after a seek. At an end that a paused seek
    /// reached it waits for Play, which starts it: reading on would join the
    /// next track and move the queue under the pause.
    fn resume_decoding(&self) {
        if self.track_ended_by_seek() && self.paused {
            return;
        }
        self.start_decoding_loop();
    }

    /// Whether `position_ms` lies past the end of the engine's track, by more
    /// than two readings of its length differ: the seek was asked for while a
    /// longer track played (one that waited for its turn while the user
    /// skipped). It is dropped. Clamped to this track's end instead, it would
    /// end the track the user went to. A step past the end is clamped by its
    /// caller (`PlaybackController::seek_relative`).
    fn is_another_tracks_place(&self, position_ms: u64) -> bool {
        let another = position_ms > self.duration.saturating_add(PAST_END_SLACK_MS);
        if another {
            debug!(
                "🔍 [SEEK] {position_ms}ms is past this track ({}ms): aimed at another one, dropped",
                self.duration
            );
        }
        another
    }

    /// Whether the coming transition blends nothing: the policy says so for
    /// this one (M4), or a seek ended the track, which leaves no audio of it
    /// to blend out.
    fn blend_suppressed(&self) -> bool {
        self.crossfade.suppress_this_transition || self.track_ended_by_seek()
    }

    /// Arm the renderer crossfade trigger from the engine's current crossfade
    /// settings against an incoming track of `incoming_duration_ms`.
    ///
    /// Reads `crossfade_duration_ms` / `next_format` / `duration` (the OUTGOING
    /// track's duration) from `&self` and hands them, with `incoming_duration_ms`
    /// last, to [`AudioRenderer::arm_crossfade`] in a single statement so the
    /// sync `parking_lot` guard is born and dropped without ever straddling an
    /// `.await`. Callers keep both the eligibility (`crossfade_eligible`) and the
    /// non-zero-duration guards at their own sites; the one gate owned HERE is
    /// [`Self::blend_suppressed`], because this helper is the
    /// single funnel for BOTH arm sites — `store_prepared_decoder` and the
    /// rearm-after-seek `rearm_crossfade_if_prepared` (gating only at the store
    /// would let a seek re-arm a suppressed transition). A suppressed arm also
    /// disarms any stale Armed state so the renderer can never disagree with
    /// the flag (invariant 4's dual-site agreement, extended to the policy
    /// gate). Does not touch `self.gapless`. The renderer's own
    /// `crossfade_blocked` / min-duration gates decide whether the arm
    /// actually takes.
    fn arm_renderer_crossfade(&self, incoming_duration_ms: u64) {
        if self.blend_suppressed() {
            debug!(
                "🔀 [ENGINE] Crossfade arm SUPPRESSED for this transition (policy: gapless join, \
                 or a seek ended the track)"
            );
            self.renderer.lock().disarm_crossfade();
            return;
        }
        self.renderer.lock().arm_crossfade(
            &self.next_format,
            crate::audio::renderer::CrossfadeLengths {
                // Effective = per-transition bar-snap override when staged (M8),
                // else the global setting.
                requested_ms: self.crossfade.effective_duration_ms(),
                outgoing_ms: self.duration,
                incoming_ms: incoming_duration_ms,
                min_track_ms: self.crossfade.min_track_ms(),
            },
        );
    }

    /// Re-arm the renderer crossfade against an already-prepared next track,
    /// no-op when nothing is prepared, crossfade is ineligible, or the format
    /// pair can't crossfade (the renderer's `arm_crossfade` gate decides the
    /// last part). Mirrors the arm in [`Self::store_prepared_decoder`] but reads
    /// the incoming duration from the existing prepared slot rather than a fresh
    /// decoder, so a seek doesn't need a re-prep to restore the armed trigger.
    async fn rearm_crossfade_if_prepared(&mut self) {
        let prepared = {
            let slot = self.gapless.lock().await;
            if !slot.is_prepared() {
                return;
            }
            slot.decoder
                .as_ref()
                .map(|d| (d.duration(), d.format().clone(), slot.replay_gain.clone()))
        };
        let Some((incoming_duration, incoming_format, replay_gain)) = prepared else {
            return;
        };
        // Re-stage the slot's ReplayGain: the finalize-time re-arm (M7
        // mid-fade store) runs AFTER `finalize_crossfade` consumed the live
        // blend's staged copy into `current_replay_gain`, and the renderer's
        // crossfade trigger builds the incoming stream from the staged copy.
        // Staged before the eligibility gate, as the ordinary store path
        // does (the gapless consumers read the slot's own copy, so they
        // don't depend on it). Redundant-but-consistent on the seek-rearm
        // path (same value the store already staged).
        self.renderer
            .lock()
            .set_pending_crossfade_replay_gain(replay_gain);
        if !self.crossfade.crossfade_eligible() || self.crossfade.effective_duration_ms() == 0 {
            return;
        }
        // Re-derive the incoming format from the slot itself: the
        // finalize-time re-arm (M7 mid-fade store) runs AFTER
        // `finalize_crossfade_engine` cleared `next_format`, and the arm
        // reads that field. Redundant-but-consistent on the seek-rearm path.
        self.next_format = incoming_format;
        self.arm_renderer_crossfade(incoming_duration);
    }

    /// Atomic pair: set source → stash ReplayGain. The caller still invokes
    /// `play()` afterward, but the source-update + RG-stash pair is
    /// uncuttable. Replaces the historical `set_pending_replay_gain` +
    /// `load_track` / `set_source` pairing in `PlaybackController`.
    ///
    /// The stash comes AFTER `set_source`: its teardown of the outgoing can
    /// promote a live skip blend ([`Self::end_crossfade_on_queue_track`]),
    /// which stages the promoted track's tags for the next rebuild. Stashing
    /// first would let that teardown overwrite the new track's tags.
    pub async fn load_track_with_rg(
        &mut self,
        url: &str,
        rg: Option<crate::types::song::ReplayGain>,
        expected_duration_ms: Option<u64>,
        expected_file_size: Option<u64>,
    ) {
        self.load_with_rg(
            url,
            rg,
            SourceKind::Track,
            expected_duration_ms,
            expected_file_size,
        )
        .await;
    }

    /// The body of [`Self::load_track_with_rg`] and
    /// [`Self::load_radio_stream`]: the source first, then the stash.
    async fn load_with_rg(
        &mut self,
        url: &str,
        rg: Option<crate::types::song::ReplayGain>,
        kind: SourceKind,
        expected_duration_ms: Option<u64>,
        expected_file_size: Option<u64>,
    ) {
        self.set_source(
            url.to_string(),
            kind,
            expected_duration_ms,
            expected_file_size,
        )
        .await;
        self.renderer.lock().set_pending_replay_gain(rg);
    }

    /// Load an internet radio stream as the source: every UI radio start
    /// (play a station, cycle stations) goes through here, then `play()`.
    ///
    /// A stream carries no ReplayGain tags, so this stages `None`, the same
    /// as an untagged track (the fallback dB, or AGC when "fall back to AGC"
    /// is on). A bare `set_source` would leave the last queue song's tags (or
    /// a promoted blend's) staged, and the station would build at that level.
    /// No expected duration: the stream is infinite. It loads as a
    /// [`SourceKind::Station`], so it stays a live stream (reconnected when
    /// it drops) even when its server sends no ICY headers. The order is
    /// [`Self::load_track_with_rg`]'s: the source first, then the stash.
    pub async fn load_radio_stream(&mut self, url: &str) {
        self.load_with_rg(url, None, SourceKind::Station, None, None)
            .await;
    }

    /// Apply the controller's per-transition verdicts (M4 suppress + M8
    /// bar-snap override + M8 gap offset) to the coordinator/channels. Called
    /// from BOTH `store_prepared_decoder` branches, after any internal
    /// reset (`discard_next_track`); the counterpart clears live in `reset_next_track`.
    fn apply_transition_directives(&mut self, directives: &PreparedTransitionDirectives) {
        self.crossfade.suppress_this_transition = directives.suppress_crossfade;
        self.crossfade.duration_override_ms = directives.duration_override_ms;
        // Invariant 9: the decode-loop watermark mirror must cover the
        // duration that will actually play — a +1-bar snap needs the bigger
        // cushion BEFORE the fade fires. Stored unconditionally at the
        // EFFECTIVE value (override or global) so the mid-blend store branch
        // — which skips the internal reset (`discard_next_track`) and therefore its
        // restore — can never leave the PREVIOUS transition's override
        // leaking under a no-override prep. `reset_next_track` restores the
        // global.
        self.channels
            .crossfade_duration_shared
            .store(self.crossfade.effective_duration_ms(), Ordering::Relaxed);
        self.channels
            .gap_offset_ms
            .store(directives.gap_offset_ms, Ordering::Release);
    }

    /// The snapshot a gapless prep takes before it peeks the queue; see
    /// [`PrepTicket`].
    pub async fn prep_ticket(&self) -> PrepTicket {
        PrepTicket {
            epoch: self.next_track_epoch,
            slot_takes: self.gapless.lock().await.takes,
        }
    }

    /// [`Self::store_prepared_decoder`] for a prep holding `ticket`. Refuses
    /// (returns `false`) when a `reset_next_track` landed since (the prep was
    /// built for a queue that has changed, and installing it would play the
    /// old next track under the new queue's label) or when a prepared track
    /// was taken out since (two preps of one epoch overlapped and the first
    /// already played; the second would install that track as its own next).
    /// Production preps store through here.
    pub async fn store_prepared_decoder_if_current(
        &mut self,
        ticket: PrepTicket,
        decoder: AudioDecoder,
        url: String,
        replay_gain: Option<crate::types::song::ReplayGain>,
        directives: PreparedTransitionDirectives,
    ) -> bool {
        if ticket.epoch != self.next_track_epoch {
            debug!(
                " [GAPLESS] Prep outlived a next-track reset (epoch {} → {}) — not stored: {}",
                ticket.epoch,
                self.next_track_epoch,
                redact_subsonic_url(&url)
            );
            return false;
        }
        let stored = self
            .store_prepared(
                Some(ticket.slot_takes),
                decoder,
                url.clone(),
                replay_gain,
                directives,
            )
            .await;
        if !stored {
            debug!(
                " [GAPLESS] A prepared track was taken since this prep started — not stored: {}",
                redact_subsonic_url(&url)
            );
        }
        stored
    }

    /// Store an already-initialized decoder for gapless playback.
    /// This is the preferred method for gapless prep because it doesn't block
    /// the engine lock during network I/O, allowing the visualizer to continue.
    ///
    /// `directives` carries the controller's per-transition verdicts
    /// (computed at prep time from `Song` metadata the engine boundary
    /// doesn't have): the M4 crossfade-vs-gapless suppress flag, the M8
    /// bar-snap duration override, and the M8 gap-offset silence length. All
    /// three follow the same lifecycle — applied AFTER this method's internal
    /// reset (`discard_next_track`), cleared BY `reset_next_track`.
    ///
    /// Caller should:
    /// 1. Create and init the decoder OUTSIDE of engine lock (do the download)
    /// 2. Call this method briefly to store the ready decoder
    pub async fn store_prepared_decoder(
        &mut self,
        decoder: AudioDecoder,
        url: String,
        replay_gain: Option<crate::types::song::ReplayGain>,
        directives: PreparedTransitionDirectives,
    ) {
        self.store_prepared(None, decoder, url, replay_gain, directives)
            .await;
    }

    /// Body of the two store entry points. `expected_takes` is the checked
    /// path's slot snapshot ([`GaplessSlot::fill`]); returns whether it stored
    /// (the unchecked path also skips an empty URL or the playing source).
    async fn store_prepared(
        &mut self,
        expected_takes: Option<u64>,
        decoder: AudioDecoder,
        url: String,
        replay_gain: Option<crate::types::song::ReplayGain>,
        directives: PreparedTransitionDirectives,
    ) -> bool {
        // Check if we should store this decoder
        if url.is_empty() || url == self.source {
            return false;
        }

        // M7: a prep landing while a blend is LIVE — or while a planned
        // manual skip's build window is open — must not reset/cancel/arm.
        // The manual-skip fade exposes both windows for real: the cursor
        // advances at skip time, the UI's song-change re-opens its gapless
        // prep latch, and a prep for the track AFTER the skip target can
        // complete mid-fade (the reset spares a skip blend, but the arm below
        // would overwrite its Active state, and the reset would cancel a
        // live AUTO blend) or mid-BUILD (arming would let the position
        // trigger fire an auto blend against the already-advanced cursor
        // before the skip's own fire). Store the slot WITHOUT the reset and WITHOUT
        // arming (`arm_crossfade` would overwrite the Active variant —
        // Armed and Active are one enum); `finalize_crossfade_engine`
        // re-arms from the slot once the incoming is promoted.
        //
        // The prep's ReplayGain rides the SLOT here, never the renderer's
        // `pending_crossfade_replay_gain`: that staging slot is owned by the
        // LIVE (or about-to-fire) blend's incoming — finalize promotes it
        // into `current_replay_gain`, so overwriting it would hand the
        // promoted track the WRONG tags and leave the re-armed next blend
        // with none. `rearm_crossfade_if_prepared` stages it after the
        // promotion consumed the live copy.
        if self.crossfade.is_crossfade_live(&self.renderer) || self.skip_fade_window_pending() {
            debug!(
                "🔀 [GAPLESS] Prep landed mid-blend/mid-skip-window — storing without reset/arm"
            );
            let format = decoder.format().clone();
            if !self
                .gapless
                .lock()
                .await
                .fill(expected_takes, decoder, url.clone(), replay_gain)
            {
                return false;
            }
            self.next_format = format;
            self.next_source = url;
            self.apply_transition_directives(&directives);
            return true;
        }

        // Only reset if we're actually going to store something new
        if self.next_source != url {
            self.discard_next_track().await;
        }

        // Per-transition policy verdicts (M4 suppress + M8 override/gap).
        // ORDERING IS LOAD-BEARING: applied AFTER the internal
        // reset (`discard_next_track`) above (which clears all three — setting earlier
        // would be silently wiped, losing a suppress verdict) and BEFORE the
        // `arm_renderer_crossfade` below (which gates on the flag and reads
        // the effective duration). Re-applied on EVERY store so a
        // re-preparation re-derives the verdicts in both directions.
        self.apply_transition_directives(&directives);

        let format = decoder.format().clone();
        let incoming_duration = decoder.duration();
        // The ReplayGain is recorded on the slot too so every later slot
        // consumer (finalize/seek re-arm, EOF-fallback fire) can re-stage it —
        // e.g. after a cancel dropped the renderer's staged copy.
        if !self.gapless.lock().await.fill(
            expected_takes,
            decoder,
            url.clone(),
            replay_gain.clone(),
        ) {
            // A track was taken since the prep's snapshot: the directives
            // applied above describe a transition that already happened.
            self.clear_transition_directives();
            return false;
        }
        self.next_format = format;
        self.next_source = url;

        // Stash the incoming track's ReplayGain so the renderer's crossfade
        // trigger builds the incoming stream at the right gain
        // (the gapless consumers read the slot's copy).
        self.renderer
            .lock()
            .set_pending_crossfade_replay_gain(replay_gain);

        // Arm the renderer to trigger crossfade when the queue drains. Crossfade
        // fires when the user's Crossfade toggle is on (bit-perfect Off) OR under
        // bit-perfect Relaxed, which runs its own same-rate crossfade even though
        // its mutually-exclusive Crossfade toggle is off. The renderer's
        // `crossfade_blocked` gate then decides per-transition (Relaxed crossfades
        // only a same-format change; Strict, which never reaches here, would
        // hard-cut all).
        if self.crossfade.crossfade_eligible() && self.crossfade.effective_duration_ms() > 0 {
            self.arm_renderer_crossfade(incoming_duration);
        }
        true
    }

    /// Consume gapless transition info that was set by the decode loop.
    /// Updates the engine's metadata (source, duration, format) to reflect
    /// the track that the decode loop has already swapped to.
    ///
    /// Drops the info instead when it is older than the last source change:
    /// the decoder it describes was replaced (`set_source` retires a pending
    /// info itself; this catches one the decode loop wrote just after). A
    /// planned skip moves the generation too, but replaces no decoder, so
    /// the swapped-in track it leaves playing is still promoted.
    pub async fn consume_gapless_transition(&mut self) {
        let info = self.gapless_transition_info.lock().await.take();
        if let Some(info) = info {
            if info.generation < self.source_change_generation {
                debug!(
                    "🎵 [GAPLESS] Dropping a stale transition to {} (swap generation {}, source changed at {})",
                    redact_subsonic_url(&info.source),
                    info.generation,
                    self.source_change_generation
                );
                return;
            }
            debug!(
                "🎵 [GAPLESS] Consuming transition: source={}, duration={}, format={:?}",
                redact_subsonic_url(&info.source),
                info.duration,
                info.format
            );
            self.promote_to_now_playing(info.source, info.format, info.duration, info.stream);
            // The swap only recorded these tags as the stream's (it can't
            // touch `pending_replay_gain`: a superseded decode loop could
            // overwrite a newer hard load's). Restage them here, under the
            // engine lock, so a Stop-then-Play rebuilds this track at its gain.
            self.renderer
                .lock()
                .set_pending_replay_gain(info.replay_gain);
        }
    }

    /// Record a track as now playing in the engine's own fields. This is the
    /// one copy of that bookkeeping for every transition that promotes an
    /// already-built decoder: the inline gapless swap (via
    /// [`Self::consume_gapless_transition`]), the crossfade finalize and
    /// [`Self::load_prepared_track`]. The caller installs the decoder and
    /// handles the renderer side, which differs per path.
    ///
    /// `next_format` normally described the track being promoted, so it is
    /// cleared (a prep stored mid-blend gets it back from
    /// `rearm_crossfade_if_prepared`).
    /// `next_source` is cleared only while it still names the promoted track:
    /// a prep stored mid-blend names the track after it.
    ///
    /// A relative seek still settling was aimed at the track this replaces,
    /// so it is dropped: not every promotion moves the source generation (an
    /// auto crossfade's finalize and `load_prepared_track` don't), and the
    /// settle would otherwise seek the promoted track to where the old one
    /// was meant to land.
    fn promote_to_now_playing(
        &mut self,
        source: String,
        format: AudioFormat,
        duration_ms: u64,
        stream: StreamFacts,
    ) {
        self.settling_seek = None;
        self.reopening = None;
        self.set_track_ended_by_seek(false);
        if self.next_source == source {
            self.next_source.clear();
        }
        self.source = source;
        self.live_sample_rate
            .store(format.sample_rate(), Ordering::Relaxed);
        self.current_format = format;
        self.duration = duration_ms;
        self.stream = stream;
        self.position = 0;
        self.next_format = AudioFormat::invalid();
    }

    // =========================================================================
    // Crossfade Engine API
    // =========================================================================

    /// Set crossfade enabled from settings.
    ///
    /// On a REAL change this also abandons any prepared/armed/in-flight
    /// transition via `reset_next_track`: the toggle flips
    /// `crossfade_eligible`, and the renderer's armed trigger fires on
    /// position alone — a blend armed under the old setting would start
    /// against an engine gate that now refuses (routing into the
    /// buffer-starvation wait) and orphan a silent incoming stream. Mirrors
    /// the `set_bit_perfect` contract below and the shuffle/repeat/consume
    /// mode-toggle contract. No-op when unchanged so a routine settings save
    /// (which re-applies every field) never disturbs an in-flight transition.
    ///
    /// `set_crossfade_duration` deliberately keeps its bare write: a duration
    /// change never flips eligibility (an armed trigger just fires once at
    /// the old offset), and cancelling a live blend on every slider step
    /// would hard-cut audio for a cosmetic knob.
    pub async fn set_crossfade_enabled(&mut self, enabled: bool) {
        let changed = self.crossfade.enabled != enabled;
        self.crossfade.enabled = enabled;
        if changed {
            self.reset_next_track().await;
        }
    }

    /// Set crossfade duration from settings (in seconds). While an M8
    /// bar-snap override is live the shared watermark mirror keeps the
    /// override (it describes the transition that will actually play);
    /// `reset_next_track` re-syncs the mirror to the new global when the
    /// override clears.
    pub fn set_crossfade_duration(&mut self, duration_secs: u32) {
        let ms = duration_secs as u64 * 1000;
        self.crossfade.duration_ms = ms;
        if self.crossfade.duration_override_ms.is_none() {
            self.channels
                .crossfade_duration_shared
                .store(ms, Ordering::Relaxed);
        }
    }

    /// Set the crossfade fade curve from settings — pushed to the renderer,
    /// which owns the curve (captured into the `Active` variant at
    /// `start_crossfade`). Like `set_crossfade_duration`, this is a bare
    /// write with no `reset_next_track`: a curve change never flips
    /// crossfade eligibility, and an in-flight fade keeps the curve it
    /// started with (the renderer's capture prevents mid-fade tearing), so
    /// cancelling a live blend would hard-cut audio for a cosmetic knob.
    pub fn set_crossfade_curve(&mut self, curve: crate::types::player_settings::CrossfadeCurve) {
        self.renderer.lock().set_crossfade_curve(curve);
    }

    /// Set the minimum-track-length crossfade floor from settings (seconds).
    /// The engine holds the only copy: the controller's prep-time policy
    /// decision, the renderer's `arm_crossfade` gate and the manual-skip fire
    /// all read it. Like `set_crossfade_duration`, a bare write with no
    /// `reset_next_track`: an armed transition keeps the floor it was armed
    /// under (fires once), and cancelling a live blend on every slider step
    /// would hard-cut audio.
    pub fn set_crossfade_min_track_secs(&mut self, secs: u32) {
        if self.crossfade.min_track_secs != secs {
            tracing::info!("🔀 Engine: crossfade min track length {}s", secs);
        }
        self.crossfade.min_track_secs = secs;
    }

    /// Set the album-continuity gate from settings (sequential same-album
    /// tracks transition gapless).
    ///
    /// On a REAL change this abandons any prepared/armed/in-flight transition
    /// via `reset_next_track`, mirroring the `set_crossfade_enabled` /
    /// `set_bit_perfect` mode-toggle contract: the toggle flips the policy
    /// verdict for the prepared pair, and the next prep re-derives it under
    /// the new setting (a same-album segue prepared as a blend must not still
    /// blend right after the user asks for seamless albums). No-op when
    /// unchanged so a routine settings save never disturbs an in-flight
    /// transition.
    pub async fn set_crossfade_album_gapless(&mut self, enabled: bool) {
        let changed = self.crossfade.album_continuity != enabled;
        self.crossfade.album_continuity = enabled;
        if changed {
            self.reset_next_track().await;
        }
    }

    /// Set the transport-fade (pause/resume/stop ramp) settings — the M5
    /// "Fading" section knobs. Stores the engine mirror (the stop pair's sole
    /// consumer is [`Self::stop`]) and pushes the pause pair down to the
    /// renderer (its consumers — `begin_pause_fade` and the resume fade-in in
    /// `start()` — live there). Durations are defensively clamped to the
    /// `TRANSPORT_FADE_MS_{MIN,MAX}` bounds so a hand-edited config can't
    /// stretch the bounded wait inside `stop()`.
    ///
    /// Bare write, like `set_crossfade_duration`: transport fades never flip
    /// crossfade eligibility, so the mode-toggle `reset_next_track` contract
    /// does not apply.
    pub fn set_transport_fades(
        &mut self,
        fade_on_pause: bool,
        fade_pause_ms: u32,
        fade_on_stop: bool,
        fade_stop_ms: u32,
    ) {
        use crate::types::player_settings::{TRANSPORT_FADE_MS_MAX, TRANSPORT_FADE_MS_MIN};
        let pause_ms = fade_pause_ms.clamp(TRANSPORT_FADE_MS_MIN, TRANSPORT_FADE_MS_MAX);
        let stop_ms = fade_stop_ms.clamp(TRANSPORT_FADE_MS_MIN, TRANSPORT_FADE_MS_MAX);
        self.fade.fade_on_stop = fade_on_stop;
        self.fade.fade_stop_ms = stop_ms;
        self.renderer
            .lock()
            .set_pause_fade(fade_on_pause, u64::from(pause_ms));
    }

    /// Set the M7 "Fade on Skip" settings (default Off). Bare write, like the
    /// other transport-fade knobs: it never flips crossfade eligibility, so
    /// the mode-toggle `reset_next_track` contract does not apply. Consumed
    /// at the next manual skip. The duration is defensively clamped to the
    /// `FADE_SKIP_SECS_{MIN,MAX}` bounds so a hand-edited config can't
    /// stretch the skip overlap (or the boundary fade's bounded wait) past
    /// the slider ceiling.
    pub fn set_skip_fade(
        &mut self,
        mode: crate::types::player_settings::FadeOnSkip,
        duration_secs: u32,
    ) {
        use crate::types::player_settings::{FADE_SKIP_SECS_MAX, FADE_SKIP_SECS_MIN};
        self.fade.fade_on_skip = mode;
        self.fade.fade_skip_ms = duration_secs.clamp(FADE_SKIP_SECS_MIN, FADE_SKIP_SECS_MAX) * 1000;
    }

    /// The current "Fade on Skip" mode — read by the manual-skip path
    /// (`PlaybackController::next`/`previous`) to pick the skip treatment.
    pub fn skip_fade_mode(&self) -> crate::types::player_settings::FadeOnSkip {
        self.fade.fade_on_skip
    }

    /// Set the M6 "Fade Radio Switches" setting (default off). Bare write,
    /// like the other transport-fade knobs: it never flips crossfade
    /// eligibility, so the mode-toggle `reset_next_track` contract does not
    /// apply. Consumed at the next radio↔queue switch.
    pub fn set_fade_radio_transitions(&mut self, enabled: bool) {
        self.fade.fade_radio_transitions = enabled;
    }

    /// Set the "Smooth Track Starts" setting (M2's de-click onset ramp gate,
    /// default on) — pushed to the renderer, which threads it into every new
    /// stream build. Bare write; takes effect on the next stream creation.
    pub fn set_smooth_track_starts(&mut self, enabled: bool) {
        self.renderer.lock().set_smooth_track_starts(enabled);
    }

    /// The controller-facing policy inputs for
    /// [`crate::audio::crossfade_policy::crossfade_decision`], read at
    /// gapless-prep time. Format gating is not part of them: it stays owned
    /// by the dual `crossfade_blocked` sites (renderer
    /// `arm_crossfade` + engine `try_start_crossfade_transition`), which see
    /// the real decoded formats.
    pub fn crossfade_policy_cfg(&self) -> crate::audio::crossfade_policy::CrossfadePolicyCfg {
        crate::audio::crossfade_policy::CrossfadePolicyCfg {
            min_track_secs: self.crossfade.min_track_secs,
            album_continuity: self.crossfade.album_continuity,
        }
    }

    /// One-lock snapshot of everything the controller's gapless prep needs to
    /// derive the per-transition directives (M4 policy inputs + the M8
    /// transition-shaping knobs). See [`TransitionPrepCfg`].
    pub fn transition_prep_cfg(&self) -> TransitionPrepCfg {
        TransitionPrepCfg {
            policy: self.crossfade_policy_cfg(),
            bar_snap: self.crossfade.bar_snap,
            crossfade_duration_ms: self.crossfade.duration_ms,
            gap_offset_ms: if self.crossfade.offset_secs > 0 {
                self.crossfade.offset_secs as u64 * 1000
            } else {
                0
            },
            // Dropping decoded samples is a content change — a bit-perfect
            // listener opted into untouched playback, so the trim stands
            // down under Strict AND Relaxed (mode intent, not the live
            // `pw_volume_active` viability, so the verdict can't flap with
            // the output backend).
            trim_leading_silence: self.crossfade.skip_silence
                && !self.crossfade.bit_perfect_mode.builds_bit_perfect(),
        }
    }

    /// Set the M8 "Gap / Overlap Trim" offset from settings (seconds,
    /// clamped to −2..+2). Negative = extra overlap (pushed to the
    /// renderer's Armed-trigger lead); positive = gap (consumed per
    /// transition via [`Self::transition_prep_cfg`] → the decode loop's EOF
    /// silence injection); 0 = untouched transitions. Bare write, like the
    /// sibling sliders: it never flips crossfade eligibility, and an armed
    /// transition fires once at the old offset.
    pub fn set_crossfade_offset(&mut self, secs: i32) {
        use crate::types::player_settings::{CROSSFADE_OFFSET_MAX_SECS, CROSSFADE_OFFSET_MIN_SECS};
        let clamped = secs.clamp(CROSSFADE_OFFSET_MIN_SECS, CROSSFADE_OFFSET_MAX_SECS);
        self.crossfade.offset_secs = clamped;
        let lead_ms = if clamped < 0 {
            clamped.unsigned_abs() as u64 * 1000
        } else {
            0
        };
        self.renderer.lock().set_crossfade_lead_ms(lead_ms);
    }

    /// Set the M8 "Snap Crossfade to Musical Bars" gate from settings.
    ///
    /// On a REAL change this abandons any prepared/armed transition via
    /// `reset_next_track` (the `set_crossfade_album_gapless` contract): the
    /// toggle changes the prepared pair's effective duration, and the next
    /// prep re-derives the override under the new setting. No-op when
    /// unchanged so a routine settings save never disturbs an in-flight
    /// transition.
    pub async fn set_crossfade_bar_snap(&mut self, enabled: bool) {
        let changed = self.crossfade.bar_snap != enabled;
        self.crossfade.bar_snap = enabled;
        if changed {
            self.reset_next_track().await;
        }
    }

    /// Set the M8 "Skip Silence Between Tracks" gate from settings — pushed
    /// to the renderer (trailing-tail trigger) and mirrored here for the
    /// prep-time leading-trim verdict.
    ///
    /// On a REAL change this abandons any prepared/armed transition via
    /// `reset_next_track` (the `set_crossfade_album_gapless` contract): the
    /// prepared decoder was built with the OLD trim verdict baked in, and
    /// the next prep re-derives it. No-op when unchanged.
    pub async fn set_skip_silence(&mut self, enabled: bool) {
        let changed = self.crossfade.skip_silence != enabled;
        self.crossfade.skip_silence = enabled;
        self.renderer.lock().set_skip_silence(enabled);
        if changed {
            self.reset_next_track().await;
        }
    }

    /// Whether crossfade is enabled
    pub fn crossfade_enabled(&self) -> bool {
        self.crossfade.enabled
    }

    /// Set bit-perfect output from settings — applied to the renderer, which
    /// owns the bit (native-rate output + DSP bypass) and the viability check
    /// (`pw_volume_active`); the engine keeps no mirrored copy.
    ///
    /// On a REAL change (the renderer reports whether the flag flipped) this
    /// also abandons any prepared/armed/in-flight transition via
    /// `reset_next_track`: bit-perfect flips crossfade eligibility, and a
    /// crossfade armed under the old mode could otherwise desync — `render_tick`
    /// fires it synchronously (renderer → Active + an incoming stream) while the
    /// engine's gate now refuses, orphaning the blend. Mirrors the
    /// shuffle/repeat/consume mode-toggle contract. No-op when unchanged so a
    /// routine settings save (which re-applies every field) never disturbs an
    /// in-flight transition.
    pub async fn set_bit_perfect(&mut self, mode: crate::types::player_settings::BitPerfectMode) {
        self.crossfade.bit_perfect_mode = mode;
        let changed = self.renderer.lock().set_bit_perfect(mode);
        if changed {
            self.reset_next_track().await;
        }
    }

    /// Whether the CURRENTLY-PLAYING primary stream was actually built
    /// bit-perfect (the renderer captures this at stream-build time, not the
    /// live setting). The honest now-playing badge reads this so a mid-track
    /// toggle — which only takes effect on the next track — can't make the badge
    /// claim BIT-PERFECT while the running stream is still on the DSP path. The
    /// brief renderer lock matches `position()`, already taken every snapshot.
    /// A song mixed down to stereo isn't, on any stream: what plays is no
    /// longer what the file holds.
    pub fn current_stream_bit_perfect(&self) -> bool {
        !self.stream.downmixed && self.renderer.lock().current_stream_bit_perfect()
    }

    // =========================================================================
    // Volume Normalization API
    // =========================================================================

    /// Update volume normalization settings on the renderer.
    ///
    /// Takes effect on the next stream creation (play, seek, crossfade).
    pub fn set_volume_normalization(
        &mut self,
        mode: crate::types::player_settings::VolumeNormalizationMode,
        target_level: f32,
        preamp_db: f32,
        fallback_db: f32,
        fallback_to_agc: bool,
        prevent_clipping: bool,
    ) {
        let mut renderer = self.renderer.lock();
        renderer.set_volume_normalization(
            mode,
            target_level,
            preamp_db,
            fallback_db,
            fallback_to_agc,
            prevent_clipping,
        );
    }

    /// Update shared EQ state. Replaces existing eq state, taking effect on new streams.
    pub fn set_eq_state(&mut self, state: super::eq::EqState) {
        let mut renderer = self.renderer.lock();
        renderer.set_eq_state(state);
    }

    /// Start a crossfade transition using the prepared next decoder.
    /// Returns `true` if crossfade was started successfully.
    pub async fn start_crossfade(&mut self) -> bool {
        if !self.crossfade.phase.is_idle() {
            debug!("🔀 [CROSSFADE] Already active, skipping");
            return false;
        }

        // Take the prepared track for crossfade use, ungating the slot and
        // decoder ownership atomically. Its ReplayGain rides along so it
        // can be re-staged below.
        let PreparedTrack {
            decoder: next_decoder,
            source: incoming_source,
            replay_gain: slot_replay_gain,
        } = {
            let mut slot = self.gapless.lock().await;
            if !slot.is_prepared() {
                drop(slot);
                debug!("🔀 [CROSSFADE] No prepared decoder, cannot start");
                return false;
            }
            match slot.take_prepared() {
                Some(track) => track,
                None => {
                    debug!("🔀 [CROSSFADE] Prepared flag set but no decoder, skipping");
                    return false;
                }
            }
        };

        let incoming_format = next_decoder.format().clone();
        // Effective = per-transition bar-snap override when staged (M8): the
        // EOF-fallback fire must blend at the same length the arm would have.
        let duration_ms = self.crossfade.effective_duration_ms();
        self.next_source.clear();

        debug!(
            "🔀 [CROSSFADE] Starting: outgoing={:?}, incoming={:?}, duration={}ms",
            self.current_format, incoming_format, duration_ms
        );

        // Wrap the decoder in a shared Arc<Mutex<Option<...>>> — this same Arc
        // is stored inside the `Active` variant AND captured by the spawned
        // decode loop. The loop watches its inner `Option` for `None` as the
        // signal to exit (see `cancel_crossfade` / `finalize_crossfade_engine`).
        let decoder_arc = Arc::new(tokio::sync::Mutex::new(Some(next_decoder)));

        // Only tell the renderer to start crossfade if it hasn't already
        // been activated synchronously by the renderer's queue-threshold
        // trigger. The renderer may have already called start_crossfade()
        // on itself before this async path runs.
        {
            let mut renderer = self.renderer.lock();
            // Re-stage the slot's ReplayGain: redundant-but-consistent on
            // the ordinary path (the store staged the same value), and
            // CORRECTIVE after a cancel dropped the renderer's staged copy
            // while the slot kept the prep (e.g. a seek mid-fade) — firing
            // with `None` would fade the incoming up at the untagged
            // fallback gain. When the renderer already went Active it built
            // the incoming from the identical store-time value, so this
            // write cannot tear it (start-time reads only).
            renderer.set_pending_crossfade_replay_gain(slot_replay_gain);
            if !renderer.is_crossfade_active() {
                renderer.start_crossfade(duration_ms, &incoming_format);
            }
        }

        self.crossfade.phase = CrossfadePhase::Active {
            decoder: decoder_arc.clone(),
            incoming_source,
        };

        // Start a decode loop for the incoming track
        self.start_crossfade_decode_loop(decoder_arc);

        true
    }

    /// Plan-time invalidation for a manual skip-crossfade (M7): called by the
    /// queue layer (`QueueNavigator::skip_to_song`) UNDER the engine lock,
    /// BEFORE it returns a [`SkipFadePlan`](crate::services::playback::SkipFadePlan)
    /// and the locks are released for the incoming decoder build.
    ///
    /// Three steps, in order:
    /// 1. Cancel a LIVE blend, auto or skip, so nothing can finalize — and
    ///    advance the queue a second time — during the unlocked build
    ///    (a second Next inside a skip blend restores the first track for
    ///    the new build window, then blends it into the newest target).
    ///    Then `reset_next_track` — the pre-skip prepared/armed transition
    ///    is void (the queue is about to re-sequence past it). The reset
    ///    alone would spare a live skip blend, hence the explicit cancel.
    /// 2. `bump_for_user_action` — the skip IS the user-driven source change
    ///    (the audible source's fate is sealed at plan time, even though the
    ///    actual `set_source`/fire happens later). Every completion dispatch
    ///    snapshotted BEFORE this instant is discarded by the renderer's
    ///    staleness gate.
    /// 3. Latch the pending window with the post-bump generation so
    ///    completions dispatched DURING the build (they snapshot the new
    ///    value) are deferred by `on_renderer_finished` / stood down by the
    ///    inline gapless swap instead of advancing the already-advanced
    ///    cursor. The latch self-invalidates: every exit from the window
    ///    either moves the generation past it (the fire's bump, the
    ///    fallback's `set_source`, any competing source change) or closes it
    ///    explicitly ([`Self::close_skip_fade_window`] on the seq-abandon
    ///    exit — a superseding consume-drain Next stamps the sequence and
    ///    stops the engine without bumping the generation).
    pub async fn plan_skip_fade(&mut self) {
        if self.crossfade.is_crossfade_live(&self.renderer) {
            self.cancel_crossfade().await;
        }
        self.reset_next_track().await;
        let generation = self.channels.source_generation.bump_for_user_action();
        // The skip moved the queue cursor: a completion fired before this
        // plan must not move it again.
        self.takeover_generation = generation;
        self.channels
            .skip_fade_pending
            .store(generation, Ordering::Release);
        debug!("🔀 [SKIP FADE] Planned — window latched at generation {generation}");
    }

    /// Land a seek deferred during `plan_generation`'s build window (see
    /// `seek`) on the skip target once the fire started blending into it:
    /// `seek` promotes the live skip blend, then seeks it. A fallback hard
    /// load starts the target there instead, through
    /// [`Self::take_deferred_skip_seek`]. Either way the record is consumed;
    /// one made under another plan's generation is dropped (a second skip
    /// replaced the target it was aimed at).
    pub(crate) async fn apply_deferred_skip_seek(&mut self, plan_generation: u64) {
        if let Some(position_ms) = self.take_deferred_skip_seek(plan_generation) {
            self.seek(position_ms).await;
        }
    }

    /// The position a seek deferred during `plan_generation`'s build window
    /// aimed the skip target at, for a fallback hard load to start it from
    /// (see [`Self::apply_deferred_skip_seek`]). Consumes the record; one
    /// made under another plan's generation is dropped.
    pub(crate) fn take_deferred_skip_seek(&mut self, plan_generation: u64) -> Option<u64> {
        let deferred = self.deferred_skip_seek.take()?;
        if deferred.plan_generation != plan_generation {
            debug!(
                "🔍 [SEEK] Dropping a seek deferred under plan generation {} (landing plan {})",
                deferred.plan_generation, plan_generation
            );
            return None;
        }
        Some(deferred.position_ms)
    }

    /// Whether a planned skip-crossfade's build window is still open: the
    /// plan-time latch matches the CURRENT source generation. See
    /// [`Self::plan_skip_fade`]. `pub(crate)` for the controller-side
    /// regression tests over the seq-abandon exit.
    pub(crate) fn skip_fade_window_pending(&self) -> bool {
        self.channels.skip_fade_pending.load(Ordering::Acquire)
            == self.channels.source_generation.current()
    }

    /// Close a planned skip fade's pending window WITHOUT a source change —
    /// the controller's `complete_skip_fade` seq-abandon exit. The
    /// superseding action normally owns the engine and bumps the generation
    /// itself, but a consuming Next at the end of the queue stamps the
    /// sequence counter and only stops the engine: no bump will un-match the abandoned plan's
    /// latch, so the abandon must close it here or every end-of-track
    /// completion defers forever at [`Self::on_renderer_finished`]. Gated on
    /// the abandoned plan's OWN generation snapshot: a newer plan re-latches
    /// at a strictly greater generation (its `plan_skip_fade` bump), so a
    /// live newer window is never touched.
    pub(crate) fn close_skip_fade_window(&self, plan_generation: u64) {
        if self.channels.source_generation.current() == plan_generation {
            self.channels
                .skip_fade_pending
                .store(NO_SKIP_FADE_PENDING, Ordering::Release);
            debug!(
                "🔀 [SKIP FADE] Abandoned plan closed its window (generation {plan_generation})"
            );
        }
    }

    /// Start an immediate manual-skip crossfade to `incoming_url` using an
    /// already-initialized on-demand decoder (M7 "Fade on Skip: Crossfade").
    ///
    /// Unlike the auto-advance path there is no `Armed` state to trigger —
    /// the fade starts `Active` DIRECTLY, preserving the load-bearing
    /// ordering (renderer Active strictly BEFORE the engine phase); the
    /// cancel-live-first contract ran at PLAN time (`plan_skip_fade`, under
    /// the locks). Because the direct fire bypasses the renderer's
    /// `arm_crossfade`, its gates are re-applied here: the
    /// `crossfade_blocked` format gate, the known-durations guard, the
    /// minimum-track floor, and the `shorter/2` clamp — plus a
    /// remaining-audio clamp `arm_crossfade` never needs (the position
    /// trigger fires exactly `fade` before the end; a manual skip can land
    /// anywhere, and a fade longer than the outgoing's remaining audio
    /// would EOF mid-blend and cut to silence).
    ///
    /// `generation` is the caller's `source_generation()` snapshot from
    /// skip time — taken AFTER `plan_skip_fade` bumped it under the locks
    /// (the decoder build then runs with no locks held — invariant 14). A
    /// mismatch means a competing user action owns the engine, so the skip
    /// fade is abandoned (`Stale`). On `Fired` the generation is bumped
    /// AGAIN, closing the pending window: completions dispatched during the
    /// build snapshotted the plan generation and are discarded.
    pub async fn crossfade_to_next(
        &mut self,
        decoder: AudioDecoder,
        incoming_url: String,
        replay_gain: Option<crate::types::song::ReplayGain>,
        generation: u64,
    ) -> SkipFadeOutcome {
        if self.channels.source_generation.current() != generation {
            debug!("🔀 [SKIP FADE] Superseded (generation moved) — abandoning");
            return SkipFadeOutcome::Stale;
        }
        if !self.skip_crossfade_viable() {
            debug!("🔀 [SKIP FADE] Not viable (not audibly playing a finite stream)");
            return SkipFadeOutcome::Blocked;
        }
        // Outgoing drained during the unlocked build (its completion was
        // deferred by the pending window, so `playing` is still true): there
        // is nothing left to blend — refuse, so the caller's fallback
        // hard-loads the target NOW instead of fading it in over 1-4s of
        // silence.
        if self.channels.decoder_eof.load(Ordering::Acquire)
            && self.renderer.lock().is_buffer_queue_empty()
        {
            debug!("🔀 [SKIP FADE] Outgoing drained during the build — falling back to hard load");
            return SkipFadeOutcome::Blocked;
        }

        // The PRE-SKIP transition (live blend + prepared slot) was already
        // cancelled at plan time (`plan_skip_fade`, under the locks), so
        // anything in the gapless slot NOW was stored DURING the window and
        // targets the track AFTER the skip target — still valid; finalize
        // re-arms from it. Only a live blend (structurally impossible while
        // the generation still matches, but belt-and-braces) must die before
        // the direct fire; `cancel_crossfade` leaves the slot alone.
        if self.crossfade.is_crossfade_live(&self.renderer) {
            self.cancel_crossfade().await;
        }

        let incoming_format = decoder.format().clone();
        let incoming_stream = StreamFacts::of(&decoder);
        if self
            .renderer
            .lock()
            .crossfade_blocked(&self.current_format, &incoming_format)
        {
            debug!("🔀 [SKIP FADE] Blocked by format gate (bit-perfect) — falling back");
            return SkipFadeOutcome::Blocked;
        }
        let Some(fade_ms) = skip_fade_duration_ms(
            crate::audio::renderer::CrossfadeLengths {
                requested_ms: u64::from(self.fade.fade_skip_ms),
                outgoing_ms: self.duration,
                incoming_ms: decoder.duration(),
                min_track_ms: self.crossfade.min_track_ms(),
            },
            // The OUTGOING's audible position (the public `position()` is
            // the target's clock by now).
            self.stream_position(),
        ) else {
            debug!("🔀 [SKIP FADE] Blocked by duration gates — falling back");
            return SkipFadeOutcome::Blocked;
        };

        debug!(
            "🔀 [SKIP FADE] Starting: outgoing={:?}, incoming={:?}, duration={}ms",
            self.current_format, incoming_format, fade_ms
        );

        let decoder_arc = Arc::new(tokio::sync::Mutex::new(Some(decoder)));

        // Renderer goes Active FIRST (the same ordering the auto trigger
        // guarantees); the incoming's ReplayGain is staged so the stream
        // build resolves the right gain.
        {
            let mut renderer = self.renderer.lock();
            renderer.set_pending_crossfade_replay_gain(replay_gain);
            renderer.start_crossfade(fade_ms, &incoming_format);
        }

        self.crossfade.phase = CrossfadePhase::Active {
            decoder: decoder_arc.clone(),
            incoming_source: incoming_url,
        };
        self.crossfade.skip_fade = true;
        self.crossfade.skip_target = incoming_stream;

        // A manual skip is a user-driven source change: invalidate stale
        // completion dispatches for the outgoing (set_source does the same
        // on the hard-cut path). The outgoing's PRIMARY decode loop is
        // unaffected — its liveness rides `decode_loop`, not this counter —
        // and every renderer dispatch from here on snapshots the new value.
        self.channels.source_generation.bump_for_user_action();

        self.start_crossfade_decode_loop(decoder_arc);

        SkipFadeOutcome::Fired
    }

    /// Whether a manual-skip crossfade can even be attempted: something must
    /// be audibly playing (there is no outgoing to blend otherwise) and the
    /// current stream must be finite (radio switches are M6's domain — its
    /// `set_source` fade handles the infinite-stream edge).
    pub fn skip_crossfade_viable(&self) -> bool {
        self.immediate_playing() && !self.channels.stream_is_infinite.load(Ordering::Acquire)
    }

    /// How a user-driven track change — a Next/Previous skip or a click
    /// that starts a track (queue click, play-from-here, browse-view play)
    /// — honors `mode` ("Fade on Skip") right now. The one decision both
    /// paths share:
    /// - [`SkipTransition::Crossfade`] needs M7's viability
    ///   ([`Self::skip_crossfade_viable`]) and no ACTIVE bit-perfect Strict.
    ///   Active Strict refuses every blend at the fire's format gate
    ///   whatever the incoming format, so planning would only buy a wasted
    ///   network decoder build before the same cut. It reads the mode that
    ///   gate enforces, not the selected one: Strict without PipeWire-native
    ///   volume is a no-op, so that change blends. Relaxed still plans (its
    ///   verdict needs the incoming format).
    /// - [`SkipTransition::BoundaryFade`] needs the same viability: nothing
    ///   is audible to ease out while paused or stopped, and a radio
    ///   outgoing is M6's switch-fade domain (`set_source` fades it when
    ///   "Fade Radio Switches" is on).
    /// - Everything else cuts.
    pub fn skip_transition(
        &self,
        mode: crate::types::player_settings::FadeOnSkip,
    ) -> SkipTransition {
        use crate::types::player_settings::{BitPerfectMode, FadeOnSkip};

        match mode {
            FadeOnSkip::Crossfade
                if self.skip_crossfade_viable()
                    && self.renderer.lock().enforced_bit_perfect_mode()
                        != BitPerfectMode::Strict =>
            {
                SkipTransition::Crossfade
            }
            FadeOnSkip::BoundaryFade if self.skip_crossfade_viable() => {
                SkipTransition::BoundaryFade
            }
            FadeOnSkip::Off | FadeOnSkip::BoundaryFade | FadeOnSkip::Crossfade => {
                SkipTransition::Cut
            }
        }
    }

    /// The M7 boundary out-fade: ramp the outgoing to silence over the
    /// "Fade on Skip" duration before the caller hard-loads the next track
    /// (M2's onset ramp then softens the incoming edge). Self-refusing like
    /// the M5/M6 out-ramps — nothing audible to fade when stopped or paused,
    /// and `begin_stop_fade` refuses on bit-perfect streams, live
    /// crossfades, and drained rings (the refusal degrades to the honest
    /// instant cut).
    pub async fn run_skip_out_fade(&mut self) {
        if !self.playing || self.paused {
            return;
        }
        self.run_bounded_out_fade(u64::from(self.fade.fade_skip_ms))
            .await;
    }

    /// End a live blend on the track the queue names. Every path that ends a
    /// blend early for its own reasons (seek, stop) goes through here.
    ///
    /// Invariant: once a manual skip or click has advanced the queue cursor,
    /// every engine path ends with the engine on the track the queue names.
    /// Only a new source change may override it.
    ///
    /// - A SKIP blend's incoming IS the queue's current track (the skip
    ///   advanced the cursor, history, consume, UI, MPRIS and scrobble before
    ///   the blend started), so it is promoted now. An early finalize is
    ///   supported at any progress, and it suppresses the completion callback
    ///   for a skip blend (the queue must not advance twice).
    /// - An AUTO blend's cursor has not advanced yet (it moves when the
    ///   finalize fires the completion callback), so its outgoing is still
    ///   the queue's track: cancel back to it.
    async fn end_crossfade_on_queue_track(&mut self) -> BlendEnding {
        if self.crossfade.skip_fade {
            debug!("🔀 [SKIP FADE] Ending the blend early — promoting the skip target");
            self.finalize_crossfade_engine().await;
            BlendEnding::PromotedSkipTarget
        } else if self.crossfade.is_crossfade_live(&self.renderer) {
            self.cancel_crossfade().await;
            BlendEnding::CancelledAutoBlend
        } else {
            BlendEnding::NoneLive
        }
    }

    /// Cancel a live blend back to its OUTGOING track. Right for an
    /// auto-advance blend (the queue cursor still names the outgoing) and
    /// for `plan_skip_fade` (a new skip replaces the target). A path that
    /// ends a blend early for any other reason goes through
    /// [`Self::end_crossfade_on_queue_track`], which promotes a skip blend
    /// instead.
    pub async fn cancel_crossfade(&mut self) {
        let phase = std::mem::replace(&mut self.crossfade.phase, CrossfadePhase::Idle);
        // A cancelled skip fade dies with its phase — a stale marker would
        // suppress the completion callback of a LATER auto-advance finalize.
        self.crossfade.skip_fade = false;
        // Clear the engine-side incoming decoder if the engine had already
        // acknowledged the crossfade. When only the renderer is Active (the
        // engine hasn't acked yet — see `reset_next_track`), there is no decoder
        // to clear, but the renderer's live incoming stream must STILL be torn
        // down, so fall through to the renderer cancel rather than early-return.
        if let CrossfadePhase::Active { decoder, .. }
        | CrossfadePhase::OutgoingFinished { decoder, .. } = phase
        {
            // Signal the spawned decode loop to exit by clearing its inner Option.
            *decoder.lock().await = None;
        }
        debug!("🔀 [CROSSFADE] Cancelling");
        let mut renderer = self.renderer.lock();
        renderer.cancel_crossfade();
        renderer.disarm_crossfade();
    }

    /// Recover from a crossfade whose incoming stream stalled at completion.
    ///
    /// Driven by the renderer's `on_renderer_crossfade_stalled` path (the fade
    /// reached 100% wall-clock progress but the incoming ring is empty, so the
    /// incoming decoder never produced audio). Rather than promoting the silent
    /// decoder — which would fade the audible outgoing track into silence — this
    /// cancels the crossfade (restoring the outgoing stream as primary at full
    /// volume and clearing the incoming decoder), bumps the source generation so
    /// any late callbacks from the abandoned incoming source are discarded by
    /// the renderer's staleness gate, then runs the normal end-of-track
    /// transition so the bad track is skipped via the standard prepared/next
    /// path. No decoder is created while a lock is held (cancel only clears).
    pub async fn recover_stalled_crossfade(&mut self) {
        // Gate on the LIVE predicate, not the engine phase alone: in the
        // desynced case (renderer Active mid-fade while the engine half never
        // started, so its phase is still Idle) a phase-idle early-return
        // no-ops without resetting the renderer — render_tick then re-reports
        // the stall every tick, an unrecoverable warn livelock.
        // `cancel_crossfade` tolerates engine-Idle and tears the renderer
        // down regardless.
        if !self.crossfade.is_crossfade_live(&self.renderer) {
            return;
        }

        // M7: a stalled SKIP fade recovers differently — the queue cursor,
        // history, and consume already advanced to the incoming at skip
        // time, so routing through `on_decoder_finished` (whose completion
        // callback runs `decide_transition` against that already-advanced
        // cursor) would advance PAST the target: one Next press lands two
        // tracks ahead and the skipped-to track never plays. Capture the
        // target + its staged RG BEFORE the cancel wipes them (`skip_fade`
        // is cleared with the phase; the renderer cancel drops the staged
        // RG), then hard-load the target — the queue's current row — via
        // the standard load path. On a dead network the reload fails
        // honestly (engine stops, queue still names the target; Play
        // retries it).
        let skip_target = if self.crossfade.skip_fade {
            match &self.crossfade.phase {
                CrossfadePhase::Active {
                    incoming_source, ..
                }
                | CrossfadePhase::OutgoingFinished {
                    incoming_source, ..
                } => Some((
                    incoming_source.clone(),
                    self.renderer.lock().take_pending_crossfade_replay_gain(),
                )),
                CrossfadePhase::Idle => None,
            }
        } else {
            None
        };

        warn!("🔀 [CROSSFADE] Incoming stalled at completion — restoring outgoing and skipping");
        self.cancel_crossfade().await;
        // The abandoned incoming source is being thrown away; invalidate any of
        // its in-flight completion callbacks.
        self.channels.source_generation.bump_for_user_action();

        if let Some((target, replay_gain)) = skip_target {
            warn!(
                "🔀 [SKIP FADE] Stalled blend was a manual skip — hard-loading the target \
                 (queue already advanced): {}",
                redact_subsonic_url(&target)
            );
            self.load_track_with_rg(&target, replay_gain, None, None)
                .await;
            if let Err(e) = self.play().await {
                warn!("🔀 [SKIP FADE] Stall-recovery reload failed: {e}");
            }
            return;
        }

        // Auto-advance blend: skip the stalled track via the standard
        // end-of-track machinery (the cursor has NOT advanced yet).
        self.on_decoder_finished().await;
    }

    /// Finalize crossfade: promote the incoming track to become the current track.
    /// Called when the renderer finishes mixing (crossfade progress reaches 1.0)
    /// or when the outgoing decoder's buffers are fully consumed.
    pub(crate) async fn finalize_crossfade_engine(&mut self) {
        let phase = std::mem::replace(&mut self.crossfade.phase, CrossfadePhase::Idle);
        let (decoder_arc, incoming_source) = match phase {
            CrossfadePhase::Idle => return,
            CrossfadePhase::Active {
                decoder,
                incoming_source,
            }
            | CrossfadePhase::OutgoingFinished {
                decoder,
                incoming_source,
            } => (decoder, incoming_source),
        };
        let cut_short = self.take_cut_short();

        debug!("🔀 [CROSSFADE] Finalizing — incoming becomes current");

        // M7: a manual-skip fade already advanced the queue (cursor, history,
        // consume) at skip time — read-and-clear the marker so the completion
        // callback below is skipped for it (decide_transition would advance
        // AGAIN, silently skipping a track).
        let was_skip_fade = std::mem::take(&mut self.crossfade.skip_fade);

        // Mark this advance as a crossfade so the completion path labels the
        // "Now Playing" log line `crossfade` (both gapless and crossfade reach
        // the engine "already playing" branch). Read-and-reset by the
        // controller — which never runs for a skip fade, so the label is only
        // stamped for auto-advances (a skip stamp would leak into the NEXT
        // transition's label).
        if !was_skip_fade {
            self.last_transition_was_crossfade = true;
        }

        // Stop outgoing decode loop by advancing generation
        self.decode_loop.supersede();

        // Take the crossfade decoder and make it the primary
        let crossfade_dec = decoder_arc.lock().await.take();
        if let Some(decoder) = crossfade_dec {
            let format = decoder.format().clone();
            let duration = decoder.duration();
            let stream = StreamFacts::of(&decoder);
            // Swap decoders
            *self.decoder.lock().await = decoder;
            self.promote_to_now_playing(incoming_source, format, duration, stream);

            // Read the stored crossfade elapsed time and apply state resets.
            // The renderer already finalized (from render_buffers), so we just
            // read the stored elapsed time and reset position tracking.
            //
            // Do NOT call renderer.init() here — it clears the primary queue,
            // wiping the crossfade buffers that finalize_crossfade() just
            // transferred. Instead, do targeted state resets.
            let crossfade_elapsed_ms;
            {
                let mut renderer = self.renderer.lock();
                // Finalize the renderer-side crossfade: swap crossfade stream → primary,
                // reset crossfade_active. In the PipeWire architecture this was done by
                // render_buffers(), but in rodio we must do it explicitly here.
                renderer.finalize_crossfade();
                // Read the stored elapsed time for position offset.
                crossfade_elapsed_ms = renderer.take_crossfade_elapsed_ms();
                // Reset position tracking with offset: the incoming track has
                // been playing for crossfade_elapsed_ms already.
                renderer.reset_position_with_offset(crossfade_elapsed_ms);
                // Reset finished_called so on_renderer_finished can fire again
                renderer.reset_finished_called();
                renderer.set_volume(self.volume);
            }
            // Engine position also starts at the crossfade offset
            self.position = crossfade_elapsed_ms;

            // Intentional no-op (was: "Don't increment source_generation here")
            // — the crossfade was an intentional transition, not a user-
            // initiated skip.
            self.channels.source_generation.accept_internal_swap();

            // Restart the primary decode loop with the new decoder
            self.start_decoding_loop();
        }

        // Re-arm the next transition from a slot stored MID-fade (see the
        // live-blend branch in `store_prepared_decoder` — arming there would
        // overwrite the Active variant). No-op when the slot is empty, i.e.
        // for every ordinary auto-advance finalize.
        self.rearm_crossfade_if_prepared().await;

        if was_skip_fade {
            // The queue advanced at skip time; the UI refresh ran there too.
            // Firing the callback would run decide_transition against an
            // already-advanced cursor — a double advance.
            debug!(
                "🔀 [SKIP FADE] Finalized — completion callback suppressed (queue already advanced)"
            );
        } else if let Some(callback) = &self.completion_callback {
            // Notify completion callback (gapless-style: a new track started)
            callback(self.advanced_now(cut_short));
        }
    }

    /// Start a decode loop for the incoming crossfade track.
    /// Similar to `start_decoding_loop` but writes to the renderer's crossfade buffer queue.
    ///
    /// `decoder_arc` is the same Arc stored inside `CrossfadePhase::Active.decoder`
    /// — the spawned loop watches its inner `Option` and exits when it
    /// becomes `None` (which `cancel_crossfade` / `finalize_crossfade_engine`
    /// trigger by clearing or taking the decoder respectively).
    fn start_crossfade_decode_loop(
        &self,
        decoder_arc: Arc<tokio::sync::Mutex<Option<AudioDecoder>>>,
    ) {
        let decoder = decoder_arc;
        let renderer = self.renderer.clone();
        let crossfade_duration_shared = self.channels.crossfade_duration_shared.clone();

        // M9 Part B: a fresh per-fade liveness handle. The loop brackets its
        // blocking decode/network call with it; the renderer's completion
        // gate reads it to tell blocked-on-socket from sleeping-on-
        // backpressure. Per-fade (not renderer-persistent) so a superseded
        // loop's late writes can never pollute a newer fade's verdict. Both
        // call sites run with NO renderer lock held (their renderer scopes
        // closed above), so this install cannot deadlock.
        let liveness = Arc::new(crate::audio::IncomingLiveness::new());
        self.renderer
            .lock()
            .set_incoming_liveness(Some(liveness.clone()));

        tokio::spawn(async move {
            trace!("🔀 [CROSSFADE DECODE] Loop started");

            // Backpressure: shared dual-watermark step (`backpressure_step`)
            // matching the primary decode loop; watermarks scale with crossfade
            // duration so the ring buffer can hold the full fade-in ramp.
            let mut backpressure_active = false;
            // Cached incoming-stream frame_rate for the time-based watermarks
            // (see the primary loop). 0 until the first decoded buffer.
            let mut frame_rate: u32 = 0;

            loop {
                // Check if crossfade is still active by checking if decoder still exists
                let decoder_guard = decoder.lock().await;
                let decoder_exists = decoder_guard.is_some();
                drop(decoder_guard);

                if !decoder_exists {
                    trace!("🔀 [CROSSFADE DECODE] Decoder removed, exiting loop");
                    break;
                }

                // Backpressure check — time-based watermarks (same as primary
                // loop), on the stream the incoming plays in: its own while
                // the blend runs, the primary once the render thread
                // promoted it, until the engine's finalize takes this
                // decoder over. Read as empty there, the loop read the whole
                // stream into nothing while the engine lock was held.
                let buffer_count = {
                    let renderer_guard = renderer.lock();
                    renderer_guard.incoming_buffer_count() // interleaved samples
                };

                let cf_ms = crossfade_duration_shared.load(Ordering::Relaxed);
                // is_infinite = false: incoming crossfade tracks are always finite.
                match backpressure_step(
                    "CROSSFADE DECODE",
                    buffer_count,
                    frame_rate,
                    cf_ms,
                    false,
                    &mut backpressure_active,
                ) {
                    BackpressureAction::Sleep(duration) => {
                        tokio::time::sleep(duration).await;
                        continue;
                    }
                    BackpressureAction::Proceed => {}
                }

                // Decode a buffer from the incoming track
                let mut decoder_guard = decoder.lock().await;
                let dec = match decoder_guard.as_mut() {
                    Some(d) => d,
                    None => break,
                };

                if !dec.is_initialized() || dec.is_eof() {
                    trace!("🔀 [CROSSFADE DECODE] EOF or not initialized, exiting loop");
                    drop(decoder_guard);
                    break;
                }

                frame_rate = dec.format().frame_rate();

                // Bracket ONLY the blocking decode/network call: a returned
                // call (data, error, or EOF alike) is a live socket, while
                // the backpressure sleep above and the lock handoffs stay
                // outside the bracket and always read as live.
                liveness.mark_read_start();
                let chunk = tokio::task::block_in_place(|| decode_one_chunk(dec));
                liveness.mark_read_end();
                // Written before the decoder is let go: the engine's finalize
                // takes it under this lock, so every chunk decoded here is in
                // the stream before the primary loop's first one.
                if let Some(samples) = &chunk {
                    renderer.lock().write_crossfade_samples(samples);
                }
                drop(decoder_guard);

                if chunk.is_none() {
                    // No data, wait a bit
                    tokio::time::sleep(tokio::time::Duration::from_millis(10)).await;
                }
            }

            trace!("🔀 [CROSSFADE DECODE] Loop finished");
        });
    }

    /// Load the prepared track at end of track, when the inline gapless swap
    /// didn't take it (a format change, a ReplayGain Track gain change, or a
    /// crossfade that didn't fire). Reuses the stream when the format and gain
    /// allow, else builds a fresh one at the track's own ReplayGain.
    pub async fn load_prepared_track(&mut self) -> Result<()> {
        // Drain the slot atomically (decoder, URL and ReplayGain together)
        // so the slot can't be reused mid-swap.
        let Some(PreparedTrack {
            decoder: next_decoder,
            source: next_source,
            replay_gain: next_replay_gain,
        }) = self.gapless.lock().await.take_prepared()
        else {
            anyhow::bail!("No prepared track to load");
        };

        // Stop current decoding loop before swapping decoders
        self.decode_loop.supersede();

        // Store previous format for gapless detection
        let prev_format = self.current_format.clone();

        let format = next_decoder.format().clone();
        let duration = next_decoder.duration();
        let stream = StreamFacts::of(&next_decoder);
        // Switch decoders
        *self.decoder.lock().await = next_decoder;
        self.promote_to_now_playing(next_source, format, duration, stream);

        // Check if formats match for gapless playback
        let formats_match = prev_format.is_valid()
            && self.current_format.is_valid()
            && prev_format == self.current_format;
        let force_reload = !formats_match;

        debug!(
            "🔄 [GAPLESS] Transition: prev={:?} → cur={:?}, formats_match={}, force_reload={}, source={}",
            prev_format,
            self.current_format,
            formats_match,
            force_reload,
            redact_subsonic_url(&self.source)
        );

        // Initialize renderer with format-aware gapless logic
        let should_start = {
            let mut renderer = self.renderer.lock();
            // Stage the incoming track's own tags first: `init` builds a
            // fresh stream from them, or switches a reused stream to their
            // gain from the track's first sample.
            renderer.set_pending_replay_gain(next_replay_gain);
            renderer.init(&self.current_format, force_reload, Some(&prev_format))?;

            // Apply current volume to renderer
            renderer.set_volume(self.volume);

            // If we were playing, continue playing
            if self.playing && !self.paused {
                renderer.start();
                true
            } else {
                false
            }
        }; // renderer lock dropped here, before any .await

        if should_start {
            // Restart decoding loop for the new track
            self.start_decoding_loop();
            // Restart render thread for new track
            self.start_render_thread();
        }

        Ok(())
    }

    /// Immediate state access methods for UI-critical operations
    /// These avoid async locks for better responsiveness
    /// Get immediate playing state (for UI updates that need instant response)
    pub fn immediate_playing(&self) -> bool {
        self.playing && !self.paused
    }

    /// Read-and-reset whether the most recent auto-advance was a crossfade
    /// (set by `finalize_crossfade_engine`). The completion path uses this to
    /// label the "Now Playing" log line; resetting on read keeps it from
    /// leaking into the next (gapless) transition.
    pub fn take_last_transition_was_crossfade(&mut self) -> bool {
        std::mem::replace(&mut self.last_transition_was_crossfade, false)
    }

    /// Get immediate paused state
    pub fn immediate_paused(&self) -> bool {
        self.paused
    }

    /// Test-only: force the transport flags to "audibly playing" so
    /// navigator-level tests can drive the skip-fade eligibility path
    /// without a real audio device. The UI crate's tests use it too, to stop
    /// or pause an engine that plays.
    #[cfg(any(test, feature = "hermetic-test-dirs"))]
    pub fn force_playing_for_test(&mut self) {
        self.playing = true;
        self.paused = false;
    }

    /// Test-only: report PipeWire-native volume, so a selected bit-perfect
    /// mode is ACTIVE (it is a no-op without it) in controller-level tests.
    #[cfg(test)]
    pub(crate) fn force_pw_volume_active_for_test(&self) {
        self.renderer.lock().force_pw_volume_active_for_test();
    }

    /// Test-only: put the engine mid-way through a live AUTO crossfade
    /// (engine phase and renderer both Active) over an audibly playing
    /// finite track, so controller tests can drive the seek-abandons-a-blend
    /// path. The returned source keeps the forced renderer stream alive.
    #[cfg(test)]
    pub(crate) fn force_live_auto_crossfade_for_test(
        &mut self,
    ) -> crate::audio::streaming_source::StreamingSource {
        self.playing = true;
        self.paused = false;
        self.duration = 240_000;
        self.source = "http://example.test/current".to_string();
        self.crossfade.phase = CrossfadePhase::Active {
            decoder: Arc::new(tokio::sync::Mutex::new(Some(AudioDecoder::new(Arc::new(
                std::sync::RwLock::new(None),
            ))))),
            incoming_source: "http://example.test/next".to_string(),
        };
        self.renderer.lock().force_crossfade_active_for_test()
    }

    /// Test-only: [`Self::force_live_auto_crossfade_for_test`], but the blend
    /// is a manual skip's (Next / Previous / a click under Fade on Skip =
    /// Crossfade), whose incoming is the queue's current track.
    #[cfg(test)]
    pub(crate) fn force_live_skip_crossfade_for_test(
        &mut self,
    ) -> crate::audio::streaming_source::StreamingSource {
        let keepalive = self.force_live_auto_crossfade_for_test();
        self.crossfade.skip_fade = true;
        keepalive
    }

    /// Test-only: `base` with every playback setting replaced by the one this
    /// engine or its renderer holds, so a test can tell which of them a
    /// settings load really delivered.
    #[cfg(test)]
    pub(crate) fn settings_in_force_for_test(
        &self,
        base: &crate::types::player_settings::LivePlayerSettings,
    ) -> crate::types::player_settings::LivePlayerSettings {
        let mut held = base.clone();
        let secs = |ms: u64| u32::try_from(ms / 1000).expect("a slider's worth");
        held.crossfade_enabled = self.crossfade.enabled;
        held.crossfade_duration_secs = secs(self.crossfade.duration_ms);
        held.crossfade_min_track_secs = self.crossfade.min_track_secs;
        held.crossfade_album_gapless = self.crossfade.album_continuity;
        held.crossfade_offset_secs = self.crossfade.offset_secs;
        held.crossfade_bar_snap = self.crossfade.bar_snap;
        held.skip_silence = self.crossfade.skip_silence;
        held.fade_on_stop = self.fade.fade_on_stop;
        held.fade_stop_ms = self.fade.fade_stop_ms;
        held.fade_radio_transitions = self.fade.fade_radio_transitions;
        held.fade_on_skip = self.fade.fade_on_skip;
        held.fade_skip_secs = secs(u64::from(self.fade.fade_skip_ms));
        self.renderer.lock().write_settings_for_test(&mut held);
        held
    }

    /// Test-only: [`AudioRenderer::eq_and_visualizer_for_test`].
    #[cfg(test)]
    pub(crate) fn eq_and_visualizer_for_test(&self) -> (super::eq::EqState, bool) {
        self.renderer.lock().eq_and_visualizer_for_test()
    }

    /// Test-only: how the prepared next track will be joined: its verdicts,
    /// whether its opening silence is trimmed, and its ReplayGain.
    #[cfg(test)]
    pub(crate) async fn prepared_transition_for_test(
        &self,
    ) -> Option<(
        PreparedTransitionDirectives,
        bool,
        Option<crate::types::song::ReplayGain>,
    )> {
        let slot = self.gapless.lock().await;
        let decoder = slot.decoder.as_ref()?;
        Some((
            PreparedTransitionDirectives {
                suppress_crossfade: self.crossfade.suppress_this_transition,
                duration_override_ms: self.crossfade.duration_override_ms,
                gap_offset_ms: self.channels.gap_offset_ms.load(Ordering::Acquire),
            },
            decoder.trims_leading_silence(),
            slot.replay_gain.clone(),
        ))
    }

    /// Test-only: shorten how long a seek's reopen waits for its answer.
    #[cfg(test)]
    pub(crate) fn forget_landed_reopen_for_test(&mut self) {
        self.landed_reopen = None;
    }

    #[cfg(test)]
    pub(crate) fn set_reopen_answer_timeout_for_test(&mut self, timeout: std::time::Duration) {
        self.reopen_answer_timeout = timeout;
    }

    /// Test-only: give the renderer a device-less output, so a test outside
    /// this module can play a track ([`AudioRenderer::install_detached_output_for_test`]).
    /// Keep the returned mixer source alive for the test.
    #[cfg(test)]
    pub(crate) fn install_detached_output_for_test(&self) -> rodio::mixer::MixerSource {
        self.renderer.lock().install_detached_output_for_test()
    }

    /// Test-only: mark the current source as an infinite (radio) stream so
    /// cross-module tests can drive the radio arm of the skip-fade gates
    /// (the `channels` field is private to this module).
    #[cfg(test)]
    pub fn force_infinite_for_test(&mut self) {
        self.channels
            .stream_is_infinite
            .store(true, Ordering::Release);
    }

    /// Get current sample rate in Hz (for UI display)
    /// Uses lock-free atomic for threading consistency with live_bitrate.
    pub fn sample_rate(&self) -> u32 {
        self.live_sample_rate.load(Ordering::Relaxed)
    }

    /// Get live compressed bitrate in kbps (updated per-packet from decoder)
    pub fn live_bitrate(&self) -> u32 {
        self.channels.live_bitrate.load(Ordering::Relaxed)
    }

    /// Current source generation (incremented on every `set_source` call).
    /// Used by the renderer's stale-callback guard.
    pub fn source_generation(&self) -> u64 {
        self.channels.source_generation.current()
    }

    /// Clear the prepared next-track decoder and all associated state.
    ///
    /// Call this whenever the play order changes (shuffle/repeat/consume toggle)
    /// to prevent a stale gapless transition to the wrong song.
    ///
    /// A live MANUAL-SKIP blend is left running: its incoming is the track
    /// the queue already names (the skip advanced the cursor before the blend
    /// started), so a next-track reset has no claim on it. Everything that
    /// belongs to the FOLLOWING transition is still cleared.
    ///
    /// Moves [`Self::next_track_epoch`]: a prep that peeked the queue before
    /// this reset can no longer store, and the UI reopens its prep latch.
    pub async fn reset_next_track(&mut self) {
        self.next_track_epoch = self.next_track_epoch.wrapping_add(1);
        self.discard_next_track().await;
    }

    /// The body of [`Self::reset_next_track`] without the epoch move, for
    /// `store_prepared_decoder` replacing one prep with another: that is no
    /// invalidation, and moving the epoch there would reopen the UI's prep
    /// latch after every store.
    async fn discard_next_track(&mut self) {
        // Cancel an in-flight AUTO crossfade FIRST. A mode toggle (shuffle /
        // repeat / consume / bit-perfect) during an auto-advance fade must
        // abandon the prepared/in-flight next track so the engine re-derives it
        // under the new mode — otherwise finalize_crossfade_engine would still
        // promote the now-wrong incoming track. cancel_crossfade resets
        // crossfade_phase → Idle, clears the incoming decoder, and restores the
        // outgoing as primary.
        //
        // A SKIP blend (`skip_fade`) is spared: cancelling it would restore
        // the outgoing while the queue, UI, MPRIS and scrobble all name the
        // incoming, and nothing would load that track again. Playing a list
        // larger than one page hit this every time — the progressive append
        // lands mid-blend.
        //
        // Check the RENDERER's state too, not just the engine's: render_tick
        // swaps the renderer Armed → Active synchronously and creates the live
        // incoming stream a tick BEFORE the spawned `on_renderer_finished` task
        // sets the engine's `crossfade_phase`. A toggle landing in that window
        // would otherwise skip the cancel (engine still Idle) and orphan the
        // renderer's live incoming stream — fading the outgoing into silence with
        // no recovery. `cancel_crossfade` tolerates the engine-Idle case and
        // tears down the renderer regardless. That window is auto-only: a skip
        // fire sets the renderer, the phase and the marker under one
        // `&mut self` (`crossfade_to_next`), so `skip_fade` is false there.
        //
        // `is_crossfade_live` brings both checks together: it locks the renderer,
        // reads its crossfade-active flag, drops the guard, and returns a plain
        // bool BEFORE the `cancel_crossfade().await` below (which re-locks the
        // renderer) — so no `parking_lot` guard ever straddles the await.
        if self.auto_crossfade_live() {
            self.cancel_crossfade().await;
        }
        self.gapless.lock().await.clear();
        self.next_source.clear();
        self.next_format = AudioFormat::invalid();
        self.clear_transition_directives();
        // Still needed for the Armed-but-not-Active case (cancel_crossfade only
        // touches Active); harmless when cancel_crossfade already disarmed, and
        // a no-op on a spared skip blend (disarm leaves Active alone).
        self.renderer.lock().disarm_crossfade();
    }

    /// The per-transition verdicts die with the transition they were derived
    /// for; the next `store_prepared_decoder` re-derives them. The M8
    /// override restore covers the shared watermark mirror too (invariant 9 —
    /// a stale snapped value must never leak into a later spawn's
    /// `compute_watermarks`), and the pending gap is voided.
    fn clear_transition_directives(&mut self) {
        self.crossfade.suppress_this_transition = false;
        self.crossfade.duration_override_ms = None;
        self.channels
            .crossfade_duration_shared
            .store(self.crossfade.duration_ms, Ordering::Relaxed);
        self.channels.gap_offset_ms.store(0, Ordering::Release);
    }

    /// Get playback state
    pub fn state(&self) -> PlaybackState {
        self.state
    }

    /// Set completion callback (see [`TrackCompletion`]).
    pub fn set_completion_callback<F>(&mut self, callback: F)
    where
        F: Fn(TrackCompletion) + Send + Sync + 'static,
    {
        self.completion_callback = Some(Arc::new(callback));
    }

    /// A completion for a track change the engine has just made itself,
    /// stamped under the engine lock.
    fn advanced_now(&self, cut_short: bool) -> TrackCompletion {
        TrackCompletion::Advanced {
            generation: self.channels.source_generation.current(),
            cut_short,
        }
    }

    /// A completion for a track that ended with the engine stopped, stamped
    /// under the engine lock after the engine's own stop.
    pub(crate) fn ended_now(&self, cut_short: bool) -> TrackCompletion {
        TrackCompletion::Ended {
            generation: self.channels.source_generation.current(),
            stops: self.stops,
            cut_short,
        }
    }

    /// Whether `completion` still describes the engine, asked by its task
    /// under the engine lock. The callback fires when the engine changes
    /// track and its task then waits for this lock, so a click, a skip or a
    /// Stop can get in first. One that re-pointed the queue itself (a new
    /// source, a planned skip fade) overtakes every completion fired before
    /// it: the queue must not move again. An `Ended` one, whose task would
    /// load and play the next song, is also overtaken by a Stop and by
    /// anything that started playback.
    pub fn completion_stands(&self, completion: &TrackCompletion) -> bool {
        match *completion {
            TrackCompletion::Advanced { generation, .. } => generation >= self.takeover_generation,
            TrackCompletion::Ended {
                generation, stops, ..
            } => {
                generation >= self.takeover_generation
                    && stops == self.stops
                    && !self.playing
                    && !self.paused
            }
        }
    }

    /// Set visualizer callback
    pub fn set_visualizer_callback(
        &mut self,
        callback: crate::audio::renderer::VisualizerCallback,
    ) {
        let renderer = self.renderer.lock();
        renderer.set_visualizer_callback(callback);
    }

    /// Toggle the master visualizer gate on every stream.
    ///
    /// When `false`, the real-time audio thread skips the per-sample visualizer
    /// tap entirely — so turning the visualizer off stops the audio-thread DSP
    /// feed, not just the GPU render. The UI calls this from the
    /// cycle-visualization handler (Off → `false`, Bars/Lines → `true`).
    pub fn set_visualizer_enabled(&self, enabled: bool) {
        let renderer = self.renderer.lock();
        renderer.set_visualizer_enabled(enabled);
    }

    /// Connect the music-output bridge (shared with the SFX engine + volume UI),
    /// then build the initial 48 kHz music sink so SFX + node volume work before
    /// the first track. The renderer rebuilds it at native rate per track in
    /// bit-perfect mode. Call once at login.
    pub fn set_music_bridge(
        &mut self,
        bridge: std::sync::Arc<crate::audio::music_bridge::MusicOutputBridge>,
    ) {
        let mut renderer = self.renderer.lock();
        renderer.set_music_bridge(bridge);
    }

    /// Set engine reference in renderer
    pub fn set_engine_reference(&mut self, engine: Weak<tokio::sync::Mutex<CustomAudioEngine>>) {
        let mut renderer = self.renderer.lock();
        renderer.set_engine_link(
            engine,
            self.channels.source_generation.clone(),
            self.channels.decoder_eof.clone(),
            self.channels.stream_is_infinite.clone(),
        );
    }

    /// Check if next track is prepared for gapless playback
    pub async fn is_next_track_prepared(&self) -> bool {
        self.gapless.lock().await.is_prepared()
    }

    /// The next-track slot's invalidation count (see the field doc). A prep
    /// snapshots it before it peeks the queue; the UI tick reports it.
    pub fn next_track_epoch(&self) -> u64 {
        self.next_track_epoch
    }

    /// Handle renderer finished (called when renderer runs out of buffers)
    /// This matches the C++ onRendererFinished implementation
    /// Returns true if the track was actually finished
    pub async fn on_renderer_finished(&mut self) -> bool {
        // Don't trigger track end if we're in the middle of seeking
        if self.seeking.load(Ordering::Acquire) {
            trace!(" [RENDERER FINISHED] Ignoring - seek in progress");
            return false;
        }

        // M7 skip-fade build window: the queue cursor ALREADY advanced for a
        // manual skip whose blend is still building (locks released, see
        // `plan_skip_fade`). Running the completion machinery here would
        // advance the already-advanced cursor — a double advance (silently
        // skipped track / now-playing desync). Defer: the skip's fire (or
        // its hard fallback) owns the transition, and if the outgoing
        // drained here, the fire detects the drained ring and falls back to
        // an immediate hard load of the skip target. The latch cannot
        // strand — every exit from the window bumps the generation (which
        // un-matches it), except the seq-abandon exit, which closes the
        // latch explicitly via `close_skip_fade_window` (its superseding
        // consume-drain Next only stops the engine).
        if self.skip_fade_window_pending() {
            debug!(
                " [RENDERER FINISHED] Deferred — a planned skip fade owns the transition \
                 (queue already advanced)"
            );
            return false;
        }

        // Renderer finished all its buffers - check if track is truly finished
        let decoder = self.decoder.lock().await;
        let is_eof = decoder.is_eof();
        let duration = decoder.duration();
        drop(decoder);

        let position = self.stream_position();

        debug!(
            " [RENDERER FINISHED] EOF={}, position={}ms, duration={}ms, playing={}, paused={}",
            is_eof, position, duration, self.playing, self.paused
        );

        // Phase 1: Crossfade finalization — outgoing queue drained
        let renderer_fade_active = self.renderer.lock().is_crossfade_active();
        if self
            .try_finalize_crossfade(is_eof, renderer_fade_active)
            .await
        {
            return false;
        }

        // Phase 2: Crossfade initiation — position-based trigger fired
        if self.try_start_crossfade_transition(is_eof).await {
            return false;
        }

        // Phase 3: Normal track completion or buffer starvation
        let position_indicates_finished = duration > 0 && position >= duration;
        if is_eof || position_indicates_finished {
            debug!(
                " [RENDERER FINISHED] Track finished (EOF={}, pos={} >= dur={}, pos_finished={})",
                is_eof, position, duration, position_indicates_finished
            );
            self.on_decoder_finished().await;
            true
        } else if !is_eof && self.playing && !self.paused {
            self.handle_buffer_starvation(position, duration).await
        } else {
            trace!(" [RENDERER FINISHED] Not playing or paused, no action taken");
            false
        }
    }

    /// Check if an active crossfade has run its course and finalize it.
    ///
    /// Handles three cases:
    /// - `Active + is_eof`: queue drained BEFORE decoder signaled EOF (race)
    /// - `OutgoingFinished`: decoder already signaled EOF, queue drained after
    /// - `Active + !renderer_fade_active`: the renderer's fade ELAPSED and it
    ///   already finalized its side, but the outgoing decoder has not reached
    ///   EOF — e.g. a coarse VBR seek landed earlier in the audio than the
    ///   position implied, leaving a long tail. The outgoing is at zero
    ///   volume past the fade, so the tail is inaudible by construction:
    ///   finalize and discard it. Waiting for EOF instead leaves a torn
    ///   state (renderer promoted, engine still Active) in which the
    ///   crossfade decode loop free-runs the incoming decoder against stale
    ///   queue bookkeeping and its premature EOF then kills the promoted
    ///   track moments after its transition.
    ///
    /// The renderer goes Active strictly BEFORE the engine phase does
    /// (render_tick swaps Armed→Active synchronously, then signals the
    /// engine), and cancel paths clear both sides together, so engine-Active
    /// with renderer-not-Active can only mean the fade completed.
    async fn try_finalize_crossfade(&mut self, is_eof: bool, renderer_fade_active: bool) -> bool {
        let should_finalize = match (&self.crossfade.phase, is_eof) {
            (CrossfadePhase::OutgoingFinished { .. }, _)
            | (CrossfadePhase::Active { .. }, true) => true,
            (CrossfadePhase::Active { .. }, false) => !renderer_fade_active,
            (CrossfadePhase::Idle, _) => false,
        };

        if should_finalize {
            debug!(
                "🔀 [RENDERER FINISHED] Crossfade ran its course (phase={}, eof={}, renderer_fade_active={}) — finalizing",
                self.crossfade.phase.label(),
                is_eof,
                renderer_fade_active
            );
            self.finalize_crossfade_engine().await;
        }
        should_finalize
    }

    /// Try to start a crossfade transition if conditions are met.
    ///
    /// This is the main crossfade entry point: render_tick's position-based trigger
    /// fired (pos >= track_duration - crossfade_duration), disarmed the trigger,
    /// and signaled us. We start the crossfade from the engine so the decode loop
    /// and stream creation happen together.
    ///
    /// NOTE: Does NOT gate on is_eof — the position-based trigger fires
    /// intentionally BEFORE EOF so both tracks can overlap during the fade.
    async fn try_start_crossfade_transition(&mut self, is_eof: bool) -> bool {
        // Crossfade is eligible when the Crossfade toggle is on OR under Relaxed
        // bit-perfect (which self-crossfades same-rate tracks). Mirror the
        // `store_prepared_decoder` arm condition so both triggers agree.
        if !self.crossfade.phase.is_idle()
            || !self.crossfade.crossfade_eligible()
            || self.crossfade.effective_duration_ms() == 0
        {
            return false;
        }

        // Per-transition suppression (M4: album continuation / too-short; a
        // track a seek ended). Mirrors the gate in `arm_renderer_crossfade` —
        // every arm/trigger site must agree (invariant 4) — so a suppressed
        // transition can never blend through the EOF fallback. Returning
        // false falls through to the normal gapless/track-end path.
        if self.blend_suppressed() {
            debug!(
                "🔀 [RENDERER FINISHED] Crossfade SUPPRESSED for this transition \
                 (policy: gapless join, or a seek ended the track)"
            );
            return false;
        }

        // Bit-perfect gates the crossfade per-transition: Strict hard-cuts
        // everything, Relaxed hard-cuts only a cross-format change. Returning
        // false here falls through to the normal gapless/hard-cut path. Gates on
        // the SAME `crossfade_blocked()` the renderer's `arm_crossfade` uses,
        // with the SAME (outgoing, incoming) format pair — `current_format` is
        // the outgoing track, `next_format` the prepared incoming one — so the
        // two triggers can't disagree and start/orphan a blend.
        if self
            .renderer
            .lock()
            .crossfade_blocked(&self.current_format, &self.next_format)
        {
            return false;
        }

        let has_prepared = self.gapless.lock().await.is_prepared();
        if has_prepared {
            debug!(
                "🔀 [RENDERER FINISHED] Starting crossfade (prepared={}, eof={})",
                has_prepared, is_eof
            );
            self.start_crossfade().await;
        }
        has_prepared
    }

    /// Handle temporary buffer starvation when decoder hasn't reached EOF.
    ///
    /// Waits briefly for the decoder to produce more buffers (e.g., after seek
    /// or transient network stall). Returns `true` if the track actually ended.
    async fn handle_buffer_starvation(&mut self, position: u64, duration: u64) -> bool {
        debug!(
            " [RENDERER FINISHED] Buffer starvation detected (pos={}, dur={}), waiting",
            position, duration
        );

        tokio::time::sleep(tokio::time::Duration::from_millis(50)).await;

        let has_buffers = !self.renderer.lock().is_buffer_queue_empty();
        if has_buffers {
            trace!(" [RENDERER FINISHED] Buffers recovered after wait");
            return false;
        }

        // Still no buffers — re-check decoder state
        let decoder = self.decoder.lock().await;
        let still_eof = decoder.is_eof();
        drop(decoder);

        if still_eof {
            debug!("🎵 [RENDERER FINISHED] Decoder reached EOF after wait, finishing track");
            self.on_decoder_finished().await;
            true
        } else {
            trace!(" [RENDERER FINISHED] Decoder still producing, continuing to wait");
            false
        }
    }

    /// Handle decoder finished (track completed)
    async fn on_decoder_finished(&mut self) {
        debug!(
            "🎵 [DECODER FINISHED] source={}, crossfade_phase={}, playing={}, paused={}",
            redact_subsonic_url(&self.source),
            self.crossfade.phase.label(),
            self.playing,
            self.paused
        );

        // If crossfade is active and the outgoing decoder finished, that's expected.
        // The renderer still has buffered outgoing audio to mix — transition to
        // OutgoingFinished to let the renderer continue the crossfade using
        // already-buffered data. Engine finalization happens when the renderer
        // completes the crossfade (crossfade_done) or the outgoing queue drains.
        match std::mem::replace(&mut self.crossfade.phase, CrossfadePhase::Idle) {
            CrossfadePhase::Active {
                decoder,
                incoming_source,
            } => {
                debug!(
                    "🔀 [DECODER FINISHED] Outgoing EOF during crossfade — phase → OutgoingFinished"
                );
                self.crossfade.phase = CrossfadePhase::OutgoingFinished {
                    decoder,
                    incoming_source,
                };
                return;
            }
            phase @ CrossfadePhase::OutgoingFinished { .. } => {
                debug!("🔀 [DECODER FINISHED] Ignoring — OutgoingFinished, waiting for renderer");
                self.crossfade.phase = phase;
                return;
            }
            CrossfadePhase::Idle => {
                // Already restored to Idle by the mem::replace above; fall
                // through to the normal track-completion path.
            }
        }

        let cut_short = self.take_cut_short();

        // Check if we have a prepared next track
        let has_prepared = self.gapless.lock().await.decoder.is_some();

        if has_prepared {
            debug!(" Track finished, loading prepared next track");
            if self.load_prepared_track().await.is_ok() {
                // Gapless transition successful - continue playing
                // NOTE: load_prepared_track() already starts the decoding loop
                // and render thread, so we do NOT call start_decoding_loop() here.
                debug!(
                    " Gapless transition successful (source: {})",
                    redact_subsonic_url(&self.source)
                );
                // IMPORTANT: Still call completion callback so playback controller updates queue index!
                // Whether this was a lap of the same song (repeat-one prepares
                // the song as its own next track) is the queue's to say: the
                // completion task compares the songs.
                if let Some(callback) = &self.completion_callback {
                    callback(self.advanced_now(cut_short));
                }
                return;
            }
            warn!(" Gapless transition failed, falling back to normal next song");
        } else {
            debug!(
                " [DECODER FINISHED] No prepared decoder available — will fall through to stop+callback"
            );
        }

        // No next track prepared, stop and emit finished
        debug!(" No prepared track, stopping playback");
        self.end_with_nothing_prepared(cut_short).await;
    }

    /// The track ended and nothing is prepared to follow it: stop, then hand
    /// the queue's side an `Ended` completion, which picks the next song and
    /// loads it. The engine cannot tell a repeat-one lap from a song change
    /// here: `stop()` leaves `source` alone and the next song is not chosen
    /// yet. A comparison of the source before and after the stop once passed
    /// for that test, and called every such end a loop.
    async fn end_with_nothing_prepared(&mut self, cut_short: bool) {
        self.stop().await;
        if let Some(callback) = &self.completion_callback {
            debug!(" [DECODER FINISHED] Calling completion callback");
            callback(self.ended_now(cut_short));
        }
    }

    /// Test-only: whether a crossfade blends, on either side.
    #[cfg(test)]
    pub(crate) fn crossfade_live_for_test(&self) -> bool {
        self.crossfade.is_crossfade_live(&self.renderer)
    }

    /// Test-only: end the playing track as its natural end does when nothing
    /// is prepared (the engine's stop, then the completion callback). A
    /// device-less test output never drains, so no track ends by itself.
    #[cfg(test)]
    pub(crate) async fn end_track_for_test(&mut self) {
        let cut_short = self.take_cut_short();
        self.end_with_nothing_prepared(cut_short).await;
    }

    /// Test-only: what the decode loop found at the playing track's end.
    #[cfg(test)]
    pub(crate) fn set_cut_short_for_test(&self) {
        self.channels.cut_short.store(true, Ordering::Release);
    }

    /// Start the dedicated render thread.
    /// With rodio, the actual audio rendering is done by the cpal callback.
    /// This thread just handles control logic: crossfade ticking, completion
    /// detection, etc. Runs at 20ms intervals (50Hz — sufficient for smooth
    /// crossfade curves and responsive completion detection).
    fn start_render_thread(&mut self) {
        // Stop any existing render thread first
        self.stop_render_thread();

        let renderer = self.renderer.clone();
        let running = self.render_running.clone();
        running.store(true, Ordering::Release);

        let handle = std::thread::Builder::new()
            .name("audio-render".into())
            .spawn(move || {
                trace!("🔊 [RENDER THREAD] Started");
                while running.load(Ordering::Acquire) {
                    {
                        let mut r = renderer.lock();
                        r.render_tick();
                    }
                    std::thread::sleep(std::time::Duration::from_millis(20));
                }
                trace!("🔊 [RENDER THREAD] Stopped");
            })
            .expect("Failed to spawn audio render thread");

        self.render_thread = Some(handle);
    }

    /// Stop the dedicated render thread
    fn stop_render_thread(&mut self) {
        self.render_running.store(false, Ordering::Release);
        if let Some(handle) = self.render_thread.take()
            && handle.join().is_err()
        {
            warn!("render thread panicked before it stopped");
        }
    }
}

impl Default for CustomAudioEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for CustomAudioEngine {
    fn drop(&mut self) {
        // Kill the decode loop immediately (lock-free atomic check).
        self.decode_loop.supersede();

        // Stop the render thread — sets render_running=false and joins the OS thread.
        // Without this, the render thread keeps feeding buffered audio to CPAL/PipeWire
        // for several seconds after the window closes.
        self.stop_render_thread();

        // Stop the audio renderer — sets `stopped=true` on the StreamingSourceHandle,
        // causing the CPAL callback to immediately emit silence instead of draining
        // the ring buffer.
        self.renderer.lock().stop();
    }
}

impl CustomAudioEngine {
    /// Signal the engine to stop all active audio work and prepare for process
    /// exit. This is the **async** counterpart to `Drop` — it performs the same
    /// cleanup steps explicitly so the caller can impose a deadline via
    /// `tokio::time::timeout` rather than relying on Drop timing.
    ///
    /// Sequence:
    /// 1. Supersede the decode-loop generation counter — the running loop will
    ///    see the mismatch within its next 5 ms sleep and exit cooperatively.
    /// 2. Stop and join the render std::thread (bounded — the loop sleeps 20 ms
    ///    and checks the atomic flag each tick, so join returns in ≤ 40 ms).
    /// 3. Stop the audio renderer (sets `stopped=true` on every StreamingSource,
    ///    making PipeWire emit silence instead of draining the ring buffer).
    ///
    /// The `AsyncNetworkBuffer` tokio task exits implicitly: once the decode loop
    /// superseded in step 1 stops calling `read_buffer`, the sync channel's
    /// receiver side is effectively drained no further; the F4 `CancellationToken`
    /// fires on the producer side within its next 15 s read timeout. This method
    /// does **not** await that exit — the bounded timeout in the caller handles it.
    ///
    /// Idempotent: calling twice does not panic (supersede is monotonic, joining
    /// a completed thread is a no-op, renderer stop is idempotent).
    pub fn request_shutdown(&mut self) {
        debug!(" [ENGINE] request_shutdown: superseding decode loop");
        self.decode_loop.supersede();

        debug!(" [ENGINE] request_shutdown: stopping render thread");
        self.stop_render_thread();

        debug!(" [ENGINE] request_shutdown: stopping renderer");
        self.renderer.lock().stop();

        debug!(" [ENGINE] request_shutdown: complete");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The one "Fade on Skip" decision, shared by skips and clicks.
    #[tokio::test(flavor = "current_thread")]
    async fn skip_transition_blends_or_eases_only_an_audible_finite_stream() {
        use crate::types::player_settings::{BitPerfectMode, FadeOnSkip};

        let mut engine = CustomAudioEngine::new();
        // Stopped: nothing audible to blend or ease out.
        assert_eq!(
            engine.skip_transition(FadeOnSkip::Crossfade),
            SkipTransition::Cut
        );
        assert_eq!(
            engine.skip_transition(FadeOnSkip::BoundaryFade),
            SkipTransition::Cut
        );

        engine.force_playing_for_test();
        assert_eq!(engine.skip_transition(FadeOnSkip::Off), SkipTransition::Cut);
        assert_eq!(
            engine.skip_transition(FadeOnSkip::Crossfade),
            SkipTransition::Crossfade
        );
        assert_eq!(
            engine.skip_transition(FadeOnSkip::BoundaryFade),
            SkipTransition::BoundaryFade
        );

        // Active Strict refuses every blend at the fire, so none is planned.
        engine.force_pw_volume_active_for_test();
        engine.set_bit_perfect(BitPerfectMode::Strict).await;
        assert_eq!(
            engine.skip_transition(FadeOnSkip::Crossfade),
            SkipTransition::Cut
        );
        // Relaxed decides at the fire, from the incoming format.
        engine.set_bit_perfect(BitPerfectMode::Relaxed).await;
        assert_eq!(
            engine.skip_transition(FadeOnSkip::Crossfade),
            SkipTransition::Crossfade
        );

        // A radio outgoing belongs to the radio switch fade.
        engine.force_infinite_for_test();
        assert_eq!(
            engine.skip_transition(FadeOnSkip::Crossfade),
            SkipTransition::Cut
        );
        assert_eq!(
            engine.skip_transition(FadeOnSkip::BoundaryFade),
            SkipTransition::Cut
        );
    }

    /// Pulled-queue start-offset lifecycle: `set_source` must clear a staged
    /// offset BEFORE its same-source early return, so a stale offset can
    /// never fire on a later fresh start of a reloaded (or unrelated) track.
    ///
    /// `#[tokio::test]`: `CustomAudioEngine::new()` builds the renderer,
    /// which captures `tokio::runtime::Handle::current()` at construction.
    #[tokio::test]
    async fn pending_start_ms_cleared_by_set_source_including_same_source() {
        let mut engine = CustomAudioEngine::new();

        // A fresh-source load clears a previously-armed offset.
        engine.set_pending_start_ms(5_000);
        engine
            .set_source(
                "http://server/rest/stream?id=a".into(),
                SourceKind::Track,
                None,
                None,
            )
            .await;
        assert_eq!(
            engine.pending_start_ms, None,
            "fresh load clears the offset"
        );

        // Armed AFTER staging (the cue_pulled_queue order) — it survives
        // until the next play()/set_source.
        engine.set_pending_start_ms(42_000);
        assert_eq!(engine.pending_start_ms, Some(42_000));

        // A same-source reload takes the early return — the offset must
        // STILL clear (the clear sits above the return).
        engine
            .set_source(
                "http://server/rest/stream?id=a".into(),
                SourceKind::Track,
                None,
                None,
            )
            .await;
        assert_eq!(
            engine.pending_start_ms, None,
            "same-source early return clears too"
        );
    }

    /// Wiring interlock for `DecodeLoopChannels`: after `set_engine_reference`
    /// installs the renderer link, the engine and the renderer must share the
    /// SAME `source_generation` / `decoder_eof` / `stream_is_infinite` handles —
    /// not equal-valued but separately-allocated look-alikes. A fresh
    /// `Arc::new(...)` on either side would compile, lint, and format clean yet
    /// silently break crossfade/EOF gating (the renderer would watch a flag the
    /// decode loop never writes). `Arc::ptr_eq` is the only check that catches it.
    ///
    /// `#[tokio::test]`: `CustomAudioEngine::new()` builds the renderer, which
    /// captures `tokio::runtime::Handle::current()` at construction.
    #[tokio::test]
    async fn set_engine_link_shares_decode_loop_channel_identity() {
        let mut engine = CustomAudioEngine::new();
        // The back-reference is irrelevant to the atomic wiring; a dangling weak
        // is sufficient because this test only inspects shared-handle identity.
        engine.set_engine_reference(Weak::new());

        let renderer = engine.renderer.lock();

        assert!(
            engine
                .channels
                .source_generation
                .ptr_eq(renderer.source_generation_handle()),
            "engine and renderer must share the SAME source_generation Arc"
        );
        assert!(
            Arc::ptr_eq(&engine.channels.decoder_eof, renderer.decoder_eof_handle()),
            "engine and renderer must share the SAME decoder_eof Arc"
        );
        assert!(
            Arc::ptr_eq(
                &engine.channels.stream_is_infinite,
                renderer.stream_is_infinite_handle()
            ),
            "engine and renderer must share the SAME stream_is_infinite Arc"
        );
    }

    /// The decoder now emits full-precision f32 (`RawSampleBuffer::<f32>`) and
    /// `decoded_bytes_to_f32` must reinterpret those bytes losslessly. This pins
    /// the bit-perfect prerequisite: samples that 16-bit quantization (the old
    /// `s16_bytes_to_f32` path) could not represent must survive untouched.
    #[test]
    fn decoded_bytes_to_f32_is_lossless_for_sub_16bit_detail() {
        // Includes values that fall strictly between adjacent 16-bit codes, plus
        // exact endpoints. A 24-bit/float source carries exactly this kind of
        // detail; the former i16 funnel would have flattened it.
        let samples: [f32; 6] = [0.0, 1.0, -1.0, 0.123_456_79, -0.000_001_5, 0.499_998_4];
        let mut bytes = Vec::with_capacity(samples.len() * 4);
        for s in samples {
            bytes.extend_from_slice(&s.to_ne_bytes());
        }

        let round_tripped = decoded_bytes_to_f32(&bytes);
        assert_eq!(round_tripped, samples, "f32 reinterpret must be bit-exact");

        // Contrast: the old S16 path quantized to i16 and back, which is lossy
        // for at least one of these values — proving the change is meaningful.
        let i16_quantized: Vec<f32> = samples
            .iter()
            .map(|&s| ((s.clamp(-1.0, 1.0) * 32768.0) as i16) as f32 / 32768.0)
            .collect();
        assert_ne!(
            round_tripped, i16_quantized,
            "the new path must preserve detail the 16-bit path destroyed"
        );
    }

    /// IG-8: the typestate makes `Idle → OutgoingFinished` direct transition
    /// impossible. Previously the bool-flag representation could be set to
    /// any value at any time; now `OutgoingFinished` only exists by destructuring
    /// `Active` (its `decoder` and `incoming_source` are non-`Default`,
    /// so they can only come from a prior `Active` state).
    ///
    /// This test exercises the runtime side: feeding `on_decoder_finished`
    /// to a fresh engine (which starts in `Idle`) must NOT promote the phase
    /// to `OutgoingFinished` — the match arm in `on_decoder_finished` falls
    /// through to the normal track-completion path instead.
    #[tokio::test]
    async fn crossfade_idle_cannot_transition_directly_to_outgoing_finished() {
        let mut engine = CustomAudioEngine::new();

        assert!(
            engine.crossfade.phase.is_idle(),
            "fresh engine must start in Idle"
        );

        engine.on_decoder_finished().await;

        assert!(
            engine.crossfade.phase.is_idle(),
            "phase must remain Idle when no crossfade is active",
        );
    }

    fn fresh_decoder() -> AudioDecoder {
        AudioDecoder::new(Arc::new(std::sync::RwLock::new(None)))
    }

    /// Pins the `None` contract of the shared decode step: an uninitialized
    /// decoder yields `AudioBuffer::invalid()` from `read_buffer`, which the
    /// prebuffers and decode loops rely on mapping to `None` (stop / EOF /
    /// empty handling) rather than an empty sample vec.
    #[test]
    fn decode_one_chunk_returns_none_for_uninitialized_decoder() {
        let mut decoder = fresh_decoder();
        assert!(decode_one_chunk(&mut decoder).is_none());
    }

    /// A seek the engine refuses (here: nothing is loaded, so there is no
    /// length to seek in) leaves the source generation alone. Bumped, the
    /// playing song's own end signal would fail the staleness gate and the
    /// queue would stop there. (`a_reopen_does_not_bump_the_source_generation`
    /// holds the same for a seek that lands.)
    #[tokio::test]
    async fn a_refused_seek_leaves_the_source_generation_alone() {
        let mut engine = CustomAudioEngine::new();
        let before = engine.source_generation();
        engine.seek(5_000).await;
        assert_eq!(engine.source_generation(), before);
    }

    /// The renderer ran out of samples ("finished"). That is the song's end
    /// when the decoder is at its end or the clock at the song's length. It
    /// is no end while the decoder has more to read (a slow network's gap:
    /// one hiccup once skipped to the next song) or in the middle of a seek,
    /// which empties the ring itself.
    #[tokio::test(start_paused = true)]
    async fn only_a_finished_song_ends_when_the_output_runs_dry() {
        for (case, at_eof, clock_ms, seeking, ends) in [
            ("a network gap", false, 60_000, false, false),
            ("the decoder's end", true, 199_000, false, true),
            ("the clock's end", false, 200_000, false, true),
            ("a seek under way", true, 199_000, true, false),
        ] {
            let mut engine = CustomAudioEngine::new();
            let completions = Arc::new(AtomicU32::new(0));
            let counter = completions.clone();
            engine.set_completion_callback(move |_| {
                counter.fetch_add(1, Ordering::SeqCst);
            });
            let mut decoder = staged_decoder(matching_format(), 200_000, "flac");
            decoder.set_eof_for_test(at_eof);
            *engine.decoder.lock().await = decoder;
            engine.force_playing_for_test();
            engine.renderer.lock().reset_position_with_offset(clock_ms);
            engine.seeking.store(seeking, Ordering::Release);

            let ended = engine.on_renderer_finished().await;

            assert_eq!(ended, ends, "{case}");
            assert_eq!(
                completions.load(Ordering::SeqCst),
                u32::from(ends),
                "{case}"
            );
            assert_eq!(engine.immediate_playing(), !ends, "{case}");
        }
    }

    /// Fade-completes-before-outgoing-EOF: when the renderer has already
    /// finalized its side of the crossfade (elapsed hit the fade duration)
    /// but the outgoing decoder has not reached EOF — e.g. a coarse VBR seek
    /// landed earlier in the audio than the position implied — the engine
    /// must finalize anyway. The outgoing is at zero volume past the fade,
    /// so its tail is inaudible by construction; waiting for EOF leaves a
    /// torn state (renderer promoted, engine Active) where the crossfade
    /// decode loop free-runs the incoming decoder to a stale EOF that then
    /// kills the next track seconds after promotion (observed live:
    /// In the House skipped 33ms after its transition).
    #[tokio::test]
    async fn fade_completed_before_outgoing_eof_finalizes() {
        let mut engine = CustomAudioEngine::new();
        engine.crossfade.phase = CrossfadePhase::Active {
            decoder: Arc::new(tokio::sync::Mutex::new(Some(fresh_decoder()))),
            incoming_source: "http://example.test/next".to_string(),
        };
        // renderer_fade_active=false mirrors the post-render-tick-finalize
        // reality: the renderer already promoted the incoming and went Idle.
        let finalized = engine.try_finalize_crossfade(false, false).await;

        assert!(
            finalized,
            "engine must finalize when the renderer's fade already completed, \
             even though the outgoing decoder is not at EOF"
        );
        assert!(
            engine.crossfade.phase.is_idle(),
            "finalize must clear the engine-side crossfade phase"
        );
    }

    /// OutgoingFinished finalize: once the outgoing decoder has hit EOF the
    /// phase is `OutgoingFinished` and `try_finalize_crossfade` finalizes
    /// unconditionally (the `(OutgoingFinished, _) => true` arm), regardless of
    /// the eof/renderer_fade_active inputs. This is the only `try_finalize`
    /// arm the other crossfade tests don't exercise.
    ///
    /// Critically, the injected decoder is `Some(fresh_decoder())`, NOT `None`:
    /// `finalize_crossfade_engine` `take()`s the inner Option, and a `None`
    /// would short-circuit the whole promotion block — skipping
    /// `accept_internal_swap()` and giving false coverage. With `Some`, the
    /// promotion runs end to end:
    ///   * phase → Idle,
    ///   * `last_transition_was_crossfade` set true (read-reset exactly once),
    ///   * `accept_internal_swap()` is a NO-OP, so `source_generation()` is
    ///     UNCHANGED across the finalize (the crossfade is an intentional
    ///     transition, not a user skip — a stray bump here would invalidate the
    ///     just-promoted incoming source's in-flight render/visualizer
    ///     callbacks).
    #[tokio::test]
    async fn outgoing_finished_finalizes_and_marks_crossfade() {
        let mut engine = CustomAudioEngine::new();
        engine.crossfade.phase = CrossfadePhase::OutgoingFinished {
            decoder: Arc::new(tokio::sync::Mutex::new(Some(fresh_decoder()))),
            incoming_source: "http://example.test/next".to_string(),
        };
        let gen_before = engine.source_generation();

        // eof/renderer_fade_active are irrelevant in OutgoingFinished — it
        // always finalizes. Pass the "least likely to finalize" inputs to prove
        // the arm, not the inputs, drove the decision.
        let finalized = engine.try_finalize_crossfade(false, true).await;

        assert!(
            finalized,
            "OutgoingFinished must finalize unconditionally, regardless of eof / renderer_fade_active"
        );
        assert!(
            engine.crossfade.phase.is_idle(),
            "finalize must clear the engine-side crossfade phase"
        );
        assert_eq!(
            engine.source_generation(),
            gen_before,
            "accept_internal_swap is a no-op: the internal crossfade promotion must NOT bump the source generation"
        );
        assert!(
            engine.take_last_transition_was_crossfade(),
            "finalize must record the advance as a crossfade transition"
        );
        // take_* read-resets, so the flag is now false: a second read must NOT
        // still report a crossfade (otherwise it would leak into the next
        // gapless transition's log label).
        assert!(
            !engine.take_last_transition_was_crossfade(),
            "the crossfade-transition flag must read-reset after a single take"
        );
    }

    /// `decode_buffer_size` characterization for full-precision F32 stereo
    /// (8 bytes/frame): one ~100ms chunk is `0.1s * sample_rate * 8`, clamped
    /// to [4096, 65_536]. The 96k case lands at 76_800 raw and must clamp DOWN
    /// to the 65_536 ceiling — a clamp-unaware expectation (76_800) would
    /// wrongly fail, and a lower ceiling would silently shrink hi-res reads and
    /// force the decode loop to run more iterations to keep pace.
    #[test]
    fn decode_buffer_size_f32_stereo_clamps_at_ceiling() {
        use crate::audio::format::SampleFormat;

        let buf = |rate: u32| decode_buffer_size(&AudioFormat::new(SampleFormat::F32, rate, 2));

        // 0.1s * 44100 * 8 = 35_280 (within range, unclamped)
        assert_eq!(buf(44_100), 35_280);
        // 0.1s * 48000 * 8 = 38_400 (within range, unclamped)
        assert_eq!(buf(48_000), 38_400);
        // 0.1s * 96000 * 8 = 76_800 → clamped to the 65_536 ceiling
        assert_eq!(buf(96_000), 65_536);
    }

    /// The 65_536 ceiling is no whole number of 5.1 frames.
    #[test]
    fn a_decoded_chunk_is_whole_frames_at_any_channel_count() {
        use crate::audio::format::SampleFormat;

        for channels in 1..=8 {
            for rate in [8_000, 22_050, 44_100, 48_000, 96_000, 192_000] {
                let format = AudioFormat::new(SampleFormat::F32, rate, channels);
                let bytes = decode_buffer_size(&format);
                assert!(bytes > 0);
                assert_eq!(
                    bytes % format.bytes_per_frame(),
                    0,
                    "{channels} channels at {rate} Hz: {bytes} bytes"
                );
            }
        }
    }

    /// Counterpart guard: while the renderer's fade is STILL ACTIVE, an
    /// on_renderer_finished with eof=false (e.g. transient outgoing-ring
    /// starvation mid-fade) must NOT finalize early.
    #[tokio::test]
    async fn fade_still_running_does_not_finalize_without_eof() {
        let mut engine = CustomAudioEngine::new();
        engine.crossfade.phase = CrossfadePhase::Active {
            decoder: Arc::new(tokio::sync::Mutex::new(Some(fresh_decoder()))),
            incoming_source: "http://example.test/next".to_string(),
        };

        let finalized = engine.try_finalize_crossfade(false, true).await;

        assert!(
            !finalized,
            "a mid-fade starvation signal must not finalize the crossfade"
        );
        assert!(
            !engine.crossfade.phase.is_idle(),
            "the engine-side phase must stay Active while the fade runs"
        );
    }

    /// N4: toggling shuffle / repeat / consume mid-crossfade must cancel the
    /// in-flight fade, not just clear the gapless slot. Previously
    /// reset_next_track only cleared the gapless slot + disarmed the Armed
    /// flag, leaving an Active crossfade running so finalize_crossfade_engine
    /// would still promote the (now wrong-under-new-mode) incoming track.
    #[tokio::test]
    async fn reset_next_track_cancels_active_crossfade() {
        let mut engine = CustomAudioEngine::new();
        engine.crossfade.phase = CrossfadePhase::Active {
            decoder: Arc::new(tokio::sync::Mutex::new(Some(fresh_decoder()))),
            incoming_source: "http://example.test/next".to_string(),
        };

        assert!(
            !engine.crossfade.phase.is_idle(),
            "precondition: engine must start mid-crossfade",
        );

        engine.reset_next_track().await;

        assert!(
            engine.crossfade.phase.is_idle(),
            "reset_next_track must cancel the active crossfade (phase → Idle)",
        );
    }

    /// M4: the per-transition policy flag lifecycle. `store_prepared_decoder`
    /// sets the flag from its argument, a suppressed prepare must NOT arm the
    /// renderer (while the gapless slot stays prepared — invariant 10: the
    /// suppressed transition falls through to the gapless swap, it doesn't
    /// fight it), and `reset_next_track` clears the flag.
    #[tokio::test]
    async fn suppressed_prepare_sets_flag_keeps_gapless_and_does_not_arm() {
        let mut engine = CustomAudioEngine::new();
        engine.crossfade.enabled = true;
        engine.crossfade.duration_ms = 5_000;
        engine.duration = 200_000;
        let mut decoder = fresh_decoder();
        decoder.set_duration_for_test(15_000);

        engine
            .store_prepared_decoder(
                decoder,
                "http://example.test/next".to_string(),
                None,
                PreparedTransitionDirectives::from_suppress(true),
            )
            .await;

        assert!(
            engine.crossfade.suppress_this_transition,
            "store_prepared_decoder must set the suppress flag from its argument"
        );
        assert!(
            !engine.renderer.lock().is_crossfade_armed(),
            "a suppressed transition must not arm the renderer crossfade"
        );
        assert!(
            engine.gapless.lock().await.is_prepared(),
            "the gapless slot must stay prepared — suppression means hard-JOIN, not hard-cut"
        );

        engine.reset_next_track().await;
        assert!(
            !engine.crossfade.suppress_this_transition,
            "reset_next_track must clear the suppress flag"
        );
    }

    /// M4: the flag re-derives on EVERY prepare, in both directions. The
    /// ordering trap this pins: `store_prepared_decoder` runs an internal
    /// reset (`discard_next_track`) (which clears the flag) partway through — a flag
    /// set before that reset would be silently wiped, losing a suppress
    /// verdict (an album segue would blend) or stranding a stale one (the
    /// next transition could never crossfade again).
    #[tokio::test]
    async fn repreparation_rederives_suppress_flag_in_both_directions() {
        let mut engine = CustomAudioEngine::new();
        engine.crossfade.enabled = true;
        engine.crossfade.duration_ms = 5_000;
        engine.duration = 200_000;

        let mut dec_a = fresh_decoder();
        dec_a.set_duration_for_test(15_000);
        engine
            .store_prepared_decoder(
                dec_a,
                "http://example.test/a".to_string(),
                None,
                PreparedTransitionDirectives::from_suppress(false),
            )
            .await;
        assert!(!engine.crossfade.suppress_this_transition);
        assert!(
            engine.renderer.lock().is_crossfade_armed(),
            "an unsuppressed prepare arms as before"
        );

        // A different next track re-preps with a SUPPRESS verdict: the new
        // flag must survive store's internal reset_next_track, and the stale
        // arm from prep A must not survive either.
        let mut dec_b = fresh_decoder();
        dec_b.set_duration_for_test(15_000);
        engine
            .store_prepared_decoder(
                dec_b,
                "http://example.test/b".to_string(),
                None,
                PreparedTransitionDirectives::from_suppress(true),
            )
            .await;
        assert!(
            engine.crossfade.suppress_this_transition,
            "the suppress verdict must survive store's internal reset_next_track"
        );
        assert!(!engine.renderer.lock().is_crossfade_armed());

        // And back: a suppressed pair followed by a blendable pair re-arms —
        // the flag is per-transition, never sticky.
        let mut dec_c = fresh_decoder();
        dec_c.set_duration_for_test(15_000);
        engine
            .store_prepared_decoder(
                dec_c,
                "http://example.test/c".to_string(),
                None,
                PreparedTransitionDirectives::from_suppress(false),
            )
            .await;
        assert!(!engine.crossfade.suppress_this_transition);
        assert!(
            engine.renderer.lock().is_crossfade_armed(),
            "the transition after a suppressed one must be able to crossfade again"
        );
    }

    /// M4: the EOF-fallback trigger gates on the suppress flag too
    /// (invariant 4 — every arm/trigger site must agree, exactly like the
    /// `crossfade_blocked` pairing): with an eligible mode and a prepared
    /// slot, a suppressed transition returns `false` so the completion path
    /// falls through to the normal gapless/track-end handling.
    #[tokio::test]
    async fn try_start_crossfade_transition_suppressed_returns_false() {
        let mut engine = CustomAudioEngine::new();
        engine.crossfade.enabled = true;
        engine.crossfade.duration_ms = 5_000;
        engine.duration = 200_000;
        engine.next_format = AudioFormat::new(crate::audio::format::SampleFormat::S16, 44_100, 2);
        {
            let mut slot = engine.gapless.lock().await;
            slot.decoder = Some(fresh_decoder());
            slot.source = "http://example.test/next".to_string();
            slot.prepared = true;
        }
        engine.crossfade.suppress_this_transition = true;

        let started = engine.try_start_crossfade_transition(false).await;

        assert!(
            !started,
            "a suppressed transition must fall through to the gapless path"
        );
        assert!(engine.crossfade.phase.is_idle());
    }

    /// M4: the configured minimum-track floor reaches the renderer's arm gate
    /// through the engine setter — a raised floor refuses a prepare the
    /// default 10s floor accepts (end-to-end pin for the settings push).
    #[tokio::test]
    async fn store_prepared_decoder_honors_configured_min_track_floor() {
        let mut engine = CustomAudioEngine::new();
        engine.crossfade.enabled = true;
        engine.crossfade.duration_ms = 5_000;
        engine.duration = 200_000;
        engine.set_crossfade_min_track_secs(30);

        let mut decoder = fresh_decoder();
        decoder.set_duration_for_test(15_000);
        engine
            .store_prepared_decoder(
                decoder,
                "http://example.test/next".to_string(),
                None,
                PreparedTransitionDirectives::from_suppress(false),
            )
            .await;

        assert!(
            !engine.renderer.lock().is_crossfade_armed(),
            "a 15s incoming track under a 30s configured floor must not arm"
        );
    }

    /// M4: toggling the album-continuity gate mid-transition must abandon the
    /// prepared/armed/in-flight transition (the shuffle/repeat/consume /
    /// crossfade-enable / bit-perfect mode-toggle contract): the toggle flips
    /// the policy verdict for the prepared pair, and the next prep re-derives
    /// it under the new setting.
    #[tokio::test]
    async fn set_crossfade_album_gapless_change_cancels_active_crossfade() {
        let mut engine = CustomAudioEngine::new();
        engine.crossfade.phase = CrossfadePhase::Active {
            decoder: Arc::new(tokio::sync::Mutex::new(Some(fresh_decoder()))),
            incoming_source: "http://example.test/next".to_string(),
        };

        engine.set_crossfade_album_gapless(true).await;

        assert!(
            engine.crossfade.phase.is_idle(),
            "a REAL album-gate change must cancel the in-flight transition"
        );
        assert!(engine.crossfade.album_continuity);
    }

    /// M4: an UNCHANGED album-gate value (routine settings save re-applies
    /// every field) must not disturb an in-flight transition.
    #[tokio::test]
    async fn set_crossfade_album_gapless_unchanged_is_noop() {
        let mut engine = CustomAudioEngine::new();
        engine.crossfade.phase = CrossfadePhase::Active {
            decoder: Arc::new(tokio::sync::Mutex::new(Some(fresh_decoder()))),
            incoming_source: "http://example.test/next".to_string(),
        };

        // album_continuity already defaults false; re-applying false is a no-op.
        engine.set_crossfade_album_gapless(false).await;

        assert!(
            !engine.crossfade.phase.is_idle(),
            "an unchanged album-gate value must not cancel the blend"
        );
    }

    /// M8 bar-snap override lifecycle: `store_prepared_decoder` stages the
    /// override + gap (after its internal reset), mirrors the override into
    /// `crossfade_duration_shared` (invariant 9 — the watermark cushion must
    /// cover the duration that will actually play), leaves the GLOBAL setting
    /// untouched, and arms the renderer with the OVERRIDE. `reset_next_track`
    /// restores all of it.
    #[tokio::test]
    async fn store_prepared_decoder_applies_override_and_gap_then_reset_restores() {
        let mut engine = CustomAudioEngine::new();
        engine.crossfade.enabled = true;
        engine.set_crossfade_duration(7);
        engine.duration = 200_000;

        let mut decoder = fresh_decoder();
        decoder.set_duration_for_test(150_000);
        engine
            .store_prepared_decoder(
                decoder,
                "http://example.test/next".to_string(),
                None,
                PreparedTransitionDirectives {
                    suppress_crossfade: false,
                    duration_override_ms: Some(4_000),
                    gap_offset_ms: 1_500,
                },
            )
            .await;

        assert_eq!(engine.crossfade.duration_override_ms, Some(4_000));
        assert_eq!(
            engine.crossfade.duration_ms, 7_000,
            "the global setting must survive a per-transition override"
        );
        assert_eq!(
            engine
                .channels
                .crossfade_duration_shared
                .load(Ordering::Relaxed),
            4_000,
            "the decode-loop watermark mirror must follow the override (invariant 9)"
        );
        assert_eq!(
            engine.channels.gap_offset_ms.load(Ordering::Relaxed),
            1_500,
            "the pending transition gap must be staged for the decode loop"
        );
        assert_eq!(
            engine.renderer.lock().armed_duration_ms_for_test(),
            Some(4_000),
            "the renderer must be armed with the snapped duration, not the global"
        );

        engine.reset_next_track().await;
        assert_eq!(engine.crossfade.duration_override_ms, None);
        assert_eq!(
            engine
                .channels
                .crossfade_duration_shared
                .load(Ordering::Relaxed),
            7_000,
            "reset must restore the shared mirror to the global setting"
        );
        assert_eq!(
            engine.channels.gap_offset_ms.load(Ordering::Relaxed),
            0,
            "reset must void the pending transition gap"
        );
    }

    /// M8: a mid-override duration-slider change updates the GLOBAL but must
    /// not clobber the live override's shared mirror; the next reset restores
    /// the shared mirror to the NEW global.
    #[tokio::test]
    async fn set_crossfade_duration_defers_to_live_override() {
        let mut engine = CustomAudioEngine::new();
        engine.crossfade.enabled = true;
        engine.set_crossfade_duration(7);
        engine.duration = 200_000;
        let mut decoder = fresh_decoder();
        decoder.set_duration_for_test(150_000);
        engine
            .store_prepared_decoder(
                decoder,
                "http://example.test/next".to_string(),
                None,
                PreparedTransitionDirectives {
                    suppress_crossfade: false,
                    duration_override_ms: Some(4_000),
                    gap_offset_ms: 0,
                },
            )
            .await;

        engine.set_crossfade_duration(9);
        assert_eq!(engine.crossfade.duration_ms, 9_000);
        assert_eq!(
            engine
                .channels
                .crossfade_duration_shared
                .load(Ordering::Relaxed),
            4_000,
            "a slider change must not clobber a live per-transition override"
        );

        engine.reset_next_track().await;
        assert_eq!(
            engine
                .channels
                .crossfade_duration_shared
                .load(Ordering::Relaxed),
            9_000,
            "after the override clears, the shared mirror follows the new global"
        );
    }

    /// M8 "Gap / Overlap Trim" setter: clamps to ±2 s, pushes the NEGATIVE
    /// side to the renderer's Armed-trigger lead, and surfaces the POSITIVE
    /// side through `transition_prep_cfg` (each side exactly one consumer).
    #[tokio::test]
    async fn set_crossfade_offset_clamps_and_routes_both_sides() {
        let mut engine = CustomAudioEngine::new();

        engine.set_crossfade_offset(-5);
        assert_eq!(
            engine.renderer.lock().crossfade_lead_ms_for_test(),
            2_000,
            "-5s must clamp to the -2s floor and push a 2s lead"
        );
        assert_eq!(engine.transition_prep_cfg().gap_offset_ms, 0);

        engine.set_crossfade_offset(1);
        assert_eq!(
            engine.renderer.lock().crossfade_lead_ms_for_test(),
            0,
            "a positive offset must clear the renderer lead"
        );
        assert_eq!(engine.transition_prep_cfg().gap_offset_ms, 1_000);

        engine.set_crossfade_offset(5);
        assert_eq!(engine.transition_prep_cfg().gap_offset_ms, 2_000);
    }

    /// M8: toggling "Skip Silence Between Tracks" follows the mode-toggle
    /// contract (reset on real change — the prepared decoder was built with
    /// the OLD trim verdict; no-op when unchanged) and pushes the renderer
    /// mirror.
    #[tokio::test]
    async fn set_skip_silence_change_cancels_active_and_pushes_mirror() {
        let mut engine = CustomAudioEngine::new();
        engine.crossfade.phase = CrossfadePhase::Active {
            decoder: Arc::new(tokio::sync::Mutex::new(Some(fresh_decoder()))),
            incoming_source: "http://example.test/next".to_string(),
        };

        engine.set_skip_silence(true).await;
        assert!(
            engine.crossfade.phase.is_idle(),
            "a REAL skip-silence change must cancel the in-flight transition"
        );
        assert!(engine.renderer.lock().skip_silence_for_test());

        engine.crossfade.phase = CrossfadePhase::Active {
            decoder: Arc::new(tokio::sync::Mutex::new(Some(fresh_decoder()))),
            incoming_source: "http://example.test/next".to_string(),
        };
        engine.set_skip_silence(true).await;
        assert!(
            !engine.crossfade.phase.is_idle(),
            "an unchanged skip-silence value must not cancel the blend"
        );
    }

    /// M8: toggling "Snap Crossfade to Musical Bars" follows the same
    /// mode-toggle contract (the prepared pair's effective duration changes).
    #[tokio::test]
    async fn set_crossfade_bar_snap_change_cancels_active_and_noop_when_unchanged() {
        let mut engine = CustomAudioEngine::new();
        engine.crossfade.phase = CrossfadePhase::Active {
            decoder: Arc::new(tokio::sync::Mutex::new(Some(fresh_decoder()))),
            incoming_source: "http://example.test/next".to_string(),
        };

        engine.set_crossfade_bar_snap(true).await;
        assert!(
            engine.crossfade.phase.is_idle(),
            "a REAL bar-snap change must cancel the in-flight transition"
        );
        assert!(engine.crossfade.bar_snap);

        engine.crossfade.phase = CrossfadePhase::Active {
            decoder: Arc::new(tokio::sync::Mutex::new(Some(fresh_decoder()))),
            incoming_source: "http://example.test/next".to_string(),
        };
        engine.set_crossfade_bar_snap(true).await;
        assert!(
            !engine.crossfade.phase.is_idle(),
            "an unchanged bar-snap value must not cancel the blend"
        );
    }

    /// M8: the prep-time leading-trim verdict stands down under bit-perfect
    /// modes (dropping decoded samples is a content change).
    #[tokio::test]
    async fn transition_prep_cfg_gates_leading_trim_under_bit_perfect() {
        let mut engine = CustomAudioEngine::new();
        engine.set_skip_silence(true).await;
        assert!(engine.transition_prep_cfg().trim_leading_silence);

        engine
            .set_bit_perfect(crate::types::player_settings::BitPerfectMode::Strict)
            .await;
        assert!(
            !engine.transition_prep_cfg().trim_leading_silence,
            "Strict must gate the leading trim off"
        );
        engine
            .set_bit_perfect(crate::types::player_settings::BitPerfectMode::Relaxed)
            .await;
        assert!(
            !engine.transition_prep_cfg().trim_leading_silence,
            "Relaxed must gate the leading trim off too"
        );
    }

    /// M8 gap injection: the pending gap becomes exactly `gap` ms of ring
    /// silence at the outgoing's frame rate, and the one-shot value is
    /// consumed.
    #[tokio::test(flavor = "multi_thread")]
    async fn inject_transition_gap_writes_silence_and_consumes_value() {
        let engine = CustomAudioEngine::new();
        let (_src, _handle) = engine.renderer.lock().force_primary_stream_for_test(0);
        let gap = Arc::new(AtomicU64::new(500));
        let skip = Arc::new(AtomicU64::new(NO_SKIP_FADE_PENDING));
        let source_generation = SourceGeneration::new();
        let decode_gen = DecodeLoopHandle::new();
        let my_gen = decode_gen.current();
        let notify = Arc::new(Notify::new());

        inject_transition_gap(TransitionGap {
            renderer: &engine.renderer,
            gap_offset_ms: &gap,
            skip_fade_pending: &skip,
            source_generation: &source_generation,
            decode_gen: &decode_gen,
            my_gen,
            frame_rate: 96_000, // 48 kHz stereo
            consumed_notify: &notify,
        })
        .await;

        assert_eq!(
            engine.renderer.lock().buffer_count(),
            48_000,
            "500ms at 96k samples/s must land as 48_000 silence samples"
        );
        assert_eq!(gap.load(Ordering::Relaxed), 0, "the gap is one-shot");
    }

    /// M8 gap injection stands down (but still consumes the one-shot) when a
    /// crossfade owns the transition or a skip-fade plan window is open.
    #[tokio::test(flavor = "multi_thread")]
    async fn inject_transition_gap_stands_down_for_crossfade_and_skip_window() {
        let engine = CustomAudioEngine::new();
        let (_src, _handle) = engine.renderer.lock().force_primary_stream_for_test(0);
        let source_generation = SourceGeneration::new();
        let decode_gen = DecodeLoopHandle::new();
        let my_gen = decode_gen.current();
        let notify = Arc::new(Notify::new());

        // Armed crossfade — the blend owns the transition.
        engine.renderer.lock().arm_crossfade(
            &AudioFormat::new(crate::audio::format::SampleFormat::F32, 48_000, 2),
            crate::audio::renderer::CrossfadeLengths {
                requested_ms: 5_000,
                outgoing_ms: 200_000,
                incoming_ms: 200_000,
                min_track_ms: 0,
            },
        );
        assert!(engine.renderer.lock().is_crossfade_armed());
        let gap = Arc::new(AtomicU64::new(500));
        let skip = Arc::new(AtomicU64::new(NO_SKIP_FADE_PENDING));
        inject_transition_gap(TransitionGap {
            renderer: &engine.renderer,
            gap_offset_ms: &gap,
            skip_fade_pending: &skip,
            source_generation: &source_generation,
            decode_gen: &decode_gen,
            my_gen,
            frame_rate: 96_000,
            consumed_notify: &notify,
        })
        .await;
        assert_eq!(
            engine.renderer.lock().buffer_count(),
            0,
            "an armed crossfade owns the transition — no silence injected"
        );
        assert_eq!(gap.load(Ordering::Relaxed), 0, "still consumed one-shot");

        // Skip-fade window open (latch == live generation).
        engine.renderer.lock().disarm_crossfade();
        let gap = Arc::new(AtomicU64::new(500));
        let skip = Arc::new(AtomicU64::new(source_generation.current()));
        inject_transition_gap(TransitionGap {
            renderer: &engine.renderer,
            gap_offset_ms: &gap,
            skip_fade_pending: &skip,
            source_generation: &source_generation,
            decode_gen: &decode_gen,
            my_gen,
            frame_rate: 96_000,
            consumed_notify: &notify,
        })
        .await;
        assert_eq!(
            engine.renderer.lock().buffer_count(),
            0,
            "an open skip-fade window owns the transition — no silence injected"
        );
        assert_eq!(gap.load(Ordering::Relaxed), 0);
    }

    /// `is_crossfade_live` reconciles the one-tick window where the renderer has
    /// already gone Active (render_tick swaps Armed → Active synchronously and
    /// creates the live incoming stream) but the spawned `on_renderer_finished`
    /// task hasn't yet set the engine phase. With the engine phase STILL Idle and
    /// the renderer Active, `is_crossfade_live` must report `true` — otherwise
    /// `reset_next_track` would skip the cancel (engine still Idle) and orphan the
    /// renderer's live incoming stream, fading the outgoing into silence.
    ///
    /// This is the predicate that must stay DISTINCT from
    /// `try_finalize_crossfade`'s renderer-Active-ONLY `renderer_fade_active`
    /// input: `is_crossfade_live` is engine-not-Idle OR renderer-Active.
    #[tokio::test]
    async fn is_crossfade_live_true_when_renderer_active_engine_idle() {
        let engine = CustomAudioEngine::new();

        // Engine phase is Idle on a fresh engine.
        assert!(
            engine.crossfade.phase.is_idle(),
            "precondition: engine phase must be Idle",
        );

        // Force ONLY the renderer side Active (keep the throwaway source alive so
        // the stream handle's atomics stay valid for the duration of the read).
        let _keepalive = engine.renderer.lock().force_crossfade_active_for_test();

        assert!(
            engine.crossfade.is_crossfade_live(&engine.renderer),
            "engine phase Idle + renderer Active must read as a LIVE crossfade",
        );
    }

    /// Toggling the Crossfade SETTING mid-transition must abandon the
    /// prepared/armed/in-flight transition, exactly like bit-perfect below:
    /// it flips `crossfade_eligible`, and the renderer's armed trigger fires
    /// on position alone — a blend armed under the old setting would start
    /// against an engine gate that now refuses (routing into the
    /// buffer-starvation wait), orphaning a silent incoming stream.
    #[tokio::test]
    async fn set_crossfade_enabled_change_cancels_active_crossfade() {
        let mut engine = CustomAudioEngine::new();
        engine.crossfade.enabled = true;
        engine.crossfade.phase = CrossfadePhase::Active {
            decoder: Arc::new(tokio::sync::Mutex::new(Some(fresh_decoder()))),
            incoming_source: "http://example.test/next".to_string(),
        };

        engine.set_crossfade_enabled(false).await;

        assert!(
            engine.crossfade.phase.is_idle(),
            "a REAL crossfade-setting change must cancel the in-flight transition",
        );
        assert!(!engine.crossfade.enabled);
    }

    /// A settings save re-applies every field; an UNCHANGED crossfade value
    /// must not disturb an in-flight transition (same no-op contract as
    /// `set_bit_perfect`).
    #[tokio::test]
    async fn set_crossfade_enabled_unchanged_is_noop() {
        let mut engine = CustomAudioEngine::new();
        engine.crossfade.enabled = true;
        engine.crossfade.phase = CrossfadePhase::Active {
            decoder: Arc::new(tokio::sync::Mutex::new(Some(fresh_decoder()))),
            incoming_source: "http://example.test/next".to_string(),
        };

        engine.set_crossfade_enabled(true).await;

        assert!(
            !engine.crossfade.phase.is_idle(),
            "an unchanged value (routine settings save) must not cancel the blend",
        );
    }

    // ═════════════════════════════════════════════════════════════════════
    //  M5 — transport fades: engine pause/stop wiring
    // ═════════════════════════════════════════════════════════════════════

    /// M5: with "Fade on Pause / Resume" enabled, `engine.pause()` captures
    /// position + flips its own state immediately (UI shows paused at once)
    /// but hands the renderer the out-ramp instead of the instant
    /// stream-level pause.
    #[tokio::test]
    async fn pause_with_fade_hands_renderer_the_out_ramp() {
        let mut engine = CustomAudioEngine::new();
        engine.set_transport_fades(true, 100, false, 100);
        let (_src, handle) = engine.renderer.lock().force_primary_stream_for_test(4_096);
        handle.set_volume(1.0);
        engine.playing = true;

        engine.pause();

        assert!(engine.paused && !engine.playing);
        assert!(matches!(engine.state, PlaybackState::Paused));
        assert!(
            engine.renderer.lock().transport_fade_is_fading_out(),
            "pause must hand the renderer the out-ramp"
        );
        assert!(
            !handle.paused.load(Ordering::Acquire),
            "the stream-level pause is deferred to ramp completion"
        );
    }

    /// M5 default: with the fade OFF (shipped default), `engine.pause()`
    /// stays the instant stream-level flip it is today.
    #[tokio::test]
    async fn pause_without_fade_pauses_stream_instantly() {
        let mut engine = CustomAudioEngine::new();
        let (_src, handle) = engine.renderer.lock().force_primary_stream_for_test(4_096);
        engine.playing = true;

        engine.pause();

        assert!(
            handle.paused.load(Ordering::Acquire),
            "default pause must flip the stream atomic immediately"
        );
        assert!(engine.renderer.lock().transport_fade_idle());
    }

    /// M5 stop ordering: the out-ramp must run BEFORE `stop_render_thread()`
    /// — the render thread is what drives the ramp. A completion count of 1
    /// proves the ramp was ticked to its end by a LIVE render thread during
    /// `stop()`'s bounded wait; tearing the thread down first would strand
    /// the ramp and burn the full timeout with zero completions.
    #[tokio::test(flavor = "multi_thread")]
    async fn stop_fade_completes_before_teardown_via_live_render_thread() {
        let mut engine = CustomAudioEngine::new();
        engine.set_transport_fades(false, 100, true, 60);
        let (_src, handle) = engine.renderer.lock().force_primary_stream_for_test(48_000);
        handle.set_volume(1.0);
        engine.playing = true;
        engine.start_render_thread();

        engine.stop().await;

        assert_eq!(
            engine.renderer.lock().transport_fade_completions(),
            1,
            "the stop ramp must complete via live render ticks before teardown"
        );
        assert!(matches!(engine.state, PlaybackState::Stopped));
        assert!(
            handle.stopped.load(Ordering::Acquire),
            "teardown must still stop the stream after the ramp"
        );
    }

    /// M5: stop-from-pause has nothing audible to fade — `render_tick`'s
    /// early-return froze the stream long ago — so `stop()` must go straight
    /// to teardown instead of waiting out a ramp that can't play.
    #[tokio::test]
    async fn stop_from_paused_skips_the_ramp() {
        let mut engine = CustomAudioEngine::new();
        engine.set_transport_fades(false, 100, true, 400);
        let (_src, _handle) = engine.renderer.lock().force_primary_stream_for_test(4_096);
        engine.playing = false;
        engine.paused = true;

        let t0 = std::time::Instant::now();
        engine.stop().await;

        assert!(
            t0.elapsed() < std::time::Duration::from_millis(300),
            "stop-from-pause must not wait for a {}ms ramp (took {:?})",
            400,
            t0.elapsed()
        );
        assert_eq!(engine.renderer.lock().transport_fade_completions(), 0);
        assert!(matches!(engine.state, PlaybackState::Stopped));
    }

    /// M5 scope pin: the internal stop inside `set_source` (every track
    /// change while playing) must NOT take the stop fade — M7 owns skip
    /// fades, and "Fade on Stop" means the user-facing stop. With no render
    /// thread running, a leaked fade would burn the full bounded wait
    /// (~650 ms); the no-fade path returns immediately.
    #[tokio::test]
    async fn set_source_track_change_keeps_instant_stop() {
        let mut engine = CustomAudioEngine::new();
        engine.set_transport_fades(false, 100, true, 400);
        let (_src, _handle) = engine.renderer.lock().force_primary_stream_for_test(4_096);
        engine.playing = true;
        engine.source = "http://example.test/old".to_string();

        let t0 = std::time::Instant::now();
        engine
            .set_source(
                "http://example.test/new".to_string(),
                SourceKind::Track,
                None,
                None,
            )
            .await;

        assert!(
            t0.elapsed() < std::time::Duration::from_millis(300),
            "set_source's internal stop must skip the stop fade (took {:?})",
            t0.elapsed()
        );
    }

    // ═════════════════════════════════════════════════════════════════════
    //  M6 — radio-switch fade: engine wiring
    // ═════════════════════════════════════════════════════════════════════

    /// M6 queue→radio edge: with "Fade Radio Switches" on and something
    /// audibly playing, `stop_for_radio_switch()` (the UI radio-start paths)
    /// must run the switch out-ramp to completion via live render ticks
    /// BEFORE teardown, then arm the renderer's first-audio fade-in for the
    /// radio stream the upcoming `load_radio_stream` + `play` will build.
    #[tokio::test(flavor = "multi_thread")]
    async fn radio_switch_stop_fades_out_and_arms_first_audio_fade_in() {
        let mut engine = CustomAudioEngine::new();
        engine.set_fade_radio_transitions(true);
        let (_src, handle) = engine.renderer.lock().force_primary_stream_for_test(48_000);
        handle.set_volume(1.0);
        engine.playing = true;
        engine.start_render_thread();

        engine.stop_for_radio_switch().await;

        assert_eq!(
            engine.renderer.lock().transport_fade_completions(),
            1,
            "the switch out-ramp must complete via live render ticks before teardown"
        );
        assert!(matches!(engine.state, PlaybackState::Stopped));
        assert!(
            handle.stopped.load(Ordering::Acquire),
            "teardown must still stop the stream after the ramp"
        );
        assert!(
            engine.renderer.lock().switch_fade_in_pending(),
            "the switch must arm the first-audio fade-in for the upcoming source"
        );
    }

    /// M6 default pin: with "Fade Radio Switches" off (shipped default),
    /// `stop_for_radio_switch()` is byte-identical to the historical
    /// explicit `stop()` these call sites used — instant, no ramp, no
    /// pending fade-in.
    #[tokio::test]
    async fn radio_switch_stop_without_flag_is_plain_instant_stop() {
        let mut engine = CustomAudioEngine::new();
        let (_src, _handle) = engine.renderer.lock().force_primary_stream_for_test(4_096);
        engine.playing = true;

        let t0 = std::time::Instant::now();
        engine.stop_for_radio_switch().await;

        assert!(
            t0.elapsed() < std::time::Duration::from_millis(300),
            "the default switch stop must not wait out a ramp (took {:?})",
            t0.elapsed()
        );
        assert_eq!(engine.renderer.lock().transport_fade_completions(), 0);
        assert!(!engine.renderer.lock().switch_fade_in_pending());
        assert!(matches!(engine.state, PlaybackState::Stopped));
    }

    /// M6 radio→queue edge: leaving a PLAYING radio stream (the engine knows
    /// via `stream_is_infinite`) for a new source must fade the radio out via
    /// live render ticks inside `set_source`'s internal stop, then arm the
    /// first-audio fade-in for the queue stream about to be built.
    #[tokio::test(flavor = "multi_thread")]
    async fn set_source_fades_out_playing_radio_and_arms_fade_in() {
        let mut engine = CustomAudioEngine::new();
        engine.set_fade_radio_transitions(true);
        let (_src, handle) = engine.renderer.lock().force_primary_stream_for_test(48_000);
        handle.set_volume(1.0);
        engine.playing = true;
        engine.source = "http://radio.test/stream".to_string();
        engine
            .channels
            .stream_is_infinite
            .store(true, Ordering::Release);
        engine.start_render_thread();

        engine
            .set_source(
                "http://example.test/next-track".to_string(),
                SourceKind::Track,
                None,
                None,
            )
            .await;

        assert_eq!(
            engine.renderer.lock().transport_fade_completions(),
            1,
            "leaving a playing radio stream must fade it out before the internal stop"
        );
        assert!(
            engine.renderer.lock().switch_fade_in_pending(),
            "the radio→queue switch must arm the first-audio fade-in"
        );
    }

    /// M6 scope pin: with "Fade Radio Switches" ON but a FINITE current
    /// stream, `set_source` keeps its instant internal stop — the radio flag
    /// must not leak fades into ordinary track changes (skip-transition
    /// fades are M7's domain).
    #[tokio::test]
    async fn set_source_finite_source_keeps_instant_stop_with_radio_fade_on() {
        let mut engine = CustomAudioEngine::new();
        engine.set_fade_radio_transitions(true);
        let (_src, _handle) = engine.renderer.lock().force_primary_stream_for_test(4_096);
        engine.playing = true;
        engine.source = "http://example.test/old".to_string();

        let t0 = std::time::Instant::now();
        engine
            .set_source(
                "http://example.test/new".to_string(),
                SourceKind::Track,
                None,
                None,
            )
            .await;

        assert!(
            t0.elapsed() < std::time::Duration::from_millis(300),
            "a finite→finite track change must keep the instant stop (took {:?})",
            t0.elapsed()
        );
        assert_eq!(engine.renderer.lock().transport_fade_completions(), 0);
        assert!(!engine.renderer.lock().switch_fade_in_pending());
    }

    // ═════════════════════════════════════════════════════════════════════
    //  M7 — manual-skip fades: crossfade_to_next + boundary fallback
    // ═════════════════════════════════════════════════════════════════════

    /// A test decoder whose duration + format clear the skip-fade gates.
    fn skip_ready_decoder(duration_ms: u64) -> AudioDecoder {
        use crate::audio::format::SampleFormat;
        let mut d = fresh_decoder();
        d.set_duration_for_test(duration_ms);
        d.set_format_for_test(AudioFormat::new(SampleFormat::S16, 48_000, 2));
        d
    }

    /// The codec and answer length the engine reports for the queue's track
    /// (`(None, None)` while a skip's decoder builds).
    fn queue_track_codec_and_len(engine: &CustomAudioEngine) -> (Option<String>, Option<u64>) {
        engine.queue_track_stream().map_or((None, None), |stream| {
            (stream.codec.clone(), stream.byte_len)
        })
    }

    /// Prime an engine as "audibly playing a finite 4-minute track" so the
    /// skip-fade viability + duration gates can pass.
    fn prime_playing_engine(engine: &mut CustomAudioEngine) {
        use crate::audio::format::SampleFormat;
        engine.playing = true;
        engine.paused = false;
        engine.duration = 240_000;
        engine.source = "http://example.test/current".to_string();
        engine.current_format = AudioFormat::new(SampleFormat::S16, 48_000, 2);
    }

    /// M7 duration math: normal case passes the requested length through;
    /// the `shorter/2` clamp and the remaining-audio clamp shrink it; the
    /// min-track floor and unknown durations refuse outright.
    #[test]
    fn skip_fade_duration_gates_and_clamps() {
        // Normal: 2s fade, both tracks long, mid-track position.
        assert_eq!(
            skip_fade_duration_ms(
                crate::audio::renderer::CrossfadeLengths {
                    requested_ms: 2_000,
                    outgoing_ms: 240_000,
                    incoming_ms: 180_000,
                    min_track_ms: 10_000,
                },
                100_000
            ),
            Some(2_000)
        );
        // shorter/2 clamp: 4s requested, shorter track 6s (floor 0) → 3s.
        assert_eq!(
            skip_fade_duration_ms(
                crate::audio::renderer::CrossfadeLengths {
                    requested_ms: 4_000,
                    outgoing_ms: 240_000,
                    incoming_ms: 6_000,
                    min_track_ms: 0,
                },
                0
            ),
            Some(3_000)
        );
        // Min-track floor: shorter track under the floor → refuse.
        assert_eq!(
            skip_fade_duration_ms(
                crate::audio::renderer::CrossfadeLengths {
                    requested_ms: 2_000,
                    outgoing_ms: 240_000,
                    incoming_ms: 5_000,
                    min_track_ms: 10_000,
                },
                0
            ),
            None
        );
        // Unknown durations → refuse (either side).
        assert_eq!(
            skip_fade_duration_ms(
                crate::audio::renderer::CrossfadeLengths {
                    requested_ms: 2_000,
                    outgoing_ms: 0,
                    incoming_ms: 180_000,
                    min_track_ms: 0,
                },
                0
            ),
            None
        );
        assert_eq!(
            skip_fade_duration_ms(
                crate::audio::renderer::CrossfadeLengths {
                    requested_ms: 2_000,
                    outgoing_ms: 240_000,
                    incoming_ms: 0,
                    min_track_ms: 0,
                },
                0
            ),
            None
        );
        // Remaining-audio clamp: 1s left of the outgoing → 1s fade.
        assert_eq!(
            skip_fade_duration_ms(
                crate::audio::renderer::CrossfadeLengths {
                    requested_ms: 4_000,
                    outgoing_ms: 240_000,
                    incoming_ms: 180_000,
                    min_track_ms: 10_000,
                },
                239_000
            ),
            Some(1_000)
        );
        // Nothing left of the outgoing → refuse (hard cut is honest there).
        assert_eq!(
            skip_fade_duration_ms(
                crate::audio::renderer::CrossfadeLengths {
                    requested_ms: 4_000,
                    outgoing_ms: 240_000,
                    incoming_ms: 180_000,
                    min_track_ms: 10_000,
                },
                240_000
            ),
            None
        );
    }

    /// M7 fire path: with the gates clear, `crossfade_to_next` starts the
    /// engine phase `Active` DIRECTLY (no Armed hop), marks it as a skip
    /// fade, and bumps the source generation exactly once so a racing
    /// natural-EOF completion for the outgoing is discarded.
    #[tokio::test]
    async fn crossfade_to_next_fires_direct_active_marks_skip_and_bumps_generation() {
        let mut engine = CustomAudioEngine::new();
        prime_playing_engine(&mut engine);
        let gen_before = engine.source_generation();

        let outcome = engine
            .crossfade_to_next(
                skip_ready_decoder(180_000),
                "http://example.test/next".to_string(),
                None,
                gen_before,
            )
            .await;

        assert_eq!(outcome, SkipFadeOutcome::Fired);
        assert!(
            !engine.crossfade.phase.is_idle(),
            "the skip fade must go engine-Active directly"
        );
        assert!(engine.crossfade.skip_fade, "the phase must be skip-marked");
        assert_eq!(
            engine.source_generation(),
            gen_before + 1,
            "a fired skip fade is a user-driven source change (stale completions discarded)"
        );
    }

    /// M7 min-track gate: the direct fire bypasses `arm_crossfade`, so the
    /// configured floor must be re-applied — a skip to a track under the
    /// floor refuses the blend (caller falls back).
    #[tokio::test]
    async fn crossfade_to_next_blocked_by_min_track_floor() {
        let mut engine = CustomAudioEngine::new();
        prime_playing_engine(&mut engine);
        engine.set_crossfade_min_track_secs(10);
        let generation = engine.source_generation();

        let outcome = engine
            .crossfade_to_next(
                skip_ready_decoder(5_000),
                "http://example.test/short".to_string(),
                None,
                generation,
            )
            .await;

        assert_eq!(outcome, SkipFadeOutcome::Blocked);
        assert!(engine.crossfade.phase.is_idle());
        assert!(!engine.crossfade.skip_fade);
    }

    /// M7 format gate (invariant 8): under viable bit-perfect Strict the
    /// skip blend is refused via the SAME `crossfade_blocked` the two auto
    /// triggers share — the caller falls back to the boundary fade / cut.
    #[tokio::test]
    async fn crossfade_to_next_blocked_under_bit_perfect_strict() {
        let mut engine = CustomAudioEngine::new();
        prime_playing_engine(&mut engine);
        {
            let mut renderer = engine.renderer.lock();
            renderer.force_pw_volume_active_for_test();
            renderer.set_bit_perfect(crate::types::player_settings::BitPerfectMode::Strict);
        }
        let generation = engine.source_generation();

        let outcome = engine
            .crossfade_to_next(
                skip_ready_decoder(180_000),
                "http://example.test/next".to_string(),
                None,
                generation,
            )
            .await;

        assert_eq!(outcome, SkipFadeOutcome::Blocked);
        assert!(engine.crossfade.phase.is_idle());
    }

    /// M7 supersession: a stale generation snapshot (a competing user action
    /// landed while the skip's decoder was building, locks released) must
    /// abandon the fade WITHOUT touching engine state.
    #[tokio::test]
    async fn crossfade_to_next_stale_generation_is_noop() {
        let mut engine = CustomAudioEngine::new();
        prime_playing_engine(&mut engine);
        let stale = engine.source_generation();
        engine.channels.source_generation.bump_for_user_action();

        let outcome = engine
            .crossfade_to_next(
                skip_ready_decoder(180_000),
                "http://example.test/next".to_string(),
                None,
                stale,
            )
            .await;

        assert_eq!(outcome, SkipFadeOutcome::Stale);
        assert!(engine.crossfade.phase.is_idle());
        assert!(engine.playing, "a stale skip must not disturb playback");
    }

    /// M7 viability: nothing audibly playing (or an infinite/radio stream)
    /// refuses the blend — the caller's hard path handles those.
    #[tokio::test]
    async fn crossfade_to_next_blocked_when_not_playing_or_infinite() {
        let mut engine = CustomAudioEngine::new();
        let generation = engine.source_generation();
        let outcome = engine
            .crossfade_to_next(
                skip_ready_decoder(180_000),
                "http://example.test/next".to_string(),
                None,
                generation,
            )
            .await;
        assert_eq!(outcome, SkipFadeOutcome::Blocked, "stopped engine");

        prime_playing_engine(&mut engine);
        engine
            .channels
            .stream_is_infinite
            .store(true, Ordering::Release);
        let generation = engine.source_generation();
        let outcome = engine
            .crossfade_to_next(
                skip_ready_decoder(180_000),
                "http://example.test/next".to_string(),
                None,
                generation,
            )
            .await;
        assert_eq!(outcome, SkipFadeOutcome::Blocked, "infinite outgoing");
    }

    /// A completion's task runs once it has the engine lock, so a user
    /// action can get in first. One that re-pointed the queue (a new source,
    /// a planned skip) overtakes every completion fired before it; a Stop, or
    /// anything that started playback, also overtakes an `Ended` one, whose
    /// task would load and play the next song. A seek's own generation bump
    /// (it drops render-thread signals) overtakes neither.
    #[tokio::test]
    async fn a_completion_is_overtaken_by_a_new_source_a_skip_plan_or_a_stop() {
        let mut engine = CustomAudioEngine::new();
        let (advanced, ended) = (engine.advanced_now(false), engine.ended_now(false));
        assert!(engine.completion_stands(&advanced) && engine.completion_stands(&ended));

        engine.channels.source_generation.bump_for_user_action();
        assert!(
            engine.completion_stands(&advanced) && engine.completion_stands(&ended),
            "a seek's bump drops render-thread signals, never a completion"
        );

        engine.stop().await;
        assert!(
            engine.completion_stands(&advanced),
            "the queue still follows a join after a Stop"
        );
        assert!(
            !engine.completion_stands(&ended),
            "a Stop just after the track's end must not start the next song"
        );

        let (advanced, ended) = (engine.advanced_now(false), engine.ended_now(false));
        engine.plan_skip_fade().await;
        assert!(
            !engine.completion_stands(&advanced) && !engine.completion_stands(&ended),
            "the skip already moved the queue cursor"
        );

        let (advanced, ended) = (engine.advanced_now(false), engine.ended_now(false));
        engine
            .load_track_with_rg("http://127.0.0.1:9/rest/stream?id=x", None, None, None)
            .await;
        assert!(
            !engine.completion_stands(&advanced) && !engine.completion_stands(&ended),
            "the new source is what the queue names"
        );

        let ended = engine.ended_now(false);
        engine.force_playing_for_test();
        assert!(
            !engine.completion_stands(&ended),
            "playback started again before the completion ran"
        );
    }

    /// M7 finalize split: a skip fade already advanced the queue at skip
    /// time, so its finalize must NOT fire the completion callback (the
    /// callback's decide_transition would advance AGAIN — a silently skipped
    /// track) and must not stamp the crossfade label. A normal auto-advance
    /// finalize keeps both.
    #[tokio::test]
    async fn finalize_after_skip_fade_suppresses_completion_callback_and_label() {
        let fired = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let mut engine = CustomAudioEngine::new();
        let fired_cb = fired.clone();
        engine.set_completion_callback(move |_| {
            fired_cb.fetch_add(1, Ordering::SeqCst);
        });

        // Skip-fade finalize: callback suppressed, label unset, marker cleared.
        engine.crossfade.phase = CrossfadePhase::Active {
            decoder: Arc::new(tokio::sync::Mutex::new(Some(skip_ready_decoder(180_000)))),
            incoming_source: "http://example.test/next".to_string(),
        };
        engine.crossfade.skip_fade = true;
        engine.finalize_crossfade_engine().await;
        assert_eq!(
            fired.load(Ordering::SeqCst),
            0,
            "a skip-fade finalize must not fire the completion callback (double advance)"
        );
        assert!(
            !engine.take_last_transition_was_crossfade(),
            "a skip-fade finalize must not stamp the auto-advance crossfade label"
        );
        assert!(!engine.crossfade.skip_fade, "marker is read-and-cleared");

        // Normal auto-advance finalize: callback + label intact.
        engine.crossfade.phase = CrossfadePhase::Active {
            decoder: Arc::new(tokio::sync::Mutex::new(Some(skip_ready_decoder(180_000)))),
            incoming_source: "http://example.test/next2".to_string(),
        };
        engine.finalize_crossfade_engine().await;
        assert_eq!(fired.load(Ordering::SeqCst), 1);
        assert!(engine.take_last_transition_was_crossfade());
    }

    /// M7 mid-fade gapless prep: a background prep landing while a blend is
    /// LIVE must not reset/cancel it (the skip fade re-opens the UI's prep
    /// latch, so this window is real). The slot is stored WITHOUT the
    /// internal reset and WITHOUT arming (Armed would overwrite the Active
    /// variant); finalize then re-arms from the stored slot.
    #[tokio::test]
    async fn store_prepared_decoder_mid_fade_stores_without_cancelling_the_blend() {
        let mut engine = CustomAudioEngine::new();
        prime_playing_engine(&mut engine);
        engine.crossfade.enabled = true;
        engine.crossfade.phase = CrossfadePhase::Active {
            decoder: Arc::new(tokio::sync::Mutex::new(Some(skip_ready_decoder(180_000)))),
            incoming_source: "http://example.test/inbound".to_string(),
        };
        // The LIVE blend's incoming RG is staged on the renderer — finalize
        // will promote it into `current_replay_gain`.
        engine
            .renderer
            .lock()
            .set_pending_crossfade_replay_gain(Some(rg(-1.0)));

        engine
            .store_prepared_decoder(
                skip_ready_decoder(200_000),
                "http://example.test/after-next".to_string(),
                Some(rg(-7.0)),
                PreparedTransitionDirectives {
                    suppress_crossfade: false,
                    duration_override_ms: Some(6_000),
                    gap_offset_ms: 1_000,
                },
            )
            .await;

        assert!(
            !engine.crossfade.phase.is_idle(),
            "a mid-fade store must not cancel the live blend"
        );
        // M8: the mid-blend branch stages the directives too — the finalize
        // re-arm reads the override, and the stored transition's gap must
        // survive the finalize-time decode-loop restart.
        assert_eq!(
            engine.crossfade.duration_override_ms,
            Some(6_000),
            "the mid-fade store must stage the bar-snap override for the re-arm"
        );
        assert_eq!(
            engine.channels.gap_offset_ms.load(Ordering::Relaxed),
            1_000,
            "the mid-fade store must stage the stored transition's gap"
        );
        assert!(
            engine.is_next_track_prepared().await,
            "the prep must still land in the gapless slot"
        );
        assert!(
            !engine.renderer.lock().is_crossfade_armed(),
            "arming while Active would overwrite the Active variant"
        );
        assert_eq!(engine.next_source, "http://example.test/after-next");
        assert_eq!(
            engine
                .renderer
                .lock()
                .pending_crossfade_replay_gain_for_test(),
            Some(rg(-1.0)),
            "the live blend's staged RG must survive the mid-fade store — \
             overwriting it makes finalize promote the WRONG track's tags"
        );
        assert_eq!(
            engine.gapless.lock().await.replay_gain,
            Some(rg(-7.0)),
            "the mid-fade prep's RG rides the slot until the finalize re-arm"
        );
    }

    /// M7 finalize re-arm: after a finalize that promoted the incoming, a
    /// slot stored mid-fade must arm the NEXT transition (the promoted track
    /// → the stored one), re-deriving the incoming format from the slot
    /// (finalize clears `next_format`) and re-staging the slot's RG (the
    /// promoted track keeps ITS OWN tags — `current_replay_gain` — while the
    /// re-armed blend gets the stored track's).
    #[tokio::test]
    async fn finalize_rearms_mid_fade_stored_prep() {
        let mut engine = CustomAudioEngine::new();
        prime_playing_engine(&mut engine);
        engine.crossfade.enabled = true;
        engine.crossfade.phase = CrossfadePhase::Active {
            decoder: Arc::new(tokio::sync::Mutex::new(Some(skip_ready_decoder(180_000)))),
            incoming_source: "http://example.test/inbound".to_string(),
        };
        // The renderer half must be genuinely Active too, so its
        // `finalize_crossfade` runs the real promotion (pending RG →
        // current) instead of early-returning.
        let _keepalive = engine.renderer.lock().force_crossfade_active_for_test();
        // The LIVE blend's incoming RG, staged when that blend was fired.
        engine
            .renderer
            .lock()
            .set_pending_crossfade_replay_gain(Some(rg(-1.0)));
        engine
            .store_prepared_decoder(
                skip_ready_decoder(200_000),
                "http://example.test/after-next".to_string(),
                Some(rg(-7.0)),
                PreparedTransitionDirectives::from_suppress(false),
            )
            .await;

        engine.finalize_crossfade_engine().await;

        assert!(engine.crossfade.phase.is_idle());
        assert!(
            engine.renderer.lock().is_crossfade_armed(),
            "finalize must re-arm the transition for a slot stored mid-fade"
        );
        assert_eq!(
            engine.renderer.lock().current_replay_gain_for_test(),
            Some(rg(-1.0)),
            "finalize must promote the LIVE blend's RG — a seek in the \
             promoted track rebuilds its stream from current_replay_gain"
        );
        assert_eq!(
            engine
                .renderer
                .lock()
                .pending_crossfade_replay_gain_for_test(),
            Some(rg(-7.0)),
            "the re-armed next blend must carry the stored track's RG, not \
             fire later with none"
        );
    }

    /// A cancelled skip fade dies with its marker, so a stale marker can never
    /// suppress the completion callback of a LATER auto-advance finalize.
    #[tokio::test]
    async fn cancel_crossfade_clears_the_skip_marker() {
        let mut engine = CustomAudioEngine::new();
        engine.crossfade.phase = CrossfadePhase::Active {
            decoder: Arc::new(tokio::sync::Mutex::new(Some(fresh_decoder()))),
            incoming_source: "http://example.test/next".to_string(),
        };
        engine.crossfade.skip_fade = true;

        engine.cancel_crossfade().await;

        assert!(engine.crossfade.phase.is_idle());
        assert!(
            !engine.crossfade.skip_fade,
            "a cancelled skip fade must clear its marker"
        );
    }

    /// Put `engine` mid-way through a live manual-skip blend into `target`:
    /// engine phase Active + skip marker, the renderer half Active too. The
    /// returned source keeps the forced renderer stream's atomics alive.
    fn force_live_skip_fade(
        engine: &mut CustomAudioEngine,
        target: &str,
    ) -> crate::audio::streaming_source::StreamingSource {
        engine.crossfade.phase = CrossfadePhase::Active {
            decoder: Arc::new(tokio::sync::Mutex::new(Some(skip_ready_decoder(180_000)))),
            incoming_source: target.to_string(),
        };
        engine.crossfade.skip_fade = true;
        engine.renderer.lock().force_crossfade_active_for_test()
    }

    /// Bug 4: a gapless prep whose decoder build outlived a queue edit must
    /// not install the old queue's next track. The edit's `reset_next_track`
    /// moves the epoch the prep snapshotted before it peeked the queue, so the
    /// store refuses it; a prep that snapshotted after the reset stores, and
    /// its own store leaves the epoch alone (the UI reopens its prep latch on
    /// every move, so a store that bumped it would re-prep forever).
    #[tokio::test]
    async fn a_prep_that_outlived_a_next_track_reset_is_not_stored() {
        let mut engine = CustomAudioEngine::new();
        prime_playing_engine(&mut engine);
        let stale_epoch = engine.next_track_epoch();
        let stale_ticket = engine.prep_ticket().await;

        // The queue edit lands while the prep's decoder builds.
        engine.reset_next_track().await;
        assert_ne!(
            engine.next_track_epoch(),
            stale_epoch,
            "a reset must move the epoch"
        );

        let stored = engine
            .store_prepared_decoder_if_current(
                stale_ticket,
                skip_ready_decoder(200_000),
                "http://example.test/old-next".to_string(),
                None,
                PreparedTransitionDirectives::default(),
            )
            .await;
        assert!(!stored, "the stale prep must be refused");
        assert!(
            !engine.is_next_track_prepared().await,
            "nothing from the old queue may be installed"
        );
        assert!(engine.next_source.is_empty());

        let epoch = engine.next_track_epoch();
        let ticket = engine.prep_ticket().await;
        for url in [
            "http://example.test/new-next",
            "http://example.test/newer-next",
        ] {
            let stored = engine
                .store_prepared_decoder_if_current(
                    ticket,
                    skip_ready_decoder(200_000),
                    url.to_string(),
                    None,
                    PreparedTransitionDirectives::default(),
                )
                .await;
            assert!(stored, "a current prep stores ({url})");
            assert_eq!(engine.next_source, url);
        }
        assert!(engine.is_next_track_prepared().await);
        assert_eq!(
            engine.next_track_epoch(),
            epoch,
            "a store (even one replacing an earlier prep) must not move the epoch"
        );
    }

    /// Two preps of one epoch can overlap (a mode toggle reopens the UI's
    /// latch and the next tick's epoch move reopens it again). Once the first
    /// prep's track is taken out of the slot (the inline swap, a blend start
    /// or `load_prepared_track`), the second must not install that same
    /// track as the next one: it would play twice.
    #[tokio::test]
    async fn a_prep_whose_twin_was_already_played_is_not_stored() {
        let mut engine = CustomAudioEngine::new();
        prime_playing_engine(&mut engine);
        let ticket = engine.prep_ticket().await;

        assert!(
            engine
                .store_prepared_decoder_if_current(
                    ticket,
                    skip_ready_decoder(200_000),
                    "http://example.test/next?_=1".to_string(),
                    None,
                    PreparedTransitionDirectives::default(),
                )
                .await,
            "the first prep stores"
        );
        // The transition takes it (here the decode loop's inline swap).
        assert!(engine.gapless.lock().await.take_prepared().is_some());

        let stored = engine
            .store_prepared_decoder_if_current(
                ticket,
                skip_ready_decoder(200_000),
                "http://example.test/next?_=2".to_string(),
                None,
                PreparedTransitionDirectives {
                    suppress_crossfade: true,
                    duration_override_ms: Some(6_000),
                    gap_offset_ms: 1_000,
                },
            )
            .await;

        assert!(!stored, "the twin must be refused");
        assert!(!engine.is_next_track_prepared().await);
        assert!(
            !engine.crossfade.suppress_this_transition
                && engine.crossfade.duration_override_ms.is_none()
                && engine.channels.gap_offset_ms.load(Ordering::Relaxed) == 0,
            "a refused prep leaves no directives behind"
        );
    }

    /// A live skip blend's incoming is the track the queue already names, so
    /// a next-track reset (every queue mutation and mode toggle) has no claim
    /// on it: the blend keeps running. The reset still clears everything that
    /// belongs to the FOLLOWING transition — the slot, `next_source`,
    /// `next_format`, the three directives and the shared-duration mirror.
    #[tokio::test]
    async fn reset_next_track_leaves_a_live_skip_fade_running() {
        let mut engine = CustomAudioEngine::new();
        prime_playing_engine(&mut engine);
        engine.crossfade.enabled = true;
        engine.crossfade.duration_ms = 5_000;
        let _keepalive = force_live_skip_fade(&mut engine, "http://example.test/target");
        // A prep for the track AFTER the target lands mid-blend (the store's
        // live-blend branch), staging a slot and all three directives.
        engine
            .store_prepared_decoder(
                skip_ready_decoder(200_000),
                "http://example.test/after-target".to_string(),
                Some(rg(-7.0)),
                PreparedTransitionDirectives {
                    suppress_crossfade: true,
                    duration_override_ms: Some(6_000),
                    gap_offset_ms: 1_000,
                },
            )
            .await;
        assert!(engine.is_next_track_prepared().await, "precondition: slot");

        engine.reset_next_track().await;

        assert!(
            !engine.crossfade.phase.is_idle(),
            "the skip blend must keep running through a next-track reset"
        );
        assert!(engine.crossfade.skip_fade, "the skip marker must survive");
        assert!(
            engine.renderer.lock().is_crossfade_active(),
            "the renderer half of the skip blend must survive"
        );
        assert!(
            !engine.is_next_track_prepared().await,
            "the following transition's slot is cleared"
        );
        assert!(engine.next_source.is_empty());
        assert!(!engine.next_format.is_valid());
        assert!(!engine.crossfade.suppress_this_transition);
        assert_eq!(engine.crossfade.duration_override_ms, None);
        assert_eq!(engine.channels.gap_offset_ms.load(Ordering::Relaxed), 0);
        assert_eq!(
            engine
                .channels
                .crossfade_duration_shared
                .load(Ordering::Relaxed),
            5_000,
            "the shared-duration mirror goes back to the global"
        );
    }

    /// The owner's every-time bug: while a song plays, play a list larger
    /// than one page. The click fires a skip blend, then the progressive
    /// append lands (`add_songs` hands back a `NextTrackResetEffect`)
    /// mid-blend. The blend must still finalize onto the clicked track —
    /// with no completion callback, since the queue advanced at click time.
    #[tokio::test]
    async fn queue_mutation_mid_skip_fade_still_lands_on_the_target() {
        let mut engine = CustomAudioEngine::new();
        let fired = install_callback_counter(&mut engine);
        prime_playing_engine(&mut engine);
        let target = "http://example.test/clicked".to_string();
        let generation = engine.source_generation();
        let outcome = engine
            .crossfade_to_next(
                skip_ready_decoder(180_000),
                target.clone(),
                None,
                generation,
            )
            .await;
        assert_eq!(outcome, SkipFadeOutcome::Fired, "precondition: blend fired");

        crate::types::next_track_reset::NextTrackResetEffect::new()
            .apply_locked(&mut engine)
            .await;
        engine.finalize_crossfade_engine().await;

        assert!(
            engine.is_playing_source(&target),
            "the engine must end on the clicked track; source is {}",
            engine.source()
        );
        assert!(engine.crossfade.phase.is_idle());
        assert!(!engine.crossfade.skip_fade);
        assert_eq!(
            fired.load(Ordering::SeqCst),
            0,
            "a skip-fade finalize must not advance the queue again"
        );
    }

    /// A settings toggle routes through the same reset: a REAL Crossfade
    /// change during a live skip blend must not cancel it (the
    /// `set_*_change_cancels_active_crossfade` tests pin the AUTO case).
    #[tokio::test]
    async fn set_crossfade_enabled_change_spares_a_live_skip_fade() {
        let mut engine = CustomAudioEngine::new();
        prime_playing_engine(&mut engine);
        engine.crossfade.enabled = true;
        let _keepalive = force_live_skip_fade(&mut engine, "http://example.test/target");

        engine.set_crossfade_enabled(false).await;

        assert!(!engine.crossfade.enabled);
        assert!(
            !engine.crossfade.phase.is_idle(),
            "a settings toggle must not cancel a live skip blend"
        );
        assert!(engine.crossfade.skip_fade);
        assert!(engine.renderer.lock().is_crossfade_active());
    }

    /// A second Next during a skip blend still restores the first track for
    /// the new build window (cancel-live-first): `plan_skip_fade` cancels a
    /// live skip blend itself now that the reset spares it.
    #[tokio::test]
    async fn plan_skip_fade_cancels_a_live_skip_fade() {
        let mut engine = CustomAudioEngine::new();
        prime_playing_engine(&mut engine);
        let _keepalive = force_live_skip_fade(&mut engine, "http://example.test/first-target");
        let gen_before = engine.source_generation();

        engine.plan_skip_fade().await;

        assert!(engine.crossfade.phase.is_idle(), "the live blend dies");
        assert!(!engine.crossfade.skip_fade, "its marker dies with it");
        assert!(
            !engine.renderer.lock().is_crossfade_active(),
            "the renderer half is torn down too"
        );
        assert_eq!(engine.source_generation(), gen_before + 1);
        assert!(engine.skip_fade_window_pending());
    }

    /// Seeking inside a live skip blend seeks the track the UI shows: the
    /// skip target. The blend is promoted first (no completion callback —
    /// the queue advanced at skip time), then the seek acts on the promoted
    /// decoder. A seek never bumps the source generation (the promotion's
    /// `accept_internal_swap` is a no-op).
    #[tokio::test(flavor = "multi_thread")]
    async fn seek_during_live_skip_fade_promotes_the_target() {
        let mut engine = CustomAudioEngine::new();
        let fired = install_callback_counter(&mut engine);
        prime_playing_engine(&mut engine);
        let target = "http://example.test/target";
        let _keepalive = force_live_skip_fade(&mut engine, target);
        let gen_before = engine.source_generation();

        engine.seek(30_000).await;

        assert!(
            engine.is_playing_source(target),
            "the seek must land on the skip target; source is {}",
            engine.source()
        );
        assert!(engine.crossfade.phase.is_idle());
        assert!(!engine.crossfade.skip_fade);
        assert!(!engine.renderer.lock().is_crossfade_active());
        assert_eq!(
            engine.duration(),
            180_000,
            "the seek clamps against the promoted track's duration"
        );
        assert_eq!(fired.load(Ordering::SeqCst), 0, "no second queue advance");
        assert_eq!(
            engine.source_generation(),
            gen_before,
            "seek must not bump the source generation"
        );
    }

    /// A seek inside a skip blend toward a live transcode is refused before
    /// the promotion: the blend keeps running instead of being cut short for
    /// a seek that can't happen. The engine reads the target unseekable.
    #[tokio::test(flavor = "multi_thread")]
    async fn seek_during_a_skip_blend_toward_a_live_transcode_leaves_the_blend() {
        let mut engine = CustomAudioEngine::new();
        prime_playing_engine(&mut engine);
        let target = "http://example.test/target";
        let _keepalive = force_live_skip_fade(&mut engine, target);
        engine.crossfade.skip_target.delivery = StreamDelivery::Unsized;

        assert!(!engine.seekable(), "the target can't seek");
        assert!(engine.is_live_transcode());
        let outcome = engine.seek(30_000).await;

        assert_eq!(outcome, SeekOutcome::Settled);
        assert!(
            !engine.crossfade.phase.is_idle(),
            "the blend must keep running"
        );
        assert!(engine.crossfade.skip_fade);
        assert!(
            !engine.is_playing_source(target),
            "the target must not be promoted by a refused seek"
        );
    }

    /// The reverse: a skip blend out of a live transcode toward a seekable
    /// track seeks the target, as any skip blend does.
    #[tokio::test(flavor = "multi_thread")]
    async fn seek_during_a_skip_blend_out_of_a_live_transcode_seeks_the_target() {
        let mut engine = CustomAudioEngine::new();
        prime_playing_engine(&mut engine);
        engine.stream.delivery = StreamDelivery::Unsized;
        let target = "http://example.test/target";
        let _keepalive = force_live_skip_fade(&mut engine, target);
        engine.crossfade.skip_target.delivery = StreamDelivery::Sized;

        assert!(engine.seekable(), "the target can seek");
        engine.seek(30_000).await;

        assert!(
            engine.is_playing_source(target),
            "the seek must land on the skip target; source is {}",
            engine.source()
        );
    }

    /// A skip from an Opus live transcode into a FLAC file: the queue
    /// already names the FLAC file, so the codec and answer length the UI
    /// pairs with it come from the incoming, not the outgoing still sounding.
    /// While the target's decoder builds nothing is known of it, and the
    /// promotion keeps the incoming's facts.
    #[tokio::test]
    async fn a_skip_blend_reports_the_queue_tracks_codec_and_length_not_the_outgoings() {
        let mut engine = CustomAudioEngine::new();
        prime_playing_engine(&mut engine);
        engine.stream.delivery = StreamDelivery::Unsized;
        engine.stream.byte_len = None;
        engine.stream.codec = Some("opus".to_string());
        engine.plan_skip_fade().await;
        let plan_generation = engine.source_generation();
        let building = queue_track_codec_and_len(&engine);
        let mut sources = vec![engine.queue_track_source().map(str::to_owned)];

        let mut flac = skip_ready_decoder(180_000);
        flac.set_live_codec_for_test(Some("flac".to_string()));
        flac.set_byte_len_for_test(Some(31_415_926));
        let outcome = engine
            .crossfade_to_next(
                flac,
                "http://example.test/flac".to_string(),
                None,
                plan_generation,
            )
            .await;
        assert_eq!(outcome, SkipFadeOutcome::Fired, "precondition: blend fired");
        let blending = queue_track_codec_and_len(&engine);
        sources.push(engine.queue_track_source().map(str::to_owned));
        engine.finalize_crossfade_engine().await;
        let promoted = queue_track_codec_and_len(&engine);
        sources.push(engine.queue_track_source().map(str::to_owned));

        assert_eq!(
            building,
            (None, None),
            "nothing is known of a target still building"
        );
        let flac_file = (Some("flac".to_string()), Some(31_415_926));
        assert_eq!(
            sources,
            [
                None,
                Some("http://example.test/flac".to_string()),
                Some("http://example.test/flac".to_string()),
            ],
            "the queue track's source: none while building, then the target"
        );
        assert_eq!(
            blending, flac_file,
            "the blend reported the outgoing's stream"
        );
        assert_eq!(
            promoted, flac_file,
            "the promotion lost the incoming's stream"
        );
    }

    /// Stop inside a live skip blend leaves the engine on the skip target,
    /// with the target's ReplayGain staged for the rebuild, so a later Play
    /// starts the track the queue names at its own level.
    #[tokio::test(flavor = "multi_thread")]
    async fn stop_during_live_skip_fade_leaves_the_engine_on_the_target() {
        let mut engine = CustomAudioEngine::new();
        let fired = install_callback_counter(&mut engine);
        prime_playing_engine(&mut engine);
        // The outgoing was hard-loaded with its own tags; the skip fire
        // staged the target's for the incoming stream.
        engine
            .renderer
            .lock()
            .set_pending_replay_gain(Some(rg(-3.0)));
        let target = "http://example.test/target";
        let _keepalive = force_live_skip_fade(&mut engine, target);
        engine
            .renderer
            .lock()
            .set_pending_crossfade_replay_gain(Some(rg(-9.0)));

        engine.stop().await;

        assert!(
            engine.is_playing_source(target),
            "a later Play must start the skip target; source is {}",
            engine.source()
        );
        assert_eq!(engine.state(), PlaybackState::Stopped);
        assert!(engine.crossfade.phase.is_idle());
        assert!(!engine.crossfade.skip_fade);
        assert_eq!(fired.load(Ordering::SeqCst), 0, "no second queue advance");
        assert_eq!(
            engine.renderer.lock().pending_replay_gain_for_test(),
            Some(rg(-9.0)),
            "the Play rebuild must use the target's ReplayGain, not the outgoing's"
        );
    }

    /// A hard load made during a live skip blend (Fade on Skip switched off
    /// mid-blend, a pulled queue, a radio start) tears the blend down inside
    /// `set_source`, which promotes the skip target first. The promotion
    /// stages the target's tags for the next rebuild, so the new track's own
    /// tags must be stashed AFTER that teardown or they are overwritten.
    #[tokio::test(flavor = "multi_thread")]
    async fn hard_load_during_live_skip_fade_keeps_the_new_tracks_rg() {
        let mut engine = CustomAudioEngine::new();
        prime_playing_engine(&mut engine);
        let _keepalive = force_live_skip_fade(&mut engine, "http://example.test/target");
        engine
            .renderer
            .lock()
            .set_pending_crossfade_replay_gain(Some(rg(-9.0)));

        engine
            .load_track_with_rg("http://example.test/other", Some(rg(-1.0)), None, None)
            .await;

        assert!(engine.is_playing_source("http://example.test/other"));
        assert_eq!(
            engine.renderer.lock().pending_replay_gain_for_test(),
            Some(rg(-1.0)),
            "the loaded track must be built with its own tags"
        );
    }

    /// A radio start after a tagged queue song: the stream has no tags, so it
    /// must build at an untagged track's gain, not the last song's.
    #[tokio::test(flavor = "multi_thread")]
    async fn radio_start_after_a_tagged_song_stages_no_replay_gain() {
        let mut engine = CustomAudioEngine::new();
        engine
            .load_track_with_rg("http://example.test/loud-song", Some(rg(-8.0)), None, None)
            .await;
        engine.force_playing_for_test();

        engine.stop_for_radio_switch().await;
        engine
            .load_radio_stream("http://example.test/station")
            .await;

        assert!(engine.is_playing_source("http://example.test/station"));
        assert_eq!(
            engine.renderer.lock().pending_replay_gain_for_test(),
            None,
            "the station must not inherit the queue song's tags"
        );
    }

    /// A radio start over a live skip blend: the radio-switch stop promotes
    /// the skip target, which stages the target's tags, and the station must
    /// still build without them.
    #[tokio::test(flavor = "multi_thread")]
    async fn radio_start_over_a_live_skip_fade_stages_no_replay_gain() {
        let mut engine = CustomAudioEngine::new();
        prime_playing_engine(&mut engine);
        let _keepalive = force_live_skip_fade(&mut engine, "http://example.test/target");
        engine
            .renderer
            .lock()
            .set_pending_crossfade_replay_gain(Some(rg(-9.0)));

        engine.stop_for_radio_switch().await;
        engine
            .load_radio_stream("http://example.test/station")
            .await;

        assert!(engine.is_playing_source("http://example.test/station"));
        assert_eq!(
            engine.renderer.lock().pending_replay_gain_for_test(),
            None,
            "the station must not inherit the promoted skip target's tags"
        );
    }

    /// A seek that cancels a live AUTO blend reports it: the blend took the
    /// prepared next track out of the slot and the cancel dropped it, so the
    /// caller must re-prepare the next transition. A skip blend (promoted,
    /// not cancelled), no blend, and an armed-only transition (the slot keeps
    /// its prep and the seek re-arms it) need nothing.
    #[tokio::test(flavor = "multi_thread")]
    async fn seek_reports_only_an_abandoned_auto_crossfade() {
        let mut auto = CustomAudioEngine::new();
        let _auto_keepalive = auto.force_live_auto_crossfade_for_test();
        assert_eq!(
            auto.seek(30_000).await,
            SeekOutcome::AbandonedAutoCrossfade,
            "a cancelled auto blend lost the next track's prep"
        );

        let mut skip = CustomAudioEngine::new();
        prime_playing_engine(&mut skip);
        let _skip_keepalive = force_live_skip_fade(&mut skip, "http://example.test/target");
        assert_eq!(skip.seek(30_000).await, SeekOutcome::Settled, "skip blend");

        let mut idle = CustomAudioEngine::new();
        prime_playing_engine(&mut idle);
        assert_eq!(idle.seek(30_000).await, SeekOutcome::Settled, "no blend");

        let mut armed = CustomAudioEngine::new();
        prime_playing_engine(&mut armed);
        armed.crossfade.enabled = true;
        armed
            .store_prepared_decoder(
                skip_ready_decoder(200_000),
                "http://example.test/next".to_string(),
                None,
                PreparedTransitionDirectives::default(),
            )
            .await;
        assert!(armed.renderer.lock().is_crossfade_armed(), "precondition");
        assert_eq!(armed.seek(30_000).await, SeekOutcome::Settled, "armed only");
    }

    /// While a planned skip's decoder builds, the queue (and so the UI's title)
    /// already names the target, so the clock the UI reads is the target's:
    /// position 0, and duration 0 ("unknown" — the UI falls back to the
    /// song's metadata length). The outgoing still sounds, but its clock
    /// would pair the old track's time with the new title — and a seek
    /// measured on it would be deferred to the target.
    #[tokio::test]
    async fn skip_clock_reads_the_target_while_its_decoder_builds() {
        let mut engine = CustomAudioEngine::new();
        prime_playing_engine(&mut engine);
        engine.renderer.lock().reset_position_with_offset(100_000);
        assert_eq!(engine.position(), 100_000, "precondition: outgoing clock");
        assert_eq!(engine.duration(), 240_000, "precondition: outgoing length");

        engine.plan_skip_fade().await;

        assert_eq!(engine.position(), 0, "the target has not started");
        assert_eq!(engine.duration(), 0, "the target's length is not known yet");

        // A seek made in the window shows where the target will start.
        engine.seek(30_000).await;
        assert_eq!(engine.position(), 30_000);
    }

    /// Bug 13: the render thread finalizes its half of an AUTO blend first
    /// (it promotes the incoming and leaves Active), and only then does the
    /// dispatched `on_renderer_finished` finalize the engine. A seek landing
    /// in that one-hop gap must not cancel the blend back to the outgoing:
    /// the audio has already moved on. It finalizes instead (the verdict
    /// `try_finalize_crossfade` reaches with the renderer no longer active),
    /// fires the completion callback once, and moves the source generation
    /// so the already-dispatched `on_renderer_finished` is dropped by the
    /// renderer's staleness gate. The seek itself, aimed at the ended
    /// track's timeline, is dropped (not pinned here: the test decoder is
    /// uninitialized, so a seek of it aborts either way).
    #[tokio::test]
    async fn a_seek_after_the_renderer_finalized_an_auto_blend_lands_on_the_incoming() {
        let mut engine = CustomAudioEngine::new();
        let completions = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let counter = completions.clone();
        engine.set_completion_callback(move |_| {
            counter.fetch_add(1, Ordering::SeqCst);
        });
        let _keepalive = engine.force_live_auto_crossfade_for_test();
        engine.crossfade.phase = CrossfadePhase::Active {
            decoder: Arc::new(tokio::sync::Mutex::new(Some(skip_ready_decoder(180_000)))),
            incoming_source: "http://example.test/next".to_string(),
        };
        // The render thread's half, and the generation its dispatched
        // `on_renderer_finished` snapshotted.
        engine.renderer.lock().finalize_crossfade();
        let dispatched_generation = engine.source_generation();

        let outcome = engine.seek(10_000).await;

        assert_eq!(
            outcome,
            SeekOutcome::Settled,
            "the blend had finished; nothing was abandoned"
        );
        assert_eq!(
            engine.source(),
            "http://example.test/next",
            "the seek must land on the promoted incoming, not the outgoing"
        );
        assert!(engine.crossfade.phase.is_idle());
        assert_eq!(
            completions.load(Ordering::SeqCst),
            1,
            "the auto-advance completion fires exactly once"
        );
        assert_ne!(
            engine.source_generation(),
            dispatched_generation,
            "the already-dispatched on_renderer_finished must fail the staleness gate"
        );
    }

    /// During the skip blend the UI clock is the incoming's: the blend's
    /// elapsed time (the same value finalize hands the promoted track, so
    /// nothing jumps at finalize) and duration 0 until the promotion.
    #[tokio::test]
    async fn skip_clock_reads_the_incoming_during_a_skip_blend() {
        let mut engine = CustomAudioEngine::new();
        prime_playing_engine(&mut engine);
        engine.renderer.lock().reset_position_with_offset(100_000);
        let _keepalive = force_live_skip_fade(&mut engine, "http://example.test/target");

        assert!(
            engine.position() < 1_000,
            "the blend just started, so the target is near 0:00, got {}",
            engine.position()
        );
        assert_eq!(engine.duration(), 0, "the UI falls back to the song length");

        // The render thread finalizes its half first; until the engine's
        // finalize takes over, the clock must hold the promoted position,
        // not the outgoing stream's offset.
        engine.renderer.lock().finalize_crossfade();
        assert!(
            engine.position() < 1_000,
            "torn window: expected the promoted position, got {}",
            engine.position()
        );

        engine.finalize_crossfade_engine().await;

        assert_eq!(
            engine.duration(),
            180_000,
            "the promoted track's own length"
        );
        assert!(engine.position() < 1_000, "no jump at finalize");
    }

    /// Guard: the engine's own skip fire still measures the OUTGOING's
    /// remaining audio (a fade must never outlive the outgoing), not the
    /// target clock the UI reads. Nothing left of the outgoing refuses the
    /// blend.
    #[tokio::test]
    async fn skip_fire_measures_the_outgoings_remaining_audio() {
        let mut engine = CustomAudioEngine::new();
        prime_playing_engine(&mut engine);
        engine.renderer.lock().reset_position_with_offset(240_000);
        engine.plan_skip_fade().await;
        let plan_generation = engine.source_generation();

        let outcome = engine
            .crossfade_to_next(
                skip_ready_decoder(180_000),
                "http://example.test/target".to_string(),
                None,
                plan_generation,
            )
            .await;

        assert_eq!(outcome, SkipFadeOutcome::Blocked, "no outgoing audio left");
    }

    /// A seek made while a planned skip's decoder builds (`nokkvi next;
    /// nokkvi seek 30` — IPC `next` replies before the fire) is aimed at the
    /// skip target. It is recorded under the plan's generation and the
    /// outgoing is left untouched: its decode loop keeps running, and no
    /// re-arm can fire an auto blend against the already-advanced cursor.
    #[tokio::test(flavor = "multi_thread")]
    async fn seek_in_skip_window_is_deferred_and_leaves_the_outgoing_alone() {
        let mut engine = CustomAudioEngine::new();
        prime_playing_engine(&mut engine);
        engine.crossfade.enabled = true;
        engine.plan_skip_fade().await;
        let plan_generation = engine.source_generation();
        // A prep for the track after the target lands in the window.
        engine
            .store_prepared_decoder(
                skip_ready_decoder(200_000),
                "http://example.test/after-target".to_string(),
                None,
                PreparedTransitionDirectives::default(),
            )
            .await;
        let decode_loop_before = engine.decode_loop.current();

        engine.seek(30_000).await;

        assert_eq!(
            engine.deferred_skip_seek,
            Some(DeferredSkipSeek {
                plan_generation,
                position_ms: 30_000,
            }),
            "the seek must be recorded for the skip target"
        );
        assert_eq!(
            engine.decode_loop.current(),
            decode_loop_before,
            "the outgoing's decode loop must be left running"
        );
        assert!(engine.is_playing_source("http://example.test/current"));
        assert!(!engine.renderer.lock().is_crossfade_armed());
        assert!(engine.skip_fade_window_pending(), "the window stays open");
    }

    /// The Fired exit: once the blend into the target starts, the deferred
    /// seek promotes the target and seeks it.
    #[tokio::test(flavor = "multi_thread")]
    async fn deferred_skip_seek_lands_on_the_target_after_the_fire() {
        let mut engine = CustomAudioEngine::new();
        let fired = install_callback_counter(&mut engine);
        prime_playing_engine(&mut engine);
        engine.plan_skip_fade().await;
        let plan_generation = engine.source_generation();
        engine.seek(30_000).await;
        let target = "http://example.test/target";
        let outcome = engine
            .crossfade_to_next(
                skip_ready_decoder(180_000),
                target.to_string(),
                None,
                plan_generation,
            )
            .await;
        assert_eq!(outcome, SkipFadeOutcome::Fired, "precondition: blend fired");

        engine.apply_deferred_skip_seek(plan_generation).await;

        assert!(
            engine.is_playing_source(target),
            "the deferred seek must land on the skip target; source is {}",
            engine.source()
        );
        assert!(engine.crossfade.phase.is_idle(), "the blend was promoted");
        assert!(!engine.crossfade.skip_fade);
        assert_eq!(engine.deferred_skip_seek, None, "the record is consumed");
        assert_eq!(fired.load(Ordering::SeqCst), 0, "no second queue advance");
    }

    /// A record from a superseded plan never applies: a second Next replaced
    /// the target the seek was aimed at.
    #[tokio::test(flavor = "multi_thread")]
    async fn deferred_skip_seek_from_a_superseded_plan_is_dropped() {
        let mut engine = CustomAudioEngine::new();
        prime_playing_engine(&mut engine);
        engine.plan_skip_fade().await;
        engine.seek(30_000).await;
        // A second Next plans a new skip before the first one fired.
        engine.plan_skip_fade().await;
        let second_plan = engine.source_generation();
        // The second plan lands its target by a load (the fallback exit).
        engine
            .load_track_with_rg("http://example.test/second-target", None, None, None)
            .await;

        engine.apply_deferred_skip_seek(second_plan).await;

        assert_eq!(engine.pending_start_ms(), None, "the stale seek is dropped");
        assert_eq!(engine.deferred_skip_seek, None);
    }

    /// Guard: a seek the engine refuses (unknown duration) leaves a live AUTO
    /// blend running, as before. Cancelling it first would restore an
    /// outgoing that may already have drained, with its completion already
    /// fired: silence while the engine reports playing.
    #[tokio::test(flavor = "multi_thread")]
    async fn refused_seek_leaves_a_live_auto_crossfade_running() {
        let mut engine = CustomAudioEngine::new();
        prime_playing_engine(&mut engine);
        engine.duration = 0;
        engine.crossfade.phase = CrossfadePhase::Active {
            decoder: Arc::new(tokio::sync::Mutex::new(Some(skip_ready_decoder(180_000)))),
            incoming_source: "http://example.test/next".to_string(),
        };
        let _keepalive = engine.renderer.lock().force_crossfade_active_for_test();

        engine.seek(30_000).await;

        assert!(
            !engine.crossfade.phase.is_idle(),
            "the blend must keep running"
        );
        assert!(engine.renderer.lock().is_crossfade_active());
    }

    /// Guard: a seek refused because the outgoing is a live transcode leaves
    /// a live AUTO blend running too (the blend is aimed at the track the UI
    /// still shows, which can't seek).
    #[tokio::test(flavor = "multi_thread")]
    async fn a_seek_refused_on_a_live_transcode_leaves_an_auto_blend_running() {
        let mut engine = CustomAudioEngine::new();
        prime_playing_engine(&mut engine);
        engine.duration = 200_000;
        engine.stream.delivery = StreamDelivery::Unsized;
        engine.crossfade.phase = CrossfadePhase::Active {
            decoder: Arc::new(tokio::sync::Mutex::new(Some(skip_ready_decoder(180_000)))),
            incoming_source: "http://example.test/next".to_string(),
        };
        let _keepalive = engine.renderer.lock().force_crossfade_active_for_test();

        let outcome = engine.seek(30_000).await;

        assert_eq!(outcome, SeekOutcome::Settled);
        assert!(
            !engine.crossfade.phase.is_idle(),
            "the blend must keep running"
        );
        assert!(engine.renderer.lock().is_crossfade_active());
    }

    /// Guard: an AUTO blend keeps today's seek semantics. Its cursor has not
    /// advanced (it moves at finalize), so the seek cancels back to the
    /// outgoing — the track the UI still shows.
    #[tokio::test(flavor = "multi_thread")]
    async fn seek_during_live_auto_crossfade_cancels_to_the_outgoing() {
        let mut engine = CustomAudioEngine::new();
        prime_playing_engine(&mut engine);
        engine.crossfade.phase = CrossfadePhase::Active {
            decoder: Arc::new(tokio::sync::Mutex::new(Some(skip_ready_decoder(180_000)))),
            incoming_source: "http://example.test/next".to_string(),
        };
        let _keepalive = engine.renderer.lock().force_crossfade_active_for_test();

        engine.seek(30_000).await;

        assert!(engine.is_playing_source("http://example.test/current"));
        assert!(engine.crossfade.phase.is_idle());
        assert!(!engine.renderer.lock().is_crossfade_active());
    }

    /// A distinct ReplayGain per track so the RG-lifecycle tests can tell
    /// exactly whose tags ended up where.
    fn rg(track_gain: f64) -> crate::types::song::ReplayGain {
        crate::types::song::ReplayGain {
            album_gain: None,
            track_gain: Some(track_gain),
            album_peak: None,
            track_peak: None,
        }
    }

    /// M7 review cycle 1 — plan-time invalidation: `plan_skip_fade` must
    /// cancel the pre-skip transition (live blend + prepared slot), bump the
    /// source generation (discarding every completion dispatch snapshotted
    /// before plan time), and latch the pending window with the post-bump
    /// generation. The latch must self-invalidate when any later action
    /// bumps the generation again.
    #[tokio::test]
    async fn plan_skip_fade_invalidates_and_latches_window() {
        let mut engine = CustomAudioEngine::new();
        prime_playing_engine(&mut engine);
        engine.crossfade.phase = CrossfadePhase::Active {
            decoder: Arc::new(tokio::sync::Mutex::new(Some(skip_ready_decoder(180_000)))),
            incoming_source: "http://example.test/live-incoming".to_string(),
        };
        {
            let mut slot = engine.gapless.lock().await;
            slot.decoder = Some(skip_ready_decoder(200_000));
            slot.source = "http://example.test/pre-skip-next".to_string();
            slot.prepared = true;
        }
        let gen_before = engine.source_generation();

        engine.plan_skip_fade().await;

        assert!(
            engine.crossfade.phase.is_idle(),
            "a live blend must be cancelled at PLAN time — its finalize during \
             the unlocked build window would advance the queue a second time"
        );
        assert!(
            !engine.is_next_track_prepared().await,
            "the pre-skip prepared slot is void once the queue re-sequences"
        );
        assert_eq!(
            engine.source_generation(),
            gen_before + 1,
            "the skip is the user-driven source change — bump at plan time, \
             under the lock, not at fire time"
        );
        assert!(
            engine.skip_fade_window_pending(),
            "the pending window must be latched with the post-bump generation"
        );

        // Self-invalidation: any competing bump closes the window.
        engine.channels.source_generation.bump_for_user_action();
        assert!(
            !engine.skip_fade_window_pending(),
            "a competing generation bump must invalidate the latch (no \
             stranded suppression possible)"
        );
    }

    /// M7 review cycle 1 — deferred completion: a track completion processed
    /// while the skip-fade build window is open must NOT run the completion
    /// machinery (the queue cursor already advanced at skip time; advancing
    /// again silently skips a track / desyncs now-playing). After the window
    /// closes (generation moves), completions flow normally again.
    #[tokio::test]
    async fn completion_deferred_while_skip_fade_window_pending() {
        let fired = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let mut engine = CustomAudioEngine::new();
        let fired_cb = fired.clone();
        engine.set_completion_callback(move |_| {
            fired_cb.fetch_add(1, Ordering::SeqCst);
        });
        engine.plan_skip_fade().await;
        // Prime a state that WOULD complete: the primary decoder reports EOF
        // (the completion path then routes through `on_decoder_finished`,
        // whose no-prep branch fires the completion callback).
        engine.decoder.lock().await.set_eof_for_test(true);

        let finished = engine.on_renderer_finished().await;

        assert!(!finished, "the completion must be deferred, not consumed");
        assert_eq!(
            fired.load(Ordering::SeqCst),
            0,
            "no completion callback while the skip plan owns the transition"
        );

        // Window closes (fire / fallback / competing action bumps) →
        // completions run normally again.
        engine.channels.source_generation.bump_for_user_action();
        engine.on_renderer_finished().await;
        assert_eq!(
            fired.load(Ordering::SeqCst),
            1,
            "a stale latch must never suppress completions after the window"
        );
    }

    /// M7 review cycle 1 — prep landing during the build window: stored
    /// WITHOUT arming (the armed position trigger could fire an auto blend
    /// against the already-advanced cursor before the skip's own fire) and
    /// WITHOUT staging its RG on the renderer (the fire stages the skip
    /// target's RG; the slot carries this one until the finalize re-arm).
    #[tokio::test]
    async fn store_prepared_decoder_during_skip_window_stores_without_arming() {
        let mut engine = CustomAudioEngine::new();
        prime_playing_engine(&mut engine);
        engine.crossfade.enabled = true;
        engine.plan_skip_fade().await;

        engine
            .store_prepared_decoder(
                skip_ready_decoder(200_000),
                "http://example.test/after-skip-target".to_string(),
                Some(rg(-3.0)),
                PreparedTransitionDirectives::from_suppress(false),
            )
            .await;

        assert!(
            engine.is_next_track_prepared().await,
            "the prep must still land in the gapless slot"
        );
        assert!(
            !engine.renderer.lock().is_crossfade_armed(),
            "arming during the window would let the auto trigger fire against \
             the already-advanced cursor"
        );
        assert!(
            engine.skip_fade_window_pending(),
            "the store must not disturb the pending window"
        );
        assert_eq!(
            engine.gapless.lock().await.replay_gain,
            Some(rg(-3.0)),
            "the slot must carry the prep's RG"
        );
        assert_eq!(
            engine
                .renderer
                .lock()
                .pending_crossfade_replay_gain_for_test(),
            None,
            "the window store must not stage RG on the renderer (the skip \
             fire stages the skip target's own RG there)"
        );
    }

    /// M7 review cycle 1 — the inline EOF gapless swap must stand down while
    /// a skip-fade build window is open: the cursor already advanced for the
    /// skip, so a swap would audibly play the wrong track and its completion
    /// callback would advance the cursor a second time.
    #[tokio::test]
    async fn gapless_swap_stands_down_while_skip_window_pending() {
        let mut engine = CustomAudioEngine::new();
        let cb_count = install_callback_counter(&mut engine);
        {
            let mut slot = engine.gapless.lock().await;
            slot.decoder = Some(staged_decoder(matching_format(), 222_000, "flac"));
            slot.source = "http://example.test/window-prep".to_string();
            slot.prepared = true;
        }
        // Open the window: latch == current generation.
        engine
            .channels
            .skip_fade_pending
            .store(engine.source_generation(), Ordering::Release);
        let gen_before = engine.source_generation();

        let outcome = try_gapless_swap(
            &engine.decoder,
            &engine.renderer,
            &engine.gapless,
            &engine.gapless_transition_info,
            &engine.channels.source_generation,
            &engine.completion_callback,
            &matching_format(),
            &engine.channels.skip_fade_pending,
            &engine.decode_loop,
            engine.decode_loop.current(),
            false,
        )
        .await;

        assert_eq!(outcome, GaplessSwapOutcome::SkipFadePlanPending);
        assert!(
            engine.gapless.lock().await.is_prepared(),
            "the staged decoder must be put back for the fire/finalize to use"
        );
        assert_eq!(cb_count.load(Ordering::SeqCst), 0, "no completion callback");
        assert_eq!(
            engine.source_generation(),
            gen_before,
            "a stood-down swap must not bump the generation"
        );
    }

    /// M7 review cycle 1 — the fire must PRESERVE a slot stored during the
    /// build window: it targets the track AFTER the skip target (the UI's
    /// prep re-dispatched at skip time), so finalize can re-arm from it.
    /// Only the pre-skip slot is void — and that was cleared at plan time.
    #[tokio::test]
    async fn crossfade_to_next_preserves_window_stored_prep() {
        let mut engine = CustomAudioEngine::new();
        prime_playing_engine(&mut engine);
        {
            let mut slot = engine.gapless.lock().await;
            slot.decoder = Some(skip_ready_decoder(200_000));
            slot.source = "http://example.test/after-skip-target".to_string();
            slot.prepared = true;
            slot.replay_gain = Some(rg(-4.5));
        }
        let generation = engine.source_generation();

        let outcome = engine
            .crossfade_to_next(
                skip_ready_decoder(180_000),
                "http://example.test/skip-target".to_string(),
                None,
                generation,
            )
            .await;

        assert_eq!(outcome, SkipFadeOutcome::Fired);
        assert!(
            engine.is_next_track_prepared().await,
            "a window-stored prep targets the post-skip next track — the fire \
             must not wipe it"
        );
    }

    /// M7 review cycle 1 — outgoing drained during the build window (its
    /// completion was deferred, so `playing` is still true): there is
    /// nothing left to blend, so the fire must refuse and let the caller's
    /// hard fallback load the target instantly instead of fading in over
    /// 1–4s of silence.
    #[tokio::test]
    async fn crossfade_to_next_blocked_when_outgoing_drained() {
        let mut engine = CustomAudioEngine::new();
        prime_playing_engine(&mut engine);
        engine.channels.decoder_eof.store(true, Ordering::Release);
        assert!(
            engine.renderer.lock().is_buffer_queue_empty(),
            "precondition: the outgoing ring is drained"
        );
        let generation = engine.source_generation();

        let outcome = engine
            .crossfade_to_next(
                skip_ready_decoder(180_000),
                "http://example.test/next".to_string(),
                None,
                generation,
            )
            .await;

        assert_eq!(outcome, SkipFadeOutcome::Blocked);
        assert!(engine.crossfade.phase.is_idle());
    }

    /// M7 review cycle 1 — engine `start_crossfade` (the EOF-fallback
    /// trigger) must stage the SLOT's ReplayGain before building the
    /// incoming stream: a cancelled blend nulls the renderer's staged copy
    /// while the slot retains the prep, and firing with `None` would fade
    /// the incoming up at the untagged-fallback gain.
    #[tokio::test]
    async fn start_crossfade_stages_slot_replay_gain() {
        let mut engine = CustomAudioEngine::new();
        prime_playing_engine(&mut engine);
        engine.crossfade.enabled = true;
        {
            let mut slot = engine.gapless.lock().await;
            slot.decoder = Some(skip_ready_decoder(200_000));
            slot.source = "http://example.test/next".to_string();
            slot.prepared = true;
            slot.replay_gain = Some(rg(-6.0));
        }
        engine.next_source = "http://example.test/next".to_string();
        assert_eq!(
            engine
                .renderer
                .lock()
                .pending_crossfade_replay_gain_for_test(),
            None,
            "precondition: the renderer's staged copy was dropped (cancel path)"
        );

        engine.start_crossfade().await;

        assert_eq!(
            engine
                .renderer
                .lock()
                .pending_crossfade_replay_gain_for_test(),
            Some(rg(-6.0)),
            "the EOF-fallback fire must re-stage the slot's RG"
        );
    }

    /// M7 review cycle 1 — stall recovery during a SKIP fade must hard-load
    /// the skip target (the queue's already-current row) instead of routing
    /// through the end-of-track machinery, whose completion callback would
    /// advance the already-advanced cursor: one Next press would land two
    /// tracks ahead and the target would never play.
    #[tokio::test(flavor = "multi_thread")]
    async fn recover_stalled_skip_fade_hard_loads_target_without_advancing() {
        let fired = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let mut engine = CustomAudioEngine::new();
        let fired_cb = fired.clone();
        engine.set_completion_callback(move |_| {
            fired_cb.fetch_add(1, Ordering::SeqCst);
        });
        prime_playing_engine(&mut engine);
        // The target port never listens (connection refused, fast + offline
        // safe): the reload attempt fails, which is the honest outcome on a
        // dead network — what matters is WHERE the engine points afterwards.
        let target = "http://127.0.0.1:9/skip-target".to_string();
        engine.crossfade.phase = CrossfadePhase::Active {
            decoder: Arc::new(tokio::sync::Mutex::new(Some(skip_ready_decoder(180_000)))),
            incoming_source: target.clone(),
        };
        engine.crossfade.skip_fade = true;
        engine
            .renderer
            .lock()
            .set_pending_crossfade_replay_gain(Some(rg(-2.0)));

        engine.recover_stalled_crossfade().await;

        assert_eq!(
            fired.load(Ordering::SeqCst),
            0,
            "no completion callback — the queue already advanced at skip time"
        );
        assert!(engine.crossfade.phase.is_idle());
        assert!(!engine.crossfade.skip_fade, "marker cleared with the phase");
        assert!(
            engine.is_playing_source(&target),
            "recovery must retry the SKIP TARGET (the queue's current row), \
             not advance past it; engine source is {}",
            redact_subsonic_url(engine.source())
        );
    }

    /// M7 boundary fade: from an audible playing state the skip out-ramp
    /// completes via live render ticks (same contract as the M5 stop fade);
    /// from paused it returns immediately — nothing audible to fade.
    #[tokio::test(flavor = "multi_thread")]
    async fn run_skip_out_fade_completes_via_live_render_thread() {
        let mut engine = CustomAudioEngine::new();
        engine.set_skip_fade(crate::types::player_settings::FadeOnSkip::BoundaryFade, 1);
        let (_src, handle) = engine.renderer.lock().force_primary_stream_for_test(48_000);
        handle.set_volume(1.0);
        engine.playing = true;
        engine.start_render_thread();

        engine.run_skip_out_fade().await;

        assert_eq!(
            engine.renderer.lock().transport_fade_completions(),
            1,
            "the skip out-ramp must complete via live render ticks"
        );
        engine.stop_render_thread();
    }

    /// M7 boundary fade from paused: `render_tick`'s early-return froze the
    /// stream at pause time, so the out-ramp must return immediately instead
    /// of burning its bounded wait.
    #[tokio::test]
    async fn run_skip_out_fade_from_paused_returns_immediately() {
        let mut engine = CustomAudioEngine::new();
        engine.set_skip_fade(crate::types::player_settings::FadeOnSkip::BoundaryFade, 4);
        let (_src, _handle) = engine.renderer.lock().force_primary_stream_for_test(4_096);
        engine.playing = false;
        engine.paused = true;

        let t0 = std::time::Instant::now();
        engine.run_skip_out_fade().await;

        assert!(
            t0.elapsed() < std::time::Duration::from_millis(300),
            "paused skip fade must not wait out a 4s ramp (took {:?})",
            t0.elapsed()
        );
        assert_eq!(engine.renderer.lock().transport_fade_completions(), 0);
    }

    /// The stall recovery must recover the DESYNCED case: renderer Active
    /// (mid-fade, incoming ring empty) while the engine phase is Idle because
    /// its half never started (e.g. the settings-toggle desync routed the
    /// trigger into the buffer-starvation wait). The old phase-idle
    /// early-return no-op'd here, leaving the renderer Active so render_tick
    /// re-reported the stall every 20ms tick — an unrecoverable warn livelock.
    #[tokio::test]
    async fn recover_stalled_crossfade_tears_down_renderer_only_stall() {
        let mut engine = CustomAudioEngine::new();
        let _keepalive = engine.renderer.lock().force_crossfade_active_for_test();
        assert!(
            engine.crossfade.phase.is_idle(),
            "precondition: engine half never started",
        );
        assert!(
            engine.renderer.lock().is_crossfade_active(),
            "precondition: renderer is mid-fade",
        );

        engine.recover_stalled_crossfade().await;

        assert!(
            !engine.renderer.lock().is_crossfade_active(),
            "recovery must tear down the renderer's orphaned blend, not no-op",
        );
        assert!(engine.crossfade.phase.is_idle());
    }

    /// M9 Part B wiring: `start_crossfade_decode_loop` must install its
    /// per-fade `IncomingLiveness` handle on the renderer so `tick_crossfade`
    /// can read the socket-blocked-vs-backpressure discriminator at fade
    /// completion. A decoder-less Arc makes the spawned loop exit
    /// immediately; the install is synchronous and must land regardless.
    #[tokio::test]
    async fn start_crossfade_decode_loop_installs_liveness_on_renderer() {
        let engine = CustomAudioEngine::new();
        assert!(!engine.renderer.lock().has_incoming_liveness_for_test());

        engine.start_crossfade_decode_loop(Arc::new(tokio::sync::Mutex::new(None)));

        assert!(
            engine.renderer.lock().has_incoming_liveness_for_test(),
            "the loop's per-fade liveness handle must be installed on the renderer"
        );
    }

    /// Toggling bit-perfect mid-transition must abandon the in-flight crossfade
    /// (it flips crossfade eligibility — a blend armed/active under the old mode
    /// would otherwise desync against the engine's now-refusing gate).
    #[tokio::test]
    async fn set_bit_perfect_change_cancels_active_crossfade() {
        let mut engine = CustomAudioEngine::new();
        engine.crossfade.phase = CrossfadePhase::Active {
            decoder: Arc::new(tokio::sync::Mutex::new(Some(fresh_decoder()))),
            incoming_source: "http://example.test/next".to_string(),
        };
        assert!(
            !engine.crossfade.phase.is_idle(),
            "precondition: engine must start mid-crossfade",
        );

        // Default bit-perfect mode is Off; switching to Strict is a real change.
        engine
            .set_bit_perfect(crate::types::player_settings::BitPerfectMode::Strict)
            .await;

        assert!(
            engine.crossfade.phase.is_idle(),
            "toggling bit-perfect must cancel the in-flight crossfade",
        );
    }

    /// A no-op `set_bit_perfect` (same value) must NOT disturb an in-flight
    /// transition — `apply_player_settings` re-applies every field on each save.
    #[tokio::test]
    async fn set_bit_perfect_no_change_preserves_active_crossfade() {
        let mut engine = CustomAudioEngine::new();
        engine.crossfade.phase = CrossfadePhase::Active {
            decoder: Arc::new(tokio::sync::Mutex::new(Some(fresh_decoder()))),
            incoming_source: "http://example.test/next".to_string(),
        };

        // bit-perfect mode already defaults to Off; setting Off again is a no-op.
        engine
            .set_bit_perfect(crate::types::player_settings::BitPerfectMode::Off)
            .await;

        assert!(
            !engine.crossfade.phase.is_idle(),
            "an unchanged bit-perfect value must not cancel a crossfade",
        );
    }

    /// `rearm_crossfade_if_prepared` (run at the end of `seek` to close the
    /// double-seek disarm race) must NOT arm when crossfade is ineligible — even
    /// with a next track prepared. Off mode + Crossfade toggle off → no arm.
    #[tokio::test]
    async fn rearm_crossfade_noop_when_ineligible() {
        use crate::types::player_settings::BitPerfectMode;
        let mut engine = CustomAudioEngine::new();
        engine.crossfade.enabled = false;
        engine.crossfade.bit_perfect_mode = BitPerfectMode::Off;
        engine.crossfade.duration_ms = 5_000;
        engine.duration = 200_000;
        engine.next_format = AudioFormat::new(crate::audio::format::SampleFormat::S16, 44_100, 2);
        {
            let mut slot = engine.gapless.lock().await;
            slot.decoder = Some(fresh_decoder());
            slot.source = "http://example.test/next".to_string();
            slot.prepared = true;
        }

        engine.rearm_crossfade_if_prepared().await;

        assert!(
            !engine.renderer.lock().is_crossfade_armed(),
            "an ineligible mode must not arm a crossfade even with a prepared next track"
        );
    }

    /// `rearm_crossfade_if_prepared` must be a no-op when nothing is prepared,
    /// even under an eligible mode (Relaxed) — there is no incoming track to
    /// crossfade into yet.
    #[tokio::test]
    async fn rearm_crossfade_noop_when_nothing_prepared() {
        use crate::types::player_settings::BitPerfectMode;
        let mut engine = CustomAudioEngine::new();
        engine.crossfade.bit_perfect_mode = BitPerfectMode::Relaxed;
        engine.crossfade.duration_ms = 5_000;
        engine.duration = 200_000;

        engine.rearm_crossfade_if_prepared().await;

        assert!(
            !engine.renderer.lock().is_crossfade_armed(),
            "no prepared next track means nothing to re-arm"
        );
    }

    /// Positive arm path through `store_prepared_decoder` (Site B): an eligible
    /// mode with a long-enough next track must actually ARM the renderer, and the
    /// OUTGOING track duration (`self.duration`) must land in the Armed state's
    /// `track_duration_ms` — NOT the incoming track's duration. The two
    /// `arm_crossfade` duration args are both `u64`, so a transposition compiles
    /// and clears the symmetric min-duration gate (both ≥ 10s here); only this
    /// asymmetric check (200_000 ≠ 15_000) catches it. The renderer defaults to
    /// bit-perfect Off, so `crossfade_blocked` is bypassed and the arm takes.
    #[tokio::test]
    async fn store_prepared_decoder_arms_crossfade_with_outgoing_track_duration() {
        let mut engine = CustomAudioEngine::new();
        engine.crossfade.enabled = true;
        engine.crossfade.duration_ms = 5_000;
        // Outgoing (current) track duration — the 3rd arm_crossfade arg.
        engine.duration = 200_000;

        // Incoming next track: a DIFFERENT non-zero duration, both it and the
        // outgoing track clear the renderer's 10s minimum.
        let mut decoder = fresh_decoder();
        decoder.set_duration_for_test(15_000);

        engine
            .store_prepared_decoder(
                decoder,
                "http://example.test/next".to_string(),
                None,
                PreparedTransitionDirectives::from_suppress(false),
            )
            .await;

        let renderer = engine.renderer.lock();
        assert!(
            renderer.is_crossfade_armed(),
            "an eligible mode with a long-enough next track must arm the crossfade"
        );
        assert_eq!(
            renderer.armed_track_duration_ms(),
            Some(200_000),
            "the OUTGOING track duration (self.duration) must land in track_duration_ms, \
             not the incoming 15_000 — guards against transposing the two u64 arm args"
        );
    }

    /// Table test for the shared `crossfade_eligible` predicate: eligible when
    /// the Crossfade toggle is on OR bit-perfect Relaxed; ineligible otherwise.
    /// In particular Strict (with the toggle off) must be `false` — Strict is not
    /// Relaxed and hard-cuts everything.
    #[tokio::test]
    async fn crossfade_eligible_table() {
        use crate::types::player_settings::BitPerfectMode;
        let cases = [
            // (crossfade_enabled, bit_perfect_mode, expected)
            (false, BitPerfectMode::Off, false),
            (false, BitPerfectMode::Strict, false),
            (false, BitPerfectMode::Relaxed, true),
            (true, BitPerfectMode::Off, true),
            (true, BitPerfectMode::Strict, true),
            (true, BitPerfectMode::Relaxed, true),
        ];
        for (enabled, mode, expected) in cases {
            let mut engine = CustomAudioEngine::new();
            engine.crossfade.enabled = enabled;
            engine.crossfade.bit_perfect_mode = mode;
            assert_eq!(
                engine.crossfade.crossfade_eligible(),
                expected,
                "crossfade_eligible(enabled={enabled}, mode={mode:?}) should be {expected}"
            );
        }
    }

    #[test]
    fn gapless_slot_decoder_alone_does_not_count_as_prepared() {
        let mut slot = GaplessSlot::new();
        slot.decoder = Some(fresh_decoder());
        assert!(!slot.is_prepared());
    }

    #[test]
    fn gapless_slot_clear_resets_all_fields() {
        let mut slot = GaplessSlot::new();
        slot.decoder = Some(fresh_decoder());
        slot.prepared = true;
        slot.source = "http://example.test/track".to_string();
        slot.clear();
        assert!(!slot.is_prepared());
        assert!(slot.decoder.is_none());
        assert!(slot.source.is_empty());
        assert!(!slot.prepared);
    }

    /// A valid stereo format used as both the "live stream" format and the
    /// staged next-track format in the success path so the gapless equality gate
    /// (`is_valid` + sample_rate + channel_count) clears.
    fn matching_format() -> AudioFormat {
        AudioFormat::new(crate::audio::SampleFormat::F32, 44_100, 2)
    }

    /// Build a decoder whose `format()` is the given (valid) format, with an
    /// identifiable duration + live codec so the success path's
    /// `GaplessTransitionInfo` can be asserted field-by-field.
    fn staged_decoder(format: AudioFormat, duration_ms: u64, codec: &str) -> AudioDecoder {
        let mut dec = fresh_decoder();
        dec.set_format_for_test(format);
        dec.set_duration_for_test(duration_ms);
        dec.set_live_codec_for_test(Some(codec.to_string()));
        dec
    }

    /// Install a completion-callback counter on the engine. The returned Arc
    /// counts how many times the callback fired (the gapless success path fires
    /// it exactly once).
    fn install_callback_counter(engine: &mut CustomAudioEngine) -> Arc<AtomicU32> {
        let counter = Arc::new(AtomicU32::new(0));
        let c = counter.clone();
        engine.completion_callback = Some(Arc::new(move |completion: TrackCompletion| {
            // Gapless always advances to a NEW track — never a loop.
            assert!(
                matches!(completion, TrackCompletion::Advanced { .. }),
                "a gapless completion reports the engine already on the next track"
            );
            c.fetch_add(1, Ordering::SeqCst);
        }));
        counter
    }

    /// S9 characterization — NotPrepared: an empty slot (nothing staged) yields
    /// `NotPrepared`, fires no callback, and leaves the source generation
    /// untouched (no `bump_for_gapless`).
    #[tokio::test]
    async fn try_gapless_swap_not_prepared() {
        let mut engine = CustomAudioEngine::new();
        let cb_count = install_callback_counter(&mut engine);
        let gen_before = engine.source_generation();

        let outcome = try_gapless_swap(
            &engine.decoder,
            &engine.renderer,
            &engine.gapless,
            &engine.gapless_transition_info,
            &engine.channels.source_generation,
            &engine.completion_callback,
            &matching_format(),
            &engine.channels.skip_fade_pending,
            &engine.decode_loop,
            engine.decode_loop.current(),
            false,
        )
        .await;

        assert_eq!(outcome, GaplessSwapOutcome::NotPrepared);
        assert_eq!(
            cb_count.load(Ordering::SeqCst),
            0,
            "no callback on NotPrepared"
        );
        assert_eq!(
            engine.source_generation(),
            gen_before,
            "NotPrepared must not bump the source generation"
        );
        assert!(
            engine.gapless_transition_info.lock().await.is_none(),
            "NotPrepared must not populate transition info"
        );
    }

    /// The inline swap runs when the DECODER reaches the join; the outgoing's
    /// last stretch (up to the decode cushion) is still waiting in the ring
    /// then. The swapped-in track's clock must start when its first sample
    /// plays, or the position, MPRIS and the word-timed lyrics run that far
    /// ahead of its audio for the whole track.
    #[tokio::test]
    async fn a_gapless_join_starts_the_clock_when_the_join_is_heard() {
        // One second of the outgoing still queued (48 kHz stereo).
        const TAIL: usize = 48_000 * 2;
        let engine = CustomAudioEngine::new();
        let (mut source, _handle) = engine.renderer.lock().force_primary_stream_for_test(TAIL);
        {
            let mut slot = engine.gapless.lock().await;
            slot.decoder = Some(staged_decoder(matching_format(), 222_000, "mp3"));
            slot.source = "http://example.test/next-gapless".to_string();
            slot.prepared = true;
        }

        let outcome = try_gapless_swap(
            &engine.decoder,
            &engine.renderer,
            &engine.gapless,
            &engine.gapless_transition_info,
            &engine.channels.source_generation,
            &engine.completion_callback,
            &matching_format(),
            &engine.channels.skip_fade_pending,
            &engine.decode_loop,
            engine.decode_loop.current(),
            false,
        )
        .await;
        assert_eq!(outcome, GaplessSwapOutcome::Swapped);

        // The decode loop writes the incoming's first half second behind the
        // tail.
        engine.renderer.lock().write_samples(&[0.25; 48_000]);

        for _ in 0..TAIL {
            source.next();
        }
        assert_eq!(
            engine.renderer.lock().position(),
            0,
            "the outgoing's tail played; the incoming has not started"
        );

        for _ in 0..48_000 {
            source.next();
        }
        assert_eq!(
            engine.renderer.lock().position(),
            500,
            "half a second of the incoming played"
        );
    }

    /// S9 characterization — Swapped (the success path): a matching-format staged
    /// decoder is installed, the source generation advances by exactly one
    /// (`bump_for_gapless`), the slot is cleared, the transition info is populated
    /// from the staged decoder, and the completion callback fires once.
    #[tokio::test]
    async fn try_gapless_swap_success() {
        let mut engine = CustomAudioEngine::new();
        let cb_count = install_callback_counter(&mut engine);

        // A fresh renderer (not in Track mode) allows the swap and has no
        // crossfade armed/active, so the matching-format slot swaps cleanly.
        let current_format = matching_format();

        // Stage the next track with an identifiable URL / duration / codec.
        {
            let mut slot = engine.gapless.lock().await;
            slot.decoder = Some(staged_decoder(matching_format(), 222_000, "flac"));
            slot.source = "http://example.test/next-gapless".to_string();
            slot.prepared = true;
        }

        let gen_before = engine.source_generation();

        let outcome = try_gapless_swap(
            &engine.decoder,
            &engine.renderer,
            &engine.gapless,
            &engine.gapless_transition_info,
            &engine.channels.source_generation,
            &engine.completion_callback,
            &current_format,
            &engine.channels.skip_fade_pending,
            &engine.decode_loop,
            engine.decode_loop.current(),
            false,
        )
        .await;

        assert_eq!(outcome, GaplessSwapOutcome::Swapped);
        assert_eq!(
            engine.source_generation(),
            gen_before + 1,
            "Swapped must bump the source generation by exactly one (bump_for_gapless)"
        );
        assert_eq!(
            cb_count.load(Ordering::SeqCst),
            1,
            "Swapped must fire the completion callback exactly once"
        );

        // Slot fully cleared: decoder taken, prepared flipped off, source drained.
        {
            let slot = engine.gapless.lock().await;
            assert!(
                slot.decoder.is_none(),
                "Swapped must take the staged decoder"
            );
            assert!(!slot.prepared, "Swapped must clear the prepared flag");
            assert!(
                slot.source.is_empty(),
                "Swapped must drain the staged source"
            );
        }

        // Transition info populated from the staged decoder.
        let info = engine
            .gapless_transition_info
            .lock()
            .await
            .clone()
            .expect("Swapped must populate transition info");
        assert_eq!(info.source, "http://example.test/next-gapless");
        assert_eq!(info.duration, 222_000);
        assert_eq!(info.format, matching_format());
        assert_eq!(info.stream.codec.as_deref(), Some("flac"));

        // The staged decoder is now the primary decoder (format carried over).
        assert_eq!(
            engine.decoder.lock().await.format(),
            &matching_format(),
            "Swapped must install the staged decoder as the primary decoder"
        );
    }

    /// The inline gapless swap carries the swapped-in track's answer length
    /// in its transition info, as it carries its delivery, and the pickup
    /// records it for the queue's track.
    #[tokio::test]
    async fn a_gapless_swap_carries_the_tracks_answer_length_through_its_pickup() {
        let mut engine = CustomAudioEngine::new();
        let _cb_count = install_callback_counter(&mut engine);
        engine.stream.byte_len = Some(1_111);
        {
            let mut slot = engine.gapless.lock().await;
            let mut next = staged_decoder(matching_format(), 222_000, "flac");
            next.set_byte_len_for_test(Some(22_222_222));
            slot.decoder = Some(next);
            slot.source = "http://example.test/next-gapless".to_string();
            slot.prepared = true;
        }

        let outcome = try_gapless_swap(
            &engine.decoder,
            &engine.renderer,
            &engine.gapless,
            &engine.gapless_transition_info,
            &engine.channels.source_generation,
            &engine.completion_callback,
            &matching_format(),
            &engine.channels.skip_fade_pending,
            &engine.decode_loop,
            engine.decode_loop.current(),
            false,
        )
        .await;
        assert_eq!(outcome, GaplessSwapOutcome::Swapped, "precondition");
        let carried = engine
            .gapless_transition_info
            .lock()
            .await
            .as_ref()
            .and_then(|info| info.stream.byte_len);
        engine.consume_gapless_transition().await;

        assert_eq!(carried, Some(22_222_222), "the info lost the answer length");
        assert_eq!(queue_track_codec_and_len(&engine).1, Some(22_222_222));
        assert_eq!(
            queue_track_codec_and_len(&engine).0.as_deref(),
            Some("flac")
        );
    }

    /// S9 characterization — FormatMismatch: a staged decoder whose format does
    /// NOT match the live stream is put BACK in the slot (`prepared` stays true)
    /// for a later retry, no generation bump, no callback.
    #[tokio::test]
    async fn try_gapless_swap_format_mismatch_puts_decoder_back() {
        let mut engine = CustomAudioEngine::new();
        let cb_count = install_callback_counter(&mut engine);

        // Live stream is 44.1k stereo; staged track is 96k stereo — mismatch.
        let current_format = matching_format();
        {
            let mut slot = engine.gapless.lock().await;
            slot.decoder = Some(staged_decoder(
                AudioFormat::new(crate::audio::SampleFormat::F32, 96_000, 2),
                180_000,
                "flac",
            ));
            slot.source = "http://example.test/next-mismatch".to_string();
            slot.prepared = true;
        }
        let gen_before = engine.source_generation();

        let outcome = try_gapless_swap(
            &engine.decoder,
            &engine.renderer,
            &engine.gapless,
            &engine.gapless_transition_info,
            &engine.channels.source_generation,
            &engine.completion_callback,
            &current_format,
            &engine.channels.skip_fade_pending,
            &engine.decode_loop,
            engine.decode_loop.current(),
            false,
        )
        .await;

        assert_eq!(outcome, GaplessSwapOutcome::FormatMismatch);
        assert_eq!(
            engine.source_generation(),
            gen_before,
            "FormatMismatch must not bump the source generation"
        );
        assert_eq!(
            cb_count.load(Ordering::SeqCst),
            0,
            "no callback on FormatMismatch"
        );
        // Decoder put BACK; slot still prepared with its source intact.
        let slot = engine.gapless.lock().await;
        assert!(
            slot.decoder.is_some(),
            "FormatMismatch must put the staged decoder BACK for a later retry"
        );
        assert!(slot.prepared, "FormatMismatch must leave prepared set");
        assert_eq!(slot.source, "http://example.test/next-mismatch");
    }

    /// S9 characterization — CrossfadeActive: when the renderer reports a
    /// crossfade armed (or active), the inline swap stands down and puts the
    /// staged decoder BACK so the renderer's position-based trigger can take it.
    /// No generation bump, no callback.
    #[tokio::test]
    async fn try_gapless_swap_crossfade_active_puts_decoder_back() {
        let mut engine = CustomAudioEngine::new();
        let cb_count = install_callback_counter(&mut engine);

        // Arm the renderer's crossfade via the engine's positive-arm path so
        // `is_crossfade_armed()` returns true. (Mirrors
        // `store_prepared_decoder_arms_crossfade_with_outgoing_track_duration`.)
        engine.crossfade.enabled = true;
        engine.crossfade.duration_ms = 5_000;
        engine.duration = 200_000;
        let mut arming_dec = fresh_decoder();
        arming_dec.set_duration_for_test(180_000);
        engine
            .store_prepared_decoder(
                arming_dec,
                "http://example.test/armer".to_string(),
                None,
                PreparedTransitionDirectives::from_suppress(false),
            )
            .await;
        assert!(
            engine.renderer.lock().is_crossfade_armed(),
            "precondition: renderer crossfade must be armed",
        );

        // Now stage a FORMAT-MATCHING decoder so the ONLY thing standing the swap
        // down is the armed crossfade (not a format mismatch).
        let current_format = matching_format();
        {
            let mut slot = engine.gapless.lock().await;
            slot.decoder = Some(staged_decoder(matching_format(), 200_000, "flac"));
            slot.source = "http://example.test/next-during-crossfade".to_string();
            slot.prepared = true;
        }
        let gen_before = engine.source_generation();

        let outcome = try_gapless_swap(
            &engine.decoder,
            &engine.renderer,
            &engine.gapless,
            &engine.gapless_transition_info,
            &engine.channels.source_generation,
            &engine.completion_callback,
            &current_format,
            &engine.channels.skip_fade_pending,
            &engine.decode_loop,
            engine.decode_loop.current(),
            false,
        )
        .await;

        assert_eq!(outcome, GaplessSwapOutcome::CrossfadeActive);
        assert_eq!(
            engine.source_generation(),
            gen_before,
            "CrossfadeActive must not bump the source generation"
        );
        assert_eq!(
            cb_count.load(Ordering::SeqCst),
            0,
            "no callback on CrossfadeActive"
        );
        let slot = engine.gapless.lock().await;
        assert!(
            slot.decoder.is_some(),
            "CrossfadeActive must put the staged decoder BACK for the renderer trigger"
        );
        assert!(slot.prepared, "CrossfadeActive must leave prepared set");
    }

    /// S9 characterization — prepared-but-decoder-missing (torn slot): the slot
    /// claims `prepared` but holds no decoder. `is_prepared()` requires BOTH the
    /// flag AND the decoder, so it returns false and the function short-circuits
    /// to `NotPrepared` — the `DecoderMissing` arm (the `take()`-returns-`None`
    /// branch) is defensive and unreachable while `is_prepared()` gates entry.
    /// This pins `is_prepared()` as the authoritative gate so a stale `prepared`
    /// flag alone never triggers a phantom swap (no generation bump, no callback),
    /// and that the original inline block's torn-slot semantics survive the
    /// extraction.
    #[tokio::test]
    async fn try_gapless_swap_prepared_but_decoder_missing() {
        let mut engine = CustomAudioEngine::new();
        let cb_count = install_callback_counter(&mut engine);

        // Torn slot: prepared set, but no decoder. `is_prepared()` is false, so
        // the function returns NotPrepared (the prepared+no-decoder combination
        // can't reach the take()-else arm because is_prepared() gates it). This
        // pins that `is_prepared()` is the authoritative gate, so a stale
        // `prepared` flag alone never triggers a phantom swap.
        {
            let mut slot = engine.gapless.lock().await;
            slot.decoder = None;
            slot.source = "http://example.test/torn".to_string();
            slot.prepared = true;
            assert!(
                !slot.is_prepared(),
                "prepared flag alone is not is_prepared()"
            );
        }
        let gen_before = engine.source_generation();

        let outcome = try_gapless_swap(
            &engine.decoder,
            &engine.renderer,
            &engine.gapless,
            &engine.gapless_transition_info,
            &engine.channels.source_generation,
            &engine.completion_callback,
            &matching_format(),
            &engine.channels.skip_fade_pending,
            &engine.decode_loop,
            engine.decode_loop.current(),
            false,
        )
        .await;

        // is_prepared() short-circuits to NotPrepared; the DecoderMissing arm is
        // reachable only if a future edit loosens that gate. Either way, no swap.
        assert_eq!(outcome, GaplessSwapOutcome::NotPrepared);
        assert_eq!(
            engine.source_generation(),
            gen_before,
            "a torn prepared-but-no-decoder slot must not bump the generation"
        );
        assert_eq!(
            cb_count.load(Ordering::SeqCst),
            0,
            "no callback on the torn-slot path"
        );
    }

    /// Characterization (S2): `consume_gapless_transition` performs every
    /// now-playing write (`promote_to_now_playing`) when the in-memory gapless
    /// slot holds an `Some(info)`. This pins each one so a decomposition that
    /// drops a write — especially the most-droppable `live_sample_rate`
    /// store — fails loudly instead of silently regressing gapless metadata
    /// pickup. It also pins the one thing it leaves alone: the prepared slot,
    /// whose URL the swap already took out with its decoder.
    ///
    /// Each field is pre-seeded to a DISTINCT non-default sentinel that differs
    /// from the value the consume writes, so every assertion can genuinely fail.
    /// `next_source` starts as the incoming URL, as the prep left it.
    /// `playing` stays false (fresh-engine default) so the cleared `position`
    /// is read straight from the private field rather than the renderer-gated
    /// `position()` branch.
    #[tokio::test]
    async fn consume_gapless_transition_applies_every_now_playing_write() {
        let mut engine = CustomAudioEngine::new();

        // The info the decode loop staged, with identifiable values.
        let staged_format = AudioFormat::new(crate::audio::SampleFormat::F32, 96_000, 2);
        *engine.gapless_transition_info.lock().await = Some(GaplessTransitionInfo {
            source: "http://example.test/incoming-gapless".to_string(),
            duration: 222_222,
            format: staged_format.clone(),
            stream: StreamFacts {
                delivery: StreamDelivery::Unsized,
                byte_len: None,
                codec: Some("flac-incoming".to_string()),
                offset_secs: 0,
                downmixed: false,
            },
            replay_gain: None,
            generation: engine.source_generation(),
        });

        // Pre-seed every destination to a DIFFERENT sentinel so each of the
        // writes is observable (not masked by an already-equal value).
        engine.source = "http://example.test/STALE-current".to_string();
        engine.duration = 111_111;
        engine.position = 77_777; // must be cleared to 0
        engine.current_format = AudioFormat::new(crate::audio::SampleFormat::S16, 44_100, 2);
        engine.stream.codec = Some("mp3-stale".to_string());
        engine.next_source = "http://example.test/incoming-gapless".to_string();
        engine.next_format = staged_format.clone();
        engine.gapless.lock().await.source = "http://example.test/later-prep".to_string();
        engine.live_sample_rate.store(44_100, Ordering::Relaxed);
        // Keep playing=false so `position` is read from the private field.
        engine.playing = false;

        engine.consume_gapless_transition().await;

        // 1. source <- info.source
        assert_eq!(
            engine.source, "http://example.test/incoming-gapless",
            "source must be replaced with the staged gapless source",
        );
        // 2. duration <- info.duration
        assert_eq!(
            engine.duration, 222_222,
            "duration must be replaced with the staged duration",
        );
        // 2b. delivery <- info.delivery (whether the track can seek)
        assert_eq!(
            engine.stream.delivery,
            StreamDelivery::Unsized,
            "delivery must be replaced with the staged delivery",
        );
        assert!(!engine.seekable(), "a swapped-in live transcode can't seek");
        // 3. position <- 0 (read the private field; engine is not playing)
        assert_eq!(
            engine.position, 0,
            "position must reset to 0 on gapless pickup",
        );
        // 4. current_format <- info.format
        assert_eq!(
            engine.current_format, staged_format,
            "current_format must be replaced with the staged format",
        );
        // 5. the codec <- info.stream.codec
        assert_eq!(
            engine.live_codec(),
            Some("flac-incoming".to_string()),
            "live codec must be replaced with the staged codec",
        );
        // 6. next_source cleared (it named the promoted track)
        assert!(
            engine.next_source.is_empty(),
            "next_source must be cleared on gapless pickup",
        );
        // 7. next_format invalidated (it described the promoted track)
        assert!(
            !engine.next_format.is_valid(),
            "next_format must be cleared on gapless pickup",
        );
        // 8. live_sample_rate <- current_format.sample_rate() (most-droppable)
        assert_eq!(
            engine.live_sample_rate.load(Ordering::Relaxed),
            96_000,
            "live_sample_rate must be stored from the new current_format",
        );
        // The slot is not consume's to touch.
        assert_eq!(
            engine.gapless.lock().await.source,
            "http://example.test/later-prep",
            "consume must leave the prepared slot alone",
        );
    }

    /// Characterization (S2): the `None` path. With an EMPTY
    /// `gapless_transition_info` slot, `consume_gapless_transition` is a no-op —
    /// every engine field it would otherwise overwrite is left untouched. This
    /// pins that the `if let Some(info)` guard genuinely gates every write.
    #[tokio::test]
    async fn consume_gapless_transition_none_path_is_noop() {
        let mut engine = CustomAudioEngine::new();

        // Slot is None by default on a fresh engine; assert that and leave it.
        assert!(
            engine.gapless_transition_info.lock().await.is_none(),
            "precondition: no staged transition",
        );

        // Distinctive pre-state that the no-op must preserve verbatim.
        engine.source = "http://example.test/keep-current".to_string();
        engine.duration = 333_333;
        engine.position = 44_444;
        engine.current_format = AudioFormat::new(crate::audio::SampleFormat::S24, 88_200, 2);
        engine.stream.codec = Some("opus-keep".to_string());
        engine.next_source = "http://example.test/keep-next".to_string();
        engine.gapless.lock().await.source = "http://example.test/keep-slot".to_string();
        engine.live_sample_rate.store(88_200, Ordering::Relaxed);
        engine.playing = false;

        engine.consume_gapless_transition().await;

        assert_eq!(engine.source, "http://example.test/keep-current");
        assert_eq!(engine.duration, 333_333);
        assert_eq!(
            engine.position, 44_444,
            "position must be untouched on the None path"
        );
        assert_eq!(
            engine.current_format,
            AudioFormat::new(crate::audio::SampleFormat::S24, 88_200, 2),
        );
        assert_eq!(engine.live_codec(), Some("opus-keep".to_string()));
        assert_eq!(engine.next_source, "http://example.test/keep-next");
        assert_eq!(
            engine.gapless.lock().await.source,
            "http://example.test/keep-slot",
            "gapless slot source must be untouched on the None path",
        );
        assert_eq!(engine.live_sample_rate.load(Ordering::Relaxed), 88_200);
    }

    // -----------------------------------------------------------------------
    // A gapless swap is retired by whatever supersedes it
    //
    // The decode loop swaps and fires the completion callback; the
    // completion task then waits for the engine lock. A source change or a
    // planned skip that gets the lock first owns the engine, so the info the
    // swap left must not be promoted over it. And a loop superseded before
    // its swap lands must not land it at all.
    // -----------------------------------------------------------------------

    const SWAPPED_URL: &str = "http://example.test/swapped-in";
    const OUTGOING_URL: &str = "http://example.test/outgoing";

    /// Stage `SWAPPED_URL` in the prepared slot, as a gapless prep does.
    async fn stage_swap_target(engine: &CustomAudioEngine) {
        let mut slot = engine.gapless.lock().await;
        slot.decoder = Some(staged_decoder(matching_format(), 222_000, "flac"));
        slot.source = SWAPPED_URL.to_string();
        slot.prepared = true;
    }

    /// An engine on `OUTGOING_URL` whose live decode loop has just swapped
    /// `SWAPPED_URL` in at the outgoing's EOF.
    async fn engine_after_a_gapless_swap() -> CustomAudioEngine {
        let mut engine = CustomAudioEngine::new();
        engine.source = OUTGOING_URL.to_string();
        stage_swap_target(&engine).await;
        let outcome = try_gapless_swap(
            &engine.decoder,
            &engine.renderer,
            &engine.gapless,
            &engine.gapless_transition_info,
            &engine.channels.source_generation,
            &engine.completion_callback,
            &matching_format(),
            &engine.channels.skip_fade_pending,
            &engine.decode_loop,
            engine.decode_loop.current(),
            false,
        )
        .await;
        assert_eq!(outcome, GaplessSwapOutcome::Swapped);
        engine
    }

    /// Run `try_gapless_swap` from the engine's live decode loop on its own
    /// task, as the loop does, over clones of the fields it shares.
    fn spawn_swap_from_live_loop(
        engine: &CustomAudioEngine,
    ) -> tokio::task::JoinHandle<GaplessSwapOutcome> {
        let decoder = engine.decoder.clone();
        let renderer = engine.renderer.clone();
        let gapless = engine.gapless.clone();
        let info = engine.gapless_transition_info.clone();
        let source_generation = engine.channels.source_generation.clone();
        let callback = engine.completion_callback.clone();
        let skip_fade_pending = engine.channels.skip_fade_pending.clone();
        let decode_loop = engine.decode_loop.clone();
        let my_gen = decode_loop.current();
        tokio::spawn(async move {
            try_gapless_swap(
                &decoder,
                &renderer,
                &gapless,
                &info,
                &source_generation,
                &callback,
                &matching_format(),
                &skip_fade_pending,
                &decode_loop,
                my_gen,
                false,
            )
            .await
        })
    }

    /// A station started before the swap's completion task got the engine
    /// lock keeps the engine: the completion must not promote the queue song
    /// the swap took in over it. It did, and the station then read as not
    /// playing (its ICY title, art and scrobbles were gated off) and as
    /// seekable.
    #[tokio::test]
    async fn a_station_started_before_a_gapless_completion_keeps_the_engine() {
        const STATION_URL: &str = "http://radio.example.test/live.mp3";
        let mut engine = engine_after_a_gapless_swap().await;

        engine.load_radio_stream(STATION_URL).await;
        // The completion task's half: `decide_transition` consumes the
        // transition on an engine the station's `play()` left playing.
        engine.consume_gapless_transition().await;

        assert!(
            engine.is_playing_source(STATION_URL),
            "the swapped-in queue song was promoted over the station"
        );
        assert_eq!(
            engine.duration, 0,
            "the station took the swapped-in track's duration"
        );
    }

    /// The other taker: `play()` on an engine that is already playing (a
    /// hard load of the same window, then its `play()`) consumes the
    /// transition too, and must not promote the swap over the loaded track.
    #[tokio::test]
    async fn a_hard_load_before_a_gapless_completion_keeps_its_track() {
        const CLICKED_URL: &str = "http://example.test/clicked";
        let mut engine = engine_after_a_gapless_swap().await;

        engine
            .load_track_with_rg(CLICKED_URL, None, None, None)
            .await;
        engine.force_playing_for_test();
        engine
            .play()
            .await
            .expect("an already-playing engine returns Ok");

        assert_eq!(
            engine.source, CLICKED_URL,
            "the swapped-in track was promoted over the hard load"
        );
    }

    /// A swap's info that reaches the slot after a source change already ran
    /// (the loop wrote it after `set_source` retired the slot) describes a
    /// decoder that change replaced: the taker drops it, consumed, so no
    /// later taker promotes it either.
    #[tokio::test]
    async fn a_transition_older_than_the_last_source_change_is_dropped() {
        const CLICKED_URL: &str = "http://example.test/clicked";
        let mut engine = engine_after_a_gapless_swap().await;
        let late = engine.gapless_transition_info.lock().await.take();

        engine
            .load_track_with_rg(CLICKED_URL, None, None, None)
            .await;
        *engine.gapless_transition_info.lock().await = late;
        engine.consume_gapless_transition().await;

        assert_eq!(
            engine.source, CLICKED_URL,
            "a transition from before the source change was promoted"
        );
        assert!(
            engine.gapless_transition_info.lock().await.is_none(),
            "the stale transition was left for a later taker"
        );
    }

    /// A planned skip moves the source generation but replaces no decoder:
    /// the swapped-in track is what plays until the skip's blend lands, so
    /// its completion still promotes it (the skip blend's clamps read its
    /// duration, not the track before it).
    #[tokio::test]
    async fn a_skip_plan_keeps_the_transition_of_the_playing_decoder() {
        let mut engine = engine_after_a_gapless_swap().await;
        engine.plan_skip_fade().await;
        engine.consume_gapless_transition().await;

        assert_eq!(engine.source, SWAPPED_URL);
        assert_eq!(engine.duration, 222_000);
    }

    /// A user action that moves the source generation while the swap waits
    /// for the primary decoder (a skip plan: it supersedes no decode loop)
    /// stands the swap down. Landing it would bump past the plan's
    /// generation, close the plan's window early and make the skip's own
    /// fire find its generation stale, so the Next was dropped.
    #[tokio::test]
    async fn a_skip_planned_while_a_swap_waits_for_the_decoder_stands_it_down() {
        let mut engine = CustomAudioEngine::new();
        let cb_count = install_callback_counter(&mut engine);
        stage_swap_target(&engine).await;

        let held = engine.decoder.clone().lock_owned().await;
        let swap = spawn_swap_from_live_loop(&engine);
        while engine.gapless.lock().await.is_prepared() {
            tokio::task::yield_now().await;
        }
        engine.plan_skip_fade().await;
        let plan_generation = engine.source_generation();
        drop(held);
        let outcome = swap.await.expect("the swap task");

        assert_eq!(outcome, GaplessSwapOutcome::Superseded);
        assert_eq!(
            engine.source_generation(),
            plan_generation,
            "the swap bumped past the skip plan's generation"
        );
        assert!(
            engine.skip_fade_window_pending(),
            "the skip plan's window closed early"
        );
        assert_eq!(cb_count.load(Ordering::SeqCst), 0, "no completion callback");
        assert!(engine.gapless_transition_info.lock().await.is_none());
        assert_eq!(
            engine.decoder.lock().await.duration(),
            0,
            "the primary decoder was replaced"
        );
    }

    /// A decode loop superseded during the awaits before its swap (a seek, a
    /// source change, a finalize) must not land it: the decoder belongs to
    /// whatever superseded the loop. Nothing is installed, bumped or
    /// reported, and the prepared track stays for the live loop.
    #[tokio::test]
    async fn a_superseded_decode_loop_never_lands_a_gapless_swap() {
        let mut engine = CustomAudioEngine::new();
        let cb_count = install_callback_counter(&mut engine);
        stage_swap_target(&engine).await;
        let stale_loop = engine.decode_loop.current();
        engine.decode_loop.supersede();
        let gen_before = engine.source_generation();

        let outcome = try_gapless_swap(
            &engine.decoder,
            &engine.renderer,
            &engine.gapless,
            &engine.gapless_transition_info,
            &engine.channels.source_generation,
            &engine.completion_callback,
            &matching_format(),
            &engine.channels.skip_fade_pending,
            &engine.decode_loop,
            stale_loop,
            false,
        )
        .await;

        assert_eq!(outcome, GaplessSwapOutcome::Superseded);
        assert!(
            engine.gapless.lock().await.is_prepared(),
            "the prepared track must stay for the live loop"
        );
        assert_eq!(
            engine.source_generation(),
            gen_before,
            "a superseded loop moved the live source generation"
        );
        assert_eq!(cb_count.load(Ordering::SeqCst), 0, "no completion callback");
        assert!(engine.gapless_transition_info.lock().await.is_none());
        assert_eq!(
            engine.decoder.lock().await.duration(),
            0,
            "the primary decoder was replaced"
        );
    }

    /// The loop can also be superseded after it took the prepared track,
    /// while it waits for the primary decoder (a seek holds it). It must
    /// still stand down there; the track is dropped rather than put back,
    /// since a stop may have cleared the slot meanwhile.
    #[tokio::test]
    async fn a_loop_superseded_while_its_swap_waits_for_the_decoder_stands_down() {
        let mut engine = CustomAudioEngine::new();
        let cb_count = install_callback_counter(&mut engine);
        stage_swap_target(&engine).await;
        let gen_before = engine.source_generation();

        let held = engine.decoder.clone().lock_owned().await;
        let swap = spawn_swap_from_live_loop(&engine);
        // Wait for the swap to take the track and block on the decoder.
        while engine.gapless.lock().await.is_prepared() {
            tokio::task::yield_now().await;
        }
        engine.decode_loop.supersede();
        drop(held);
        let outcome = swap.await.expect("the swap task");

        assert_eq!(outcome, GaplessSwapOutcome::Superseded);
        assert_eq!(
            engine.source_generation(),
            gen_before,
            "a superseded loop moved the live source generation"
        );
        assert_eq!(cb_count.load(Ordering::SeqCst), 0, "no completion callback");
        assert!(engine.gapless_transition_info.lock().await.is_none());
        assert_eq!(
            engine.decoder.lock().await.duration(),
            0,
            "the primary decoder was replaced"
        );
        assert!(
            engine.gapless.lock().await.decoder.is_none(),
            "the taken track must not be put back"
        );
    }

    // -----------------------------------------------------------------------
    // A prepared track plays at its own ReplayGain
    //
    // The prepared slot carries the track's ReplayGain beside its decoder.
    // Every path that promotes the prepared track has to apply THOSE tags;
    // the renderer's `pending_replay_gain` still holds the last track loaded
    // by hand.
    // -----------------------------------------------------------------------

    const PREPARED_URL: &str = "http://example.test/prepared";

    /// An engine playing a 44.1 kHz track whose stream was built at
    /// `outgoing_rg`, in ReplayGain Track mode, on a device-less output so
    /// `load_prepared_track` can build real streams. Keep the returned mixer
    /// source alive for the test.
    fn engine_playing_at(
        outgoing_rg: crate::types::song::ReplayGain,
    ) -> (CustomAudioEngine, rodio::mixer::MixerSource) {
        let mut engine = CustomAudioEngine::new();
        let mixer = {
            let mut renderer = engine.renderer.lock();
            let mixer = renderer.install_detached_output_for_test();
            renderer.set_volume_normalization(
                crate::types::player_settings::VolumeNormalizationMode::ReplayGainTrack,
                1.0,
                0.0,
                0.0,
                false,
                false,
            );
            renderer.set_pending_replay_gain(Some(outgoing_rg));
            renderer
                .init(&matching_format(), false, None)
                .expect("the outgoing stream builds");
            mixer
        };
        engine.current_format = matching_format();
        engine.source = "http://example.test/outgoing".to_string();
        (engine, mixer)
    }

    /// Stage the next track the way the controller's gapless prep does.
    async fn prepare_next(
        engine: &mut CustomAudioEngine,
        format: AudioFormat,
        replay_gain: crate::types::song::ReplayGain,
    ) {
        engine
            .store_prepared_decoder(
                staged_decoder(format, 200_000, "flac"),
                PREPARED_URL.to_string(),
                Some(replay_gain),
                PreparedTransitionDirectives::default(),
            )
            .await;
    }

    /// A 44.1 kHz → 48 kHz auto-advance can't reuse the stream, so
    /// `load_prepared_track` builds a new one. It must build it from the
    /// incoming track's tags, not the last hand-loaded track's.
    #[tokio::test]
    async fn load_prepared_track_builds_a_cross_rate_track_at_its_own_replay_gain() {
        let (mut engine, _mixer) = engine_playing_at(rg(-3.0));
        prepare_next(
            &mut engine,
            AudioFormat::new(crate::audio::SampleFormat::F32, 48_000, 2),
            rg(-9.0),
        )
        .await;

        engine
            .load_prepared_track()
            .await
            .expect("the prepared track loads");

        let renderer = engine.renderer.lock();
        assert_eq!(
            renderer.current_replay_gain_for_test(),
            Some(rg(-9.0)),
            "the 48 kHz stream must be built at the incoming track's ReplayGain"
        );
        assert_eq!(
            renderer.pending_replay_gain_for_test(),
            Some(rg(-9.0)),
            "a seek or Stop-then-Play must rebuild it at the same tags"
        );
    }

    /// The end-of-track load of the prepared track records its answer length
    /// beside its delivery, so the UI judges the new track by its own stream.
    #[tokio::test]
    async fn load_prepared_track_records_the_tracks_answer_length() {
        let (mut engine, _mixer) = engine_playing_at(rg(-3.0));
        engine.stream.byte_len = Some(1_111);
        let mut next = staged_decoder(matching_format(), 200_000, "flac");
        next.set_byte_len_for_test(Some(33_333_333));
        engine
            .store_prepared_decoder(
                next,
                PREPARED_URL.to_string(),
                None,
                PreparedTransitionDirectives::default(),
            )
            .await;

        engine
            .load_prepared_track()
            .await
            .expect("the prepared track loads");

        assert_eq!(queue_track_codec_and_len(&engine).1, Some(33_333_333));
        assert_eq!(
            queue_track_codec_and_len(&engine).0.as_deref(),
            Some("flac")
        );
    }

    /// Linear factor for `db` decibels (what the stream applies for a gain tag).
    fn db(db: f32) -> f32 {
        10f32.powf(db / 20.0)
    }

    /// A same-format track with a different Track-mode gain keeps the
    /// outgoing's stream (a gapless join): the stream switches to the new
    /// gain from the track's first sample instead of being rebuilt.
    #[tokio::test]
    async fn load_prepared_track_switches_a_track_mode_gain_on_the_same_stream() {
        let (mut engine, _mixer) = engine_playing_at(rg(-3.0));
        let outgoing = engine
            .renderer
            .lock()
            .primary_stream_handle_for_test()
            .expect("precondition: the outgoing stream exists");
        prepare_next(&mut engine, matching_format(), rg(-9.0)).await;

        engine
            .load_prepared_track()
            .await
            .expect("the prepared track loads");

        assert!(
            !outgoing.stopped.load(Ordering::Acquire),
            "a gain change must not cost the gapless stream"
        );
        let renderer = engine.renderer.lock();
        let gain = renderer.primary_write_gain_for_test().expect("a stream");
        assert!(
            (gain - db(-9.0)).abs() < 1e-6,
            "the incoming track's gain, got {gain}"
        );
        assert_eq!(renderer.current_replay_gain_for_test(), Some(rg(-9.0)));
    }

    /// Album mode: a same-format track from another album plays at that
    /// album's gain on the same stream. Album mode used to reuse the stream
    /// at the previous album's gain.
    #[tokio::test]
    async fn load_prepared_track_plays_another_album_at_its_gain_in_album_mode() {
        let album = |gain: f64| crate::types::song::ReplayGain {
            album_gain: Some(gain),
            ..rg(-3.0)
        };
        let (mut engine, _mixer) = engine_playing_at(album(-6.0));
        engine.renderer.lock().set_volume_normalization(
            crate::types::player_settings::VolumeNormalizationMode::ReplayGainAlbum,
            1.0,
            0.0,
            0.0,
            false,
            false,
        );
        let outgoing = engine
            .renderer
            .lock()
            .primary_stream_handle_for_test()
            .expect("precondition: the outgoing stream exists");
        prepare_next(&mut engine, matching_format(), album(-11.0)).await;

        engine
            .load_prepared_track()
            .await
            .expect("the prepared track loads");

        assert!(
            !outgoing.stopped.load(Ordering::Acquire),
            "an album change must not cost the gapless stream"
        );
        let gain = engine
            .renderer
            .lock()
            .primary_write_gain_for_test()
            .expect("a stream");
        assert!(
            (gain - db(-11.0)).abs() < 1e-6,
            "the new album's gain, got {gain}"
        );
    }

    /// Same format and same Track-mode gain: the prepared track keeps the
    /// outgoing's stream (a gapless join) and takes over the bookkeeping, so
    /// the next swap verdict and a later seek read the playing track's tags.
    #[tokio::test]
    async fn load_prepared_track_keeps_the_stream_when_the_gain_matches() {
        let (mut engine, _mixer) = engine_playing_at(rg(-3.0));
        let outgoing = engine
            .renderer
            .lock()
            .primary_stream_handle_for_test()
            .expect("precondition: the outgoing stream exists");
        let incoming = crate::types::song::ReplayGain {
            album_gain: Some(-5.0),
            ..rg(-3.0)
        };
        prepare_next(&mut engine, matching_format(), incoming.clone()).await;

        engine
            .load_prepared_track()
            .await
            .expect("the prepared track loads");

        assert!(
            !outgoing.stopped.load(Ordering::Acquire),
            "an equal Track-mode gain must keep the gapless stream"
        );
        assert_eq!(
            engine.renderer.lock().current_replay_gain_for_test(),
            Some(incoming),
            "the reused stream's bookkeeping must name the incoming track's tags"
        );
    }

    /// The inline swap keeps the stream across a Track-mode gain change and
    /// switches the stream to the swapped-in track's gain at the join.
    #[tokio::test]
    async fn try_gapless_swap_switches_the_gain_on_the_same_stream() {
        let (mut engine, _mixer) = engine_playing_at(rg(-3.0));
        prepare_next(&mut engine, matching_format(), rg(-9.0)).await;

        let outcome = try_gapless_swap(
            &engine.decoder,
            &engine.renderer,
            &engine.gapless,
            &engine.gapless_transition_info,
            &engine.channels.source_generation,
            &engine.completion_callback,
            &matching_format(),
            &engine.channels.skip_fade_pending,
            &engine.decode_loop,
            engine.decode_loop.current(),
            false,
        )
        .await;

        assert_eq!(outcome, GaplessSwapOutcome::Swapped);
        let gain = engine
            .renderer
            .lock()
            .primary_write_gain_for_test()
            .expect("a stream");
        assert!((gain - db(-9.0)).abs() < 1e-6, "got {gain}");
    }

    /// Stop then Play after a gapless join into a track with another gain
    /// rebuilds the stream from `pending_replay_gain`, so the engine's
    /// pickup of the join must restage the swapped-in track's tags there.
    /// The swap itself leaves `pending` alone (a superseded decode loop could
    /// otherwise clobber a newer hard load's tags); the pickup runs under the
    /// engine lock.
    #[tokio::test]
    async fn stop_then_play_after_a_gapless_join_keeps_the_joined_tracks_gain() {
        let (mut engine, _mixer) = engine_playing_at(rg(-3.0));
        prepare_next(&mut engine, matching_format(), rg(-9.0)).await;
        let outcome = try_gapless_swap(
            &engine.decoder,
            &engine.renderer,
            &engine.gapless,
            &engine.gapless_transition_info,
            &engine.channels.source_generation,
            &engine.completion_callback,
            &matching_format(),
            &engine.channels.skip_fade_pending,
            &engine.decode_loop,
            engine.decode_loop.current(),
            false,
        )
        .await;
        assert_eq!(outcome, GaplessSwapOutcome::Swapped);
        engine.consume_gapless_transition().await;

        let gain = {
            let mut renderer = engine.renderer.lock();
            renderer.stop();
            renderer
                .init(&matching_format(), false, None)
                .expect("Play rebuilds the stream");
            renderer.primary_write_gain_for_test().expect("a stream")
        };
        assert!(
            (gain - db(-9.0)).abs() < 1e-6,
            "the joined track's gain, got {gain}"
        );
    }

    /// A stream can't switch AGC on mid-stream: an untagged track that
    /// falls back to AGC goes back in the slot for `load_prepared_track` to
    /// build a stream of its own.
    #[tokio::test]
    async fn try_gapless_swap_gives_an_agc_change_its_own_stream() {
        let (mut engine, _mixer) = engine_playing_at(rg(-3.0));
        engine.renderer.lock().set_volume_normalization(
            crate::types::player_settings::VolumeNormalizationMode::ReplayGainTrack,
            1.0,
            0.0,
            0.0,
            true,
            false,
        );
        prepare_next(
            &mut engine,
            matching_format(),
            crate::types::song::ReplayGain::default(),
        )
        .await;

        let outcome = try_gapless_swap(
            &engine.decoder,
            &engine.renderer,
            &engine.gapless,
            &engine.gapless_transition_info,
            &engine.channels.source_generation,
            &engine.completion_callback,
            &matching_format(),
            &engine.channels.skip_fade_pending,
            &engine.decode_loop,
            engine.decode_loop.current(),
            false,
        )
        .await;

        assert_eq!(outcome, GaplessSwapOutcome::NeedsOwnStream);
        let slot = engine.gapless.lock().await;
        assert!(
            slot.is_prepared(),
            "the refused track goes back in the slot"
        );
        assert_eq!(slot.source, PREPARED_URL);
    }

    /// The inline swap takes the swapped-in track's tags from the slot, where
    /// they ride with its decoder. The renderer's staged copy can be gone (a
    /// mid-fade cancel drops it while the slot keeps the prep).
    #[tokio::test]
    async fn try_gapless_swap_adopts_the_slot_replay_gain() {
        let mut engine = CustomAudioEngine::new();
        prepare_next(&mut engine, matching_format(), rg(-9.0)).await;
        engine
            .renderer
            .lock()
            .set_pending_crossfade_replay_gain(None);

        let outcome = try_gapless_swap(
            &engine.decoder,
            &engine.renderer,
            &engine.gapless,
            &engine.gapless_transition_info,
            &engine.channels.source_generation,
            &engine.completion_callback,
            &matching_format(),
            &engine.channels.skip_fade_pending,
            &engine.decode_loop,
            engine.decode_loop.current(),
            false,
        )
        .await;

        assert_eq!(outcome, GaplessSwapOutcome::Swapped);
        assert_eq!(
            engine.renderer.lock().current_replay_gain_for_test(),
            Some(rg(-9.0)),
            "the swapped-in track's bookkeeping must carry its own tags"
        );
    }

    /// A queue song the server transcodes on the fly arrives with no length.
    /// At its end the decode loop must signal EOF so the queue moves on. It
    /// used to take the stream for a radio station and reconnect, which
    /// re-requested the song and played it again from the start.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_live_transcode_ends_at_eof_instead_of_reconnecting() {
        use crate::audio::decoder::tests::spawn_live_transcode;

        let (url, requests) = spawn_live_transcode(Some("0.261")).await;
        let mut engine = CustomAudioEngine::new();
        let _mixer = engine.renderer.lock().install_detached_output_for_test();
        engine.load_track_with_rg(&url, None, Some(261), None).await;
        engine.play().await.expect("the transcode plays");
        let opened = requests.load(Ordering::SeqCst);

        // The body is shorter than the decode cushion, so the loop reaches
        // the end without anything draining the ring.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while !engine.channels.decoder_eof.load(Ordering::Acquire)
            && std::time::Instant::now() < deadline
        {
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        let ended = engine.channels.decoder_eof.load(Ordering::Acquire);
        // A reconnect's first attempt comes after a 2 s backoff.
        tokio::time::sleep(std::time::Duration::from_millis(2_500)).await;
        let requested_again = requests.load(Ordering::SeqCst) > opened;
        engine.stop().await;

        assert!(ended, "the decode loop never signalled the transcode's end");
        assert!(
            !requested_again,
            "the decode loop re-requested the track at its end (a radio reconnect)"
        );
    }

    /// An engine playing the fake live transcode on a device-less output.
    /// Its URL asks for no transcode (the server transcodes on its own, as a
    /// player-row setting makes it do), so nokkvi can't seek it by reopening,
    /// even though the server honours `timeOffset`. Returns the engine, the
    /// server's request counter and the mixer source (keep it alive for the
    /// test).
    async fn engine_playing_a_live_transcode() -> (
        CustomAudioEngine,
        Arc<std::sync::atomic::AtomicUsize>,
        rodio::mixer::MixerSource,
    ) {
        use crate::audio::decoder::tests::spawn_live_transcode;

        let (url, requests) = spawn_live_transcode(Some("200")).await;
        let mut engine = CustomAudioEngine::new();
        engine.set_transcode_offset_supported(true);
        let mixer = engine.renderer.lock().install_detached_output_for_test();
        engine
            .load_track_with_rg(&url, None, Some(200_000), None)
            .await;
        engine.play().await.expect("the transcode plays");
        (engine, requests, mixer)
    }

    /// A live transcode nokkvi did not ask for can only be read from its
    /// start (reopening it at an offset would ask for a transcode the
    /// settings never asked for), so a seek is refused: playback is left
    /// untouched (the decode loop keeps running, nothing is re-requested)
    /// and the engine reports the track unseekable.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_seek_on_a_live_transcode_is_refused() {
        let (mut engine, requests, _mixer) = engine_playing_a_live_transcode().await;
        let generation = engine.decode_loop.current();
        let opened = requests.load(Ordering::SeqCst);

        assert!(!engine.seekable(), "a live transcode must read unseekable");
        assert!(engine.is_live_transcode());
        let outcome = engine.seek(60_000).await;
        let loop_kept = engine.decode_loop.current() == generation;
        let requested = requests.load(Ordering::SeqCst) > opened;
        engine.stop().await;

        assert_eq!(outcome, SeekOutcome::Settled);
        assert!(loop_kept, "the refused seek tore down the decode loop");
        assert!(!requested, "the refused seek re-requested the track");
    }

    /// Stop then Play of a live transcode starts it again from the top: the
    /// track is opened again (a seek to 0 can't work on it), so the audio
    /// matches the clock that restarts at 0.
    #[tokio::test(flavor = "multi_thread")]
    async fn replaying_a_live_transcode_opens_it_again() {
        let (mut engine, requests, _mixer) = engine_playing_a_live_transcode().await;
        // Let the decode loop read the short body to its end.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while !engine.channels.decoder_eof.load(Ordering::Acquire)
            && std::time::Instant::now() < deadline
        {
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        engine.stop().await;
        let opened = requests.load(Ordering::SeqCst);

        let played = engine.play().await;
        let reopened = requests.load(Ordering::SeqCst) > opened;
        engine.stop().await;

        assert!(played.is_ok(), "the replay failed: {played:?}");
        assert!(reopened, "the replay did not open the track again");
    }

    /// A resume offset (a pulled queue's saved position) can't be honoured on
    /// a live transcode nokkvi did not ask for without reading through to it
    /// under the engine lock: the track starts at 0 instead, and the clock
    /// says so.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_live_transcode_ignores_a_start_offset() {
        use crate::audio::decoder::tests::spawn_live_transcode;

        let (url, _requests) = spawn_live_transcode(Some("200")).await;
        let mut engine = CustomAudioEngine::new();
        engine.set_transcode_offset_supported(true);
        let _mixer = engine.renderer.lock().install_detached_output_for_test();
        engine
            .load_track_with_rg(&url, None, Some(200_000), None)
            .await;
        engine.set_pending_start_ms(100);
        engine.play().await.expect("the transcode plays");
        let position = engine.position;
        engine.stop().await;

        assert_eq!(
            position, 0,
            "the start offset was applied to a live transcode"
        );
    }

    /// A hard load records the answer length with the delivery when the
    /// track opens; a new source has none until it opens.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_played_file_reports_its_answer_length_for_the_queue_track() {
        use crate::audio::decoder::tests::{SIZED_FILE, spawn_sized_file};

        let (url, _requests) = spawn_sized_file().await;
        let mut engine = CustomAudioEngine::new();
        let _mixer = engine.renderer.lock().install_detached_output_for_test();
        engine.load_track_with_rg(&url, None, None, None).await;
        engine.play().await.expect("the file plays");
        let played = queue_track_codec_and_len(&engine);
        engine
            .load_track_with_rg("http://example.test/next", None, None, None)
            .await;
        let staged = queue_track_codec_and_len(&engine).1;
        engine.stop().await;

        assert_eq!(
            played,
            (Some("mp3".to_string()), Some(SIZED_FILE.len() as u64))
        );
        assert_eq!(staged, None, "a new source has no length until it opens");
    }

    /// Stop then Play of a track whose first open had no length reopens it,
    /// and the reopened answer can differ: a transcode the server finished
    /// caching meanwhile comes back sized. The replay records that answer's
    /// length, so the UI judges the stream that now plays.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_replay_records_the_reopened_answers_length() {
        use crate::audio::decoder::tests::{SIZED_FILE, spawn_sized_file};

        let (url, _requests) = spawn_sized_file().await;
        let mut engine = CustomAudioEngine::new();
        let _mixer = engine.renderer.lock().install_detached_output_for_test();
        engine.load_track_with_rg(&url, None, None, None).await;
        engine.play().await.expect("the track plays");
        engine.stop().await;
        // As if the first open had been the live transcode.
        engine
            .decoder
            .lock()
            .await
            .set_delivery_for_test(StreamDelivery::Unsized);
        engine.stream.delivery = StreamDelivery::Unsized;
        engine.stream.byte_len = None;

        let replayed = engine.play().await;
        let reported = queue_track_codec_and_len(&engine).1;
        engine.stop().await;

        assert!(replayed.is_ok(), "the replay failed: {replayed:?}");
        assert_eq!(reported, Some(SIZED_FILE.len() as u64));
    }

    /// A live transcode has no answer length to report.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_played_live_transcode_reports_no_answer_length() {
        let (mut engine, _requests, _mixer) = engine_playing_a_live_transcode().await;
        let reported = queue_track_codec_and_len(&engine);
        engine.stop().await;

        assert_eq!(reported, (Some("mp3".to_string()), None));
    }

    /// A station whose server sends no length and no ICY headers answers
    /// exactly like a live transcode. Loaded as a station it must still be
    /// a live stream, so the decode loop reconnects it when it drops.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_station_without_icy_headers_loads_as_a_live_stream() {
        use crate::audio::decoder::tests::spawn_live_transcode;

        let (url, _requests) = spawn_live_transcode(None).await;
        let mut engine = CustomAudioEngine::new();
        engine.load_radio_stream(&url).await;

        let mut decoder = engine.decoder.lock().await;
        decoder.init(&url).await.expect("the station opens");
        assert!(
            decoder.is_infinite_stream(),
            "a station loaded through load_radio_stream was read as a finite track"
        );
    }

    /// A station stays silent until five seconds of it are buffered, even
    /// when Play has already started the output, and then sounds.
    #[tokio::test]
    async fn a_station_sounds_once_five_seconds_are_buffered() {
        // 48 kHz stereo.
        const RATE: u32 = 96_000;
        let target = samples_for_duration(RATE, RADIO_JITTER_PREBUFFER_MS);
        let renderer = PlMutex::new(AudioRenderer::new());
        let (_source, handle) = renderer.lock().force_primary_stream_for_test(target - 2);
        let not_paused = AtomicBool::new(false);
        let mut filled = false;

        radio_jitter_prebuffer_step(&renderer, RATE, true, &not_paused, &mut filled);
        assert!(handle.paused.load(Ordering::Acquire), "one frame short");
        assert!(!filled);

        renderer.lock().write_samples(&[0.0, 0.0]);
        radio_jitter_prebuffer_step(&renderer, RATE, true, &not_paused, &mut filled);
        assert!(!handle.paused.load(Ordering::Acquire), "it sounds");
        assert!(filled);
    }

    /// A station that drops its listener and is reached again fills its five
    /// seconds once more before it sounds; without them it drops out at every
    /// late packet. The first connection carries over seven seconds, the second
    /// under two, so the output stays paused on those.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_station_that_comes_back_fills_its_buffer_again() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        // Close to a second of sound each.
        let audio = |times| crate::audio::decoder::tests::transcode_body().repeat(times);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/live.mp3", listener.local_addr().unwrap());
        let connections = Arc::new(AtomicU32::new(0));
        let served = connections.clone();
        // Later answers wait until the first one has been played out.
        let played_out = tokio_util::sync::CancellationToken::new();
        let go = played_out.clone();
        tokio::spawn(async move {
            while let Ok((mut socket, _)) = listener.accept().await {
                let first = served.fetch_add(1, Ordering::SeqCst) == 0;
                let go = go.clone();
                tokio::spawn(async move {
                    let _ = socket.read(&mut [0u8; 2048]).await;
                    let headers = "HTTP/1.1 200 OK\r\nContent-Type: audio/mpeg\r\n\
                                   icy-name: X\r\nConnection: close\r\n\r\n";
                    let _ = socket.write_all(headers.as_bytes()).await;
                    if first {
                        let _ = socket.write_all(&audio(8)).await;
                    } else {
                        go.cancelled().await;
                        let _ = socket.write_all(&audio(2)).await;
                        // Stalled: the station keeps its listener.
                        tokio::time::sleep(std::time::Duration::from_secs(60)).await;
                    }
                });
            }
        });
        // Wired to itself as the app's engine is: the renderer then knows a
        // station from a song, whose dry ring it would pause by itself.
        let wired = Arc::new(tokio::sync::Mutex::new(CustomAudioEngine::new()));
        let mut engine = wired.lock().await;
        engine.set_engine_reference(Arc::downgrade(&wired));
        let mut mixer = engine.renderer.lock().install_detached_output_for_test();
        engine.load_radio_stream(&url).await;
        engine.play().await.expect("the station plays");
        let handle = engine
            .renderer
            .lock()
            .primary_stream_handle_for_test()
            .expect("a stream");
        let is_paused = || handle.paused.load(Ordering::Acquire);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);

        // Play the first connection out; its end is reconnected after 2 s.
        while connections.load(Ordering::SeqCst) < 2 || engine.renderer.lock().buffer_count() > 0 {
            assert!(std::time::Instant::now() < deadline, "it reconnects");
            play_out(&mut mixer, 200);
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
        assert!(!is_paused(), "the first connection sounded");
        played_out.cancel();
        while !is_paused() && std::time::Instant::now() < deadline {
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
        let paused = is_paused();
        engine.stop().await;
        assert!(paused, "two seconds are not enough to sound again");
    }

    /// A user who leaves a dropped station while the reconnect sleeps owns
    /// the engine from then on. When the backoff ends, the old loop must
    /// not reconnect the old station: it would stream it in the background
    /// and write its titles into the ICY slot the new station reads.
    #[tokio::test(flavor = "multi_thread")]
    async fn radio_reconnect_stands_down_when_superseded_during_backoff() {
        use crate::audio::decoder::tests::{AfterAudio, spawn_slow_start_station};

        let url = spawn_slow_start_station(AfterAudio::Stall).await;
        let decoder = tokio::sync::Mutex::new(AudioDecoder::default());
        {
            let mut dec = decoder.lock().await;
            dec.init(&url).await.expect("the station opens");
            // The connection dropped.
            dec.set_eof_for_test(true);
        }
        let decode_gen = DecodeLoopHandle::new();
        let my_gen = decode_gen.current();

        let guard = decoder.lock().await;
        let output_format = AudioFormat::invalid();
        let (outcome, ()) = tokio::join!(
            radio_reconnect_loop(
                &decoder,
                guard,
                &decode_gen,
                my_gen,
                STATION_RECONNECT_WAITS,
                &url,
                &output_format,
            ),
            async {
                // The user switches stations during the first backoff sleep.
                tokio::time::sleep(std::time::Duration::from_millis(300)).await;
                decode_gen.supersede();
            }
        );

        assert_eq!(outcome, RadioReconnectOutcome::Superseded);
        assert!(
            decoder.lock().await.is_eof(),
            "the superseded loop must not reopen the old station"
        );
    }

    /// A station can come back in another format (its relay fell over to a
    /// mono 48 kHz one). The output still runs in the first one, so the new
    /// stream is handed over in that: at its own speed, on both channels.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_reconnected_station_keeps_the_format_the_output_runs_in() {
        use crate::audio::decoder::tests::{
            LEFT_TONE_44K, MONO_TONE_48K, spawn_ogg_station, stereo_to_eof, tone_at,
        };

        let url = spawn_ogg_station(vec![LEFT_TONE_44K.to_vec(), MONO_TONE_48K.to_vec()]).await;
        let decoder = tokio::sync::Mutex::new(AudioDecoder::default());
        let mut guard = decoder.lock().await;
        guard.set_source_kind(SourceKind::Station);
        guard.init(&url).await.expect("the station opens");
        let running_in = guard.format().clone();
        stereo_to_eof(&mut guard);
        let decode_gen = DecodeLoopHandle::new();

        let outcome = radio_reconnect_loop(
            &decoder,
            guard,
            &decode_gen,
            decode_gen.current(),
            STATION_RECONNECT_WAITS,
            &url,
            &AudioFormat::invalid(),
        )
        .await;

        assert_eq!(outcome, RadioReconnectOutcome::Reconnected);
        let mut decoder = decoder.lock().await;
        assert_eq!(decoder.format(), &running_in);
        let (left, right) = stereo_to_eof(&mut decoder);
        let heard_ms = left.len() * 10 / 441;
        assert!((950..=1_050).contains(&heard_ms), "heard {heard_ms} ms");
        for channel in [&left, &right] {
            let (pitch, _) = tone_at(channel, 200);
            assert!((430..=450).contains(&pitch), "{pitch} Hz");
        }
    }

    /// A station that never comes back is given up on after the documented
    /// schedule: five attempts, 2 + 4 + 8 + 16 + 16 s of backoff. A path that
    /// does not exist fails every re-init at once without a socket, so the paused
    /// clock runs the 46 s in no real time.
    #[tokio::test(start_paused = true)]
    async fn radio_reconnect_gives_up_after_its_backoff_schedule() {
        let dir = tempfile::TempDir::new().unwrap();
        let url = dir.path().join("gone.mp3").to_string_lossy().into_owned();
        let decoder = tokio::sync::Mutex::new(AudioDecoder::default());
        let decode_gen = DecodeLoopHandle::new();
        let my_gen = decode_gen.current();

        let started = tokio::time::Instant::now();
        let guard = decoder.lock().await;
        let outcome = radio_reconnect_loop(
            &decoder,
            guard,
            &decode_gen,
            my_gen,
            STATION_RECONNECT_WAITS,
            &url,
            &AudioFormat::invalid(),
        )
        .await;

        assert_eq!(outcome, RadioReconnectOutcome::GaveUp);
        assert_eq!(
            started.elapsed(),
            std::time::Duration::from_secs(2 + 4 + 8 + 16 + 16)
        );
    }

    /// An engine playing a station that hangs up after a second of sound and
    /// is gone from then on, with short waits before the attempts to reach it
    /// again. The counter is of the tracks that ended; keep the mixer alive.
    async fn engine_on_a_station_that_dies() -> (
        Arc<tokio::sync::Mutex<CustomAudioEngine>>,
        Arc<AtomicU32>,
        rodio::mixer::MixerSource,
    ) {
        use crate::audio::decoder::tests::LEFT_TONE_44K;
        // An empty body can't be opened, as no answer at all.
        engine_on_a_station(vec![LEFT_TONE_44K.to_vec(), Vec::new()]).await
    }

    /// [`engine_on_a_station_that_dies`] with what each connection gets, the
    /// last one's for all that follow.
    async fn engine_on_a_station(
        bodies: Vec<Vec<u8>>,
    ) -> (
        Arc<tokio::sync::Mutex<CustomAudioEngine>>,
        Arc<AtomicU32>,
        rodio::mixer::MixerSource,
    ) {
        use crate::audio::decoder::tests::spawn_ogg_station;

        const WAITS: [std::time::Duration; 3] = [std::time::Duration::from_millis(150); 3];
        let url = spawn_ogg_station(bodies).await;
        let engine = Arc::new(tokio::sync::Mutex::new(CustomAudioEngine::new()));
        let ended = Arc::new(AtomicU32::new(0));
        let mixer = {
            let mut e = engine.lock().await;
            let mixer = e.renderer.lock().install_detached_output_for_test();
            e.set_engine_reference(Arc::downgrade(&engine));
            e.station_reconnect_waits = &WAITS;
            let counter = ended.clone();
            e.set_completion_callback(move |_| {
                counter.fetch_add(1, Ordering::SeqCst);
            });
            e.load_radio_stream(&url).await;
            e.play().await.expect("the station plays");
            mixer
        };
        (engine, ended, mixer)
    }

    /// Whether `engine` stops by itself within a few seconds.
    async fn stops_by_itself(engine: &tokio::sync::Mutex<CustomAudioEngine>) -> bool {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while std::time::Instant::now() < deadline {
            {
                let engine = engine.lock().await;
                if !engine.playing() && !engine.immediate_paused() {
                    return true;
                }
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        false
    }

    /// A station given up on went on "playing" for good: its end was taken
    /// for a gap in a stream. The engine stops and leaves word, and no track
    /// has ended, or the queue would play its next song.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_station_given_up_on_stops_and_ends_no_track() {
        let (engine, ended, _mixer) = engine_on_a_station_that_dies().await;

        let stopped = stops_by_itself(&engine).await;
        // A completion would come from a task of its own.
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        let mut engine = engine.lock().await;
        let told = [engine.take_station_lost(), engine.take_station_lost()];
        engine.stop().await;

        assert!(stopped, "still playing a dead station");
        assert_eq!(told, [true, false], "said once");
        assert_eq!(ended.load(Ordering::SeqCst), 0, "no track ended");
    }

    /// Whether the decoder of `engine` is open (or closed) within a few seconds.
    async fn decoder_gets(engine: &tokio::sync::Mutex<CustomAudioEngine>, open: bool) -> bool {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        let decoder = engine.lock().await.decoder.clone();
        while decoder.lock().await.is_initialized() != open {
            if std::time::Instant::now() > deadline {
                return false;
            }
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
        true
    }

    /// The output's paused state once five seconds of a station are in the ring,
    /// or `None` if they don't arrive.
    async fn paused_once_filled(engine: &tokio::sync::Mutex<CustomAudioEngine>) -> Option<bool> {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        let renderer = engine.lock().await.renderer.clone();
        let target = samples_for_duration(88_200, RADIO_JITTER_PREBUFFER_MS);
        while renderer.lock().buffer_count() < target {
            if std::time::Instant::now() > deadline {
                return None;
            }
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
        // The step that starts a filled station follows the write.
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        let paused = renderer.lock().is_paused();
        Some(paused)
    }

    /// A station paused while its first seconds fill up stays silent once they
    /// are there, and sounds at the next Play.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_station_paused_while_it_fills_stays_paused() {
        use crate::audio::decoder::tests::LEFT_TONE_44K;
        let (engine, _ended, _mixer) = engine_on_a_station(vec![LEFT_TONE_44K.to_vec()]).await;
        engine.lock().await.pause();

        let while_paused = paused_once_filled(&engine).await;
        engine.lock().await.play().await.expect("a resume");
        let after_play = paused_once_filled(&engine).await;
        engine.lock().await.stop().await;
        assert_eq!(while_paused, Some(true), "it sounds under a pause");
        assert_eq!(after_play, Some(false), "it stays silent after Play");
    }

    /// The same for a pause while a dropped station is being reached again.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_station_back_under_a_pause_stays_paused() {
        use crate::audio::decoder::tests::LEFT_TONE_44K;
        let bodies = vec![LEFT_TONE_44K.to_vec(), Vec::new(), LEFT_TONE_44K.to_vec()];
        let (engine, _ended, _mixer) = engine_on_a_station(bodies).await;
        assert!(decoder_gets(&engine, false).await, "one attempt failed");
        engine.lock().await.pause();

        let while_paused = paused_once_filled(&engine).await;
        engine.lock().await.stop().await;
        assert_eq!(while_paused, Some(true), "it sounds under a pause");
    }

    async fn pause_and_play_once_it_is_away(engine: &tokio::sync::Mutex<CustomAudioEngine>) {
        assert!(decoder_gets(engine, false).await, "one attempt failed");
        let mut engine = engine.lock().await;
        engine.pause();
        engine.play().await.expect("a resume");
    }

    /// The Play's loop meets a decoder the failed attempt closed, which has no
    /// format any more. The output still runs in the first one, and a station
    /// back in another (mono, 48 kHz) would play at nearly double speed.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_station_back_after_a_pause_keeps_the_format_the_output_runs_in() {
        use crate::audio::decoder::tests::{LEFT_TONE_44K, MONO_TONE_48K};
        let away = Vec::new;
        let bodies = vec![
            LEFT_TONE_44K.to_vec(),
            away(),
            away(),
            MONO_TONE_48K.to_vec(),
        ];
        let (engine, _ended, _mixer) = engine_on_a_station(bodies).await;
        let runs_in = engine.lock().await.current_format.clone();
        assert_eq!(
            (runs_in.sample_rate(), runs_in.channel_count()),
            (44_100, 2)
        );
        pause_and_play_once_it_is_away(&engine).await;

        let is_back = decoder_gets(&engine, true).await;
        let decoder = engine.lock().await.decoder.clone();
        let hands_over = decoder.lock().await.format().clone();
        engine.lock().await.stop().await;
        assert!(is_back, "the station is back");
        assert_eq!(hands_over, runs_in);
    }

    /// A pause and a Play while the station is out of reach start another
    /// decode loop, on a decoder the last attempt closed. It goes on trying,
    /// or the silence would last.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_play_while_a_station_is_away_goes_on_trying() {
        let (engine, _ended, _mixer) = engine_on_a_station_that_dies().await;
        pause_and_play_once_it_is_away(&engine).await;

        let stopped = stops_by_itself(&engine).await;
        let told = engine.lock().await.take_station_lost();
        engine.lock().await.stop().await;
        assert!(stopped && told, "stopped: {stopped}, told: {told}");
    }

    /// Word of a lost station that comes after another source took over, or
    /// that the UI has not taken by then, says nothing about that one.
    #[tokio::test]
    async fn a_lost_station_says_nothing_about_what_plays_next() {
        let mut engine = CustomAudioEngine::new();
        let old_loop = engine.decode_loop.current();
        engine.decode_loop.supersede();
        engine.playing = true;
        engine.on_station_lost(old_loop).await;
        assert!(engine.playing(), "a newer loop's sound goes on");
        assert!(!engine.take_station_lost());

        engine.on_station_lost(engine.decode_loop.current()).await;
        engine
            .load_track_with_rg("http://example.test/rest/stream?id=other", None, None, None)
            .await;
        assert!(!engine.take_station_lost());
    }

    // -----------------------------------------------------------------------
    // F3: pause-aware decode-loop — consumed_notify unit tests
    //
    // These tests exercise the Notify primitive added to StreamingSource
    // without requiring a live PipeWire device or a real HTTP radio stream.
    // The integration behaviour (decode loop sleeping during pause) follows
    // directly from: paused → no consume → no notify fire → 500 ms timeout.
    // -----------------------------------------------------------------------

    /// Build a minimal `StreamingSource` backed by a filled ring buffer so we
    /// can drive `next()` manually in tests.
    fn make_source_with_data(
        samples: usize,
        paused: bool,
    ) -> (
        crate::audio::streaming_source::StreamingSource,
        crate::audio::streaming_source::StreamHandle,
    ) {
        use std::{num::NonZero, sync::Arc};

        use ringbuf::{HeapRb, traits::Split};
        use tokio::sync::Notify;

        use crate::audio::streaming_source::{
            SharedVisualizerCallback, StreamSettings, StreamingSource,
        };

        let rb = HeapRb::<f32>::new(samples.max(1));
        let (mut producer, consumer) = rb.split();
        {
            use ringbuf::traits::Producer;
            let data: Vec<f32> = (0..samples).map(|i| i as f32 * 0.001).collect();
            producer.push_slice(&data);
        }

        let viz: SharedVisualizerCallback = Arc::new(parking_lot::RwLock::new(None));
        let notify = Arc::new(Notify::new());

        let (source, handle) = StreamingSource::new(
            consumer,
            NonZero::new(2).unwrap(),
            NonZero::new(48000).unwrap(),
            viz,
            Arc::new(std::sync::atomic::AtomicBool::new(true)),
            notify,
            StreamSettings {
                initial_volume: 1.0,
                initial_fade: 1.0,
                eq_state: None,
                feeds_visualizer: true,
                smooth_starts: true,
                bit_perfect: false,
            },
        );

        if paused {
            handle.pause();
        }

        (source, handle)
    }

    /// While paused, `StreamingSource::next()` returns silence without consuming
    /// from the ring buffer.  `consumed_notify` must NOT fire — the decode loop
    /// relies on this silence to sleep cheaply for the full 500 ms timeout
    /// instead of busy-waking every 5 ms.
    #[tokio::test]
    async fn streaming_source_does_not_fire_consumed_notify_while_paused() {
        // Ring has samples but the source is paused — next() returns silence.
        let (mut source, handle) = make_source_with_data(2048, true);

        // Pull many samples — all should be silence (paused), none consumed.
        for _ in 0..2048 {
            let s = source
                .next()
                .expect("paused source should return Some(0.0)");
            assert_eq!(s, 0.0, "paused source must emit silence");
        }

        // The notify must NOT have fired — no permit stored.
        let fired = tokio::time::timeout(
            tokio::time::Duration::from_millis(1),
            handle.consumed_notify().notified(),
        )
        .await;
        assert!(
            fired.is_err(),
            "consumed_notify must not fire while the stream is paused"
        );
    }

    /// Unpause wakes the waiting side: pause → consume silence (no fire) →
    /// resume → consume `CONSUMED_NOTIFY_STRIDE` (512) real samples → notify
    /// fires, as it does every stride while playing.
    #[tokio::test]
    async fn streaming_source_fires_consumed_notify_after_unpause() {
        let (mut source, handle) = make_source_with_data(1024, true);

        // Drain while paused — no fires.
        for _ in 0..512 {
            let _ = source.next();
        }
        // No permit yet.
        let still_silent = tokio::time::timeout(
            tokio::time::Duration::from_millis(1),
            handle.consumed_notify().notified(),
        )
        .await;
        assert!(still_silent.is_err(), "no fire expected while paused");

        // Resume and drain 512 real samples — exactly one STRIDE → one fire.
        handle.resume();
        for _ in 0..512 {
            let _ = source.next();
        }

        let woke = tokio::time::timeout(
            tokio::time::Duration::from_millis(10),
            handle.consumed_notify().notified(),
        )
        .await;
        assert!(
            woke.is_ok(),
            "consumed_notify must fire after resuming and consuming ≥512 samples"
        );
    }

    /// A gap injection that meets a full ring waits `WRITE_RETRY_WAIT` for
    /// the renderer to drain it, then re-checks its generation: a loop
    /// superseded during the wait aborts at the end of that one wait and
    /// writes nothing. That one wait is what bounds a superseded loop's exit.
    #[tokio::test(start_paused = true)]
    async fn a_superseded_gap_injection_exits_after_one_write_retry_wait() {
        let engine = CustomAudioEngine::new();
        let (_src, _handle) = engine
            .renderer
            .lock()
            .force_primary_stream_for_test(crate::audio::RING_BUFFER_CAPACITY);
        let full = engine.renderer.lock().buffer_count();
        let gap = Arc::new(AtomicU64::new(500));
        let skip = Arc::new(AtomicU64::new(NO_SKIP_FADE_PENDING));
        let source_generation = SourceGeneration::new();
        let decode_gen = DecodeLoopHandle::new();
        let my_gen = decode_gen.current();
        let notify = Arc::new(Notify::new());

        let started = tokio::time::Instant::now();
        tokio::join!(
            inject_transition_gap(TransitionGap {
                renderer: &engine.renderer,
                gap_offset_ms: &gap,
                skip_fade_pending: &skip,
                source_generation: &source_generation,
                decode_gen: &decode_gen,
                my_gen,
                frame_rate: 96_000,
                consumed_notify: &notify,
            }),
            async {
                // A skip supersedes the loop while the write waits.
                tokio::time::sleep(std::time::Duration::from_millis(100)).await;
                decode_gen.supersede();
            }
        );

        assert_eq!(
            started.elapsed(),
            WRITE_RETRY_WAIT,
            "a superseded injection must end with the wait it was in"
        );
        assert_eq!(
            engine.renderer.lock().buffer_count(),
            full,
            "a superseded injection writes nothing"
        );
    }
    // =========================================================================
    // F2 — request_shutdown tests
    // =========================================================================

    /// `request_shutdown` must complete (not hang) well under any reasonable
    /// wall-clock budget. A fresh engine has no running decode loop and no
    /// render thread, so this should be near-instant; we allow 1 s to give
    /// CI headroom on slow machines.
    ///
    /// Requires a tokio runtime because `CustomAudioEngine::new()` captures
    /// `tokio::runtime::Handle::current()` inside `AudioRenderer::new()`.
    #[tokio::test]
    async fn request_shutdown_completes_within_timeout() {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(1);
        let mut engine = CustomAudioEngine::new();
        engine.request_shutdown();
        assert!(
            std::time::Instant::now() < deadline,
            "request_shutdown took longer than 1 s"
        );
    }

    /// Superseding the decode-loop generation is the primary signal that the
    /// decode loop should exit. After `request_shutdown`, the generation
    /// counter must be strictly greater than the initial value of 0.
    ///
    /// Requires a tokio runtime — see `request_shutdown_completes_within_timeout`.
    #[tokio::test]
    async fn request_shutdown_supersedes_decode_loop() {
        let mut engine = CustomAudioEngine::new();
        let gen_before = engine.decode_loop.current();
        engine.request_shutdown();
        let gen_after = engine.decode_loop.current();
        assert!(
            gen_after > gen_before,
            "generation must advance after request_shutdown (before={gen_before}, after={gen_after})"
        );
    }

    /// Quit ends the render thread and silences the stream, instead of
    /// leaving both to the end of the process.
    #[tokio::test]
    async fn request_shutdown_ends_the_render_thread_and_the_sound() {
        let mut engine = CustomAudioEngine::new();
        let (_source, handle) = engine.renderer.lock().force_primary_stream_for_test(4_096);
        engine.start_render_thread();
        assert!(engine.render_thread.is_some());

        engine.request_shutdown();

        assert!(engine.render_thread.is_none(), "the thread was joined");
        assert!(
            handle.stopped.load(Ordering::Acquire),
            "the stream is silent"
        );
    }

    /// Calling `request_shutdown` twice must not panic. The generation counter
    /// is monotonically increasing, the render-thread join is idempotent (join
    /// on a completed thread returns immediately, and `take()` on a consumed
    /// `Option<JoinHandle>` returns `None`), and `renderer.stop()` is
    /// idempotent.
    ///
    /// Requires a tokio runtime — see `request_shutdown_completes_within_timeout`.
    #[tokio::test]
    async fn request_shutdown_is_idempotent() {
        let mut engine = CustomAudioEngine::new();
        engine.request_shutdown();
        // Must not panic:
        engine.request_shutdown();
    }

    // =========================================================================
    // Group M Lane 1 — module-level constants + LiveStringSlot newtype
    // =========================================================================

    /// `compute_watermarks` is time-based: the cushion (high) holds a constant
    /// ~`CUSHION_MS` of audio at any sample rate and the release (low) is
    /// `high / BACKPRESSURE_RELEASE_DIVISOR`. A 96k stream therefore gets ~2.18x
    /// the SAMPLES of a 44.1k stream for the same DURATION — the property whose
    /// absence (a fixed 96_000-sample cushion = ~0.5s at 96k) drove the issue-9
    /// hi-res rebuffer deadlock. `frame_rate == 0` must never backpressure.
    #[test]
    fn compute_watermarks_hold_constant_time_across_rates() {
        let (high_44, low_44) = compute_watermarks(44_100 * 2, 0);
        assert_eq!(high_44, (88_200u64 * CUSHION_MS / 1000) as usize);
        assert_eq!(low_44, high_44 / BACKPRESSURE_RELEASE_DIVISOR as usize);

        let (high_96, _) = compute_watermarks(96_000 * 2, 0);
        assert_eq!(high_96, (192_000u64 * CUSHION_MS / 1000) as usize);
        // Same ~1.1s of audio → proportionally more samples at the higher rate.
        assert!(high_96 > high_44);

        // Unknown format → a non-triggering high so the loop never backpressures.
        assert_eq!(compute_watermarks(0, 0), (usize::MAX, 0));
    }

    // -----------------------------------------------------------------------
    // backpressure_step state machine (shared by primary + crossfade loops)
    // -----------------------------------------------------------------------

    /// 44.1k stereo frame rate for the backpressure tests.
    const BP_FRAME_RATE: u32 = 88_200;

    /// A crossfade longer than the usual cushion (the slider goes to 12 s)
    /// gets a larger one, so the outgoing song doesn't run dry mid-blend.
    #[test]
    fn a_long_crossfade_gets_a_larger_cushion() {
        let cushion = |crossfade_ms| compute_watermarks(96_000, crossfade_ms).0;
        assert_eq!(cushion(5_000), cushion(0), "a short one fits the usual");
        assert!(cushion(12_000) > cushion(0));
    }

    #[test]
    fn backpressure_enters_at_high_watermark() {
        let (high, _) = compute_watermarks(BP_FRAME_RATE, 0);
        let mut active = false;
        let action = backpressure_step("TEST", high, BP_FRAME_RATE, 0, false, &mut active);
        assert_eq!(
            action,
            BackpressureAction::Sleep(std::time::Duration::from_millis(100))
        );
        assert!(active, "latch must engage at the high watermark");
    }

    #[test]
    fn backpressure_holds_between_low_and_high_while_active() {
        let (high, low) = compute_watermarks(BP_FRAME_RATE, 0);
        let mut active = true;
        let mid = (low + high) / 2;
        let action = backpressure_step("TEST", mid, BP_FRAME_RATE, 0, false, &mut active);
        assert_eq!(
            action,
            BackpressureAction::Sleep(std::time::Duration::from_millis(50))
        );
        assert!(active, "latch must stay engaged while draining toward low");
    }

    #[test]
    fn backpressure_releases_at_low_watermark() {
        let (_, low) = compute_watermarks(BP_FRAME_RATE, 0);
        let mut active = true;
        let action = backpressure_step("TEST", low, BP_FRAME_RATE, 0, false, &mut active);
        assert_eq!(action, BackpressureAction::Proceed);
        assert!(!active, "latch must release at the low watermark");
    }

    #[test]
    fn backpressure_never_engages_for_infinite_streams() {
        let mut active = false;
        let action = backpressure_step("TEST", usize::MAX, BP_FRAME_RATE, 0, true, &mut active);
        assert_eq!(
            action,
            BackpressureAction::Proceed,
            "radio must proceed at ANY buffer count"
        );
        assert!(!active, "radio must never enter backpressure");
    }

    #[test]
    fn backpressure_never_engages_before_frame_rate_is_known() {
        let mut active = false;
        // frame_rate 0 → compute_watermarks high == usize::MAX (non-triggering).
        let action = backpressure_step("TEST", usize::MAX - 1, 0, 0, false, &mut active);
        assert_eq!(action, BackpressureAction::Proceed);
        assert!(
            !active,
            "frame_rate 0 yields a non-triggering high watermark"
        );
    }

    /// Pins the gate invariant that REPLACES the old `phantom_unreachable` test:
    /// when a crossfade is armed OR active the inline gapless swap stands down, so
    /// the renderer's position-based trigger owns the transition. This is what
    /// lets BASE_HIGH grow the decoded cushion past the crossfade lead without
    /// re-arming the phantom-crossfade (dead-air) bug. Both predicates matter —
    /// render_tick flips Armed->Active synchronously while the engine clears the
    /// prepared slot asynchronously.
    #[test]
    fn should_attempt_gapless_swap_defers_when_crossfade_armed_or_active() {
        assert!(
            !should_attempt_gapless_swap(true, false),
            "armed crossfade ⇒ defer to the renderer trigger"
        );
        assert!(
            !should_attempt_gapless_swap(false, true),
            "active crossfade ⇒ defer (covers the Armed->Active window)"
        );
        assert!(
            should_attempt_gapless_swap(false, false),
            "no crossfade ⇒ the inline gapless swap proceeds"
        );
    }

    /// A title written through `clone_arc` (the IcyMetadataReader callback
    /// does, on its own thread) is the slot's own, and `reset`, the B11
    /// hot-path-safe clear, drops it.
    #[test]
    fn live_string_slot_reset_clears() {
        let slot = LiveStringSlot::new();
        *slot.clone_arc().write().expect("write lock") = Some("x".to_string());
        assert_eq!(slot.get(), Some("x".to_string()));
        slot.reset();
        assert_eq!(slot.get(), None);
    }

    // =========================================================================
    // Seeking a requested transcode by reopening it at `timeOffset`
    // =========================================================================

    use crate::audio::decoder::tests::{
        CLOCK_RATE, CLOCK_SECS, ClockReply, ClockServer, LoggedRequest, clock_ms_of,
        clock_wav_from, spawn_clock_server,
    };

    /// The clock song's length, as the server reports it.
    const CLOCK_MS: u64 = CLOCK_SECS * 1000;

    /// An engine playing the clock song as the transcode nokkvi asked for, on
    /// a server that honours `timeOffset`, answering `reply`. Its streams
    /// are built bit-perfect, so the samples the device-less output pulls
    /// are the decoded clock's untouched. Keep the mixer source alive.
    async fn engine_playing_the_clock(
        reply: ClockReply,
    ) -> (CustomAudioEngine, ClockServer, rodio::mixer::MixerSource) {
        let server = spawn_clock_server(reply).await;
        let mut engine = CustomAudioEngine::new();
        let mixer = clock_output(&mut engine).await;
        engine.set_transcode_offset_supported(true);
        engine
            .load_track_with_rg(&server.song_url("s1"), None, Some(CLOCK_MS), None)
            .await;
        engine.play().await.expect("the clock plays");
        (engine, server, mixer)
    }

    /// A device-less output whose streams build bit-perfect.
    async fn clock_output(engine: &mut CustomAudioEngine) -> rodio::mixer::MixerSource {
        let mixer = engine.renderer.lock().install_detached_output_for_test();
        engine.renderer.lock().force_pw_volume_active_for_test();
        engine
            .set_bit_perfect(crate::types::player_settings::BitPerfectMode::Strict)
            .await;
        mixer
    }

    /// The song time (ms) of the next frame the output plays. Whole frames
    /// only: the mixer takes in a new stream at a frame's start.
    fn next_heard_ms(mixer: &mut rodio::mixer::MixerSource) -> u64 {
        let [left, _right] = next_frame(mixer);
        clock_ms_of(left)
    }

    /// The next stereo frame the output plays.
    fn next_frame(mixer: &mut rodio::mixer::MixerSource) -> [f32; 2] {
        [
            mixer.next().expect("the mixer runs"),
            mixer.next().expect("the mixer runs"),
        ]
    }

    /// Play `ms` of audio through the output (a stereo 48 kHz clock).
    fn play_out(mixer: &mut rodio::mixer::MixerSource, ms: u64) {
        for _ in 0..ms * 96 {
            mixer.next();
        }
    }

    /// The requests after the first `skip`, with the `timeOffset` each asked.
    fn offsets_after(server: &ClockServer, skip: usize) -> Vec<Option<String>> {
        server
            .requests()
            .iter()
            .skip(skip)
            .map(crate::audio::decoder::tests::LoggedRequest::time_offset)
            .collect()
    }

    /// The tones of `tones_5_1.*` (half a second at 48 kHz, each at half of
    /// full scale), front left, front right, centre, LFE, back left, back
    /// right, and the share of each the stereo mix plays left and right: the
    /// ITU-R BS.775 weights over their sum, 1 + 2 * 0.7071.
    const TONES_5_1: [(f32, [f32; 2]); 6] = [
        (400.0, [0.4142, 0.0]),
        (700.0, [0.0, 0.4142]),
        (1_100.0, [0.2929, 0.2929]),
        (100.0, [0.0, 0.0]),
        (1_700.0, [0.2929, 0.0]),
        (2_300.0, [0.0, 0.2929]),
    ];

    /// Play `song` to its first sound through a stereo output and give back
    /// 200 ms of it, left and right, from 100 ms on.
    async fn heard_in_stereo(engine: &mut CustomAudioEngine, song: &[u8]) -> [Vec<f32>; 2] {
        use crate::audio::chunk_server::{ChunkReply, spawn_chunk_server};
        let mut mixer = clock_output(engine).await;
        let (url, _) = spawn_chunk_server(ChunkReply::WellBehaved, song.to_vec()).await;
        engine.load_track_with_rg(&url, None, None, None).await;
        engine.play().await.expect("the song plays");
        // Half a second fits the ring: with all of it read, no pull runs dry.
        while !engine.decoder.lock().await.is_eof() {
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
        while next_frame(&mut mixer) == [0.0, 0.0] {}
        play_out(&mut mixer, 100);
        let heard = (0..9_600).map(|_| next_frame(&mut mixer));
        let (left, right) = heard.map(|[left, right]| (left, right)).unzip();
        [left, right]
    }

    /// How loud the tone at `hz` is in 200 ms of `channel` (48 kHz), as a
    /// share of the half of full scale the file has it at.
    fn share_of(channel: &[f32], hz: f32) -> f32 {
        let (mut sin, mut cos) = (0.0_f64, 0.0_f64);
        for (i, sample) in channel.iter().enumerate() {
            let angle = std::f64::consts::TAU * f64::from(hz) * i as f64 / 48_000.0;
            sin += f64::from(*sample) * angle.sin();
            cos += f64::from(*sample) * angle.cos();
        }
        (sin.hypot(cos) * 2.0 / channel.len() as f64 / 0.5) as f32
    }

    /// The device is stereo. A 5.1 song used to play its front left and right
    /// there and nothing else, so a voice in the centre was missing. The
    /// Vorbis file holds its channels in another order than the FLAC, and
    /// Symphonia 0.6.1 lets some of each into the others (ffmpeg doesn't), so
    /// that one is only asked to have every tone in about its place.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_5_1_song_plays_every_channel_in_stereo() {
        for (name, song, within) in [
            (
                "flac",
                &include_bytes!("../../testdata/tones_5_1.flac")[..],
                0.01,
            ),
            (
                "vorbis",
                &include_bytes!("../../testdata/tones_5_1.ogg")[..],
                0.2,
            ),
        ] {
            let mut engine = CustomAudioEngine::new();
            let heard = heard_in_stereo(&mut engine, song).await;
            engine.stop().await;

            let shares =
                TONES_5_1.map(|(hz, _)| [share_of(&heard[0], hz), share_of(&heard[1], hz)]);
            let as_mixed = TONES_5_1
                .iter()
                .zip(&shares)
                .all(|((_, mix), heard)| (0..2).all(|to| (mix[to] - heard[to]).abs() < within));
            assert!(
                as_mixed,
                "{name}: FL FR C LFE BL BR, each [left, right]: {shares:.2?}"
            );
        }
    }

    /// A 5.1 song plays into the stereo one after it with no frame between
    /// them, and only the stereo one is bit-perfect: a mix isn't what the
    /// file holds, though its stream was built for untouched samples.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_5_1_song_joins_a_stereo_one_and_never_counts_as_bit_perfect() {
        use crate::audio::chunk_server::{ChunkReply, spawn_chunk_server};
        let song = include_bytes!("../../testdata/tones_5_1.flac").to_vec();
        let (url, _) = spawn_chunk_server(ChunkReply::WellBehaved, song).await;
        let (next_url, _) = spawn_chunk_server(ChunkReply::WellBehaved, clock_wav_from(0)).await;
        let mut engine = CustomAudioEngine::new();
        let mut mixer = clock_output(&mut engine).await;
        engine.load_track_with_rg(&url, None, None, None).await;
        let mut next = AudioDecoder::default();
        next.init(&next_url).await.expect("the next song opens");
        engine.play().await.expect("the 5.1 song plays");
        // The read-ahead is at the end of so short a song already: paused, it
        // waits there for Play, which finds the next song prepared.
        engine.pause();
        engine
            .store_prepared_decoder(
                next,
                next_url.clone(),
                None,
                PreparedTransitionDirectives::default(),
            )
            .await;
        engine.play().await.expect("the 5.1 song plays on");
        assert!(engine.renderer.lock().current_stream_bit_perfect());
        assert!(!engine.current_stream_bit_perfect(), "a mix is on");
        let joined = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while engine.gapless_transition_info.lock().await.is_none() {
            assert!(std::time::Instant::now() < joined, "the songs join");
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
        // Let the read-ahead put the start of the next song in the ring.
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;

        while next_frame(&mut mixer) == [0.0, 0.0] {}
        // The tones start at 0, so the frame just taken is the second of the
        // 24,000 (half a second); the clock then counts milliseconds from 0.
        for _ in 2..24_000 {
            next_frame(&mut mixer);
        }
        let clock: Vec<u64> = (0..9_600).map(|_| next_heard_ms(&mut mixer)).collect();
        engine.consume_gapless_transition().await;
        let stereo_is_bit_perfect = engine.current_stream_bit_perfect();
        engine.stop().await;

        let off = (0..).zip(&clock).find(|(frame, ms)| frame / 48 != **ms);
        assert_eq!(off, None, "(frame after the join, the ms it plays)");
        assert!(stereo_is_bit_perfect);
    }

    /// A seek on a transcode nokkvi asked for opens the track again ONCE, at
    /// the target's whole second, with the track's own params; the engine
    /// reports the target and keeps the track's own URL as its source.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_seek_on_a_requested_transcode_reopens_once_at_the_target() {
        let (mut engine, server, _mixer) = engine_playing_the_clock(ClockReply::Live).await;
        let source = engine.source().to_owned();
        assert!(engine.seekable(), "the transcode can seek by reopening");
        assert_eq!(server.requests().len(), 1, "precondition: one open");

        engine.seek(4_000).await;
        let position = engine.position();
        let stream = engine.queue_track_stream().cloned();
        let requests = server.requests();
        engine.stop().await;

        assert_eq!(requests.len(), 2, "one reopen: {requests:?}");
        assert_eq!(requests[1].method, "GET");
        assert_eq!(requests[1].time_offset().as_deref(), Some("4"));
        assert_eq!(requests[1].param("format").as_deref(), Some("opus"));
        assert_eq!(requests[1].param("maxBitRate").as_deref(), Some("128"));
        assert_eq!(requests[1].param("id").as_deref(), Some("s1"));
        assert_eq!(position, 4_000);
        assert_eq!(
            engine.source(),
            source,
            "the source stays the track's own URL"
        );
        let stream = stream.expect("the queue track's stream");
        assert_eq!(stream.offset_secs, 4);
        assert_eq!(stream.delivery, StreamDelivery::Unsized);
    }

    /// `timeOffset` carries the target's whole second only; the milliseconds
    /// past it are decoded and dropped through the seek preroll, so the first
    /// sample heard after the seek is the target's.
    #[tokio::test(flavor = "multi_thread")]
    async fn the_offset_is_a_whole_second_and_the_fraction_is_dropped_by_preroll() {
        let (mut engine, server, mut mixer) = engine_playing_the_clock(ClockReply::Live).await;

        engine.seek(7_300).await;
        let heard = next_heard_ms(&mut mixer);
        engine.stop().await;

        assert_eq!(offsets_after(&server, 1), [Some("7".to_owned())]);
        assert_eq!(heard, 7_300, "audio resumes exactly at the target");
    }

    /// The reopened stream holds only the rest of the song, but the track's
    /// length stays the whole song's (the server's `X-Content-Duration`).
    #[tokio::test(flavor = "multi_thread")]
    async fn duration_stays_the_whole_song_after_a_reopen() {
        let (mut engine, server, _mixer) = engine_playing_the_clock(ClockReply::Live).await;

        engine.seek(6_000).await;
        let duration = engine.duration();
        let decoder_duration = engine.decoder.lock().await.duration();
        engine.stop().await;

        assert_eq!(
            offsets_after(&server, 1),
            [Some("6".to_owned())],
            "it reopened"
        );
        assert_eq!(duration, CLOCK_MS);
        assert_eq!(decoder_duration, CLOCK_MS);
    }

    /// A seek that reopens the stream is not a source change: the source
    /// generation stays (a bump would stale the renderer's callbacks).
    #[tokio::test(flavor = "multi_thread")]
    async fn a_reopen_does_not_bump_the_source_generation() {
        let (mut engine, server, _mixer) = engine_playing_the_clock(ClockReply::Live).await;
        let before = engine.source_generation();

        engine.seek(3_000).await;
        let after = engine.source_generation();
        engine.stop().await;

        assert_eq!(
            offsets_after(&server, 1),
            [Some("3".to_owned())],
            "it reopened"
        );
        assert_eq!(after, before, "seek must not bump the source generation");
    }

    /// Stop then Play after a seek that reopened the stream starts the song
    /// at 0:00: it opens the track's own URL again, without the offset,
    /// whether the reopen streamed live or came from the server's cache at
    /// its offset (sized, but its bytes start at the offset, so a seek to 0
    /// within it would replay from there).
    #[tokio::test(flavor = "multi_thread")]
    async fn stop_then_play_after_a_reopen_starts_at_the_top() {
        for answer in [ClockReply::Live, ClockReply::CachedAtOffset] {
            let (mut engine, server, mut mixer) = engine_playing_the_clock(ClockReply::Live).await;
            server.set_reply(answer);
            engine.seek(5_000).await;
            engine.stop().await;
            let before_replay = server.requests().len();

            engine.play().await.expect("the replay plays");
            let heard = next_heard_ms(&mut mixer);
            let position = engine.position();
            let offset = engine.queue_track_stream().map(|stream| stream.offset_secs);
            let replay = offsets_after(&server, before_replay);
            engine.stop().await;

            assert_eq!(
                offsets_after(&server, 1)
                    .first()
                    .cloned()
                    .flatten()
                    .as_deref(),
                Some("5"),
                "{answer:?}"
            );
            assert!(
                replay.iter().any(Option::is_none),
                "{answer:?}: the replay asks for the song from its start: {replay:?}"
            );
            assert_eq!(heard, 0, "{answer:?}");
            assert_eq!(position, 0, "{answer:?}");
            assert_eq!(offset, Some(0), "{answer:?}");
        }
    }

    /// Between the inline gapless swap and its completion the engine still
    /// names the outgoing, but the decoder playing is the next song's. A seek
    /// there reopens the song actually playing, and the completion then
    /// promotes it with the offset it plays from.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_seek_between_a_gapless_swap_and_its_completion_reopens_the_song_playing() {
        let (mut engine, server, _mixer) = engine_playing_the_clock(ClockReply::Live).await;
        let next_url = server.song_url("next");
        let mut next = AudioDecoder::default();
        next.set_expected_duration_ms(Some(CLOCK_MS));
        next.init(&next_url).await.expect("the next song opens");
        engine
            .store_prepared_decoder(
                next,
                next_url.clone(),
                None,
                PreparedTransitionDirectives::from_suppress(false),
            )
            .await;
        let outcome = try_gapless_swap(
            &engine.decoder,
            &engine.renderer,
            &engine.gapless,
            &engine.gapless_transition_info,
            &engine.channels.source_generation,
            &engine.completion_callback,
            &engine.current_format.clone(),
            &engine.channels.skip_fade_pending,
            &engine.decode_loop,
            engine.decode_loop.current(),
            false,
        )
        .await;
        assert_eq!(outcome, GaplessSwapOutcome::Swapped);
        let opened = server.requests().len();

        engine.seek(3_000).await;
        let reopen = server.requests().get(opened).cloned();
        engine.consume_gapless_transition().await;
        let source = engine.source().to_owned();
        let offset = engine.queue_track_stream().map(|stream| stream.offset_secs);
        engine.stop().await;

        let reopen = reopen.expect("the seek reopened a stream");
        assert_eq!(reopen.param("id").as_deref(), Some("next"), "{reopen:?}");
        assert_eq!(reopen.time_offset().as_deref(), Some("3"));
        assert_eq!(source, next_url, "the completion promotes the next song");
        assert_eq!(offset, Some(3), "with the offset it plays from");
    }

    /// When the request resolves to the song's own file, the server ignores
    /// the offset and sends the whole file. The engine then seeks within that
    /// file to the target in ranges, and later seeks stay in ranges.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_reopen_answered_by_the_songs_file_range_seeks_it_to_the_target() {
        let (mut engine, server, mut mixer) = engine_playing_the_clock(ClockReply::Live).await;
        server.set_reply(ClockReply::Raw);

        engine.seek(6_200).await;
        let heard = next_heard_ms(&mut mixer);
        let stream = engine.queue_track_stream().cloned();
        let reopened = server.requests().len();
        engine.seek(2_000).await;
        let heard_again = next_heard_ms(&mut mixer);
        let later = offsets_after(&server, reopened);
        engine.stop().await;

        assert_eq!(heard, 6_200);
        let stream = stream.expect("the queue track's stream");
        assert_eq!(stream.offset_secs, 0, "the file starts at the song's start");
        assert_eq!(stream.delivery, StreamDelivery::Sized);
        assert_eq!(stream.byte_len, Some(clock_wav_from(0).len() as u64));
        assert_eq!(heard_again, 2_000);
        assert!(
            later.iter().all(|offset| offset.as_deref() != Some("2")),
            "the second seek reads the file in ranges, no new offset: {later:?}"
        );
    }

    /// A transcode the server's cache holds whole for the offset asked comes
    /// back sized, at that entry's own length, and starts at the offset: the
    /// clock reads offset + decoded, the length stays the whole song's, and
    /// the next seek opens the track again at its own offset (the entry's
    /// bytes start at the first offset, so a range seek in it would land
    /// wrong).
    #[tokio::test(flavor = "multi_thread")]
    async fn a_reopen_answered_from_the_cache_at_its_offset_seeks_by_offset_again() {
        let (mut engine, server, mut mixer) = engine_playing_the_clock(ClockReply::Live).await;
        server.set_reply(ClockReply::CachedAtOffset);

        engine.seek(4_300).await;
        let heard = next_heard_ms(&mut mixer);
        let position = engine.position();
        let duration = engine.duration();
        let stream = engine.queue_track_stream().cloned();
        let seekable = engine.seekable();
        let reopened = server.requests().len();
        engine.seek(7_000).await;
        let heard_again = next_heard_ms(&mut mixer);
        let later = offsets_after(&server, reopened);
        engine.stop().await;

        assert_eq!(heard, 4_300);
        assert!(
            position.abs_diff(4_300) <= 1,
            "offset + decoded: {position}"
        );
        assert_eq!(duration, CLOCK_MS);
        let stream = stream.expect("the queue track's stream");
        assert_eq!(stream.delivery, StreamDelivery::Sized);
        assert_eq!(stream.offset_secs, 4);
        assert_eq!(stream.byte_len, Some(clock_wav_from(4).len() as u64));
        assert!(seekable);
        assert!(
            later.iter().any(|offset| offset.as_deref() == Some("7")),
            "the next seek opens the track at its own offset: {later:?}"
        );
        assert_eq!(heard_again, 7_000);
    }

    /// A transcode whose first open the server's cache answered sized (its
    /// entry from the song's start) seeks within that entry in ranges, as
    /// before: no request asks for an offset.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_cached_transcode_opened_from_the_start_still_seeks_in_ranges() {
        let (mut engine, server, mut mixer) =
            engine_playing_the_clock(ClockReply::CachedAtOffset).await;
        assert_eq!(
            engine.queue_track_stream().map(|s| s.delivery),
            Some(StreamDelivery::Sized)
        );

        engine.seek(5_000).await;
        let heard = next_heard_ms(&mut mixer);
        engine.stop().await;

        assert_eq!(heard, 5_000);
        assert!(
            offsets_after(&server, 0).iter().all(Option::is_none),
            "no reopen at an offset: {:?}",
            server.requests()
        );
    }

    /// A seek into the song's last second can land past what the server can
    /// still send: Navidrome answers with an Ogg holding only its headers, or
    /// an empty body. The track ends as at its natural end (the completion
    /// runs, so the queue moves on), and no error is reported.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_seek_past_the_last_second_ends_the_track_without_an_error() {
        for reply in [ClockReply::PastEndOgg, ClockReply::PastEndEmpty] {
            let server = spawn_clock_server(ClockReply::Live).await;
            let engine = Arc::new(tokio::sync::Mutex::new(CustomAudioEngine::new()));
            let ended = Arc::new(AtomicU32::new(0));
            let _mixer = {
                let mut e = engine.lock().await;
                let mixer = clock_output(&mut e).await;
                e.set_engine_reference(Arc::downgrade(&engine));
                e.set_transcode_offset_supported(true);
                let counter = ended.clone();
                e.set_completion_callback(move |_| {
                    counter.fetch_add(1, Ordering::SeqCst);
                });
                e.load_track_with_rg(&server.song_url("s1"), None, Some(CLOCK_MS), None)
                    .await;
                e.play().await.expect("the clock plays");
                mixer
            };
            server.set_reply(reply);

            let failure = {
                let mut e = engine.lock().await;
                e.seek(9_600).await;
                e.take_seek_failure()
            };
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
            while ended.load(Ordering::SeqCst) == 0 && std::time::Instant::now() < deadline {
                tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            }
            let requests = server.requests();
            engine.lock().await.stop().await;

            assert_eq!(
                requests.last().and_then(|r| r.time_offset()).as_deref(),
                Some("9"),
                "{reply:?}: {requests:?}"
            );
            assert_eq!(failure, None, "{reply:?}: the end of a song is no error");
            assert_eq!(
                ended.load(Ordering::SeqCst),
                1,
                "{reply:?}: the track ended as at its natural end"
            );
        }
    }

    /// A seek to the song's end reads nothing of the file and drops the old
    /// place's buffered audio. Asked for again (a held key), it leaves the
    /// ended track alone: no new decode loop, no new output stream, so
    /// nothing that would put the next song off. A seek back from there is
    /// heard from its place on.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_seek_to_the_end_ends_the_track_once_and_a_seek_back_is_heard() {
        let (mut engine, server, mut mixer) = engine_playing_the_clock(ClockReply::Flac).await;
        engine.seek(4_000).await;
        assert_eq!(next_heard_ms(&mut mixer), 4_000, "precondition");
        let asked = server.requests().len();

        engine.seek(CLOCK_MS).await;
        let ended = (engine.position(), engine.track_ended_by_seek());
        let silent = next_frame(&mut mixer);
        let decode_loop = engine.decode_loop.current();
        for repeat in [CLOCK_MS, CLOCK_MS + 1_000] {
            engine.seek(repeat).await;
        }
        let repeated = (engine.position(), engine.decode_loop.current());
        let requests = server.requests().len();
        engine.seek(2_000).await;
        let back = (engine.position(), engine.track_ended_by_seek());
        let heard = next_heard_ms(&mut mixer);
        engine.stop().await;

        assert_eq!(ended, (CLOCK_MS, true));
        assert_eq!(silent, [0.0, 0.0], "none of the old place's audio");
        assert_eq!(repeated, (CLOCK_MS, decode_loop), "it stays ended");
        assert_eq!(requests, asked, "nothing is read for the end");
        assert_eq!(back, (2_000, false));
        assert_eq!(heard, 2_000);
    }

    /// A transcode whose connection dropped plays on from what was read, and
    /// a drag to its end in that time ends it like any other: the decode
    /// loop, at the end of a stream that was cut, opened it again where it
    /// had stopped, and the song went on from the old place. So did every
    /// further drag to the end.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_seek_to_the_end_of_a_dropped_transcode_ends_the_song() {
        for paused in [false, true] {
            let server = spawn_clock_server(ClockReply::Live).await;
            server.cut_live_answers(clock_bytes_through(3_000), Some(1));
            let (engine, ended, mut mixer) = clock_engine_with_completion(&server, None).await;
            tokio::time::sleep(std::time::Duration::from_millis(400)).await;
            if paused {
                engine.lock().await.pause();
            }

            server.set_reply(ClockReply::PastEndOgg);
            engine.lock().await.seek(CLOCK_MS).await;
            server.set_reply(ClockReply::Live);
            let asked = server.requests().len();
            if paused {
                engine.lock().await.play().await.expect("Play goes on");
            }
            let mut heard = None;
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
            while ended.load(Ordering::SeqCst) == 0 && std::time::Instant::now() < deadline {
                for _ in 0..480 {
                    // The output goes with the song's end.
                    let (Some(left), Some(_)) = (mixer.next(), mixer.next()) else {
                        break;
                    };
                    if left != 0.0 {
                        heard.get_or_insert_with(|| clock_ms_of(left));
                    }
                }
                tokio::time::sleep(std::time::Duration::from_millis(5)).await;
            }
            let resumed = server.requests().len() - asked;
            engine.lock().await.stop().await;

            assert_eq!(heard, None, "paused {paused}: the old place plays on");
            assert_eq!(ended.load(Ordering::SeqCst), 1, "paused {paused}");
            assert_eq!(resumed, 0, "paused {paused}: nothing is asked for");
        }
    }

    /// A stream opened again after a drop means that its song plays on. An
    /// end a seek had set does not outlive that, or every later drag to the
    /// end would be taken for a repeat. (No seek leaves the two together any
    /// more, so the end is set by hand here.)
    #[tokio::test(flavor = "multi_thread")]
    async fn a_song_that_resumes_is_not_at_its_end() {
        let server = spawn_clock_server(ClockReply::Live).await;
        server.cut_live_answers(clock_bytes_through(1_000), Some(1));
        let (engine, _ended, mut mixer) = clock_engine_with_completion(&server, None).await;
        engine.lock().await.set_track_ended_by_seek(true);

        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while server.requests().len() < 2 && std::time::Instant::now() < deadline {
            play_out(&mut mixer, 10);
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
        // The answer to the second request still has to be opened.
        let mut ended = true;
        while ended && std::time::Instant::now() < deadline {
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
            ended = engine.lock().await.track_ended_by_seek();
        }
        let requests = server.requests().len();
        engine.lock().await.stop().await;

        assert_eq!(requests, 2, "precondition: resumed once");
        assert!(!ended);
    }

    /// A file cut short holds nothing past the cut, and its reader runs out
    /// of bytes there: far from the song's end that is a failed seek, which
    /// leaves the song playing where it was. Only the very end ends a song.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_seek_past_a_cut_keeps_the_old_place() {
        use crate::audio::decoder::tests::CLOCK_FLAC;

        let dir = tempfile::tempdir().expect("a directory");
        let path = dir.path().join("cut.flac");
        std::fs::write(&path, &CLOCK_FLAC[..CLOCK_FLAC.len() / 2]).expect("the cut file");
        let mut engine = CustomAudioEngine::new();
        let mut mixer = clock_output(&mut engine).await;
        engine
            .load_track_with_rg(&path.to_string_lossy(), None, Some(CLOCK_MS), None)
            .await;
        engine.play().await.expect("the first half plays");
        play_out(&mut mixer, 1_000);

        engine.seek(7_000).await;
        let ended = engine.track_ended_by_seek();
        let position = engine.position();
        let heard = next_heard_ms(&mut mixer);
        engine.stop().await;

        assert!(!ended, "7 s into 10 s is no end");
        assert!(position.abs_diff(1_000) <= 20, "the old place: {position}");
        assert!(heard.abs_diff(1_000) <= 20, "still heard there: {heard}");
    }

    /// The server's transcode limit (429), or a network failure, on a seek's
    /// reopen leaves the old stream playing on from where it was, and says
    /// why once.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_busy_server_on_a_seek_keeps_the_old_stream_playing_where_it_was() {
        let (mut engine, server, mut mixer) = engine_playing_the_clock(ClockReply::Live).await;
        play_out(&mut mixer, 1_000);
        let before = engine.position();
        server.set_reply(ClockReply::TooBusy);

        engine.seek(6_000).await;
        let after = engine.position();
        let heard = next_heard_ms(&mut mixer);
        let failure = engine.take_seek_failure();
        let failure_again = engine.take_seek_failure();
        let offset = engine.queue_track_stream().map(|stream| stream.offset_secs);
        engine.stop().await;

        assert_eq!(offsets_after(&server, 1), [Some("6".to_owned())]);
        assert!(
            after.abs_diff(before) <= 20,
            "the old position: {before} → {after}"
        );
        assert!(
            heard.abs_diff(1_000) <= 20,
            "the old stream plays on: {heard}"
        );
        assert_eq!(failure, Some(SeekFailure::Busy));
        assert_eq!(failure_again, None, "said once");
        assert_eq!(offset, Some(0));
    }

    /// A seek while paused reopens the stream and stays paused, at the target.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_reopen_while_paused_stays_paused_at_the_target() {
        let (mut engine, server, mut mixer) = engine_playing_the_clock(ClockReply::Live).await;
        engine.pause();

        engine.seek(5_500).await;
        let paused = engine.immediate_paused();
        let position = engine.position();
        let silent = next_frame(&mut mixer);
        engine.play().await.expect("resumes");
        let heard = next_heard_ms(&mut mixer);
        engine.stop().await;

        assert_eq!(offsets_after(&server, 1), [Some("5".to_owned())]);
        assert!(paused, "the seek kept the pause");
        assert_eq!(position, 5_500);
        assert_eq!(silent, [0.0, 0.0], "nothing plays while paused");
        assert_eq!(heard, 5_500, "resume plays from the target");
    }

    /// A start offset (a pulled queue's saved position, a seek made while a
    /// skip's decoder built) on a transcode nokkvi asks for goes out with the
    /// track's FIRST request: one request, carrying `timeOffset`, not an
    /// open at 0:00 followed by a reopen.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_start_offset_goes_out_with_the_first_request() {
        let server = spawn_clock_server(ClockReply::Live).await;
        let mut engine = CustomAudioEngine::new();
        let mut mixer = clock_output(&mut engine).await;
        engine.set_transcode_offset_supported(true);
        engine
            .load_track_with_rg(&server.song_url("s1"), None, Some(CLOCK_MS), None)
            .await;
        engine.set_pending_start_ms(6_400);

        engine.play().await.expect("the clock plays");
        let heard = next_heard_ms(&mut mixer);
        let position = engine.position();
        engine.stop().await;

        assert_eq!(
            offsets_after(&server, 0),
            [Some("6".to_owned())],
            "one request"
        );
        assert_eq!(heard, 6_400);
        assert_eq!(position, 6_400);
    }

    /// When that first request resolves to the song's own file, the offset
    /// is ignored and the whole file arrives: the engine seeks it to the
    /// start offset in ranges.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_start_offset_answered_by_the_songs_file_seeks_it_in_ranges() {
        let server = spawn_clock_server(ClockReply::Raw).await;
        let mut engine = CustomAudioEngine::new();
        let mut mixer = clock_output(&mut engine).await;
        engine.set_transcode_offset_supported(true);
        engine
            .load_track_with_rg(&server.song_url("s1"), None, Some(CLOCK_MS), None)
            .await;
        engine.set_pending_start_ms(6_400);

        engine.play().await.expect("the clock plays");
        let heard = next_heard_ms(&mut mixer);
        engine.stop().await;

        assert_eq!(
            offsets_after(&server, 0)
                .first()
                .cloned()
                .flatten()
                .as_deref(),
            Some("6")
        );
        assert_eq!(heard, 6_400);
    }

    /// On a server that does not advertise `transcodeOffset`, a transcode
    /// nokkvi asked for stays unseekable as before: the seek is refused and
    /// nothing is requested.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_requested_transcode_without_the_extension_refuses_a_seek() {
        let (mut engine, server, _mixer) = engine_playing_the_clock(ClockReply::Live).await;
        engine.set_transcode_offset_supported(false);

        let seekable = engine.seekable();
        engine.seek(4_000).await;
        let requests = server.requests().len();
        engine.stop().await;

        assert!(!seekable);
        assert_eq!(requests, 1, "nothing reopened");
    }

    /// A settling relative seek is held for `SEEK_SETTLE` after its last
    /// repeat: the engine reports its target meanwhile, each repeat moves
    /// the target and the deadline, and the seek runs once at the end.
    #[tokio::test(start_paused = true)]
    async fn the_seek_settle_waits_out_the_last_repeat() {
        let engine = Arc::new(tokio::sync::Mutex::new(CustomAudioEngine::new()));
        let started = tokio::time::Instant::now();
        assert!(
            engine.lock().await.defer_seek(5_000),
            "the first repeat starts a wait"
        );
        let position = engine.lock().await.position();

        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
        assert!(
            !engine.lock().await.defer_seek(8_000),
            "a repeat only moves it"
        );
        let moved = engine.lock().await.position();
        let due = engine.lock().await.settling_seek_due();

        let early = engine
            .lock()
            .await
            .take_settled_seek(tokio::time::Instant::now());
        tokio::time::sleep_until(due.expect("settling")).await;
        let fired = engine
            .lock()
            .await
            .take_settled_seek(tokio::time::Instant::now());
        let after = engine
            .lock()
            .await
            .take_settled_seek(tokio::time::Instant::now());

        assert_eq!(position, 5_000, "the clock shows the pending target");
        assert_eq!(moved, 8_000);
        assert_eq!(
            due,
            Some(started + std::time::Duration::from_millis(200) + SEEK_SETTLE)
        );
        assert!(matches!(early, SettleStep::Wait(_)), "{early:?}");
        assert_eq!(fired, SettleStep::Fire(8_000));
        assert_eq!(after, SettleStep::Gone, "it runs once");
    }

    /// A track change drops a settling seek: it was aimed at the old track.
    #[tokio::test]
    async fn a_track_change_drops_a_settling_seek() {
        let mut engine = CustomAudioEngine::new();
        engine.defer_seek(5_000);
        assert_eq!(engine.position(), 5_000, "precondition: it settles");

        engine
            .load_track_with_rg("http://example.test/rest/stream?id=other", None, None, None)
            .await;

        assert_eq!(engine.position(), 0);
        assert_eq!(
            engine.take_settled_seek(tokio::time::Instant::now() + SEEK_SETTLE),
            SettleStep::Gone
        );
    }

    /// The whole seconds `timeOffset` asks for and the milliseconds the
    /// preroll drops always add up to the target; the seconds are whole.
    #[test]
    fn a_seek_target_splits_into_whole_seconds_and_a_preroll() {
        assert_eq!(split_seek_target(7_300), (7, 300));
        assert_eq!(split_seek_target(999), (0, 999));
        assert_eq!(split_seek_target(0), (0, 0));
        assert_eq!(split_seek_target(180_000), (180, 0));
    }

    // =========================================================================
    // A seek's reopen: review fixes
    // =========================================================================

    /// A relative seek settling on the track playing is aimed at that track.
    /// Every promotion drops it, not only the ones that move the source
    /// generation: an auto crossfade's finalize promotes the next track
    /// without moving it, and the settle would then seek the next track to
    /// where the last one was meant to land.
    #[tokio::test]
    async fn an_auto_blend_finalize_drops_a_settling_seek() {
        let mut engine = CustomAudioEngine::new();
        engine.defer_seek(5_000);
        engine.crossfade.phase = CrossfadePhase::OutgoingFinished {
            decoder: Arc::new(tokio::sync::Mutex::new(Some(fresh_decoder()))),
            incoming_source: "http://example.test/next".to_string(),
        };

        assert!(engine.try_finalize_crossfade(false, true).await);

        assert_ne!(
            engine.position(),
            5_000,
            "the clock names the promoted track"
        );
        assert_eq!(
            engine.take_settled_seek(tokio::time::Instant::now() + SEEK_SETTLE),
            SettleStep::Gone,
            "no seek lands on the promoted track"
        );
    }

    /// The end-of-track load of the prepared track is a promotion too.
    #[tokio::test]
    async fn loading_the_prepared_track_drops_a_settling_seek() {
        let (mut engine, _mixer) = engine_playing_at(rg(-3.0));
        prepare_next(&mut engine, matching_format(), rg(-3.0)).await;
        engine.defer_seek(5_000);

        engine
            .load_prepared_track()
            .await
            .expect("the prepared track loads");

        assert_eq!(engine.position(), 0, "the clock names the promoted track");
        assert_eq!(
            engine.take_settled_seek(tokio::time::Instant::now() + SEEK_SETTLE),
            SettleStep::Gone
        );
    }

    /// An answer with no audio in it mid-song (ffmpeg wrote nothing) is a
    /// failed seek: the old stream plays on where it was, the UI is told,
    /// and the song does not end.
    #[tokio::test(flavor = "multi_thread")]
    async fn an_empty_answer_mid_song_keeps_the_old_stream_playing() {
        let server = spawn_clock_server(ClockReply::Live).await;
        let engine = Arc::new(tokio::sync::Mutex::new(CustomAudioEngine::new()));
        let ended = Arc::new(AtomicU32::new(0));
        let mut mixer = {
            let mut e = engine.lock().await;
            let mixer = clock_output(&mut e).await;
            e.set_engine_reference(Arc::downgrade(&engine));
            e.set_transcode_offset_supported(true);
            let counter = ended.clone();
            e.set_completion_callback(move |_| {
                counter.fetch_add(1, Ordering::SeqCst);
            });
            e.load_track_with_rg(&server.song_url("s1"), None, Some(CLOCK_MS), None)
                .await;
            e.play().await.expect("the clock plays");
            mixer
        };
        play_out(&mut mixer, 1_000);
        server.set_reply(ClockReply::PastEndEmpty);

        let (failure, position, ended_by_seek) = {
            let mut e = engine.lock().await;
            e.seek(3_000).await;
            (e.take_seek_failure(), e.position(), e.track_ended_by_seek())
        };
        let heard = next_heard_ms(&mut mixer);
        // An end would have ended the playing decoder where it was and
        // marked the track ended by the seek, at once; the completion runs
        // later, so its count alone can't tell.
        let at_its_end = engine.lock().await.decoder.lock().await.is_eof();
        engine.lock().await.stop().await;

        assert_eq!(failure, Some(SeekFailure::Other));
        assert!(
            position.abs_diff(1_000) <= 20,
            "the old position: {position}"
        );
        assert!(
            heard.abs_diff(1_000) <= 20,
            "the old stream plays on: {heard}"
        );
        assert!(!ended_by_seek, "the seek did not end the song");
        assert!(!at_its_end, "its decoder reads on");
        assert_eq!(ended.load(Ordering::SeqCst), 0, "the song did not end");
    }

    /// The reopen opens the new stream while the old one still plays: the
    /// old decode loop keeps running (no ring drained into silence by a slow
    /// server) until the new stream is there to replace it.
    #[tokio::test(flavor = "multi_thread")]
    async fn the_old_stream_plays_on_while_the_reopen_waits_for_the_server() {
        let (mut engine, server, _mixer) = engine_playing_the_clock(ClockReply::Live).await;
        let server = Arc::new(server);
        server.set_answer_delay(std::time::Duration::from_millis(300));
        let decode_loop = engine.decode_loop.clone();
        let before = decode_loop.current();
        let opened = server.requests().len();
        let watcher = {
            let server = server.clone();
            tokio::spawn(async move {
                let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(3);
                while server.requests().len() == opened && tokio::time::Instant::now() < deadline {
                    tokio::time::sleep(std::time::Duration::from_millis(5)).await;
                }
                decode_loop.current()
            })
        };

        engine.seek(4_000).await;
        let during = watcher.await.expect("the watcher");
        let position = engine.position();
        engine.stop().await;

        assert_eq!(
            during, before,
            "the old decode loop still ran while the server answered"
        );
        assert_eq!(position, 4_000, "and the seek landed once it did");
    }

    /// A reopen that fails during an auto crossfade leaves the blend running:
    /// nothing is touched before the new stream is open.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_failed_reopen_leaves_an_auto_blend_running() {
        let (mut engine, server, _mixer) = engine_playing_the_clock(ClockReply::Live).await;
        engine.crossfade.phase = CrossfadePhase::Active {
            decoder: Arc::new(tokio::sync::Mutex::new(Some(skip_ready_decoder(180_000)))),
            incoming_source: "http://example.test/next".to_string(),
        };
        let _keepalive = engine.renderer.lock().force_crossfade_active_for_test();
        server.set_reply(ClockReply::TooBusy);

        let outcome = engine.seek(6_000).await;
        let failure = engine.take_seek_failure();
        let blending =
            !engine.crossfade.phase.is_idle() && engine.renderer.lock().is_crossfade_active();
        engine.stop().await;

        assert_eq!(outcome, SeekOutcome::Settled);
        assert_eq!(failure, Some(SeekFailure::Busy));
        assert!(blending, "the blend keeps running");
    }

    /// A server that never answers a reopen holds the engine lock only for
    /// the reopen's own time, then the seek fails as "no answer" and the old
    /// stream plays on.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_reopen_with_no_answer_gives_up_in_its_own_time() {
        let (mut engine, server, mut mixer) = engine_playing_the_clock(ClockReply::Live).await;
        play_out(&mut mixer, 1_000);
        engine.set_reopen_answer_timeout_for_test(std::time::Duration::from_millis(300));
        server.set_reply(ClockReply::Stall);

        let started = std::time::Instant::now();
        let landed =
            tokio::time::timeout(std::time::Duration::from_secs(3), engine.seek(6_000)).await;
        let took = started.elapsed();
        let failure = engine.take_seek_failure();
        let heard = next_heard_ms(&mut mixer);
        engine.stop().await;

        assert!(
            landed.is_ok(),
            "the seek gave up within its own time ({took:?})"
        );
        assert_eq!(failure, Some(SeekFailure::NoAnswer));
        assert!(
            heard.abs_diff(1_000) <= 20,
            "the old stream plays on: {heard}"
        );
    }

    /// A start offset stays armed until the track really started: a failed
    /// output (the renderer can't build its stream) leaves it for the next
    /// Play, as a failed open does.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_start_offset_survives_an_output_that_failed_to_start() {
        let server = spawn_clock_server(ClockReply::Live).await;
        let mut engine = CustomAudioEngine::new();
        let _mixer = clock_output(&mut engine).await;
        engine.renderer.lock().drop_output_for_test();
        engine.set_transcode_offset_supported(true);
        engine
            .load_track_with_rg(&server.song_url("s1"), None, Some(CLOCK_MS), None)
            .await;
        engine.set_pending_start_ms(6_400);

        let played = engine.play().await;

        assert!(played.is_err(), "the output could not start");
        assert_eq!(engine.pending_start_ms(), Some(6_400), "still armed");
    }

    /// A reopen answered in another sample rate (the song's 44.1 kHz file
    /// where its 48 kHz transcode played) rebuilds the output at it and lands
    /// on the target.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_reopen_answered_in_another_sample_rate_rebuilds_the_output() {
        let (mut engine, server, mut mixer) = engine_playing_the_clock(ClockReply::Live).await;
        server.set_reply(ClockReply::Raw44k);

        engine.seek(6_200).await;
        // The output's rate converter eases a new 44.1 kHz stream in over
        // its first few frames; judge it just past them.
        let frames: Vec<u64> = (0..16).map(|_| next_heard_ms(&mut mixer)).collect();
        let heard = frames[15];
        let rate = engine.sample_rate();
        let stream = engine.queue_track_stream().cloned();
        engine.stop().await;

        assert!(heard.abs_diff(6_200) <= 2, "{frames:?}");
        assert_eq!(rate, 44_100);
        let stream = stream.expect("the queue track's stream");
        assert_eq!(stream.offset_secs, 0, "the file, read from its start");
        assert_eq!(stream.delivery, StreamDelivery::Sized);
    }

    /// The same between an inline gapless swap and its completion: the
    /// engine's format and rate describe the stream the decoder and the
    /// output play (the crossfade gate and the next load compare against
    /// them), so they follow the reopen at once.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_reopen_in_the_gapless_window_records_the_new_format() {
        let (mut engine, server, _mixer) = engine_playing_the_clock(ClockReply::Live).await;
        let next_url = server.song_url("next");
        let mut next = AudioDecoder::default();
        next.set_expected_duration_ms(Some(CLOCK_MS));
        next.init(&next_url).await.expect("the next song opens");
        engine
            .store_prepared_decoder(
                next,
                next_url.clone(),
                None,
                PreparedTransitionDirectives::from_suppress(false),
            )
            .await;
        let outcome = try_gapless_swap(
            &engine.decoder,
            &engine.renderer,
            &engine.gapless,
            &engine.gapless_transition_info,
            &engine.channels.source_generation,
            &engine.completion_callback,
            &engine.current_format.clone(),
            &engine.channels.skip_fade_pending,
            &engine.decode_loop,
            engine.decode_loop.current(),
            false,
        )
        .await;
        assert_eq!(outcome, GaplessSwapOutcome::Swapped);
        server.set_reply(ClockReply::Raw44k);

        engine.seek(3_000).await;
        let rate = engine.sample_rate();
        let format_rate = engine.current_format.sample_rate();
        engine.consume_gapless_transition().await;
        let promoted_rate = engine.current_format.sample_rate();
        engine.stop().await;

        assert_eq!(rate, 44_100);
        assert_eq!(format_rate, 44_100);
        assert_eq!(promoted_rate, 44_100, "the completion promotes the same");
    }

    // =========================================================================
    // A seek's reopen: what moves while the server answers
    // =========================================================================

    /// An engine playing the clock song as a requested transcode with a 2 s
    /// crossfade on and the next song prepared, so the renderer's trigger is
    /// armed for 8 s. Its streams build bit-perfect under Relaxed, which
    /// blends same-format songs: outside a blend the output plays the clock's
    /// samples untouched. Wired to itself as the app's engine is, so the
    /// render thread's signals reach it. Keep the mixer source alive.
    async fn engine_crossfading_the_clock() -> (
        Arc<tokio::sync::Mutex<CustomAudioEngine>>,
        ClockServer,
        rodio::mixer::MixerSource,
    ) {
        let server = spawn_clock_server(ClockReply::Live).await;
        let engine = Arc::new(tokio::sync::Mutex::new(CustomAudioEngine::new()));
        let mixer = {
            let mut e = engine.lock().await;
            let mixer = e.renderer.lock().install_detached_output_for_test();
            e.renderer.lock().force_pw_volume_active_for_test();
            e.set_bit_perfect(crate::types::player_settings::BitPerfectMode::Relaxed)
                .await;
            e.set_engine_reference(Arc::downgrade(&engine));
            e.set_transcode_offset_supported(true);
            e.set_crossfade_enabled(true).await;
            e.set_crossfade_duration(2);
            e.set_crossfade_min_track_secs(0);
            e.load_track_with_rg(&server.song_url("s1"), None, Some(CLOCK_MS), None)
                .await;
            e.play().await.expect("the clock plays");
            let next_url = server.song_url("next");
            let mut next = AudioDecoder::default();
            next.set_expected_duration_ms(Some(CLOCK_MS));
            next.init(&next_url).await.expect("the next song opens");
            e.store_prepared_decoder(
                next,
                next_url,
                None,
                PreparedTransitionDirectives::from_suppress(false),
            )
            .await;
            assert!(
                e.renderer.lock().is_crossfade_armed(),
                "precondition: the trigger is armed"
            );
            mixer
        };
        (engine, server, mixer)
    }

    /// Pull the output until the renderer's clock reaches `ms`, giving the
    /// decode loop time to refill the ring as it goes.
    fn pull_until(
        mixer: &mut rodio::mixer::MixerSource,
        renderer: &PlMutex<AudioRenderer>,
        ms: u64,
    ) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while renderer.lock().position() < ms {
            assert!(
                std::time::Instant::now() < deadline,
                "the clock stalled at {} ms",
                renderer.lock().position()
            );
            play_out(mixer, 10);
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }

    /// A blend the render thread fired while a seek's reopen waited for the
    /// server, its signal not yet through to the engine when the seek lands
    /// (here the seek holds the engine lock throughout, the widest that gap
    /// can be): the seek abandons it, as it does a blend the engine knows,
    /// and the queued signal is dropped, so no blend into the next song runs
    /// on from the seek target. The caller re-prepares the next track
    /// ([`SeekOutcome::AbandonedAutoCrossfade`]).
    #[tokio::test(flavor = "multi_thread")]
    async fn a_blend_fired_during_a_seeks_reopen_is_abandoned_by_the_seek() {
        let (engine, server, mut mixer) = engine_crossfading_the_clock().await;
        let server = Arc::new(server);
        let renderer = engine.lock().await.renderer.clone();
        pull_until(&mut mixer, &renderer, 7_500);
        server.set_answer_delay(std::time::Duration::from_secs(1));
        let opened = server.requests().len();
        // While the server holds its answer, the old stream plays on past
        // the trigger point (8 s), and the render thread ticks over it. The
        // player stops once the seek has landed (the clock went back), so it
        // never plays the reopened stream into the trigger it re-arms.
        let player = {
            let server = server.clone();
            let renderer = renderer.clone();
            std::thread::spawn(move || {
                let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
                while server.requests().len() == opened && std::time::Instant::now() < deadline {
                    std::thread::sleep(std::time::Duration::from_millis(2));
                }
                loop {
                    let position = renderer.lock().position();
                    if !(7_000..8_300).contains(&position) || std::time::Instant::now() > deadline {
                        break;
                    }
                    play_out(&mut mixer, 10);
                    std::thread::sleep(std::time::Duration::from_millis(1));
                }
                std::thread::sleep(std::time::Duration::from_millis(60));
                mixer
            })
        };

        let outcome = engine.lock().await.seek(2_000).await;
        let _mixer = player.join().expect("the player");
        // Whatever the render thread queued on the engine runs first: the
        // lock serves its waiters in order.
        let e = engine.lock().await;
        let blending = !e.crossfade.phase.is_idle() || e.renderer.lock().is_crossfade_active();
        let armed = e.renderer.lock().is_crossfade_armed();
        let position = e.position();
        drop(e);
        engine.lock().await.stop().await;

        assert!(!blending, "no blend runs on after the seek");
        assert_eq!(outcome, SeekOutcome::AbandonedAutoCrossfade);
        assert!(armed, "the trigger is armed again for the new position");
        assert!(position.abs_diff(2_000) <= 100, "{position}");
    }

    /// An ordinary crossfade, left to run out by itself: when the blend is
    /// over the engine is told, once, and takes the new song over with its
    /// clock. Untold, the title, the queue position and the scrobble stayed
    /// on the old song.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_blend_that_runs_out_by_itself_moves_on_to_the_new_song() {
        let (engine, server, mut mixer) = engine_crossfading_the_clock().await;
        let completions = install_callback_counter(&mut *engine.lock().await);
        let renderer = engine.lock().await.renderer.clone();
        pull_until(&mut mixer, &renderer, 8_000);

        // In real time from here: the blend lasts 2 s, the new song 10 s, so
        // no other end can move the song on before the deadline.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while completions.load(Ordering::SeqCst) == 0 && std::time::Instant::now() < deadline {
            play_out(&mut mixer, 10);
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        let (source, position) = {
            let e = engine.lock().await;
            (e.source().to_owned(), e.position())
        };
        engine.lock().await.stop().await;

        assert_eq!(completions.load(Ordering::SeqCst), 1);
        assert_eq!(source, server.song_url("next"));
        assert!((1_000..5_000).contains(&position), "{position}");
    }

    /// A decode loop that reaches its song's end just as another one replaces
    /// it (here the user changed songs while it waited for the next song's
    /// slot) says nothing about it: the end it signals would be the new
    /// song's, which would stop or skip as soon as its buffer ran low.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_replaced_decode_loop_does_not_signal_its_end() {
        let (engine, _server, mut mixer) = engine_playing_the_clock(ClockReply::Raw).await;
        let slot = engine.gapless.clone();
        let held = slot.lock().await;
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
        while !engine.decoder.lock().await.is_eof() {
            assert!(std::time::Instant::now() < deadline, "the song's end");
            play_out(&mut mixer, 100);
            tokio::time::sleep(std::time::Duration::from_millis(1)).await;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        assert!(!engine.channels.decoder_eof.load(Ordering::Acquire));

        engine.decode_loop.supersede();
        drop(held);
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;

        assert!(!engine.channels.decoder_eof.load(Ordering::Acquire));
    }

    /// A new source starts without the last station's title.
    #[tokio::test]
    async fn a_new_source_drops_the_last_stations_title() {
        let mut engine = CustomAudioEngine::new();
        engine.load_radio_stream("http://example.test/live").await;
        *engine
            .live_icy_metadata
            .clone_arc()
            .write()
            .expect("the slot") = Some("Old Title".to_owned());

        engine.load_radio_stream("http://example.test/other").await;

        assert_eq!(engine.live_icy_metadata.get(), None);
    }

    /// The ticket a reopening seek hands back, or a panic.
    fn reopen_ticket(begun: SeekBegun) -> ReopenTicket {
        match begun {
            SeekBegun::Reopen(ticket) => ticket,
            SeekBegun::Done(outcome) => panic!("the seek did not reopen: {outcome:?}"),
        }
    }

    /// A seek that reopens its stream leaves the engine free while the
    /// server answers: `begin_seek` returns a ticket with nothing stopped,
    /// the old stream plays on, the engine reports the target as its
    /// position, and `finish_seek` lands the answer. Held under the engine
    /// lock, that wait stalled a blend's finalize, the tick and MPRIS for as
    /// long as the server took.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_reopening_seek_waits_for_the_server_without_the_engine() {
        let (mut engine, server, mut mixer) = engine_playing_the_clock(ClockReply::Live).await;
        play_out(&mut mixer, 1_000);

        let ticket = reopen_ticket(engine.begin_seek(6_400).await);
        let shown = engine.position();
        let still_playing = next_heard_ms(&mut mixer);
        let asked_yet = server.requests().len();
        let answer = ticket.open().await;
        let outcome = engine.finish_seek(answer).await;
        let landed = engine.position();
        let heard = next_heard_ms(&mut mixer);
        let failure = engine.take_seek_failure();
        engine.stop().await;

        assert_eq!(shown, 6_400, "the clock shows the target meanwhile");
        assert!(
            still_playing.abs_diff(1_000) <= 20,
            "the old stream plays on: {still_playing}"
        );
        assert_eq!(asked_yet, 1, "begin_seek sends nothing");
        assert_eq!(outcome, SeekOutcome::Settled);
        assert_eq!(landed, 6_400);
        assert!(heard.abs_diff(6_400) <= 20, "{heard}");
        assert_eq!(failure, None);
    }

    /// The track changed while a seek's reopen was out (here the source
    /// generation moves, as every track change moves it): the answer is
    /// dropped. Landed, it would put the old song's stream under the new
    /// song.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_track_change_during_a_seeks_reopen_drops_the_seek() {
        let (mut engine, _server, mut mixer) = engine_playing_the_clock(ClockReply::Live).await;
        play_out(&mut mixer, 1_000);

        let ticket = reopen_ticket(engine.begin_seek(6_400).await);
        engine.channels.source_generation.bump_for_user_action();
        let answer = ticket.open().await;
        let outcome = engine.finish_seek(answer).await;
        let position = engine.position();
        let heard = next_heard_ms(&mut mixer);
        let offset = engine.queue_track_stream().map(|stream| stream.offset_secs);
        let failure = engine.take_seek_failure();
        engine.stop().await;

        assert_eq!(outcome, SeekOutcome::Settled);
        assert!(position.abs_diff(1_000) <= 20, "not moved: {position}");
        assert!(
            heard.abs_diff(1_000) <= 20,
            "the stream is untouched: {heard}"
        );
        assert_eq!(offset, Some(0));
        assert_eq!(failure, None, "a dropped seek says nothing");
    }

    /// A newer seek replaces one whose reopen is still out: only the newer
    /// answer lands, whichever comes back first.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_newer_seek_replaces_one_whose_reopen_is_out() {
        for older_lands_first in [true, false] {
            let (mut engine, _server, mut mixer) = engine_playing_the_clock(ClockReply::Live).await;
            play_out(&mut mixer, 1_000);

            let older = reopen_ticket(engine.begin_seek(3_000).await);
            let newer = reopen_ticket(engine.begin_seek(6_400).await);
            let shown = engine.position();
            let older = older.open().await;
            let newer = newer.open().await;
            if older_lands_first {
                engine.finish_seek(older).await;
                engine.finish_seek(newer).await;
            } else {
                engine.finish_seek(newer).await;
                engine.finish_seek(older).await;
            }
            let landed = engine.position();
            let heard = next_heard_ms(&mut mixer);
            engine.stop().await;

            assert_eq!(shown, 6_400, "the newer target shows");
            assert_eq!(landed, 6_400, "older first: {older_lands_first}");
            assert!(heard.abs_diff(6_400) <= 20, "{heard}");
        }
    }

    /// A drag let go where it was pressed reaches the engine as two seeks to
    /// the same spot. On a track that reopens, the second would be a second
    /// transcode on the server for a stream that already stands there: it
    /// is skipped. A seek to the same spot later on (the song has played on
    /// since) reopens as usual.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_repeat_of_the_seek_that_just_landed_asks_the_server_nothing() {
        let (mut engine, server, mut mixer) = engine_playing_the_clock(ClockReply::Live).await;
        play_out(&mut mixer, 1_000);

        engine.seek(6_400).await;
        let outcome = engine.seek(6_400).await;
        let after_repeat = offsets_after(&server, 1);
        let position = engine.position();
        let heard = next_heard_ms(&mut mixer);
        engine.forget_landed_reopen_for_test();
        engine.seek(6_400).await;
        let after_later = offsets_after(&server, 1);
        engine.stop().await;

        assert_eq!(after_repeat, [Some("6".to_owned())], "one request");
        assert_eq!(outcome, SeekOutcome::Settled);
        assert_eq!(position, 6_400);
        assert!(heard.abs_diff(6_400) <= 20, "{heard}");
        assert_eq!(
            after_later,
            [Some("6".to_owned()), Some("6".to_owned())],
            "a later seek to the same spot reopens"
        );
    }

    /// A relative seek that starts settling while an earlier seek's reopen
    /// is out replaces it: the earlier answer is dropped (it would land a
    /// stream the settling seek is about to replace), and the clock keeps
    /// showing the settling target.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_settling_seek_replaces_one_whose_reopen_is_out() {
        let (mut engine, server, mut mixer) = engine_playing_the_clock(ClockReply::Live).await;
        play_out(&mut mixer, 1_000);

        let ticket = reopen_ticket(engine.begin_seek(3_000).await);
        engine.defer_seek(6_400);
        let answer = ticket.open().await;
        engine.finish_seek(answer).await;
        let shown = engine.position();
        let offset = engine.queue_track_stream().map(|stream| stream.offset_secs);
        let heard = next_heard_ms(&mut mixer);
        engine.stop().await;

        assert_eq!(offsets_after(&server, 1), [Some("3".to_owned())]);
        assert_eq!(shown, 6_400, "the settling target still shows");
        assert_eq!(offset, Some(0), "the earlier answer did not land");
        assert!(
            heard.abs_diff(1_000) <= 20,
            "the old stream plays on: {heard}"
        );
    }

    /// Stop while a seek's reopen is out: the answer is dropped, and the
    /// stopped engine neither starts playing nor shows the target.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_stop_during_a_seeks_reopen_drops_the_seek() {
        let (mut engine, _server, mut mixer) = engine_playing_the_clock(ClockReply::Live).await;
        play_out(&mut mixer, 1_000);

        let ticket = reopen_ticket(engine.begin_seek(6_400).await);
        engine.stop().await;
        let shown = engine.position();
        let answer = ticket.open().await;
        let outcome = engine.finish_seek(answer).await;
        let position = engine.position();
        let state = engine.state();

        assert_ne!(shown, 6_400, "a stopped engine shows no pending target");
        assert_eq!(outcome, SeekOutcome::Settled);
        assert_ne!(position, 6_400);
        assert_eq!(state, PlaybackState::Stopped);
    }

    /// A blend the render thread finished while a seek's reopen waited for
    /// the server is finalized, not cancelled: the next song is already
    /// playing, so the seek (measured on the ended track) is dropped, the
    /// completion fires once, and the source generation moves so the signal
    /// the render thread queued is dropped. Cancelled, the old song came
    /// back at the seek target after the next one had been heard.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_blend_that_ends_during_a_seeks_reopen_is_finalized_not_undone() {
        let (mut engine, server, _mixer) = engine_playing_the_clock(ClockReply::Live).await;
        engine.stop_render_thread();
        let completions = Arc::new(AtomicU32::new(0));
        let counter = completions.clone();
        engine.set_completion_callback(move |_| {
            counter.fetch_add(1, Ordering::SeqCst);
        });
        engine.crossfade.phase = CrossfadePhase::Active {
            decoder: Arc::new(tokio::sync::Mutex::new(Some(skip_ready_decoder(180_000)))),
            incoming_source: "http://example.test/next".to_string(),
        };
        let _keepalive = engine.renderer.lock().force_crossfade_active_for_test();
        let server = Arc::new(server);
        server.set_answer_delay(std::time::Duration::from_secs(1));
        let opened = server.requests().len();
        // The render thread's half, while the server holds its answer, and
        // the generation its signal snapshots.
        let render_thread = {
            let server = server.clone();
            let renderer = engine.renderer.clone();
            let generation = engine.channels.source_generation.clone();
            tokio::spawn(async move {
                let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(3);
                while server.requests().len() == opened && tokio::time::Instant::now() < deadline {
                    tokio::time::sleep(std::time::Duration::from_millis(2)).await;
                }
                renderer.lock().finalize_crossfade();
                generation.current()
            })
        };

        let outcome = engine.seek(6_000).await;
        let signalled_generation = render_thread.await.expect("the render thread");
        let source = engine.source().to_owned();
        let generation = engine.source_generation();
        let idle = engine.crossfade.phase.is_idle();
        engine.stop().await;

        assert_eq!(
            source, "http://example.test/next",
            "the next song stays, the old one is not brought back"
        );
        assert_eq!(outcome, SeekOutcome::Settled, "nothing was abandoned");
        assert!(idle);
        assert_eq!(
            completions.load(Ordering::SeqCst),
            1,
            "the song moves on once"
        );
        assert_ne!(
            generation, signalled_generation,
            "the queued signal fails the staleness gate"
        );
    }

    /// A real blend the render thread finishes while a seek's reopen waits
    /// for a slow server (the engine lock held all that time, so the engine
    /// can't take its half over): the incoming song plays on from where the
    /// blend left it. Its decode loop lost its ring at the renderer's
    /// finalize, read the whole stream at once into nothing, and the song,
    /// promoted at its end, stopped as soon as the blend's audio ran out
    /// (live: cut off 4 s in, then the song after it).
    #[tokio::test(flavor = "multi_thread")]
    async fn a_blend_that_ends_during_a_slow_reopen_keeps_the_incoming_playing() {
        let (engine, server, mut mixer) = engine_crossfading_the_clock().await;
        let completions = Arc::new(AtomicU32::new(0));
        let counter = completions.clone();
        engine.lock().await.set_completion_callback(move |_| {
            counter.fetch_add(1, Ordering::SeqCst);
        });
        let renderer = engine.lock().await.renderer.clone();
        // Into the blend: the trigger at 8 s, then the engine's half.
        pull_until(&mut mixer, &renderer, 8_000);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while engine.lock().await.crossfade.phase.is_idle() {
            assert!(std::time::Instant::now() < deadline, "the blend started");
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
        // The answer comes after the 2 s blend has ended on the render
        // thread, and playback goes on in real time meanwhile.
        server.set_answer_delay(std::time::Duration::from_secs(3));
        let playing = Arc::new(AtomicBool::new(true));
        let player = {
            let playing = playing.clone();
            std::thread::spawn(move || {
                let started = std::time::Instant::now();
                let mut played_ms = 0;
                while playing.load(Ordering::Acquire) {
                    let due = u64::try_from(started.elapsed().as_millis()).unwrap();
                    play_out(&mut mixer, due.saturating_sub(played_ms));
                    played_ms = due;
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
                mixer
            })
        };

        let outcome = engine.lock().await.seek(2_000).await;
        playing.store(false, Ordering::Release);
        let mut mixer = player.join().expect("the player");
        let (source, at_its_end, decoded_ms, position) = {
            let e = engine.lock().await;
            let decoder = e.decoder.lock().await;
            (
                e.source().to_owned(),
                decoder.is_eof(),
                decoder.decoded_ms(),
                e.position(),
            )
        };
        let heard = next_heard_ms(&mut mixer);

        assert_eq!(source, server.song_url("next"), "the blend's song plays");
        assert_eq!(outcome, SeekOutcome::Settled);
        assert!(
            !at_its_end && decoded_ms < 7_000,
            "the incoming was read only as far as it played (decoded {decoded_ms} ms, at \
             its end: {at_its_end})"
        );
        assert!(
            heard > 2_500 && heard.abs_diff(position) <= 300,
            "the song plays on from where the blend left it, under its own clock: heard \
             {heard} ms, clock {position} ms"
        );
        // And on: two more seconds of it, and nothing ends it.
        pull_until(&mut mixer, &renderer, position + 2_000);
        let ended = completions.load(Ordering::SeqCst);
        engine.lock().await.stop().await;
        assert_eq!(ended, 1, "the blend moved the song on once");
    }

    /// The same wait in the gapless window: the old song reaches its end
    /// while the server holds the reopen's answer, and the decode loop swaps
    /// the next song in. The seek, aimed at the old song, is dropped, and the
    /// next song plays on from its start, fed all the while.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_gapless_swap_during_a_slow_reopen_keeps_the_next_song_playing() {
        let (mut engine, server, mut mixer) = engine_playing_the_clock(ClockReply::Live).await;
        let next_url = server.song_url("next");
        let mut next = AudioDecoder::default();
        next.set_expected_duration_ms(Some(CLOCK_MS));
        next.init(&next_url).await.expect("the next song opens");
        engine
            .store_prepared_decoder(
                next,
                next_url.clone(),
                None,
                PreparedTransitionDirectives::from_suppress(false),
            )
            .await;
        let renderer = engine.renderer.clone();
        pull_until(&mut mixer, &renderer, 8_000);
        let server = Arc::new(server);
        server.set_answer_delay(std::time::Duration::from_secs(2));
        let opened = server.requests().len();
        // While the server holds its answer, play on until the decoder (a
        // cushion ahead) has reached the old song's end and the loop swapped
        // the next one in: the swap starts the clock over for the join.
        let player = {
            let server = server.clone();
            let renderer = renderer.clone();
            std::thread::spawn(move || {
                let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
                while server.requests().len() == opened && std::time::Instant::now() < deadline {
                    std::thread::sleep(std::time::Duration::from_millis(2));
                }
                while renderer.lock().position() >= 7_000 && std::time::Instant::now() < deadline {
                    play_out(&mut mixer, 10);
                    std::thread::sleep(std::time::Duration::from_millis(1));
                }
                mixer
            })
        };

        engine.seek(3_000).await;
        let mut mixer = player.join().expect("the player");
        let swapped_in = engine.decoder.lock().await.url() == next_url;
        let completion_pending = engine.gapless_transition_info.lock().await.is_some();
        engine.consume_gapless_transition().await;
        // Past the join: the next song is heard from its start. Played out
        // all at once, two seconds of output can run through the old song's
        // tail and empty the ring before a decode loop short of CPU has
        // written the next song's first samples (a CI runner, 2026-11-14),
        // so an empty ring waits for the loop.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        let mut heard: Vec<u64> = Vec::new();
        while !heard.last().is_some_and(|ms| (1..3_000).contains(ms))
            && std::time::Instant::now() < deadline
        {
            play_out(&mut mixer, 1);
            let ms = next_heard_ms(&mut mixer);
            if ms == 0 {
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
            heard.push(ms);
        }
        let (source, at_its_end) = (
            engine.source().to_owned(),
            engine.decoder.lock().await.is_eof(),
        );
        engine.stop().await;

        assert!(swapped_in, "the swap happened while the reopen waited");
        assert!(
            completion_pending,
            "its completion was waiting on the engine"
        );
        assert_eq!(source, next_url);
        assert!(!at_its_end, "the next song reads on");
        assert!(
            heard.iter().any(|&ms| (1..3_000).contains(&ms)),
            "the next song is heard from its start: {:?}",
            &heard[heard.len().saturating_sub(5)..]
        );
    }

    /// A reopen is bounded as a whole: a server that sends its headers and
    /// first bytes and then stalls while the format probe reads on holds the
    /// engine lock for the reopen's own time, not the probe's read timeouts
    /// (seconds of a frozen UI and MPRIS). The old stream plays on.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_reopen_stalled_after_its_first_bytes_gives_up_in_its_own_time() {
        let (mut engine, server, mut mixer) = engine_playing_the_clock(ClockReply::Live).await;
        play_out(&mut mixer, 1_000);
        engine.set_reopen_answer_timeout_for_test(std::time::Duration::from_millis(300));
        server.set_reply(ClockReply::StallAfterFirstBytes);

        let started = std::time::Instant::now();
        let landed =
            tokio::time::timeout(std::time::Duration::from_secs(3), engine.seek(6_000)).await;
        let took = started.elapsed();
        let failure = engine.take_seek_failure();
        let heard = next_heard_ms(&mut mixer);
        engine.stop().await;

        assert!(
            took < std::time::Duration::from_secs(2) && landed.is_ok(),
            "the seek gave up within its own time ({took:?})"
        );
        assert_eq!(failure, Some(SeekFailure::NoAnswer));
        assert!(
            heard.abs_diff(1_000) <= 20,
            "the old stream plays on: {heard}"
        );
    }

    /// The song's own file answered at an offset, at a size other than the
    /// one the queue's copy of the song holds (the file was retagged since),
    /// is still read as the file: its probed length runs the whole song, so
    /// the seek lands in it at the target. Told by the size alone it was
    /// taken for a cache entry at the offset, and the audio started over
    /// from 0:00 under a clock reading the target.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_reopen_answered_by_the_file_at_a_stale_size_lands_on_the_target() {
        let server = spawn_clock_server(ClockReply::Live).await;
        let mut engine = CustomAudioEngine::new();
        let mut mixer = clock_output(&mut engine).await;
        engine.set_transcode_offset_supported(true);
        let stale_size = clock_wav_from(0).len() as u64 + 2_048;
        engine
            .load_track_with_rg(
                &server.song_url("s1"),
                None,
                Some(CLOCK_MS),
                Some(stale_size),
            )
            .await;
        engine.play().await.expect("the clock plays");
        server.set_reply(ClockReply::Raw);

        engine.seek(6_200).await;
        let heard = next_heard_ms(&mut mixer);
        let offset = engine.queue_track_stream().map(|stream| stream.offset_secs);
        engine.stop().await;

        assert_eq!(heard, 6_200, "audio resumes at the target");
        assert_eq!(offset, Some(0), "the file, read from its start");
    }

    /// A start offset (a pulled queue's saved position) the server answers
    /// with no audio, short of the song's end (ffmpeg wrote nothing from
    /// there), starts the song from its top, as an offset past the end does.
    /// Kept armed instead, the same failing request went out on every Play.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_start_offset_answered_with_no_audio_starts_the_song_from_the_top() {
        let server = spawn_clock_server(ClockReply::PastEndEmpty).await;
        let mut engine = CustomAudioEngine::new();
        let mut mixer = clock_output(&mut engine).await;
        engine.set_transcode_offset_supported(true);
        engine
            .load_track_with_rg(&server.song_url("s1"), None, Some(CLOCK_MS), None)
            .await;
        engine.set_pending_start_ms(3_400);

        let played = engine.play().await;
        assert!(played.is_ok(), "{played:?}");
        let heard = next_heard_ms(&mut mixer);
        let pending = engine.pending_start_ms();
        engine.stop().await;

        assert_eq!(
            offsets_after(&server, 0),
            [Some("3".to_owned()), None],
            "the offset, then the song from its top"
        );
        assert_eq!(heard, 0);
        assert_eq!(pending, None, "the offset is spent");
    }

    /// A busy server keeps the start offset for the next Play: it may well
    /// answer it in a moment.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_busy_server_keeps_a_start_offset_for_the_next_play() {
        let server = spawn_clock_server(ClockReply::TooBusy).await;
        let mut engine = CustomAudioEngine::new();
        let _mixer = clock_output(&mut engine).await;
        engine.set_transcode_offset_supported(true);
        engine
            .load_track_with_rg(&server.song_url("s1"), None, Some(CLOCK_MS), None)
            .await;
        engine.set_pending_start_ms(3_400);

        let played = engine.play().await;

        assert!(played.is_err(), "the server refused");
        assert_eq!(offsets_after(&server, 0), [Some("3".to_owned())]);
        assert_eq!(engine.pending_start_ms(), Some(3_400), "still armed");
    }

    // =========================================================================
    // A requested transcode whose connection drops mid-song resumes there
    // =========================================================================

    /// An engine playing the clock song with a completion counter wired, as
    /// the controller wires one, on a server that honours `timeOffset`;
    /// `url` overrides the requested transcode's URL. Keep the mixer alive.
    async fn clock_engine_with_completion(
        server: &ClockServer,
        url: Option<String>,
    ) -> (
        Arc<tokio::sync::Mutex<CustomAudioEngine>>,
        Arc<AtomicU32>,
        rodio::mixer::MixerSource,
    ) {
        let engine = Arc::new(tokio::sync::Mutex::new(CustomAudioEngine::new()));
        let ended = Arc::new(AtomicU32::new(0));
        let mixer = {
            let mut e = engine.lock().await;
            let mixer = clock_output(&mut e).await;
            e.set_engine_reference(Arc::downgrade(&engine));
            e.set_transcode_offset_supported(true);
            let counter = ended.clone();
            e.set_completion_callback(move |_| {
                counter.fetch_add(1, Ordering::SeqCst);
            });
            let url = url.unwrap_or_else(|| server.song_url("s1"));
            e.load_track_with_rg(&url, None, Some(CLOCK_MS), None).await;
            e.play().await.expect("the clock plays");
            mixer
        };
        (engine, ended, mixer)
    }

    /// Pull the output until the track's completion fires (or `limit`
    /// passes), checking that the clock it plays never repeats and never
    /// jumps: every audible frame names the last one's millisecond or the
    /// next (silence, while the output waits for audio or has no stream, is
    /// skipped). Returns the last millisecond heard.
    fn play_to_the_end(
        mixer: &mut rodio::mixer::MixerSource,
        ended: &AtomicU32,
        limit: std::time::Duration,
    ) -> u64 {
        let deadline = std::time::Instant::now() + limit;
        let mut last = 0;
        while ended.load(Ordering::SeqCst) == 0 && std::time::Instant::now() < deadline {
            for _ in 0..4_800 {
                // No stream on the output at all (between a stop and the
                // next stream) reads as silence too.
                let (Some(left), Some(_right)) = (mixer.next(), mixer.next()) else {
                    break;
                };
                if left == 0.0 {
                    continue;
                }
                let ms = clock_ms_of(left);
                assert!(
                    ms == last || ms == last + 1,
                    "the clock ran {last} ms → {ms} ms"
                );
                last = ms;
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        last
    }

    /// WAV bytes holding the clock's first `ms` (its 44-byte header included).
    fn clock_bytes_through(ms: u64) -> usize {
        44 + usize::try_from(ms * CLOCK_RATE / 1000 * 4).unwrap()
    }

    /// A requested transcode whose connection drops mid-song (live: a proxy
    /// cut it, "error decoding response body", the song then ended 157 s
    /// early with no word) opens again where its audio stopped, at that
    /// whole second with the rest dropped through the preroll, so the song
    /// plays on to its end with nothing repeated or skipped.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_dropped_transcode_resumes_where_it_stopped_and_plays_to_the_end() {
        let server = spawn_clock_server(ClockReply::Live).await;
        server.cut_live_answers(clock_bytes_through(3_000), Some(1));
        let (engine, ended, mut mixer) = clock_engine_with_completion(&server, None).await;

        let last = play_to_the_end(&mut mixer, &ended, std::time::Duration::from_secs(20));
        let lost = engine.lock().await.take_stream_lost();
        let requests = server.requests();
        engine.lock().await.stop().await;

        assert_eq!(ended.load(Ordering::SeqCst), 1, "the song ended once");
        assert!(last >= CLOCK_MS - 5, "played to its end: {last}");
        assert_eq!(
            requests
                .iter()
                .map(LoggedRequest::time_offset)
                .collect::<Vec<_>>(),
            [None, Some("3".to_owned())],
            "one resume, at 3 s"
        );
        assert!(!lost, "nothing was lost");
    }

    /// A server that drops every stream makes the resume give up after its
    /// attempts (3, with a growing wait between them), so it can't loop or
    /// hammer the server: the song then ends where its audio stopped, as
    /// before, and the UI is told once.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_transcode_dropped_every_time_gives_up_after_its_attempts() {
        let server = spawn_clock_server(ClockReply::Live).await;
        server.cut_live_answers(clock_bytes_through(1_000), None);
        let (engine, ended, mut mixer) = clock_engine_with_completion(&server, None).await;
        let cut = hear_cuts(&engine, &ended).await;

        let last = play_to_the_end(&mut mixer, &ended, std::time::Duration::from_secs(20));
        let lost = engine.lock().await.take_stream_lost();
        let lost_again = engine.lock().await.take_stream_lost();
        let requests = server.requests();
        engine.lock().await.stop().await;

        assert_eq!(ended.load(Ordering::SeqCst), 1, "the song ended");
        assert!(last.abs_diff(4_000) <= 5, "where its audio stopped: {last}");
        assert_eq!(
            requests
                .iter()
                .map(LoggedRequest::time_offset)
                .collect::<Vec<_>>(),
            [
                None,
                Some("1".to_owned()),
                Some("2".to_owned()),
                Some("3".to_owned())
            ],
            "three resumes, then no more"
        );
        assert!(lost, "the UI is told");
        assert!(!lost_again, "once");
        assert!(cut.load(Ordering::SeqCst), "the end was none");
    }

    /// Whether the next completion says that its track was cut short; told
    /// beside `ended`, which counts them.
    async fn hear_cuts(
        engine: &tokio::sync::Mutex<CustomAudioEngine>,
        ended: &Arc<AtomicU32>,
    ) -> Arc<AtomicBool> {
        let cut = Arc::new(AtomicBool::new(false));
        let (told, counter) = (cut.clone(), ended.clone());
        let mut engine = engine.lock().await;
        engine.set_completion_callback(move |completion| {
            told.store(completion.cut_short(), Ordering::SeqCst);
            counter.fetch_add(1, Ordering::SeqCst);
        });
        cut
    }

    /// At Original quality nothing reopens a stream: where its bytes end, the
    /// song ends like any other, with no word to the user. Its completion says
    /// so.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_file_that_stops_in_the_middle_ends_cut_short() {
        let server = spawn_clock_server(ClockReply::Raw).await;
        server.cut_the_file_at(clock_bytes_through(4_000));
        let (engine, ended, mut mixer) = clock_engine_with_completion(&server, None).await;
        let cut = hear_cuts(&engine, &ended).await;

        let last = play_to_the_end(&mut mixer, &ended, std::time::Duration::from_secs(20));
        let lost = engine.lock().await.take_stream_lost();
        engine.lock().await.stop().await;

        assert_eq!(ended.load(Ordering::SeqCst), 1, "the song ended once");
        assert!(last.abs_diff(4_000) <= 5, "in the middle: {last}");
        assert!(cut.load(Ordering::SeqCst), "and not at its end");
        assert!(!lost, "no toast");
    }

    /// The same song read to its end, and one a seek ended.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_song_played_or_sought_to_its_end_is_not_cut_short() {
        for sought in [false, true] {
            let server = spawn_clock_server(ClockReply::Raw).await;
            let (engine, ended, mut mixer) = clock_engine_with_completion(&server, None).await;
            let cut = hear_cuts(&engine, &ended).await;
            if sought {
                engine.lock().await.seek(CLOCK_MS).await;
            }
            play_to_the_end(&mut mixer, &ended, std::time::Duration::from_secs(20));
            engine.lock().await.stop().await;
            assert_eq!(ended.load(Ordering::SeqCst), 1, "sought: {sought}");
            assert!(!cut.load(Ordering::SeqCst), "sought: {sought}");
        }
    }

    #[test]
    fn an_end_counts_as_early_past_the_slack_and_what_was_trimmed() {
        assert!(!ended_early(190_000, 200_000, false), "5 % off");
        assert!(ended_early(189_999, 200_000, false));
        assert!(!ended_early(8_000, 10_000, false), "two seconds off");
        assert!(ended_early(7_999, 10_000, false));
        assert!(!ended_early(500, 0, false), "nobody knows its length");
        // A trimmed intro may have been 15 seconds.
        assert!(!ended_early(175_000, 200_000, true));
        assert!(ended_early(174_999, 200_000, true));
        assert!(!ended_early(u64::MAX, 200_000, true));
    }

    /// The verdict on the track that ends goes out with its own completion, by
    /// whichever way the next one comes, and is used up.
    #[tokio::test]
    async fn the_verdict_on_an_end_rides_with_its_completion() {
        for blended in [true, false] {
            let mut engine = CustomAudioEngine::new();
            let told = Arc::new(parking_lot::Mutex::new(Vec::new()));
            let tell = told.clone();
            engine.set_completion_callback(move |completion| {
                tell.lock().push(completion.cut_short());
            });
            for cut_short in [true, false] {
                if cut_short {
                    engine.channels.cut_short.store(true, Ordering::Release);
                }
                if blended {
                    engine.crossfade.phase = CrossfadePhase::Active {
                        decoder: Arc::new(tokio::sync::Mutex::new(Some(skip_ready_decoder(
                            180_000,
                        )))),
                        incoming_source: "http://example.test/next".to_string(),
                    };
                    engine.finalize_crossfade_engine().await;
                } else {
                    engine.on_decoder_finished().await;
                }
            }
            assert_eq!(told.lock().as_slice(), [true, false], "blended: {blended}");

            // A new source: the verdict was the old song's.
            engine.channels.cut_short.store(true, Ordering::Release);
            engine
                .set_source(
                    "http://127.0.0.1:9/rest/stream?id=x".to_string(),
                    crate::audio::SourceKind::Track,
                    None,
                    None,
                )
                .await;
            assert!(!engine.take_cut_short());
        }
    }

    /// A stream that ends cleanly is the song's end, never a drop, however
    /// short of its length it is: no request follows it.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_transcode_that_ends_cleanly_is_not_resumed() {
        let server = spawn_clock_server(ClockReply::Live).await;
        server.end_live_answers_at(clock_bytes_through(5_000));
        let (engine, ended, mut mixer) = clock_engine_with_completion(&server, None).await;
        let cut = hear_cuts(&engine, &ended).await;

        let last = play_to_the_end(&mut mixer, &ended, std::time::Duration::from_secs(20));
        let lost = engine.lock().await.take_stream_lost();
        let requests = server.requests().len();
        engine.lock().await.stop().await;

        assert_eq!(ended.load(Ordering::SeqCst), 1);
        assert!(last.abs_diff(5_000) <= 5, "{last}");
        assert_eq!(requests, 1, "nothing reopened");
        assert!(!lost);
        assert!(cut.load(Ordering::SeqCst), "half of it is missing");
    }

    /// A connection that drops within the song's last moments (inside the
    /// end tolerance) is its end too: nothing is left worth a new transcode.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_drop_at_the_songs_end_is_its_end() {
        let server = spawn_clock_server(ClockReply::Live).await;
        server.cut_live_answers(clock_bytes_through(CLOCK_MS - 5), Some(1));
        let (engine, ended, mut mixer) = clock_engine_with_completion(&server, None).await;
        let cut = hear_cuts(&engine, &ended).await;

        play_to_the_end(&mut mixer, &ended, std::time::Duration::from_secs(20));
        let lost = engine.lock().await.take_stream_lost();
        let requests = server.requests().len();
        engine.lock().await.stop().await;

        assert_eq!(ended.load(Ordering::SeqCst), 1);
        assert_eq!(requests, 1, "nothing reopened");
        assert!(!lost);
        assert!(!cut.load(Ordering::SeqCst));
    }

    /// A transcode the server forced on its own (no `format` in nokkvi's
    /// URL) is never reopened by nokkvi: a drop ends it as before.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_dropped_transcode_nokkvi_did_not_ask_for_is_not_resumed() {
        let server = spawn_clock_server(ClockReply::Live).await;
        server.cut_live_answers(clock_bytes_through(2_000), None);
        let url = format!(
            "{}/rest/stream?id=s1&u=nk&t=token&s=salt&f=json&v=1.8.0&c=nokkvi&_=1",
            server.base
        );
        let (engine, ended, mut mixer) = clock_engine_with_completion(&server, Some(url)).await;

        let last = play_to_the_end(&mut mixer, &ended, std::time::Duration::from_secs(20));
        let lost = engine.lock().await.take_stream_lost();
        let requests = server.requests();
        engine.lock().await.stop().await;

        assert_eq!(ended.load(Ordering::SeqCst), 1);
        assert!(last.abs_diff(2_000) <= 5, "{last}");
        assert!(
            requests.iter().all(|r| r.time_offset().is_none()),
            "nothing reopened at an offset: {requests:?}"
        );
        assert!(!lost);
    }

    /// A track change while a dropped transcode's last resume is out keeps
    /// "the server stopped sending this song" off the new song: the loop that
    /// gives up was superseded, so it says nothing.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_resume_that_gives_up_after_a_track_change_says_nothing() {
        let server = spawn_clock_server(ClockReply::Live).await;
        server.cut_live_answers(clock_bytes_through(1_000), Some(1));
        let (engine, _ended, _mixer) = clock_engine_with_completion(&server, None).await;
        // Every resume (a request at an offset) is refused, slowly.
        server.set_reply(ClockReply::TooBusy);
        server.set_answer_delay(std::time::Duration::from_millis(800));
        let old_decoder = engine.lock().await.decoder.clone();
        // The decode loop reads ahead to the cut on its own; wait for its
        // third and last resume to go out.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while server.requests().len() < 4 {
            assert!(
                std::time::Instant::now() < deadline,
                "{:?}",
                server.requests()
            );
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }

        engine
            .lock()
            .await
            .load_track_with_rg(&server.song_url("s2"), None, Some(CLOCK_MS), None)
            .await;
        // The old loop ends once its last resume is refused.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while Arc::strong_count(&old_decoder) > 1 && std::time::Instant::now() < deadline {
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
        let loop_ended = Arc::strong_count(&old_decoder) == 1;
        let lost = engine.lock().await.take_stream_lost();
        engine.lock().await.stop().await;

        assert!(loop_ended, "the old decode loop ended");
        assert!(!lost, "nothing is said on the new song");
    }

    /// A lost stream the UI has not been told of yet is the old song's: a
    /// track change drops it.
    #[tokio::test]
    async fn a_track_change_drops_an_untold_lost_stream() {
        let mut engine = CustomAudioEngine::new();
        engine.channels.stream_lost.store(true, Ordering::Release);

        engine
            .load_track_with_rg("http://example.test/rest/stream?id=other", None, None, None)
            .await;

        assert!(!engine.take_stream_lost());
    }
}
