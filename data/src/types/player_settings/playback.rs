//! Playback normalization settings — AGC level and mode (off / AGC / ReplayGain).

use serde::{Deserialize, Serialize};

use crate::define_labeled_enum;

/// Seek-step bounds and default, in seconds — how far the Seek Backward /
/// Seek Forward keys jump per press. Single source of truth shared by the
/// enforcement clamp in `SettingsManager::set_seek_step`, the slider's
/// declared `min`/`max` in the general settings table, and the UI-side
/// `SeekState` default used until the settings load. 1 s is a fine nudge;
/// 60 s leaps through a long mix.
pub const SEEK_STEP_MIN_SECS: u32 = 1;
pub const SEEK_STEP_MAX_SECS: u32 = 60;
pub const SEEK_STEP_DEFAULT_SECS: u32 = 5;

/// Crossfade duration bounds, in seconds. Single source of truth shared by the
/// enforcement clamp in `SettingsManager::set_crossfade_duration` and the
/// slider's declared `min`/`max` in the playback settings table, so the slider
/// can never offer a value the setter would silently truncate.
pub const CROSSFADE_DURATION_MIN_SECS: u32 = 1;
pub const CROSSFADE_DURATION_MAX_SECS: u32 = 12;

/// Minimum-track-length bounds and default, in seconds — the floor below
/// which a transition plays gapless instead of crossfading. Single source of
/// truth shared by the enforcement clamp in
/// `SettingsManager::set_crossfade_min_track`, the slider's declared
/// `min`/`max` in the playback settings table, and the renderer's
/// arm-gate default. 0 = blend everything with a known duration; the
/// 10 s default preserves the historical hardcoded floor.
pub const CROSSFADE_MIN_TRACK_MIN_SECS: u32 = 0;
pub const CROSSFADE_MIN_TRACK_MAX_SECS: u32 = 60;
pub const CROSSFADE_MIN_TRACK_DEFAULT_SECS: u32 = 10;

/// Transport-fade (pause/resume/stop ramp) duration bounds and default, in
/// milliseconds. Single source of truth shared by the enforcement clamps in
/// `SettingsManager::set_fade_pause_ms` / `set_fade_stop_ms`, the sliders'
/// declared `min`/`max` in the playback settings table, the engine's
/// defensive clamp in `set_transport_fades`, and the renderer's seeded
/// default. 20 ms barely rounds the cut edge; 500 ms is a slow dip/swell.
pub const TRANSPORT_FADE_MS_MIN: u32 = 20;
pub const TRANSPORT_FADE_MS_MAX: u32 = 500;
pub const TRANSPORT_FADE_MS_DEFAULT: u32 = 100;

/// M8 "Gap / Overlap Trim" bounds, in seconds. Single source of truth shared
/// by the enforcement clamp in `SettingsManager::set_crossfade_offset_secs`,
/// the slider's declared `min`/`max` in the playback settings table, and the
/// engine's defensive clamp in `set_crossfade_offset`. Negative = the blend
/// starts early (overlap trims the outgoing tail); positive = silence held
/// between tracks; 0 = untouched transitions.
pub const CROSSFADE_OFFSET_MIN_SECS: i32 = -2;
pub const CROSSFADE_OFFSET_MAX_SECS: i32 = 2;

/// "Fade on Skip" duration bounds and default, in seconds (M7). Single
/// source of truth shared by the enforcement clamp in
/// `SettingsManager::set_fade_skip_secs`, the slider's declared `min`/`max`
/// in the playback settings table, and the engine's defensive clamp in
/// `set_skip_fade`. Used for both modes: the skip-crossfade overlap length
/// and the Boundary Fade ease-out length.
pub const FADE_SKIP_SECS_MIN: u32 = 1;
pub const FADE_SKIP_SECS_MAX: u32 = 4;
pub const FADE_SKIP_SECS_DEFAULT: u32 = 2;

/// Scrobble-threshold bounds, as a whole percentage of the track. The slider
/// works in these percentages; `PersistedPlayerSettings` stores the fraction
/// (`SCROBBLE_THRESHOLD_MIN` / `_MAX`). Shared by the setter clamp, the
/// load-time `validate()`, and the slider's declared `min`/`max`.
pub const SCROBBLE_THRESHOLD_PCT_MIN: u32 = 25;
pub const SCROBBLE_THRESHOLD_PCT_MAX: u32 = 90;
pub const SCROBBLE_THRESHOLD_MIN: f64 = SCROBBLE_THRESHOLD_PCT_MIN as f64 / 100.0;
pub const SCROBBLE_THRESHOLD_MAX: f64 = SCROBBLE_THRESHOLD_PCT_MAX as f64 / 100.0;

/// Rating-reminder percentage bounds (percent of the track played before the
/// reminder fires). Shared by the setter clamp, the load-time `validate()`,
/// and the slider's declared `min`/`max`.
pub const RATING_REMINDER_PERCENT_MIN: u32 = 60;
pub const RATING_REMINDER_PERCENT_MAX: u32 = 90;

/// ReplayGain pre-amp and untagged-fallback bounds, in dB. Shared by both
/// setter clamps, the load-time `validate()`, and both sliders.
pub const REPLAY_GAIN_DB_MIN: f32 = -15.0;
pub const REPLAY_GAIN_DB_MAX: f32 = 15.0;

/// Sound-effects volume bounds (linear gain). Shared by the setter clamp and
/// the load-time `validate()`.
pub const SFX_VOLUME_MIN: f64 = 0.0;
pub const SFX_VOLUME_MAX: f64 = 1.0;

/// Lyrics text-size bounds: a multiplier on the lyric text, on top of the
/// lyrics panel's own fit to its size (1.0 = the size lyrics always drew at).
/// Shared by the setter clamp, the load-time `validate()`, the slider's
/// declared `min`/`max`, and the viewport.
pub const LYRICS_TEXT_SIZE_MIN: f32 = 0.5;
pub const LYRICS_TEXT_SIZE_MAX: f32 = 2.0;
pub const LYRICS_TEXT_SIZE_DEFAULT: f32 = 1.0;
const _: () = assert!(
    LYRICS_TEXT_SIZE_MIN < LYRICS_TEXT_SIZE_DEFAULT
        && LYRICS_TEXT_SIZE_DEFAULT < LYRICS_TEXT_SIZE_MAX
);

define_labeled_enum! {
    /// Volume normalization level — controls the AGC target loudness.
    ///
    /// Maps to rodio's `AutomaticGainControlSettings::target_level`.
    /// Serializes to lowercase strings for redb storage.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
    #[serde(rename_all = "lowercase")]
    pub enum NormalizationLevel {
        /// Reduced loudness, maximum headroom (target_level = 0.6)
        Quiet { label: "Quiet", wire: "quiet" },
        /// Maintain original perceived level (target_level = 1.0)
        #[default]
        Normal { label: "Normal", wire: "normal" },
        /// Boost quiet tracks more aggressively (target_level = 1.4)
        Loud { label: "Loud", wire: "loud" },
    }
}

impl NormalizationLevel {
    /// AGC target level for this normalization level.
    pub fn target_level(self) -> f32 {
        match self {
            Self::Quiet => 0.6,
            Self::Normal => 1.0,
            Self::Loud => 1.4,
        }
    }
}

define_labeled_enum! {
    /// Volume normalization mode — selects between off, real-time AGC, or
    /// static ReplayGain (track or album scope).
    ///
    /// AGC is rodio's `automatic_gain_control` source; ReplayGain modes use
    /// pre-computed loudness tags (`replay_gain.track_gain` /
    /// `replay_gain.album_gain`) read from the Subsonic API.
    ///
    /// Serializes to snake_case strings for redb storage.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum VolumeNormalizationMode {
        /// No normalization. Decoded audio passes through unchanged.
        #[default]
        Off { label: "Off", wire: "off" },
        /// Static gain from per-track ReplayGain tag.
        ReplayGainTrack { label: "ReplayGain (Track)", wire: "replay_gain_track" },
        /// Static gain from per-album ReplayGain tag (preserves within-album dynamics).
        ReplayGainAlbum { label: "ReplayGain (Album)", wire: "replay_gain_album" },
        /// Real-time automatic gain control.
        Agc { label: "AGC", wire: "agc" },
    }
}

impl VolumeNormalizationMode {
    pub fn is_replay_gain(self) -> bool {
        matches!(self, Self::ReplayGainTrack | Self::ReplayGainAlbum)
    }

    pub fn prefers_album(self) -> bool {
        matches!(self, Self::ReplayGainAlbum)
    }
}

define_labeled_enum! {
    /// When the rate-this-track desktop reminder fires.
    ///
    /// `OnScrobble` fires the instant the server confirms a play (the scrobble
    /// submission lands), which means the listener genuinely heard most of the
    /// track. `PercentagePlayed` fires once a configurable fraction of the
    /// track has elapsed (position-based, see `rating_reminder_percent`).
    ///
    /// Serializes to snake_case strings for redb storage.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum RatingReminderTrigger {
        /// Fire when the track's play is confirmed (scrobbled) by the server.
        #[default]
        OnScrobble { label: "On Scrobble", wire: "on_scrobble" },
        /// Fire once a configurable percentage of the track has played.
        PercentagePlayed { label: "Percentage Played", wire: "percentage_played" },
    }
}

impl RatingReminderTrigger {
    /// Whether this trigger fires off the position-based percentage threshold
    /// (as opposed to the scrobble-confirmed edge).
    pub fn is_percentage(self) -> bool {
        matches!(self, Self::PercentagePlayed)
    }

    /// Whether this trigger fires off the scrobble-confirmed edge.
    pub fn is_scrobble(self) -> bool {
        matches!(self, Self::OnScrobble)
    }
}

define_labeled_enum! {
    /// When a song change shows a desktop notification.
    ///
    /// `WhenUnfocused` is silent while nokkvi's window has the keyboard focus;
    /// a window that is visible but unfocused, and one closed to the tray,
    /// both count as unfocused.
    ///
    /// Serializes to snake_case strings for redb storage.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum SongChangeNotification {
        /// No notification.
        #[default]
        Off { label: "Off", wire: "off" },
        /// Only while nokkvi's window is not focused, or is closed.
        WhenUnfocused { label: "When Unfocused", wire: "when_unfocused" },
        /// Every song change.
        Always { label: "Always", wire: "always" },
    }
}

impl SongChangeNotification {
    /// Whether a song change is announced with nokkvi's window focused or not.
    pub fn announces(self, window_focused: bool) -> bool {
        match self {
            Self::Off => false,
            Self::WhenUnfocused => !window_focused,
            Self::Always => true,
        }
    }
}

define_labeled_enum! {
    /// Crossfade gain-curve shape — how the outgoing/incoming gains sweep
    /// across the blend.
    ///
    /// `EqualPower` (the default) is the true equal-power pair `cos`/`sin`
    /// (first power): the gains' POWER sum (`out² + in²`) is 1 at every
    /// point, so perceived loudness holds steady through the middle of the
    /// fade for uncorrelated material (i.e. two different songs — the normal
    /// track-boundary case). `ConstantGain` is the historical `cos²`/`sin²`
    /// pair whose AMPLITUDE sum (`out + in`) is 1 — equal-power only for
    /// correlated content, it dips ~3 dB at the midpoint on uncorrelated
    /// material (a softer center some prefer for same-album blends).
    /// `Linear` is a plain straight-line ramp with harder ends.
    ///
    /// All three curves cross at progress 0.5 (the visualizer-handoff point)
    /// and hit exactly 1.0 at their full-gain endpoints (which the
    /// bit-perfect unity snap depends on — see `fade_gains`).
    ///
    /// Serializes to snake_case strings for redb storage.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum CrossfadeCurve {
        /// True equal-power cos/sin — flat loudness for uncorrelated tracks.
        #[default]
        EqualPower { label: "Equal Power", wire: "equal_power" },
        /// cos²/sin² constant amplitude-sum — softer center, ~3 dB midpoint dip.
        ConstantGain { label: "Constant Gain", wire: "constant_gain" },
        /// Straight-line ramp — constant amplitude-sum with harder ends.
        Linear { label: "Linear", wire: "linear" },
    }
}

impl CrossfadeCurve {
    /// Cycle to the next curve: EqualPower → ConstantGain → Linear →
    /// EqualPower. Mirrors [`BitPerfectMode::next`]'s shape (the settings row
    /// cycles via option badges; this exists for a future cycle hotkey).
    pub fn next(self) -> Self {
        match self {
            Self::EqualPower => Self::ConstantGain,
            Self::ConstantGain => Self::Linear,
            Self::Linear => Self::EqualPower,
        }
    }
}

define_labeled_enum! {
    /// "Fade on Skip" mode (M7; clicks joined in M10) — what a manual skip
    /// (Next/Previous, or clicking a track to start it) does to the sound
    /// instead of a hard cut.
    ///
    /// `Off` keeps the historical instant cut. `BoundaryFade` ramps the
    /// outgoing track to silence over `fade_skip_secs` before the hard load
    /// (single stream, no overlap — the M2 onset ramp then softens the
    /// incoming edge). `Crossfade` overlaps and blends the outgoing into the
    /// skipped-to track like an automatic track change, falling back to the
    /// boundary fade (or the plain cut) when a blend is blocked — format
    /// mismatch under bit-perfect, tracks under the minimum-length floor, or
    /// nothing audibly playing.
    ///
    /// Serializes to snake_case strings for redb storage.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum FadeOnSkip {
        /// Manual skips hard-cut instantly (the historical behavior).
        #[default]
        Off { label: "Off", wire: "off" },
        /// Ease the outgoing track out, then start the next one fresh.
        BoundaryFade { label: "Boundary Fade", wire: "boundary_fade" },
        /// Overlap and blend the outgoing track into the skipped-to track.
        Crossfade { label: "Crossfade", wire: "crossfade" },
    }
}

define_labeled_enum! {
    /// Bit-perfect output mode — three states cycled by the player-bar button
    /// (Off → Strict → Relaxed → Off).
    ///
    /// `Strict` and `Relaxed` both build bit-perfect streams (EQ + software
    /// volume + limiter bypassed, the DAC fed each track at its native rate).
    /// They differ ONLY at track transitions:
    /// - `Strict` hard-cuts every transition — a crossfade blends two streams
    ///   with a gain envelope, which can never be bit-perfect.
    /// - `Relaxed` allows a crossfade between adjacent tracks that share the
    ///   same sample rate AND channel count (the few-second blend itself is not
    ///   bit-perfect; cross-rate / cross-channel changes still hard-cut, since
    ///   the DAC can't re-clock mid-blend without resampling the incoming
    ///   track). A crossfade only fires when the user's Crossfade setting is on.
    ///
    /// Serializes to snake_case strings for redb storage. Legacy `bit_perfect`
    /// records held a bool (`true`/`false`); a custom deserializer maps
    /// `true → Strict`, `false → Off` (see `settings.rs` / `toml_settings.rs`).
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum BitPerfectMode {
        /// Normal DSP path: EQ, software volume, limiter, and crossfade active.
        #[default]
        Off { label: "Off", wire: "off" },
        /// Untouched samples to the DAC; every track change hard-cuts.
        Strict { label: "Strict", wire: "strict" },
        /// Untouched samples, but same-rate tracks may crossfade.
        Relaxed { label: "Relaxed", wire: "relaxed" },
    }
}

impl BitPerfectMode {
    /// Whether streams should be built bit-perfect (DSP bypass + native-rate
    /// sink). True for both `Strict` and `Relaxed`; only `Off` uses the normal
    /// DSP path.
    pub fn builds_bit_perfect(self) -> bool {
        !matches!(self, Self::Off)
    }

    /// Cycle to the next mode for the player-bar button: Off → Strict →
    /// Relaxed → Off.
    pub fn next(self) -> Self {
        match self {
            Self::Off => Self::Strict,
            Self::Strict => Self::Relaxed,
            Self::Relaxed => Self::Off,
        }
    }
}

/// Field-level shim used by `#[serde(deserialize_with = ...)]` on the
/// `bit_perfect` fields of `PersistedPlayerSettings` and `TomlSettings`.
///
/// Accepts the new enum wire format (`"off"` / `"strict"` / `"relaxed"`) and
/// the legacy bool from the pre-tri-state era (`true` → `Strict`,
/// `false` → `Off`) in the same field, so upgrading does not reset users'
/// existing preference. Mirrors [`deserialize_rounded_mode_with_bool_compat`].
///
/// [`deserialize_rounded_mode_with_bool_compat`]: super::deserialize_rounded_mode_with_bool_compat
pub fn deserialize_bit_perfect_with_bool_compat<'de, D>(
    deserializer: D,
) -> Result<BitPerfectMode, D::Error>
where
    D: serde::Deserializer<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Repr {
        Bool(bool),
        Mode(BitPerfectMode),
    }
    match Repr::deserialize(deserializer)? {
        Repr::Bool(true) => Ok(BitPerfectMode::Strict),
        Repr::Bool(false) => Ok(BitPerfectMode::Off),
        Repr::Mode(mode) => Ok(mode),
    }
}

define_labeled_enum! {
    /// Cover-art blur behind the synced-lyrics overlay — how strongly the
    /// Queue cover frosts while lyrics display. Applied by CPU-blurring the
    /// cover bitmap once per track (cached), never per frame; `Off` leaves
    /// the art sharp and skips the work entirely.
    ///
    /// Serializes to lowercase strings for redb storage.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
    #[serde(rename_all = "lowercase")]
    pub enum LyricsBackdropBlur {
        /// No blur — the cover stays sharp under the lyrics scrim.
        #[default]
        Off { label: "Off", wire: "off" },
        /// A gentle soften — detail readable through the frost.
        Light { label: "Light", wire: "light" },
        /// A true frosted-glass read — shapes survive, detail goes.
        Medium { label: "Medium", wire: "medium" },
        /// Melts the cover to pure color wash.
        Heavy { label: "Heavy", wire: "heavy" },
    }
}

impl LyricsBackdropBlur {
    /// Gaussian sigma for the blur pass, tuned for the ≤800 px working image
    /// the blur pipeline downscales to. `None` = no blur (skip the pipeline).
    pub fn sigma(self) -> Option<f32> {
        match self {
            Self::Off => None,
            Self::Light => Some(6.0),
            Self::Medium => Some(14.0),
            Self::Heavy => Some(28.0),
        }
    }
}

define_labeled_enum! {
    /// How the lyrics overlay lights the active line when the sheet carries
    /// word timing (a TTML or enhanced-LRC sidecar, the server's cue layer).
    /// A line without word timing keeps the whole-line accent whatever this
    /// says, so a plain or line-synced sheet never changes.
    ///
    /// Serializes to lowercase strings for redb storage.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
    #[serde(rename_all = "lowercase")]
    pub enum LyricsWordHighlight {
        /// The whole active line in accent, as for a line-synced sheet.
        Off { label: "Off", wire: "off" },
        /// The accent floods each word left to right as it is sung (karaoke).
        #[default]
        Sweep { label: "Sweep", wire: "sweep" },
        /// Each word lights up whole as its moment comes.
        Word { label: "Word", wire: "word" },
    }
}

define_labeled_enum! {
    /// The Lyrics setting: whether lyrics show over the Queue cover and in
    /// Theater Mode.
    ///
    /// On disk it keeps the key and the values of the bool it replaced
    /// (`lyrics_enabled = false` / `true`), so a config.toml or redb store
    /// written before the mode existed loads unchanged and an older nokkvi
    /// still reads what this one writes. The hand-written serde impls below
    /// own that wire; Auto, which the bool never had, writes `"auto"`. The
    /// `wire` strings are what `Display` prints, and they all load.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
    pub enum LyricsMode {
        /// No lyrics, and none looked up.
        #[default]
        Off { label: "Off", wire: "off" },
        /// Lyrics over the cover for every song (a note when a song has none).
        On { label: "On", wire: "on" },
        /// Lyrics over the cover only for songs that have some. Every song is
        /// looked up while a lyrics surface shows, overlay hidden or not.
        Auto { label: "Auto", wire: "auto" },
    }
}

impl LyricsMode {
    /// Whether the playing song's lyrics are looked up and kept: every mode
    /// but Off.
    pub fn is_active(self) -> bool {
        !matches!(self, Self::Off)
    }
}

impl Serialize for LyricsMode {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Off => serializer.serialize_bool(false),
            Self::On => serializer.serialize_bool(true),
            Self::Auto => serializer.serialize_str("auto"),
        }
    }
}

impl<'de> Deserialize<'de> for LyricsMode {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct ModeVisitor;

        impl serde::de::Visitor<'_> for ModeVisitor {
            type Value = LyricsMode;

            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(r#"true, false, "off", "on" or "auto""#)
            }

            fn visit_bool<E: serde::de::Error>(self, v: bool) -> Result<LyricsMode, E> {
                Ok(if v { LyricsMode::On } else { LyricsMode::Off })
            }

            fn visit_str<E: serde::de::Error>(self, v: &str) -> Result<LyricsMode, E> {
                match v {
                    "off" => Ok(LyricsMode::Off),
                    "on" => Ok(LyricsMode::On),
                    "auto" => Ok(LyricsMode::Auto),
                    other => Err(E::unknown_variant(other, &["off", "on", "auto"])),
                }
            }
        }

        deserializer.deserialize_any(ModeVisitor)
    }
}

define_labeled_enum! {
    /// Where lyric lines sit across the lyrics panel (the Queue cover and
    /// Theater Mode): against the left edge, centered, or against the right
    /// edge. Each row of a wrapped line follows it.
    ///
    /// Serializes to lowercase strings for redb storage and config.toml.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
    #[serde(rename_all = "lowercase")]
    pub enum LyricsAlignment {
        /// Every line starts at the left inset.
        Left { label: "Left", wire: "left" },
        /// Every line is centered across the panel (the default).
        #[default]
        Center { label: "Center", wire: "center" },
        /// Every line ends at the right inset.
        Right { label: "Right", wire: "right" },
    }
}

define_labeled_enum! {
    /// How far the lyric lines around the current one fade (the Lyrics:
    /// Other Lines setting). Normal is the fade lyrics always had; Bright
    /// keeps the other lines nearly as legible as the current one, Dim and
    /// Faint push them back so the current line stands alone. A plain
    /// (untimed) sheet keeps its full-brightness band whatever this says and
    /// fades past it by the same steps.
    ///
    /// Serializes to lowercase strings for redb storage and config.toml.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
    #[serde(rename_all = "lowercase")]
    pub enum LyricsOtherLines {
        /// A light fade: the far lines stay readable.
        Bright { label: "Bright", wire: "bright" },
        /// The fade lyrics always had (the default).
        #[default]
        Normal { label: "Normal", wire: "normal" },
        /// A deeper fade than Normal.
        Dim { label: "Dim", wire: "dim" },
        /// The far lines all but vanish: the current line stands alone.
        Faint { label: "Faint", wire: "faint" },
    }
}

define_labeled_enum! {
    /// The Skip Low-Rated Songs setting: the highest star rating Autoplay and
    /// Instant Mix leave out of the songs they pick themselves
    /// (`types::instant_mix::instant_mix_keeps`). One star (the default) is
    /// the rule the two always had. Unrated songs always stay in, and what
    /// the user queues or plays by hand is never filtered.
    ///
    /// Serializes to snake_case strings for redb storage and config.toml
    /// (`skip_low_rated = "two_stars"`).
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum SkipLowRated {
        /// Leave out songs rated one star (the default).
        #[default]
        OneStar { label: "1 star", wire: "one_star" },
        /// Leave out songs rated one or two stars.
        TwoStars { label: "2 stars and below", wire: "two_stars" },
        /// Leave out songs rated one, two or three stars.
        ThreeStars { label: "3 stars and below", wire: "three_stars" },
    }
}

impl SkipLowRated {
    /// The highest rating left out: 1, 2 or 3 stars.
    pub const fn max_stars(self) -> u32 {
        match self {
            Self::OneStar => 1,
            Self::TwoStars => 2,
            Self::ThreeStars => 3,
        }
    }

    /// Whether a song with `rating` is left out: rated at least one star and
    /// at most [`Self::max_stars`]. Unrated (`None`) and a cleared rating
    /// (`Some(0)`) stay in.
    pub fn skips(self, rating: Option<u32>) -> bool {
        rating.is_some_and(|stars| (1..=self.max_stars()).contains(&stars))
    }
}

define_labeled_enum! {
    /// What nokkvi asks the server to stream a queue song as: the file as it
    /// is (Original), or a smaller Opus or MP3 copy the server makes on the
    /// fly, capped at [`StreamMaxBitrate`]. Which songs actually get the
    /// copy is decided per song by `types::stream_quality::stream_params`.
    ///
    /// Serializes to lowercase strings for redb storage and config.toml.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
    #[serde(rename_all = "lowercase")]
    pub enum StreamFormat {
        /// Every song streams as its own file (the default).
        #[default]
        Original { label: "Original", wire: "original" },
        /// Bigger songs stream as Opus.
        Opus { label: "Opus", wire: "opus" },
        /// Bigger songs stream as MP3 (a piped MP3 carries no gapless info,
        /// so joins can gain a short gap).
        Mp3 { label: "MP3", wire: "mp3" },
    }
}

define_labeled_enum! {
    /// The bitrate cap a transcoded stream is asked for (Navidrome's
    /// `maxBitRate`, in kbps). Used only when [`StreamFormat`] is not
    /// Original.
    ///
    /// Serializes as the plain number of kbps (`stream_max_bitrate = 128` in
    /// config.toml, `128` in redb); only the listed rates load.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
    pub enum StreamMaxBitrate {
        Kbps64 { label: "64 kbps", wire: "64" },
        Kbps96 { label: "96 kbps", wire: "96" },
        /// The default: Opus at 128 kbps is hard to tell from the original.
        #[default]
        Kbps128 { label: "128 kbps", wire: "128" },
        Kbps160 { label: "160 kbps", wire: "160" },
        Kbps192 { label: "192 kbps", wire: "192" },
        Kbps256 { label: "256 kbps", wire: "256" },
        Kbps320 { label: "320 kbps", wire: "320" },
    }
}

impl StreamMaxBitrate {
    /// Every rate, lowest first (the row's order).
    pub const ALL: [Self; 7] = [
        Self::Kbps64,
        Self::Kbps96,
        Self::Kbps128,
        Self::Kbps160,
        Self::Kbps192,
        Self::Kbps256,
        Self::Kbps320,
    ];

    /// The cap in kbps, as the stream URL's `maxBitRate` carries it.
    pub const fn kbps(self) -> u32 {
        match self {
            Self::Kbps64 => 64,
            Self::Kbps96 => 96,
            Self::Kbps128 => 128,
            Self::Kbps160 => 160,
            Self::Kbps192 => 192,
            Self::Kbps256 => 256,
            Self::Kbps320 => 320,
        }
    }

    /// The rate for `kbps`, or `None` for a number that is not one of the
    /// listed rates.
    pub fn from_kbps(kbps: u32) -> Option<Self> {
        Self::ALL.into_iter().find(|rate| rate.kbps() == kbps)
    }

    /// The listed rate a hand-written number loads as: the highest one at
    /// or below `kbps`, and the lowest (64) for anything under that. A cap
    /// is never raised past what was written, except up to the floor.
    pub fn at_most(kbps: i64) -> Self {
        Self::ALL
            .into_iter()
            .rev()
            .find(|rate| i64::from(rate.kbps()) <= kbps)
            .unwrap_or(Self::Kbps64)
    }
}

impl Serialize for StreamMaxBitrate {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_u32(self.kbps())
    }
}

/// Any whole number loads (snapped by [`StreamMaxBitrate::at_most`]), so a
/// hand-edited `stream_max_bitrate = 200` in config.toml becomes 192 instead
/// of making the whole `[settings]` section unreadable; this snap is the
/// key's load-time clamp (`every_numeric_setting_is_clamped_on_load`).
impl<'de> Deserialize<'de> for StreamMaxBitrate {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        i64::deserialize(deserializer).map(Self::at_most)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LYRICS_MODES: [LyricsMode; 3] = [LyricsMode::Off, LyricsMode::On, LyricsMode::Auto];

    #[derive(Serialize, Deserialize)]
    struct LyricsWrapper {
        lyrics_enabled: LyricsMode,
    }

    #[test]
    fn lyrics_mode_keeps_the_bool_wire_for_off_and_on() {
        for (mode, json, toml_line) in [
            (
                LyricsMode::Off,
                r#"{"lyrics_enabled":false}"#,
                "lyrics_enabled = false",
            ),
            (
                LyricsMode::On,
                r#"{"lyrics_enabled":true}"#,
                "lyrics_enabled = true",
            ),
        ] {
            let w = LyricsWrapper {
                lyrics_enabled: mode,
            };
            assert_eq!(serde_json::to_string(&w).unwrap(), json, "{mode:?}");
            assert_eq!(toml::to_string(&w).unwrap().trim(), toml_line, "{mode:?}");
        }
    }

    #[test]
    fn lyrics_mode_loads_the_legacy_bools_and_its_wire_strings() {
        for (raw, want) in [
            ("true", LyricsMode::On),
            ("false", LyricsMode::Off),
            (r#""on""#, LyricsMode::On),
            (r#""off""#, LyricsMode::Off),
        ] {
            let json = format!(r#"{{"lyrics_enabled":{raw}}}"#);
            let w: LyricsWrapper = serde_json::from_str(&json).unwrap();
            assert_eq!(w.lyrics_enabled, want, "json {raw}");
            let w: LyricsWrapper = toml::from_str(&format!("lyrics_enabled = {raw}")).unwrap();
            assert_eq!(w.lyrics_enabled, want, "toml {raw}");
        }
        // Every mode's Display string is one the reader takes back.
        for mode in LYRICS_MODES {
            let json = format!(r#"{{"lyrics_enabled":"{mode}"}}"#);
            let w: LyricsWrapper = serde_json::from_str(&json).unwrap();
            assert_eq!(w.lyrics_enabled, mode);
        }
    }

    #[test]
    fn lyrics_mode_auto_round_trips_as_a_string() {
        let w = LyricsWrapper {
            lyrics_enabled: LyricsMode::Auto,
        };
        assert_eq!(
            serde_json::to_string(&w).unwrap(),
            r#"{"lyrics_enabled":"auto"}"#
        );
        let toml_line = toml::to_string(&w).unwrap();
        assert_eq!(toml_line.trim(), r#"lyrics_enabled = "auto""#);
        let back: LyricsWrapper = toml::from_str(&toml_line).unwrap();
        assert_eq!(back.lyrics_enabled, LyricsMode::Auto);
    }

    #[test]
    fn lyrics_mode_rejects_an_unknown_value() {
        assert!(
            serde_json::from_str::<LyricsWrapper>(r#"{"lyrics_enabled":"sometimes"}"#).is_err()
        );
        assert!(serde_json::from_str::<LyricsWrapper>(r#"{"lyrics_enabled":1}"#).is_err());
    }

    #[test]
    fn lyrics_mode_labels_round_trip() {
        for mode in LYRICS_MODES {
            assert_eq!(LyricsMode::from_label(mode.as_label()), mode);
        }
        assert_eq!(LyricsMode::LABELS, ["Off", "On", "Auto"]);
    }

    #[test]
    fn volume_normalization_mode_default_is_off() {
        assert_eq!(
            VolumeNormalizationMode::default(),
            VolumeNormalizationMode::Off
        );
    }

    #[test]
    fn volume_normalization_mode_serde_roundtrip() {
        let modes = [
            VolumeNormalizationMode::Off,
            VolumeNormalizationMode::Agc,
            VolumeNormalizationMode::ReplayGainTrack,
            VolumeNormalizationMode::ReplayGainAlbum,
        ];
        for mode in modes {
            let json = serde_json::to_string(&mode).unwrap();
            let deserialized: VolumeNormalizationMode = serde_json::from_str(&json).unwrap();
            assert_eq!(mode, deserialized);
        }
    }

    #[test]
    fn volume_normalization_mode_serializes_to_snake_case() {
        assert_eq!(
            serde_json::to_string(&VolumeNormalizationMode::Off).unwrap(),
            "\"off\""
        );
        assert_eq!(
            serde_json::to_string(&VolumeNormalizationMode::Agc).unwrap(),
            "\"agc\""
        );
        assert_eq!(
            serde_json::to_string(&VolumeNormalizationMode::ReplayGainTrack).unwrap(),
            "\"replay_gain_track\""
        );
        assert_eq!(
            serde_json::to_string(&VolumeNormalizationMode::ReplayGainAlbum).unwrap(),
            "\"replay_gain_album\""
        );
    }

    #[test]
    fn volume_normalization_mode_label_roundtrip() {
        for mode in [
            VolumeNormalizationMode::Off,
            VolumeNormalizationMode::Agc,
            VolumeNormalizationMode::ReplayGainTrack,
            VolumeNormalizationMode::ReplayGainAlbum,
        ] {
            assert_eq!(VolumeNormalizationMode::from_label(mode.as_label()), mode);
        }
    }

    #[test]
    fn volume_normalization_mode_classifiers() {
        assert!(VolumeNormalizationMode::ReplayGainTrack.is_replay_gain());
        assert!(VolumeNormalizationMode::ReplayGainAlbum.is_replay_gain());
        assert!(VolumeNormalizationMode::ReplayGainAlbum.prefers_album());
        assert!(!VolumeNormalizationMode::ReplayGainTrack.prefers_album());
    }

    #[test]
    fn crossfade_curve_default_is_equal_power() {
        assert_eq!(CrossfadeCurve::default(), CrossfadeCurve::EqualPower);
    }

    #[test]
    fn crossfade_curve_cycles_equal_power_constant_gain_linear() {
        assert_eq!(
            CrossfadeCurve::EqualPower.next(),
            CrossfadeCurve::ConstantGain
        );
        assert_eq!(CrossfadeCurve::ConstantGain.next(), CrossfadeCurve::Linear);
        assert_eq!(CrossfadeCurve::Linear.next(), CrossfadeCurve::EqualPower);
    }

    #[test]
    fn crossfade_curve_serde_roundtrip_and_snake_case() {
        for curve in [
            CrossfadeCurve::EqualPower,
            CrossfadeCurve::ConstantGain,
            CrossfadeCurve::Linear,
        ] {
            let json = serde_json::to_string(&curve).unwrap();
            let back: CrossfadeCurve = serde_json::from_str(&json).unwrap();
            assert_eq!(curve, back);
        }
        assert_eq!(
            serde_json::to_string(&CrossfadeCurve::EqualPower).unwrap(),
            "\"equal_power\""
        );
        assert_eq!(
            serde_json::to_string(&CrossfadeCurve::ConstantGain).unwrap(),
            "\"constant_gain\""
        );
    }

    #[test]
    fn crossfade_curve_label_roundtrip() {
        for curve in [
            CrossfadeCurve::EqualPower,
            CrossfadeCurve::ConstantGain,
            CrossfadeCurve::Linear,
        ] {
            assert_eq!(CrossfadeCurve::from_label(curve.as_label()), curve);
        }
    }

    #[test]
    fn fade_on_skip_default_is_off() {
        assert_eq!(FadeOnSkip::default(), FadeOnSkip::Off);
    }

    #[test]
    fn fade_on_skip_serde_roundtrip_and_snake_case() {
        for mode in [
            FadeOnSkip::Off,
            FadeOnSkip::BoundaryFade,
            FadeOnSkip::Crossfade,
        ] {
            let json = serde_json::to_string(&mode).unwrap();
            let back: FadeOnSkip = serde_json::from_str(&json).unwrap();
            assert_eq!(mode, back);
        }
        assert_eq!(
            serde_json::to_string(&FadeOnSkip::BoundaryFade).unwrap(),
            "\"boundary_fade\""
        );
    }

    #[test]
    fn fade_on_skip_label_roundtrip() {
        for mode in [
            FadeOnSkip::Off,
            FadeOnSkip::BoundaryFade,
            FadeOnSkip::Crossfade,
        ] {
            assert_eq!(FadeOnSkip::from_label(mode.as_label()), mode);
        }
    }

    #[test]
    fn bit_perfect_mode_default_is_off() {
        assert_eq!(BitPerfectMode::default(), BitPerfectMode::Off);
    }

    #[test]
    fn bit_perfect_mode_cycles_off_strict_relaxed_off() {
        assert_eq!(BitPerfectMode::Off.next(), BitPerfectMode::Strict);
        assert_eq!(BitPerfectMode::Strict.next(), BitPerfectMode::Relaxed);
        assert_eq!(BitPerfectMode::Relaxed.next(), BitPerfectMode::Off);
    }

    #[test]
    fn bit_perfect_mode_builds_bit_perfect_for_strict_and_relaxed_only() {
        assert!(!BitPerfectMode::Off.builds_bit_perfect());
        assert!(BitPerfectMode::Strict.builds_bit_perfect());
        assert!(BitPerfectMode::Relaxed.builds_bit_perfect());
    }

    #[test]
    fn bit_perfect_mode_serde_roundtrip_and_snake_case() {
        for mode in [
            BitPerfectMode::Off,
            BitPerfectMode::Strict,
            BitPerfectMode::Relaxed,
        ] {
            let json = serde_json::to_string(&mode).unwrap();
            let back: BitPerfectMode = serde_json::from_str(&json).unwrap();
            assert_eq!(mode, back);
        }
        assert_eq!(
            serde_json::to_string(&BitPerfectMode::Relaxed).unwrap(),
            "\"relaxed\""
        );
    }

    #[test]
    fn bit_perfect_mode_label_roundtrip() {
        for mode in [
            BitPerfectMode::Off,
            BitPerfectMode::Strict,
            BitPerfectMode::Relaxed,
        ] {
            assert_eq!(BitPerfectMode::from_label(mode.as_label()), mode);
        }
    }

    #[derive(Deserialize)]
    struct BitPerfectWrapper {
        #[serde(deserialize_with = "deserialize_bit_perfect_with_bool_compat")]
        bit_perfect: BitPerfectMode,
    }

    #[test]
    fn legacy_bit_perfect_bool_true_loads_as_strict() {
        let w: BitPerfectWrapper = serde_json::from_str(r#"{"bit_perfect": true}"#).unwrap();
        assert_eq!(w.bit_perfect, BitPerfectMode::Strict);
    }

    #[test]
    fn legacy_bit_perfect_bool_false_loads_as_off() {
        let w: BitPerfectWrapper = serde_json::from_str(r#"{"bit_perfect": false}"#).unwrap();
        assert_eq!(w.bit_perfect, BitPerfectMode::Off);
    }

    #[test]
    fn new_bit_perfect_string_loads_as_mode() {
        let w: BitPerfectWrapper = serde_json::from_str(r#"{"bit_perfect": "relaxed"}"#).unwrap();
        assert_eq!(w.bit_perfect, BitPerfectMode::Relaxed);
    }

    #[test]
    fn legacy_bit_perfect_bool_compat_roundtrips_through_toml() {
        // config.toml stored a bool pre-migration; confirm the same shim works
        // under the toml deserializer, not just serde_json.
        let w: BitPerfectWrapper = toml::from_str("bit_perfect = true").unwrap();
        assert_eq!(w.bit_perfect, BitPerfectMode::Strict);
        let w: BitPerfectWrapper = toml::from_str(r#"bit_perfect = "relaxed""#).unwrap();
        assert_eq!(w.bit_perfect, BitPerfectMode::Relaxed);
    }

    #[test]
    fn lyrics_alignment_wire_and_labels() {
        for (mode, wire, label) in [
            (LyricsAlignment::Left, "left", "Left"),
            (LyricsAlignment::Center, "center", "Center"),
            (LyricsAlignment::Right, "right", "Right"),
        ] {
            assert_eq!(serde_json::to_string(&mode).unwrap(), format!("\"{wire}\""));
            assert_eq!(mode.to_string(), wire, "Display is the wire string");
            assert_eq!(LyricsAlignment::from_label(label), mode);
            let back: LyricsAlignment = serde_json::from_str(&format!("\"{wire}\"")).unwrap();
            assert_eq!(back, mode);
        }
        assert_eq!(LyricsAlignment::LABELS, ["Left", "Center", "Right"]);
        assert_eq!(LyricsAlignment::default(), LyricsAlignment::Center);
    }

    #[test]
    fn lyrics_other_lines_wire_and_labels() {
        for (mode, wire, label) in [
            (LyricsOtherLines::Bright, "bright", "Bright"),
            (LyricsOtherLines::Normal, "normal", "Normal"),
            (LyricsOtherLines::Dim, "dim", "Dim"),
            (LyricsOtherLines::Faint, "faint", "Faint"),
        ] {
            assert_eq!(serde_json::to_string(&mode).unwrap(), format!("\"{wire}\""));
            assert_eq!(mode.to_string(), wire, "Display is the wire string");
            assert_eq!(LyricsOtherLines::from_label(label), mode);
            let back: LyricsOtherLines = serde_json::from_str(&format!("\"{wire}\"")).unwrap();
            assert_eq!(back, mode);
        }
        assert_eq!(
            LyricsOtherLines::LABELS,
            ["Bright", "Normal", "Dim", "Faint"]
        );
        assert_eq!(LyricsOtherLines::default(), LyricsOtherLines::Normal);
    }

    #[test]
    fn stream_format_round_trips_its_wire_and_labels_and_defaults_to_original() {
        for (format, wire, label) in [
            (StreamFormat::Original, "original", "Original"),
            (StreamFormat::Opus, "opus", "Opus"),
            (StreamFormat::Mp3, "mp3", "MP3"),
        ] {
            assert_eq!(
                serde_json::to_string(&format).unwrap(),
                format!("\"{wire}\"")
            );
            assert_eq!(format.to_string(), wire, "Display is the wire string");
            assert_eq!(StreamFormat::from_label(label), format);
            let back: StreamFormat = serde_json::from_str(&format!("\"{wire}\"")).unwrap();
            assert_eq!(back, format);
        }
        assert_eq!(StreamFormat::LABELS, ["Original", "Opus", "MP3"]);
        assert_eq!(StreamFormat::default(), StreamFormat::Original);
    }

    #[test]
    fn skip_low_rated_round_trips_its_wire_and_labels_and_defaults_to_one_star() {
        for (skip, wire, label) in [
            (SkipLowRated::OneStar, "one_star", "1 star"),
            (SkipLowRated::TwoStars, "two_stars", "2 stars and below"),
            (SkipLowRated::ThreeStars, "three_stars", "3 stars and below"),
        ] {
            assert_eq!(serde_json::to_string(&skip).unwrap(), format!("\"{wire}\""));
            assert_eq!(skip.to_string(), wire, "Display is the wire string");
            assert_eq!(SkipLowRated::from_label(label), skip);
            let back: SkipLowRated = serde_json::from_str(&format!("\"{wire}\"")).unwrap();
            assert_eq!(back, skip);
        }
        assert_eq!(
            SkipLowRated::LABELS,
            ["1 star", "2 stars and below", "3 stars and below"]
        );
        assert_eq!(SkipLowRated::default(), SkipLowRated::OneStar);
    }

    #[test]
    fn skip_low_rated_leaves_out_ratings_up_to_its_cutoff_and_never_unrated() {
        let cases = [
            (
                SkipLowRated::OneStar,
                [false, false, true, false, false, false, false],
            ),
            (
                SkipLowRated::TwoStars,
                [false, false, true, true, false, false, false],
            ),
            (
                SkipLowRated::ThreeStars,
                [false, false, true, true, true, false, false],
            ),
        ];
        let ratings = [None, Some(0), Some(1), Some(2), Some(3), Some(4), Some(5)];
        for (skip, want) in cases {
            for (rating, skipped) in ratings.into_iter().zip(want) {
                assert_eq!(skip.skips(rating), skipped, "{skip:?} on {rating:?}");
            }
        }
    }

    #[derive(Serialize, Deserialize)]
    struct BitrateWrapper {
        stream_max_bitrate: StreamMaxBitrate,
    }

    #[test]
    fn stream_max_bitrate_is_a_plain_number_on_both_wires_and_defaults_to_128() {
        for (rate, kbps, label) in [
            (StreamMaxBitrate::Kbps64, 64, "64 kbps"),
            (StreamMaxBitrate::Kbps96, 96, "96 kbps"),
            (StreamMaxBitrate::Kbps128, 128, "128 kbps"),
            (StreamMaxBitrate::Kbps160, 160, "160 kbps"),
            (StreamMaxBitrate::Kbps192, 192, "192 kbps"),
            (StreamMaxBitrate::Kbps256, 256, "256 kbps"),
            (StreamMaxBitrate::Kbps320, 320, "320 kbps"),
        ] {
            assert_eq!(rate.kbps(), kbps);
            assert_eq!(StreamMaxBitrate::from_kbps(kbps), Some(rate));
            assert_eq!(StreamMaxBitrate::from_label(label), rate);
            assert_eq!(rate.to_string(), kbps.to_string(), "Display is the wire");
            assert_eq!(serde_json::to_string(&rate).unwrap(), kbps.to_string());
            let w = BitrateWrapper {
                stream_max_bitrate: rate,
            };
            let line = format!("stream_max_bitrate = {kbps}");
            assert_eq!(toml::to_string(&w).unwrap().trim(), line);
            let back: BitrateWrapper = toml::from_str(&line).unwrap();
            assert_eq!(back.stream_max_bitrate, rate);
        }
        assert_eq!(
            StreamMaxBitrate::LABELS,
            [
                "64 kbps", "96 kbps", "128 kbps", "160 kbps", "192 kbps", "256 kbps", "320 kbps"
            ]
        );
        assert_eq!(StreamMaxBitrate::default(), StreamMaxBitrate::Kbps128);
    }

    #[test]
    fn a_hand_written_max_bitrate_loads_as_the_listed_rate_at_or_below_it() {
        assert_eq!(StreamMaxBitrate::from_kbps(200), None);
        for (written, loads) in [
            ("200", StreamMaxBitrate::Kbps192),
            ("319", StreamMaxBitrate::Kbps256),
            ("1000000", StreamMaxBitrate::Kbps320),
            ("63", StreamMaxBitrate::Kbps64),
            ("0", StreamMaxBitrate::Kbps64),
            ("-5", StreamMaxBitrate::Kbps64),
        ] {
            let w: BitrateWrapper = toml::from_str(&format!("stream_max_bitrate = {written}"))
                .unwrap_or_else(|e| panic!("{written} must load: {e}"));
            assert_eq!(w.stream_max_bitrate, loads, "{written}");
            let json: StreamMaxBitrate = serde_json::from_str(written).unwrap();
            assert_eq!(json, loads, "{written} from redb");
        }
        // Not a number at all is still an error, like any other mistyped key.
        assert!(toml::from_str::<BitrateWrapper>("stream_max_bitrate = \"128\"").is_err());
    }

    #[test]
    fn song_change_notification_asks_the_window_only_when_unfocused() {
        use SongChangeNotification::{Always, Off, WhenUnfocused};
        for (setting, focused, announces) in [
            (Off, true, false),
            (Off, false, false),
            (WhenUnfocused, true, false),
            (WhenUnfocused, false, true),
            (Always, true, true),
            (Always, false, true),
        ] {
            assert_eq!(
                setting.announces(focused),
                announces,
                "{setting:?}, focused: {focused}"
            );
        }
        assert_eq!(SongChangeNotification::default(), Off);
    }
}
