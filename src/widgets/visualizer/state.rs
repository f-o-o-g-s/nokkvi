//! Shared visualizer state
//!
//! Manages FFT processing and shared state between UI and audio callback.
//! Uses a pure-Rust SpectrumEngine (RustFFT) for DSP — no C/FFI dependencies.
//! Configuration is loaded from config.toml and hot-reloadable.

use std::{
    num::NonZero,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, AtomicUsize, Ordering},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use nokkvi_data::audio::spectrum::{self, SpectrumEngine};
use parking_lot::{Mutex, RwLock};
use tracing::{debug, trace};

use super::{
    VisualizationMode,
    flash::FlashField,
    horizon::{HorizonRows, RowShape},
    milkdrop::MilkdropShared,
    particles::ParticleSystem,
    reflection::{KickRipples, RIPPLE_SLOTS, WATER_LINE},
    tunnel::TunnelRings,
};
use crate::visualizer_config::VisualizerConfig;

/// Maximum number of bars the FFT can meaningfully produce for a given sample rate.
///
/// Delegates to the SpectrumEngine's calculation (treble_buffer_size / 2).
pub(super) fn max_bars_for_sample_rate(sample_rate: u32) -> usize {
    spectrum::max_bars_for_sample_rate(sample_rate)
}

/// Linearly interpolate FFT output (fft_count bins) to a larger visual bar count.
///
/// Each visual bar maps to a fractional position in the FFT output and lerps
/// between the two nearest bins. Adjacent frequency bins are naturally correlated,
/// so the interpolation is visually seamless.
pub(super) fn interpolate_bars(fft_output: &[f64], visual_count: usize) -> Vec<f64> {
    let fft_count = fft_output.len();
    if fft_count == 0 || visual_count == 0 {
        return vec![0.0; visual_count];
    }
    if visual_count <= fft_count {
        // No upsampling needed — just truncate (shouldn't happen in practice)
        return fft_output[..visual_count].to_vec();
    }

    let mut result = Vec::with_capacity(visual_count);
    let scale = (fft_count - 1) as f64 / (visual_count - 1) as f64;

    for i in 0..visual_count {
        let pos = i as f64 * scale;
        let idx_lo = (pos as usize).min(fft_count - 1);
        let idx_hi = (idx_lo + 1).min(fft_count - 1);
        let frac = pos - idx_lo as f64;
        let value = fft_output[idx_lo] * (1.0 - frac) + fft_output[idx_hi] * frac;
        result.push(value);
    }

    result
}

/// S16 full-scale magnitude. The audio tap scales each PCM sample by `32767.0`
/// (`streaming_source.rs`), so dividing by `32768.0` normalizes the waveform to
/// roughly `[-1.0, 1.0]` (a hair under, by design — leaves headroom).
const WAVEFORM_FULL_SCALE: f32 = 32768.0;

/// Samples in one tick's chunk at `sample_rate`: a 60th of a second of stereo
/// frames, at least 256. Counted in frames so a chunk never ends between a
/// frame's two channels (a 60th of a second at 22.05 kHz is an odd number of
/// samples).
fn chunk_size_for(sample_rate: u32) -> usize {
    ((sample_rate / VisualizerTiming::TICK_RATE_HZ) as usize).max(256) * 2
}

/// Mix a raw interleaved-stereo PCM chunk (L,R,L,R… in S16-range `f64`, the same
/// buffer the FFT eats) down to a normalized mono `f32` buffer (~`[-1.0, 1.0]`).
fn chunk_to_mono(samples: &[f64]) -> Vec<f32> {
    let frames = samples.len() / 2;
    let mut out = Vec::with_capacity(frames);
    for f in 0..frames {
        let l = samples[f * 2];
        let r = samples[f * 2 + 1];
        let mono = ((l + r) * 0.5) as f32 / WAVEFORM_FULL_SCALE;
        out.push(mono.clamp(-1.0, 1.0));
    }
    out
}

/// Nearest-resample `mono[start..start + window]` to `out_len` points. Indices
/// clamp to the buffer, so an over-long window simply repeats the last sample.
fn resample_window(mono: &[f32], start: usize, window: usize, out_len: usize) -> Vec<f32> {
    if out_len == 0 {
        return Vec::new();
    }
    if window == 0 || mono.is_empty() {
        return vec![0.0; out_len];
    }
    let last = mono.len() - 1;
    let mut out = Vec::with_capacity(out_len);
    for j in 0..out_len {
        let idx = (start + j * window / out_len).min(last);
        out.push(mono[idx]);
    }
    out
}

/// Build the ring waveform from a raw PCM chunk: mix to mono and resample the
/// whole chunk to the ring point count, plotted directly around the ring.
///
/// Deliberately raw — no phase trigger and no seam closure. The ring shows a
/// small radius step where it closes at angle 0, because an audio window's
/// first and last samples are unrelated. Earlier mirror / detrend / taper "seam
/// fixes" hid that step but smoothed the trace and cost waveform purity; the
/// true time-domain trace is shown instead.
fn raw_waveform(samples: &[f64], out_len: usize) -> Vec<f32> {
    let mono = chunk_to_mono(samples);
    let frames = mono.len();
    resample_window(&mono, 0, frames, out_len)
}

// ========================================
// Spectrum Engine Initialization Helper
// ========================================

/// Build a new SpectrumEngine instance with the given parameters.
///
/// Centralized function to ensure consistent configuration across all initialization sites:
/// - `new()` - Initial construction
/// - `apply_config()` - Config hot-reload
/// - `reinit_engine_with_current_sample_rate()` - Sample rate change
/// - `apply_pending_resize()` - Window resize
/// - `reset()` - Track change
fn build_spectrum_engine(
    bar_count: usize,
    sample_rate: u32,
    config: &SharedVisualizerConfig,
) -> Option<SpectrumEngine> {
    let cfg = config.read();
    let (auto_sensitivity, noise_reduction, lower_cutoff, higher_cutoff) = (
        cfg.auto_sensitivity,
        cfg.noise_reduction,
        cfg.lower_cutoff_freq,
        // A low-rate stream holds nothing above half its rate, so the cutoff
        // stops there: the engine refuses a higher one.
        cfg.higher_cutoff_freq.min(sample_rate / 2),
    );
    drop(cfg);

    SpectrumEngine::new(
        bar_count,
        sample_rate,
        auto_sensitivity,
        noise_reduction,
        lower_cutoff,
        higher_cutoff,
    )
    .ok()
}

/// Shared config type alias for convenience
pub(crate) type SharedVisualizerConfig = Arc<RwLock<VisualizerConfig>>;

// ========================================
// Visualizer tick rate (60 Hz family)
// ========================================

/// Visualizer timing constants derived from the 60 Hz tick rate.
///
/// All three constants are const-fn-arithmeticked from `TICK_RATE_HZ` so a
/// future agent re-tunes the family by changing a single value. Replaces
/// scattered 16667 / 16670 / 16.67 / 0.01667 literals that had each been
/// transcribed by hand and drifted by ≤ 0.5 µs/frame coincidentally.
///
/// Integer division on `TICK_INTERVAL` yields 16_666_666 ns (1e9 / 60 with
/// a 40 ns remainder dropped). The f64 / f32 variants use the exact
/// `repeating` representation at their precision.
pub(crate) struct VisualizerTiming;

impl VisualizerTiming {
    /// Tick rate in Hz. The FFT thread targets this, peak decay and flash
    /// effects are scaled to it, and the GPU shader's animation clock is
    /// driven from elapsed time at this cadence.
    pub(crate) const TICK_RATE_HZ: u32 = 60;
    /// One tick as a `Duration` — used by `thread::sleep` budgeting and
    /// by `apply_peak_decay_step` as the per-frame decrement.
    pub(crate) const TICK_INTERVAL: Duration =
        Duration::from_nanos(1_000_000_000_u64 / Self::TICK_RATE_HZ as u64);
    /// One tick in milliseconds as `f64` — used by the peak-fade math
    /// (`tick_ms / peak_fade_time_ms` per frame).
    pub(crate) const TICK_INTERVAL_MS_F64: f64 = 1000.0 / Self::TICK_RATE_HZ as f64;
    /// Ticks with no audio arriving before the FFT thread idles: longer than
    /// the UI's visualizer settle (`state::VISUALIZER_SETTLE`, 4 s), so the
    /// bars and peaks have fallen before the worker stops ticking.
    pub(crate) const IDLE_AFTER_EMPTY_TICKS: u32 = Self::TICK_RATE_HZ * 5;
    /// How often an idle FFT thread looks for audio again: the first bars of
    /// a resumed track show within this.
    pub(crate) const IDLE_POLL: Duration = Duration::from_millis(50);
}

// ========================================
// Consolidated Inner Structs
// ========================================

/// Output buffers read by the GPU renderer
/// Groups all display-related data behind a single lock
#[derive(Clone)]
struct DisplayBuffers {
    /// Frequency bar values (0.0-1.0 normalized)
    bars: Vec<f64>,
    /// Time-domain waveform points (signed, ~-1.0..1.0) for the circular
    /// oscilloscope (Scope mode). Snapshotted from the raw PCM chunk in
    /// `tick()` instead of the FFT magnitudes. Same length as `bars` so it
    /// rides the existing `bar_buffer` upload (one point per ring vertex).
    waveform: Vec<f32>,
    /// Scope particle field snapshot: two `vec4`s per particle —
    /// `[x, y, size, alpha, colour_t, _, _, _]` in normalized ring-space (see
    /// `particles.rs`). Independent of `bar_count` (sized to the particle
    /// count), so `resize()` leaves it alone.
    particles: Vec<[f32; 8]>,
    /// Bars / Lines Horizon rows snapshot (see `horizon.rs`), empty while the
    /// Horizon is off. Independent of `bar_count`, like `particles`.
    horizon: Vec<[f32; 8]>,
    /// Scope Tunnel snapshot (see `tunnel.rs`), empty while the Tunnel is off.
    tunnel: Vec<f32>,
    /// Peak bar values (0.0-1.0 normalized) - tracks recent maximums
    peak_bars: Vec<f64>,
    /// Alpha values for each peak (1.0 = visible, 0.0 = hidden) - for fade mode
    peak_alphas: Vec<f64>,
    /// Flash intensity for each bar (0.0-1.0, decays over time)
    flash_intensities: Vec<f32>,
    /// Dirty flag: true when data has changed and needs GPU upload
    dirty: bool,
}

impl DisplayBuffers {
    fn new(bar_count: usize) -> Self {
        let s = Self {
            bars: vec![0.0; bar_count],
            waveform: vec![0.0; bar_count],
            particles: Vec::new(),
            horizon: Vec::new(),
            tunnel: Vec::new(),
            peak_bars: vec![0.0; bar_count],
            peak_alphas: vec![1.0; bar_count],
            flash_intensities: vec![0.0; bar_count],
            dirty: false,
        };
        debug_assert_eq!(s.bars.len(), s.peak_bars.len());
        debug_assert_eq!(s.bars.len(), s.peak_alphas.len());
        debug_assert_eq!(s.bars.len(), s.flash_intensities.len());
        debug_assert_eq!(s.bars.len(), s.waveform.len());
        s
    }

    fn resize(&mut self, bar_count: usize) {
        self.bars = vec![0.0; bar_count];
        self.waveform = vec![0.0; bar_count];
        self.peak_bars = vec![0.0; bar_count];
        self.peak_alphas = vec![1.0; bar_count];
        self.flash_intensities = vec![0.0; bar_count];
        debug_assert_eq!(self.bars.len(), self.peak_bars.len());
        debug_assert_eq!(self.bars.len(), self.peak_alphas.len());
        debug_assert_eq!(self.bars.len(), self.flash_intensities.len());
        debug_assert_eq!(self.bars.len(), self.waveform.len());
    }

    fn clear(&mut self) {
        for bar in self.bars.iter_mut() {
            *bar = 0.0;
        }
        for sample in self.waveform.iter_mut() {
            *sample = 0.0;
        }
        self.particles.clear();
        self.horizon.clear();
        self.tunnel.clear();
        for peak in self.peak_bars.iter_mut() {
            *peak = 0.0;
        }
        for alpha in self.peak_alphas.iter_mut() {
            *alpha = 1.0;
        }
        for flash in self.flash_intensities.iter_mut() {
            *flash = 0.0;
        }
        self.dirty = true;
    }
}

/// Peak animation state (internal to tick)
/// Groups peak decay state that's only used during tick processing
#[derive(Clone)]
struct PeakState {
    /// Hold time for each peak (Duration remaining before decay starts)
    hold_times: Vec<Duration>,
    /// Decay velocities for each peak (accelerating fall)
    velocities: Vec<f64>,
}

const PEAK_INITIAL_VELOCITY: f64 = 0.01;

/// Minimum delta above the current peak required to register a "new" peak.
///
/// Tiny rises (≤ 0.001) instead fall through to the invariant clamp, which
/// bumps the peak up without resetting hold/velocity/alpha to fresh values
/// — a deliberate "refresh" that extends an existing peak rather than
/// re-arming it.
const PEAK_UPDATE_THRESHOLD: f64 = 0.001;

impl PeakState {
    fn new(bar_count: usize) -> Self {
        let s = Self {
            hold_times: vec![Duration::ZERO; bar_count],
            velocities: vec![PEAK_INITIAL_VELOCITY; bar_count],
        };
        debug_assert_eq!(s.hold_times.len(), s.velocities.len());
        s
    }

    fn resize(&mut self, bar_count: usize) {
        self.hold_times = vec![Duration::ZERO; bar_count];
        self.velocities = vec![PEAK_INITIAL_VELOCITY; bar_count];
        debug_assert_eq!(self.hold_times.len(), self.velocities.len());
    }
}

/// Flash effect state (internal to tick)
/// Groups effect processing state
#[derive(Clone)]
struct EffectState {
    /// Beat-highlight flash field: onset events, their baseline, and the
    /// per-bar render published to `DisplayBuffers::flash_intensities`
    flash: FlashField,
}

impl EffectState {
    fn new(bar_count: usize) -> Self {
        Self {
            flash: FlashField::new(bar_count),
        }
    }

    fn resize(&mut self, bar_count: usize) {
        self.flash.resize(bar_count);
    }

    fn clear(&mut self, bar_count: usize) {
        self.flash.resize(bar_count);
    }
}

/// Audio processing state
/// Groups smoothing and sync tracking
#[derive(Clone)]
struct ProcessingState {
    /// Number of samples processed since last reset (for sync calculation)
    processed_samples: u64,
}

impl ProcessingState {
    fn new(_bar_count: usize) -> Self {
        Self {
            processed_samples: 0,
        }
    }

    fn clear(&mut self, _bar_count: usize) {
        self.processed_samples = 0;
    }
}

// ========================================
// Peak Decay Helper (shared by tick() and decay_peaks())
// ========================================

/// Apply one column's worth of peak state evolution: new-peak detection,
/// hold-time countdown, decay step (per `peak_mode`), and the invariant
/// clamp that pins `peak_bars[i] >= bar`.
///
/// Designed so `tick()` (FFT thread, has fresh bar values) and
/// `decay_peaks()` (currently no in-tree call sites; UI-thread API for
/// callers that animate peaks without re-running the FFT) can share the
/// exact same per-column state machine. The behavior split is driven by
/// `output_at_i`:
///
/// * `Some(bar)` — full fidelity: detect new peaks above the threshold,
///   decay if eligible, then clamp up to `bar` so a rising bar mid-decay
///   immediately re-arms the peak.
/// * `None` — no current bar available (e.g. animating between FFT
///   frames): skip both the new-peak detection and the invariant clamp,
///   only run the hold-tick / decay portion. The clamp omission is a
///   latent correctness compromise — the peak can decay below the bar
///   until the next call with `Some(bar)` corrects it. Acceptable for
///   short animation ticks; flag if a caller ever has bar values and
///   forgets to thread them through.
#[expect(
    clippy::too_many_arguments,
    reason = "one bar's peak step; tick()'s per-bar loop passes locals named like each tunable, the tests pin every slot with a distinct value, and a crossed pair only misdraws a peak cap"
)]
fn apply_peak_decay_step(
    display: &mut DisplayBuffers,
    peaks: &mut PeakState,
    i: usize,
    output_at_i: Option<f64>,
    peak_mode: u32,
    fade_rate: f64,
    peak_constant_velocity: f64,
    peak_falloff_multiplier: f64,
    peak_hold_duration: Duration,
    tick_duration: Duration,
) {
    // New-peak detection — only meaningful when we have a current bar value.
    if let Some(bar) = output_at_i
        && bar > display.peak_bars[i] + PEAK_UPDATE_THRESHOLD
    {
        display.peak_bars[i] = bar;
        peaks.hold_times[i] = peak_hold_duration;
        peaks.velocities[i] = PEAK_INITIAL_VELOCITY;
        display.peak_alphas[i] = 1.0;
        return;
    }

    if peaks.hold_times[i] > Duration::ZERO {
        peaks.hold_times[i] = peaks.hold_times[i].saturating_sub(tick_duration);
    } else if display.peak_bars[i] > 0.0 || display.peak_alphas[i] > 0.0 {
        match peak_mode {
            1 => {
                // Fade mode
                display.peak_alphas[i] = (display.peak_alphas[i] - fade_rate).max(0.0);
                if display.peak_alphas[i] <= 0.0 {
                    display.peak_bars[i] = 0.0;
                }
            }
            2 => {
                // Fall mode
                let new_peak = display.peak_bars[i] - peak_constant_velocity;
                display.peak_bars[i] = if new_peak <= 0.0 { 0.0 } else { new_peak };
            }
            3 => {
                // Fall_accel mode
                let new_peak = display.peak_bars[i] - peaks.velocities[i];
                let new_velocity = peaks.velocities[i] * peak_falloff_multiplier;
                if new_peak <= 0.0 {
                    display.peak_bars[i] = 0.0;
                    peaks.velocities[i] = PEAK_INITIAL_VELOCITY;
                } else {
                    display.peak_bars[i] = new_peak;
                    peaks.velocities[i] = new_velocity;
                }
            }
            _ => {
                // Fall_fade mode: fall at constant speed + fade opacity
                let new_peak = display.peak_bars[i] - peak_constant_velocity;
                display.peak_alphas[i] = (display.peak_alphas[i] - fade_rate).max(0.0);
                if new_peak <= 0.0 || display.peak_alphas[i] <= 0.0 {
                    display.peak_bars[i] = 0.0;
                    display.peak_alphas[i] = 0.0;
                } else {
                    display.peak_bars[i] = new_peak;
                }
            }
        }
    }

    // Invariant: peak must never be below the current bar value.
    // During decay (fade/fall/fall_accel), the bar can rise back up past
    // the decaying peak. Clamp the peak up and reset its state.
    if let Some(bar) = output_at_i
        && display.peak_bars[i] < bar
    {
        display.peak_bars[i] = bar;
        peaks.hold_times[i] = peak_hold_duration;
        peaks.velocities[i] = PEAK_INITIAL_VELOCITY;
        display.peak_alphas[i] = 1.0;
    }
}

/// The mode the FFT worker processes for, readable lock-free from the worker.
/// Written from update only (`Visualizer::set_mode`), never from `view()`.
#[derive(Debug, Default)]
struct WorkerMode(AtomicU8);

impl WorkerMode {
    fn load(&self) -> VisualizationMode {
        match self.0.load(Ordering::Relaxed) {
            1 => VisualizationMode::Lines,
            2 => VisualizationMode::Scope,
            3 => VisualizationMode::Milkdrop,
            _ => VisualizationMode::Bars,
        }
    }

    fn store(&self, mode: VisualizationMode) {
        let raw = match mode {
            VisualizationMode::Bars => 0,
            VisualizationMode::Lines => 1,
            VisualizationMode::Scope => 2,
            VisualizationMode::Milkdrop => 3,
        };
        self.0.store(raw, Ordering::Relaxed);
    }
}

// ========================================
// Main State Struct
// ========================================

/// Visualizer state shared between UI and audio callback
#[derive(Clone)]
pub(crate) struct VisualizerState {
    /// Unique instance ID for debugging
    _instance_id: u64,

    // === Consolidated Buffers (R5 refactoring) ===
    /// Display output buffers (bars, peaks, flash) — single lock for renderer reads
    display: Arc<Mutex<DisplayBuffers>>,
    /// Peak animation state (hold times, velocities) — internal to tick
    peaks: Arc<Mutex<PeakState>>,
    /// Effect processing state (beat-highlight flash field) — internal to tick
    effects: Arc<Mutex<EffectState>>,
    /// Audio processing state (smoothed, processed_samples) — internal to tick
    processing: Arc<Mutex<ProcessingState>>,

    // === Separate (different access patterns) ===
    /// Sample buffer for FFT processing (audio callback writes, tick reads).
    /// Always whole interleaved-stereo frames, whatever the file's layout.
    sample_buffer: Arc<Mutex<Vec<f64>>>,
    /// Spectrum engine (needs exclusive access, reinitializes on resize).
    /// `None` when initialization failed — tick() produces flat bars.
    engine: Arc<Mutex<Option<SpectrumEngine>>>,
    /// Sample rate for sync calculations (rarely changes, lock-free)
    sample_rate: Arc<AtomicU32>,

    // === Shared Config ===
    /// Shared config for hot-reloadable settings
    config: SharedVisualizerConfig,

    // === Resize debouncing (prevents audio stutter during window resize) ===
    /// Pending bar count from resize request (0 = no pending resize)
    pending_bar_count: Arc<AtomicUsize>,
    /// Timestamp of last resize request for debouncing
    last_resize_request: Arc<Mutex<Option<Instant>>>,

    // === Track change buffer clear (atomic to avoid deadlocks) ===
    /// Flag to signal tick() should clear all display buffers
    pending_clear: Arc<AtomicBool>,
    /// Flag indicating we're rebuilding buffer after clear
    rebuilding_after_clear: Arc<AtomicBool>,

    /// Dynamic sample rate handling ===
    /// `chunk_size_for` the current sample rate (updated atomically when it changes)
    cached_chunk_size: Arc<AtomicUsize>,
    /// Flag indicating engine needs reinitialization due to sample rate change
    pending_engine_reinit: Arc<AtomicBool>,
    /// Desired visual bar count (may exceed FFT limit; interpolation bridges the gap)
    visual_bar_count: Arc<AtomicUsize>,

    // === Background FFT Thread ===
    /// Flag to control background FFT thread (true = running, false = stop)
    fft_thread_running: Arc<AtomicBool>,
    /// Handle to background FFT thread (wrapped in Arc for Clone)
    fft_thread_handle: Arc<Mutex<Option<JoinHandle<()>>>>,

    // === Visualization mode ===
    /// What `tick()` processes for: MilkDrop feeds the analyzer instead of the
    /// spectrum engine, a stroke mode skips the CPU smoothing filters and the
    /// flash field, and a waveform mode snapshots the raw PCM chunk into
    /// `display.waveform`. Bars until the first `set_mode`.
    mode: Arc<WorkerMode>,

    /// Particle field for Scope mode (the NCS-style glowing dust around the
    /// ring). Simulated each `tick()` while in scope mode; the per-frame GPU
    /// snapshot is copied into `DisplayBuffers.particles` for upload.
    particles: Arc<Mutex<ParticleSystem>>,

    /// Bars / Lines Horizon rows (horizon.rs), stepped each `tick()` while
    /// the active mode's Horizon is on; snapshotted into `display.horizon`.
    horizon: Arc<Mutex<HorizonRows>>,
    /// Scope Tunnel rings (tunnel.rs), stepped each `tick()` while Scope's
    /// Tunnel is on; snapshotted into `display.tunnel`.
    tunnel: Arc<Mutex<TunnelRings>>,
    /// Bars / Lines Reflection kick ripples (reflection.rs), stepped each
    /// `tick()` while the active mode's Reflection is on.
    ripples: Arc<Mutex<KickRipples>>,
    /// How much of its band the scene took in the last frame drawn with the
    /// Reflection on (f32 bits): `WATER_LINE` while the water stays in the
    /// band, up to 1 as it hangs below the cover (`BandLayout`). Written by
    /// the shader's `prepare`; the over-cover boat rides this line.
    scene_share: Arc<AtomicU32>,

    /// Master feed gate — `false` when the visualizer is toggled Off.
    ///
    /// The 60 Hz worker checks this at the top of `tick()` and the audio
    /// callback checks it before buffering samples, so turning the visualizer
    /// off idles the DSP pipeline instead of running FFTs nobody renders. The
    /// cycle-visualization handler flips it synchronously so it takes effect
    /// the instant the user toggles — ahead of the async engine-side tap gate.
    feed_active: Arc<AtomicBool>,

    // === Spectral flux / onset envelope ===
    /// Fast smoothed spectral-flux envelope (`f32::to_bits()` packed
    /// into a u32 for lock-free reads from the boat handler). Updated
    /// each `tick()` after the FFT output is interpolated to the visual
    /// bar count: flux = sum of positive bin-to-bin diffs vs. the
    /// previous frame, then EMA-smoothed by `ONSET_ENVELOPE_ALPHA_FAST`.
    /// Range is roughly `[0, 1]` for typical music — louder transients
    /// push it up, decay is governed by `1 - ALPHA`.
    onset_envelope: Arc<AtomicU32>,
    /// Slow-decay envelope of the same flux signal — long-window EMA
    /// with `ONSET_ENVELOPE_ALPHA_SLOW` for a ~10 s time constant.
    /// Read by the boat handler as a song-level "energy" indicator
    /// that drives baseline sail thrust on un-tagged tracks (where
    /// BPM isn't available to set the cadence directly).
    long_onset_envelope: Arc<AtomicU32>,
    /// Previous `output` snapshot used for the spectral-flux delta.
    /// Resized lazily on the first tick if the visual bar count
    /// changes (e.g., resize debounce).
    prev_flux_bars: Arc<Mutex<Vec<f64>>>,
    /// Beat pulse: the fast onset envelope auto-scaled by a decaying running
    /// max, so transients read ~1.0 regardless of song loudness. ~`[0,1]`,
    /// f32-packed for lock-free reads. Drives beat-reactive visual effects
    /// (e.g. the bloom flares on each kick).
    beat_pulse: Arc<AtomicU32>,
    /// Internal decaying running-max of the onset envelope that normalizes
    /// `beat_pulse` across loud/quiet songs.
    beat_running_max: Arc<AtomicU32>,
    /// Per-band energy: mean of the low / mid / high third of the FFT output,
    /// each ~`[0,1]` (auto-sensitivity scaled), f32-packed for lock-free reads.
    /// Lets effects respond to bass drops specifically rather than any
    /// transient (the bloom surge weights `band_bass` heavily).
    band_bass: Arc<AtomicU32>,
    band_mid: Arc<AtomicU32>,
    band_treble: Arc<AtomicU32>,
    /// Frames the motion trail still needs to keep draining after the last FFT
    /// tick. Re-armed each dirtying tick; decremented once per rendered frame
    /// in `clear_dirty()`. While > 0 the widget keeps self-requesting redraws
    /// so a PAUSED trail fades out instead of freezing on screen, then converges
    /// to 0 so the GPU still idles once nothing is animating.
    trail_settle_frames: Arc<AtomicU32>,

    // === MilkDrop mode ===
    /// The MilkDrop analyzer and its conversion scratch. Only the FFT worker
    /// touches it (`try_lock`); the Arc exists because the state is `Clone`.
    milkdrop_feed: Arc<Mutex<MilkdropFeed>>,
    /// Where the analyzer's features go; the render pipeline reads them.
    milkdrop: Arc<MilkdropShared>,
}

/// The FFT worker's MilkDrop analysis state.
#[derive(Default)]
struct MilkdropFeed {
    /// The analyzer plus the stream rate it was built for. Stateful (tempo, AGC
    /// averages), so it is rebuilt only when that rate changes, never on
    /// `pending_engine_reinit`, which every settings write also sets.
    analyzer: Option<(u32, particle_audio::Analyzer)>,
    /// Reused ±1 `f32` copy of the buffered run.
    scratch: Vec<f32>,
}

/// EMA smoothing coefficient for the fast onset envelope. At 60 Hz tick
/// rate, `α = 0.3` gives a ~50 ms time constant — fast enough that bass
/// kicks produce a visible spike on the same beat, slow enough that the
/// envelope doesn't twitch on individual FFT-frame jitter.
/// Decay/floor for the `beat_pulse` running-max normalizer. The max decays
/// slowly toward a floor so a sudden quiet section doesn't make stray noise
/// read as full-scale beats, while loud songs still normalize to ~`[0,1]`.
const BEAT_MAX_DECAY: f32 = 0.995;
const BEAT_MAX_FLOOR: f32 = 0.15;

/// How many frames to keep redrawing the trail after the last FFT tick so it
/// can fully fade. Worst case (max decay 0.92) reaches ~1/255 in ~66 frames;
/// 90 (~1.5 s at 60 Hz) leaves margin before the redraw gate goes idle.
const TRAIL_SETTLE_FRAMES: u32 = 90;

const ONSET_ENVELOPE_ALPHA_FAST: f64 = 0.3;

/// EMA smoothing coefficient for the slow onset envelope. At 60 Hz, an
/// `α = 0.0056` setting gives ≈ 1/α / 60 ≈ 3 s time constant — averages
/// out bar-to-bar transients and tracks the song's overall energy
/// trajectory, but settles fast enough that switching songs produces a
/// visibly different boat cruise speed within a few seconds.
const ONSET_ENVELOPE_ALPHA_SLOW: f64 = 0.0056;

/// Refcount-keyed kill switch for the background FFT worker.
///
/// `Visualizer` (`mod.rs`) holds an `Arc<FftShutdownGuard>`; per-frame
/// `viz.clone()` calls just bump the Arc refcount, so the guard's
/// `Drop` only fires when the LAST `Visualizer` clone is released —
/// flipping `fft_thread_running` and joining the worker. Without this
/// each re-login orphaned one `visualizer-fft` OS thread.
///
/// The guard is intentionally NOT reachable from the spawned FFT
/// thread closure (which only captures a `VisualizerState` clone): if
/// it were, the thread's clone would extend its own lifetime and the
/// shutdown chain would deadlock.
pub(crate) struct FftShutdownGuard {
    running: Arc<AtomicBool>,
    handle: Arc<Mutex<Option<JoinHandle<()>>>>,
}

impl Drop for FftShutdownGuard {
    fn drop(&mut self) {
        self.running.store(false, Ordering::Relaxed);
        if let Some(handle) = self.handle.lock().take()
            && let Err(panic) = handle.join()
        {
            tracing::warn!("FFT thread panicked during shutdown: {panic:?}");
        }
    }
}

/// Bands in the Harbour scene's coarse spectrum (bass first).
pub(crate) const SCENE_BANDS: usize = 8;

/// The music for the Harbour Trawl scene (`VisualizerState::scene_music`):
/// a coarse spectrum, bass first, and a kick envelope, each 0..1.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct SceneMusic {
    pub spectrum: [f32; SCENE_BANDS],
    pub kick: f32,
}

impl SceneMusic {
    /// Average `fine` (bass first, any length) down to the scene's bands.
    pub(crate) fn bands(fine: &[f32]) -> [f32; SCENE_BANDS] {
        std::array::from_fn(|i| {
            let start = i * fine.len() / SCENE_BANDS;
            let end = ((i + 1) * fine.len() / SCENE_BANDS)
                .max(start + 1)
                .min(fine.len());
            let chunk = fine.get(start..end).unwrap_or(&[]);
            if chunk.is_empty() {
                0.0
            } else {
                (chunk.iter().sum::<f32>() / chunk.len() as f32).clamp(0.0, 1.0)
            }
        })
    }
}

impl VisualizerState {
    pub(crate) fn new(
        bar_count: usize,
        config: SharedVisualizerConfig,
        milkdrop: Arc<MilkdropShared>,
    ) -> Self {
        let state = Self::build(bar_count, config, milkdrop);
        // Spawn the background FFT thread
        state.start_fft_thread();
        state
    }

    /// Construct the state WITHOUT spawning the background FFT worker.
    ///
    /// `new()` spawns the worker on top of this; tests call `build()` directly
    /// so they can drive `tick()` deterministically — with no concurrent worker
    /// draining the sample buffer underneath the assertions.
    fn build(
        bar_count: usize,
        config: SharedVisualizerConfig,
        milkdrop: Arc<MilkdropShared>,
    ) -> Self {
        // Generate unique instance ID for debugging
        static INSTANCE_COUNTER: AtomicU64 = AtomicU64::new(0);
        let instance_id = INSTANCE_COUNTER.fetch_add(1, Ordering::Relaxed);

        // FFT bar count may be lower than visual if FFT-limited
        let fft_limit = max_bars_for_sample_rate(44100);
        let fft_count = bar_count.min(fft_limit);

        // Create spectrum engine (default 44.1kHz, will reinit when audio starts).
        // If this fails (e.g. resource exhaustion), the visualizer shows flat bars.
        let engine = build_spectrum_engine(fft_count, 44100, &config);
        if engine.is_none() {
            tracing::error!("Failed to initialize spectrum engine — visualizer disabled");
        }

        // Create background thread control
        let fft_thread_running = Arc::new(AtomicBool::new(true));
        let fft_thread_handle = Arc::new(Mutex::new(None));

        Self {
            _instance_id: instance_id,
            // Consolidated buffers (sized to visual bar count)
            display: Arc::new(Mutex::new(DisplayBuffers::new(bar_count))),
            peaks: Arc::new(Mutex::new(PeakState::new(bar_count))),
            effects: Arc::new(Mutex::new(EffectState::new(bar_count))),
            processing: Arc::new(Mutex::new(ProcessingState::new(bar_count))),
            // Separate buffers
            sample_buffer: Arc::new(Mutex::new(Vec::new())),
            engine: Arc::new(Mutex::new(engine)),
            sample_rate: Arc::new(AtomicU32::new(44100)),
            config,
            // Resize debouncing
            pending_bar_count: Arc::new(AtomicUsize::new(0)),
            last_resize_request: Arc::new(Mutex::new(None)),
            pending_clear: Arc::new(AtomicBool::new(false)),
            rebuilding_after_clear: Arc::new(AtomicBool::new(false)),
            cached_chunk_size: Arc::new(AtomicUsize::new(chunk_size_for(44100))),
            pending_engine_reinit: Arc::new(AtomicBool::new(false)),
            visual_bar_count: Arc::new(AtomicUsize::new(bar_count)),
            // Background FFT thread
            fft_thread_running,
            fft_thread_handle,
            // Visualization mode
            mode: Arc::new(WorkerMode::default()),
            // Scope particle field — placeholder size/radius; tick() resizes and
            // drives it from the live [visualizer.scope] config.
            particles: Arc::new(Mutex::new(ParticleSystem::new(
                384,
                0.7,
                instance_id as u32,
            ))),
            horizon: Arc::new(Mutex::new(HorizonRows::new())),
            tunnel: Arc::new(Mutex::new(TunnelRings::new())),
            ripples: Arc::new(Mutex::new(KickRipples::new())),
            scene_share: Arc::new(AtomicU32::new(WATER_LINE.to_bits())),
            // Feed gate — on by default; the handler flips it off when Off
            feed_active: Arc::new(AtomicBool::new(true)),
            // Onset envelope
            onset_envelope: Arc::new(AtomicU32::new(0_f32.to_bits())),
            long_onset_envelope: Arc::new(AtomicU32::new(0_f32.to_bits())),
            prev_flux_bars: Arc::new(Mutex::new(vec![0.0; bar_count])),
            beat_pulse: Arc::new(AtomicU32::new(0_f32.to_bits())),
            beat_running_max: Arc::new(AtomicU32::new(BEAT_MAX_FLOOR.to_bits())),
            band_bass: Arc::new(AtomicU32::new(0_f32.to_bits())),
            band_mid: Arc::new(AtomicU32::new(0_f32.to_bits())),
            band_treble: Arc::new(AtomicU32::new(0_f32.to_bits())),
            trail_settle_frames: Arc::new(AtomicU32::new(0)),
            milkdrop_feed: Arc::new(Mutex::new(MilkdropFeed::default())),
            milkdrop,
        }
    }

    /// Start the background FFT processing thread
    ///
    /// This thread runs tick() at 60fps, completely independent of the UI/render thread.
    /// This is the key fix for visualizer lag when the system is under GPU load.
    fn start_fft_thread(&self) {
        let running = self.fft_thread_running.clone();
        let state_clone = self.clone();

        let handle = thread::Builder::new()
            .name("visualizer-fft".to_string())
            .spawn(move || {
                debug!("📊 [FFT THREAD] Started background FFT processing at 60fps");
                let mut frame_count: u64 = 0;
                let mut empty_ticks: u32 = 0;
                let target_interval = VisualizerTiming::TICK_INTERVAL;

                while running.load(Ordering::Relaxed) {
                    // Paused, stopped or off: once no audio has arrived for a
                    // while, everything has settled and nothing draws, so poll
                    // for audio instead of ticking at 60 fps.
                    empty_ticks = if state_clone.awaiting_audio() {
                        empty_ticks.saturating_add(1)
                    } else {
                        0
                    };
                    if empty_ticks > VisualizerTiming::IDLE_AFTER_EMPTY_TICKS {
                        thread::sleep(VisualizerTiming::IDLE_POLL);
                        continue;
                    }

                    let frame_start = Instant::now();

                    // Run FFT processing
                    state_clone.tick();

                    frame_count += 1;
                    if frame_count.is_multiple_of(600) {
                        trace!("📊 [FFT THREAD] Processed {} frames", frame_count);
                    }

                    // Sleep for remaining time to hit 60fps
                    let elapsed = frame_start.elapsed();
                    if elapsed < target_interval {
                        thread::sleep(target_interval - elapsed);
                    }
                }

                debug!("📊 [FFT THREAD] Stopped after {} frames", frame_count);
            });

        match handle {
            Ok(h) => *self.fft_thread_handle.lock() = Some(h),
            Err(e) => tracing::error!("Failed to spawn FFT thread — visualizer disabled: {e}"),
        }
    }

    /// Build a `FftShutdownGuard` tied to this state's FFT worker.
    ///
    /// `Visualizer` stores the returned `Arc<FftShutdownGuard>` so each
    /// per-frame `viz.clone()` (e.g. `app_view.rs`'s builder-pattern
    /// usage) just bumps the Arc refcount. The guard's `Drop` only
    /// fires when the LAST `Visualizer` clone is released — at which
    /// point we flip `fft_thread_running` and join the worker so each
    /// re-login reuses the OS thread slot instead of leaking one.
    pub(super) fn make_fft_shutdown_guard(&self) -> Arc<FftShutdownGuard> {
        Arc::new(FftShutdownGuard {
            running: self.fft_thread_running.clone(),
            handle: self.fft_thread_handle.clone(),
        })
    }

    /// Less than one analysis chunk of audio is waiting (a pause leaves a
    /// tail the tick never drains), or the feed is off, and no clear is
    /// pending. A contended buffer counts as audio arriving.
    fn awaiting_audio(&self) -> bool {
        if !self.feed_active.load(Ordering::Relaxed) {
            return true;
        }
        if self.pending_clear.load(Ordering::Relaxed) {
            return false;
        }
        let chunk_size = self.cached_chunk_size.load(Ordering::Acquire);
        self.sample_buffer
            .try_lock()
            .is_some_and(|buffer| buffer.len() < chunk_size)
    }

    /// Toggle the feed gate. `false` idles the FFT worker (`tick()` early-returns)
    /// and drops incoming audio batches (the callback early-returns) so the DSP
    /// pipeline stops when the visualizer is off; `true` resumes both.
    pub(crate) fn set_feed_active(&self, active: bool) {
        self.feed_active.store(active, Ordering::Relaxed);
    }

    #[cfg(test)]
    pub(crate) fn feed_active(&self) -> bool {
        self.feed_active.load(Ordering::Relaxed)
    }

    #[cfg(test)]
    pub(super) fn fft_thread_running_handle(&self) -> Arc<AtomicBool> {
        self.fft_thread_running.clone()
    }

    /// Get audio callback for connecting to audio engine.
    /// This ONLY buffers samples — actual processing happens in tick() at 60 FPS.
    ///
    /// Accepts `&[f32]` directly from the `StreamingSource` (cpal audio thread).
    /// Converts f32→f64 inline during `extend` to avoid any heap allocation on
    /// the real-time audio thread.
    ///
    /// The batch is interleaved at the file's own channel count and is folded
    /// to stereo frames here, the way the stereo output plays it (rodio's
    /// `ChannelCountConverter`): mono goes to both sides, a surround track
    /// keeps its front pair. Everything that reads the buffer can then take
    /// left, right, left, right for granted.
    pub(crate) fn audio_callback(
        &self,
    ) -> impl Fn(&[f32], u32, NonZero<u16>) + Send + Sync + use<> {
        let sample_buffer = self.sample_buffer.clone();
        let sample_rate_arc = self.sample_rate.clone();
        let cached_chunk_size = self.cached_chunk_size.clone();
        let pending_engine_reinit = self.pending_engine_reinit.clone();
        let feed_active = self.feed_active.clone();

        move |samples: &[f32], sample_rate: u32, channels: NonZero<u16>| {
            // Visualizer off: drop the incoming batch so the buffer never fills.
            // This closes the window between the synchronous gate flip and the
            // engine-side tap gate landing, and guarantees no buffer growth.
            if !feed_active.load(Ordering::Relaxed) {
                return;
            }

            // Update sample rate and cached chunk size if changed (lock-free)
            {
                let sr = sample_rate_arc.load(Ordering::Relaxed);
                if sr != sample_rate && sample_rate > 0 {
                    sample_rate_arc.store(sample_rate, Ordering::Release);
                    let new_chunk_size = chunk_size_for(sample_rate);
                    cached_chunk_size.store(new_chunk_size, Ordering::Release);
                    // Signal engine needs reinitialization with new sample rate
                    pending_engine_reinit.store(true, Ordering::Release);
                    tracing::debug!(
                        "Sample rate changed to {}Hz, chunk_size now {} samples, engine reinit pending",
                        sample_rate,
                        new_chunk_size
                    );
                }
            }

            // Buffer samples with inline f32→f64 conversion (zero-alloc on audio thread).
            // The parking_lot Mutex lock is ~20ns, well within audio deadline budgets.
            let mut buffer = sample_buffer.lock();
            // `chunks_exact`: a stream that stops mid-frame flushes a partial
            // one, which would swap the channels of every frame after it.
            let frames = samples.chunks_exact(usize::from(channels.get()));
            buffer.extend(frames.flat_map(|frame| {
                let left = frame[0];
                [left, frame.get(1).copied().unwrap_or(left)].map(f64::from)
            }));

            // Simple buffer limit: keep ~10 seconds max to prevent unbounded growth
            // Use a generous limit that works for all sample rates up to 192kHz
            const MAX_BUFFER_SIZE: usize = 192000 * 2 * 10; // 10 seconds stereo at max rate
            if buffer.len() > MAX_BUFFER_SIZE {
                let excess = buffer.len() - MAX_BUFFER_SIZE;
                buffer.drain(..excess);
            }
        }
    }

    /// Process one chunk of buffered samples (called at 60 FPS from shader prepare())
    /// Returns true if the visualizer was updated
    pub(crate) fn tick(&self) -> bool {
        // Visualizer off: idle the worker entirely — no buffer drain, no FFT,
        // no peak/flux work for a spectrum nothing renders. Pending clear /
        // reinit flags are intentionally left set; they're handled on the
        // first tick after the feed is re-enabled.
        if !self.feed_active.load(Ordering::Relaxed) {
            return false;
        }

        // Check for pending buffer clear (from track change callback)
        if self.pending_clear.swap(false, Ordering::SeqCst) {
            self.apply_pending_clear();
            return true;
        }

        // MilkDrop renders from the analyzer's features, never from the
        // spectrum engine. `pending_engine_reinit` stays set for the next
        // spectrum mode.
        let mode = self.mode.load();
        if mode == VisualizationMode::Milkdrop {
            return self.milkdrop_tick();
        }

        // Check for pending resize (debounced)
        self.apply_pending_resize();

        // Check for pending engine reinitialization (sample rate changed)
        if self.pending_engine_reinit.swap(false, Ordering::SeqCst) {
            self.reinit_engine_with_current_sample_rate();
        }

        // Process samples in chunks matching ~16.67ms at current sample rate
        let chunk_size = self.cached_chunk_size.load(Ordering::Acquire);
        let min_buffer_after_reset = chunk_size;

        if self.rebuilding_after_clear.load(Ordering::SeqCst) {
            // Use try_lock to avoid blocking during shutdown
            let Some(buffer) = self.sample_buffer.try_lock() else {
                return false; // Lock contended, skip this tick
            };
            if buffer.len() < min_buffer_after_reset {
                return false;
            }
            self.rebuilding_after_clear.store(false, Ordering::SeqCst);
        }

        // Use try_lock to avoid blocking during shutdown - if locks are contended, skip this tick
        let Some(mut engine_guard) = self.engine.try_lock() else {
            return false; // Engine lock contended, skip this tick
        };
        let Some(ref mut engine) = *engine_guard else {
            return false; // Engine not initialized (init failed), skip
        };
        let Some(mut buffer) = self.sample_buffer.try_lock() else {
            return false; // Sample buffer lock contended, skip this tick
        };

        // Get FFT bar count (what the engine is initialized with, may be < visual count)
        let fft_bar_count = self.fft_bar_count();
        // Get visual bar count (what the display buffers are sized to)
        let visual_count = self.visual_bar_count.load(Ordering::Relaxed);

        if buffer.len() >= chunk_size {
            // Keep within ~50ms of real time by analysing whatever is past
            // three chunks along with this tick's chunk. The worker ticks a
            // touch under 60 Hz, so there is a surplus a couple of times a
            // second; cutting it out would splice the stream, and every splice
            // is a click that lights bars nowhere near the music.
            let surplus = buffer.len().saturating_sub(chunk_size * 3);
            let process_samples: Vec<f64> = buffer.drain(..chunk_size + surplus).collect();
            // Scope mode: snapshot the raw PCM chunk as a time-domain waveform —
            // mixed to mono and resampled to the ring point count, plotted as-is
            // (no phase trigger, no seam closure) so the trace stays pure. The
            // FFT below still runs so the glow/beat/band effects stay reactive.
            let scope_waveform = mode
                .uses_waveform()
                .then(|| raw_waveform(&process_samples[surplus..], visual_count));

            // Track processed samples
            {
                let mut proc = self.processing.lock();
                proc.processed_samples += process_samples.len() as u64;
            }

            // Execute spectrum engine FFT at the FFT-limited bar count
            let mut fft_output = vec![0.0; fft_bar_count];
            engine.execute(&process_samples, &mut fft_output);

            {
                // Read config values for hot-reload support
                let cfg = self.config.read();
                let (waves, waves_smoothing, monstercat) =
                    (cfg.waves, cfg.waves_smoothing, cfg.monstercat);
                let (scope_radius, scope_sensitivity, particles_on, particle_count, particle_speed) = (
                    cfg.scope.radius,
                    cfg.scope.sensitivity,
                    cfg.scope.particles,
                    cfg.scope.particle_count,
                    cfg.scope.particle_speed,
                );
                let tunnel_on = mode == VisualizationMode::Scope && cfg.scope.tunnel;
                let (reflection_on, horizon_on) = match mode {
                    VisualizationMode::Bars => (cfg.bars.reflection, cfg.bars.horizon),
                    VisualizationMode::Lines => (cfg.lines.reflection, cfg.lines.horizon),
                    VisualizationMode::Scope | VisualizationMode::Milkdrop => (false, false),
                };
                drop(cfg);

                // Apply smoothing filters on FFT output (before interpolation).
                // Only in bars mode — lines/scope do their own GPU-side smoothing
                // (and scope doesn't render the bars at all).
                if !mode.is_stroke() {
                    if waves {
                        waves_filter(&mut fft_output, waves_smoothing as usize);
                    } else if monstercat > 0.0 {
                        monstercat_filter(&mut fft_output, monstercat);
                    }
                }

                // Interpolate from FFT bins to visual bar count
                let output = if visual_count > fft_bar_count {
                    interpolate_bars(&fft_output, visual_count)
                } else {
                    fft_output
                };

                // Scope particle field: advance the (O(n) curl-noise) sim OUTSIDE
                // the display lock so we never hold `display` while iterating the
                // pool. The result stays in the system's own capacity-reused
                // buffer and is copied into `display.particles` below.
                let scope_particles = mode == VisualizationMode::Scope && particles_on;
                if scope_particles && let Some(mut psys) = self.particles.try_lock() {
                    psys.set_count(particle_count, scope_radius);
                    let energy = self.current_onset_energy();
                    let beat = self.current_beat_pulse();
                    // Crest sparks are importance-sampled off the live ring
                    // waveform (empty until the first scope snapshot lands).
                    let wave: &[f32] = scope_waveform.as_deref().unwrap_or(&[]);
                    psys.update(
                        scope_radius,
                        energy,
                        beat,
                        particle_speed,
                        wave,
                        scope_sensitivity,
                    );
                }

                // The Scope Tunnel keeps this tick's spectrum as a ring. Reads
                // last tick's beat / bass like the dust. Off, its history is
                // dropped so switching it back on never shows stale rings.
                if let Some(mut rings) = self.tunnel.try_lock() {
                    if tunnel_on {
                        let (bass, _, _) = self.current_bands();
                        rings.update(&output, self.current_beat_pulse(), bass);
                    } else if !rings.is_empty() {
                        rings.clear();
                    }
                }

                // Horizon rows and the Reflection's kick ripples. Like the Scope
                // dust, they read last tick's beat / bass (the flux block below
                // writes this tick's).
                if horizon_on && let Some(mut rows) = self.horizon.try_lock() {
                    let shape = if mode == VisualizationMode::Bars {
                        RowShape::Stepped
                    } else {
                        RowShape::Smooth
                    };
                    rows.update(&output, shape);
                }
                if reflection_on && let Some(mut ripples) = self.ripples.try_lock() {
                    let (bass, _, _) = self.current_bands();
                    ripples.update(&output, self.current_beat_pulse(), bass);
                }

                // Spectral flux: positive bin-to-bin deltas vs. the last
                // frame, EMA-smoothed into a single onset-envelope scalar.
                // Standard "give me an energy proxy from STFT" formulation
                // — Bello et al. 2005 onset detection survey, eq. (5).
                // Cheap per tick (one subtract + max + accumulate per bar)
                // and the boat handler reads it lock-free via
                // `current_onset_energy()` to modulate sail thrust.
                if let Some(mut prev) = self.prev_flux_bars.try_lock() {
                    if prev.len() != output.len() {
                        prev.resize(output.len(), 0.0);
                    }
                    let mut flux = 0.0_f64;
                    for (cur, prev_val) in output.iter().zip(prev.iter()) {
                        let diff = *cur - *prev_val;
                        if diff > 0.0 {
                            flux += diff;
                        }
                    }
                    // Use raw-sum flux (no per-bar normalization) so the
                    // signal has a meaningful dynamic range. Typical
                    // music settles the slow EMA somewhere in 0.1–2.0;
                    // boat physics scales by `LONG_ONSET_AMP` which is
                    // tuned against this raw range. Per-bar averaging
                    // would crush the signal toward zero on dense bar
                    // counts and made the boat look constant across
                    // songs.
                    // EMA smooth (fast + slow) and stash both atomically.
                    let prev_fast = f32::from_bits(self.onset_envelope.load(Ordering::Relaxed));
                    let smoothed_fast = (ONSET_ENVELOPE_ALPHA_FAST * flux
                        + (1.0 - ONSET_ENVELOPE_ALPHA_FAST) * prev_fast as f64)
                        as f32;
                    self.onset_envelope
                        .store(smoothed_fast.to_bits(), Ordering::Relaxed);

                    // Beat pulse: auto-scale the fast onset envelope by a
                    // slowly-decaying running max so a kick reads ~1.0 in both
                    // loud and quiet songs. Drives beat-reactive visuals.
                    let prev_max = f32::from_bits(self.beat_running_max.load(Ordering::Relaxed));
                    let new_max = (prev_max * BEAT_MAX_DECAY)
                        .max(BEAT_MAX_FLOOR)
                        .max(smoothed_fast);
                    self.beat_running_max
                        .store(new_max.to_bits(), Ordering::Relaxed);
                    let beat = (smoothed_fast / new_max).clamp(0.0, 1.0);
                    self.beat_pulse.store(beat.to_bits(), Ordering::Relaxed);

                    // Per-band energy (low / mid / high third of the spectrum)
                    // so effects can react to bass specifically.
                    let n = output.len();
                    if n >= 3 {
                        let third = n / 3;
                        let mean = |slice: &[f64]| {
                            (slice.iter().sum::<f64>() / slice.len().max(1) as f64) as f32
                        };
                        self.band_bass
                            .store(mean(&output[0..third]).to_bits(), Ordering::Relaxed);
                        self.band_mid
                            .store(mean(&output[third..2 * third]).to_bits(), Ordering::Relaxed);
                        self.band_treble
                            .store(mean(&output[2 * third..]).to_bits(), Ordering::Relaxed);
                    }
                    let prev_slow =
                        f32::from_bits(self.long_onset_envelope.load(Ordering::Relaxed));
                    let smoothed_slow = (ONSET_ENVELOPE_ALPHA_SLOW * flux
                        + (1.0 - ONSET_ENVELOPE_ALPHA_SLOW) * prev_slow as f64)
                        as f32;
                    self.long_onset_envelope
                        .store(smoothed_slow.to_bits(), Ordering::Relaxed);
                    prev.copy_from_slice(&output);
                }

                // Beat-highlight flash field. Stepped after the beat pulse above (it
                // scales onset strength) and before any display try_lock early return
                // below, so its baseline never skips a tick.
                self.update_flash_effect(&output);

                // Update display buffers. Copy into the existing buffers in place
                // (clear + extend retains their capacity) so the 60 Hz tick path
                // doesn't heap-allocate a fresh Vec every frame.
                {
                    let Some(mut display) = self.display.try_lock() else {
                        return true; // Skip display update if lock contended
                    };
                    display.bars.clear();
                    display.bars.extend_from_slice(&output);
                    if let Some(waveform) = scope_waveform {
                        // Reuse the buffer's capacity (clear + extend) just like
                        // `bars` above, rather than move-assigning a fresh Vec —
                        // both are `visual_count` long, so this is identical in
                        // result and keeps the display copy alloc-free.
                        display.waveform.clear();
                        display.waveform.extend_from_slice(&waveform);
                    }
                    // Brief nested lock: the expensive sim already ran above, so
                    // this only memcpys the snapshot. Only this thread ever locks
                    // `particles`, so the re-lock is effectively uncontended.
                    if scope_particles && let Some(psys) = self.particles.try_lock() {
                        display.particles.clear();
                        display.particles.extend_from_slice(psys.gpu_data());
                    }
                    if horizon_on && let Some(rows) = self.horizon.try_lock() {
                        display.horizon.clear();
                        display.horizon.extend_from_slice(rows.gpu_data());
                    }
                    if !tunnel_on {
                        display.tunnel.clear();
                    } else if let Some(rings) = self.tunnel.try_lock() {
                        display.tunnel.clear();
                        display.tunnel.extend_from_slice(rings.gpu_data());
                    }
                    display.dirty = true;
                    // Re-arm the trail drain budget while audio is live; when it
                    // stops, the budget runs out and the redraw gate idles.
                    self.trail_settle_frames
                        .store(TRAIL_SETTLE_FRAMES, Ordering::Relaxed);
                }

                // Update peaks
                let cfg = self.config.read();
                let (peak_mode, peak_hold_time_ms, peak_fade_time_ms, peak_fall_speed) = (
                    cfg.bars.get_peak_mode_value(),
                    cfg.bars.peak_hold_time,
                    cfg.bars.peak_fade_time,
                    cfg.bars.peak_fall_speed,
                );
                drop(cfg);

                if peak_mode != 0 {
                    let Some(mut display) = self.display.try_lock() else {
                        return true; // Skip peak update if lock contended
                    };
                    let Some(mut peaks) = self.peaks.try_lock() else {
                        return true; // Skip peak update if lock contended
                    };

                    // Scale velocities by peak_fall_speed (5 = baseline)
                    let speed_scale = peak_fall_speed as f64 / 5.0;
                    let peak_falloff_multiplier = 1.0 + (0.05 * speed_scale);
                    let peak_constant_velocity = 0.02 * speed_scale;

                    let peak_hold_duration = Duration::from_millis(u64::from(peak_hold_time_ms));
                    let fade_rate_per_frame = if peak_fade_time_ms > 0 {
                        VisualizerTiming::TICK_INTERVAL_MS_F64 / f64::from(peak_fade_time_ms)
                    } else {
                        0.1
                    };

                    let chunk_duration = VisualizerTiming::TICK_INTERVAL;
                    let safe_len = visual_count
                        .min(output.len())
                        .min(display.peak_bars.len())
                        .min(display.peak_alphas.len())
                        .min(peaks.hold_times.len())
                        .min(peaks.velocities.len());

                    for (i, &bar) in output.iter().enumerate().take(safe_len) {
                        apply_peak_decay_step(
                            &mut display,
                            &mut peaks,
                            i,
                            Some(bar),
                            peak_mode,
                            fade_rate_per_frame,
                            peak_constant_velocity,
                            peak_falloff_multiplier,
                            peak_hold_duration,
                            chunk_duration,
                        );
                    }
                } else {
                    // peak_mode == 0 ("none"): clear any lingering peak data
                    if let Some(mut display) = self.display.try_lock() {
                        for peak in display.peak_bars.iter_mut() {
                            *peak = 0.0;
                        }
                        for alpha in display.peak_alphas.iter_mut() {
                            *alpha = 0.0;
                        }
                    }
                }

                return true;
            }
        }
        false
    }

    /// MilkDrop half of `tick()`: push the WHOLE buffered run into the analyzer
    /// (a chunk a tick, like the spectrum path, would only hold audio back from
    /// a stateful analyzer) and publish its latest features. `try_lock` only.
    fn milkdrop_tick(&self) -> bool {
        let Some(mut feed) = self.milkdrop_feed.try_lock() else {
            return false;
        };
        let feed = &mut *feed;

        let rate = self.sample_rate.load(Ordering::Acquire);
        if feed
            .analyzer
            .as_ref()
            .is_none_or(|(built_for, _)| *built_for != rate)
        {
            let analyzer = particle_audio::Analyzer::new(rate, 1.0);
            // The analyzer decimates high rates; the engine is told the rate it
            // actually analyzes at, never the stream rate.
            self.milkdrop
                .set_analysis_rate(analyzer.analysis_sample_rate());
            debug!(
                "MilkDrop analyzer built for {rate} Hz (analysis rate {} Hz)",
                analyzer.analysis_sample_rate()
            );
            feed.analyzer = Some((rate, analyzer));
        }

        {
            let Some(mut buffer) = self.sample_buffer.try_lock() else {
                return false;
            };
            // The buffer holds whole stereo frames (see `audio_callback`).
            if buffer.is_empty() {
                return false;
            }
            feed.scratch.clear();
            feed.scratch.extend(
                buffer
                    .drain(..)
                    .map(|s| (s as f32 / WAVEFORM_FULL_SCALE).clamp(-1.0, 1.0)),
            );
        }

        let Some((_, analyzer)) = feed.analyzer.as_mut() else {
            return false;
        };
        let features = *analyzer.push_interleaved(&feed.scratch, 2);
        if let Some(mut slot) = self.milkdrop.features.try_lock() {
            *slot = features;
        }
        if let Some(mut display) = self.display.try_lock() {
            display.dirty = true;
        }
        true
    }

    /// Advance the beat-highlight flash field one tick and publish it for
    /// `bars.wgsl`, which blooms each bar toward the peak color by its value.
    ///
    /// Runs on the FFT worker, so both locks are `try_lock`. The field keeps its
    /// own baseline behind `effects` and re-renders from its event list every
    /// tick, so a publish skipped on a contended `display` heals on the next.
    fn update_flash_effect(&self, output: &[f64]) {
        let Some(mut effects) = self.effects.try_lock() else {
            return;
        };
        // Only Bars mode reads the flash buffer. Elsewhere drop any live events
        // so a switch back to Bars starts from a fresh baseline.
        if self.mode.load().is_stroke() {
            effects.flash.reset();
            return;
        }
        let field = effects.flash.step(output, self.current_beat_pulse());
        if let Some(mut display) = self.display.try_lock() {
            display.flash_intensities.clear();
            display.flash_intensities.extend_from_slice(field);
        }
    }

    pub(crate) fn get_bars(&self) -> Vec<f64> {
        if self.pending_clear.load(Ordering::SeqCst)
            || self.rebuilding_after_clear.load(Ordering::SeqCst)
        {
            let display = self.display.lock();
            return vec![0.0; display.bars.len()];
        }
        self.display.lock().bars.clone()
    }

    /// Time-domain waveform points (signed, ~-1.0..1.0) for Scope mode. Mirrors
    /// `get_bars()` — returns silence (flat zero) mid-clear so the ring doesn't
    /// snap to stale audio across track changes.
    pub(crate) fn get_waveform(&self) -> Vec<f32> {
        if self.pending_clear.load(Ordering::SeqCst)
            || self.rebuilding_after_clear.load(Ordering::SeqCst)
        {
            let display = self.display.lock();
            return vec![0.0; display.waveform.len()];
        }
        self.display.lock().waveform.clone()
    }

    /// The Reflection's kick ripples for the shader.
    pub(crate) fn reflection_ripples(&self) -> [[f32; 4]; RIPPLE_SLOTS] {
        self.ripples.lock().events()
    }

    /// Record how much of its band the scene took this frame (see
    /// `scene_share`).
    pub(crate) fn set_scene_share(&self, share: f32) {
        self.scene_share
            .store(share.clamp(0.0, 1.0).to_bits(), Ordering::Relaxed);
    }

    /// How much of its band the scene took in the last frame drawn with the
    /// Reflection on: the waterline, as a share of the band from its top.
    pub(crate) fn scene_share(&self) -> f32 {
        f32::from_bits(self.scene_share.load(Ordering::Relaxed))
    }

    /// The Horizon rows snapshot (see `horizon.rs`). Empty mid-clear so the
    /// rows don't flash a stale history across track changes.
    pub(crate) fn get_horizon(&self) -> Vec<[f32; 8]> {
        if self.pending_clear.load(Ordering::SeqCst)
            || self.rebuilding_after_clear.load(Ordering::SeqCst)
        {
            return Vec::new();
        }
        self.display.lock().horizon.clone()
    }

    /// The Scope Tunnel snapshot (see `tunnel.rs`). Empty mid-clear, like
    /// the Horizon.
    pub(crate) fn get_tunnel(&self) -> Vec<f32> {
        if self.pending_clear.load(Ordering::SeqCst)
            || self.rebuilding_after_clear.load(Ordering::SeqCst)
        {
            return Vec::new();
        }
        self.display.lock().tunnel.clone()
    }

    /// Scope particle-field snapshot (two `vec4`s per particle). Empty mid-clear
    /// so the field doesn't flash stale positions across track changes.
    pub(crate) fn get_particles(&self) -> Vec<[f32; 8]> {
        if self.pending_clear.load(Ordering::SeqCst)
            || self.rebuilding_after_clear.load(Ordering::SeqCst)
        {
            return Vec::new();
        }
        self.display.lock().particles.clone()
    }

    /// Fast smoothed spectral-flux envelope, in `[0, ~1]` for typical
    /// music. Lock-free atomic read — safe to call every frame from
    /// the boat handler. Returns `0.0` while the visualizer is
    /// mid-clear so the boat doesn't surge on stale energy across
    /// track changes.
    pub(crate) fn current_onset_energy(&self) -> f32 {
        if self.pending_clear.load(Ordering::SeqCst)
            || self.rebuilding_after_clear.load(Ordering::SeqCst)
        {
            return 0.0;
        }
        f32::from_bits(self.onset_envelope.load(Ordering::Relaxed))
    }

    /// Slow-decay onset envelope (~10 s time constant) — a song-level
    /// "average energy" indicator. The boat handler uses this to scale
    /// baseline sail thrust on un-tagged tracks: bass-heavy songs
    /// settle high → faster baseline, acoustic songs settle low →
    /// slower baseline. Same mid-clear gating as the fast envelope.
    pub(crate) fn current_long_onset_energy(&self) -> f32 {
        if self.pending_clear.load(Ordering::SeqCst)
            || self.rebuilding_after_clear.load(Ordering::SeqCst)
        {
            return 0.0;
        }
        f32::from_bits(self.long_onset_envelope.load(Ordering::Relaxed))
    }

    /// Normalized beat pulse (~`[0,1]`) — rises on transients/kicks, decays
    /// between. Lock-free atomic read. Returns `0.0` mid-clear so effects
    /// don't flare on stale energy across track changes.
    pub(crate) fn current_beat_pulse(&self) -> f32 {
        if self.pending_clear.load(Ordering::SeqCst)
            || self.rebuilding_after_clear.load(Ordering::SeqCst)
        {
            return 0.0;
        }
        f32::from_bits(self.beat_pulse.load(Ordering::Relaxed))
    }

    /// The music as the Harbour Trawl scene reads it, from whichever path
    /// the worker runs: MilkDrop's analyzer (its 32-band spectrum and kick
    /// onset) or the spectrum engine (the display bars and the beat pulse).
    /// Silent (all zero) while the feed is closed or mid-clear, so the scene
    /// settles instead of surging on stale energy.
    pub(crate) fn scene_music(&self) -> SceneMusic {
        if !self.feed_active.load(Ordering::Relaxed)
            || self.pending_clear.load(Ordering::SeqCst)
            || self.rebuilding_after_clear.load(Ordering::SeqCst)
        {
            return SceneMusic::default();
        }
        if self.mode.load() == VisualizationMode::Milkdrop {
            let Some(f) = self.milkdrop.features.try_lock() else {
                return SceneMusic::default();
            };
            if f.is_silent > 0.5 {
                return SceneMusic::default();
            }
            return SceneMusic {
                spectrum: SceneMusic::bands(&f.spectrum),
                kick: f.kick_onset.clamp(0.0, 1.0),
            };
        }
        let bars: Vec<f32> = self.get_bars().iter().map(|&b| b as f32).collect();
        SceneMusic {
            spectrum: SceneMusic::bands(&bars),
            kick: self.current_beat_pulse(),
        }
    }

    /// Per-band energies (bass, mid, treble), each ~`[0,1]`. Lock-free reads,
    /// gated to `(0,0,0)` mid-clear so effects don't surge on stale energy.
    pub(crate) fn current_bands(&self) -> (f32, f32, f32) {
        if self.pending_clear.load(Ordering::SeqCst)
            || self.rebuilding_after_clear.load(Ordering::SeqCst)
        {
            return (0.0, 0.0, 0.0);
        }
        (
            f32::from_bits(self.band_bass.load(Ordering::Relaxed)),
            f32::from_bits(self.band_mid.load(Ordering::Relaxed)),
            f32::from_bits(self.band_treble.load(Ordering::Relaxed)),
        )
    }

    pub(crate) fn get_peak_bars(&self) -> Vec<f64> {
        if self.pending_clear.load(Ordering::SeqCst)
            || self.rebuilding_after_clear.load(Ordering::SeqCst)
        {
            let display = self.display.lock();
            return vec![0.0; display.peak_bars.len()];
        }
        self.display.lock().peak_bars.clone()
    }

    pub(crate) fn get_peak_alphas(&self) -> Vec<f64> {
        self.display.lock().peak_alphas.clone()
    }

    pub(crate) fn get_flash_intensities(&self) -> Vec<f32> {
        self.display.lock().flash_intensities.clone()
    }

    /// Point `tick()` at a mode: MilkDrop feeds the whole buffered run into
    /// the MilkDrop analyzer instead of the spectrum engine; Lines and Scope
    /// skip the CPU smoothing (their shaders smooth); Scope also snapshots the
    /// raw PCM chunk into the waveform buffer.
    pub(crate) fn set_mode(&self, mode: VisualizationMode) {
        self.mode.store(mode);
    }

    /// The mode `tick()` processes for.
    #[cfg(test)]
    pub(crate) fn mode(&self) -> VisualizationMode {
        self.mode.load()
    }

    pub(crate) fn milkdrop_shared(&self) -> Arc<MilkdropShared> {
        self.milkdrop.clone()
    }

    /// Apply config changes by signaling engine reinitialization on the FFT thread.
    ///
    /// The FFT thread picks up the reinit flag on its next tick() and rebuilds
    /// the SpectrumEngine with updated config values.
    pub(crate) fn apply_config(&self) {
        self.pending_engine_reinit.store(true, Ordering::SeqCst);
        debug!(
            " Config change queued for FFT thread reinit ({} visual bars)",
            self.visual_bar_count.load(Ordering::Relaxed)
        );
    }

    /// Reinitialize the spectrum engine with the current sample rate.
    fn reinit_engine_with_current_sample_rate(&self) {
        let sample_rate = self.sample_rate.load(Ordering::Relaxed);
        let fft_count = self.fft_bar_count();

        if let Some(new_engine) = build_spectrum_engine(fft_count, sample_rate, &self.config) {
            *self.engine.lock() = Some(new_engine);
        } else {
            tracing::warn!(
                " [VIZ] Failed to reinit spectrum engine for sample rate change, keeping existing instance"
            );
        }
        // Clear sample buffer since engine state is reset
        self.sample_buffer.lock().clear();
        // Mark as rebuilding to allow buffer to fill before processing
        self.rebuilding_after_clear.store(true, Ordering::SeqCst);

        debug!(
            " Spectrum engine reinitialized for sample rate change: {}Hz, {} FFT bars ({} visual)",
            sample_rate,
            fft_count,
            self.visual_bar_count.load(Ordering::Relaxed)
        );
    }

    /// Decay peaks based on configured peak_mode.
    ///
    /// This is a UI-thread entry point for animating peaks between FFT
    /// frames. Currently has no in-tree call sites — it's part of the
    /// public widget API surface. Because callers here don't have access
    /// to the current bar values, the invariant clamp (peak >= bar) is
    /// skipped (`output = None` in `apply_peak_decay_step`). If a future
    /// caller has bar values, thread them through as `Some(bar)` to get
    /// the same fidelity as `tick()`.
    pub(crate) fn decay_peaks(&self, delta_time: Duration) {
        let cfg = self.config.read();
        let (peak_mode, peak_hold_time_ms, peak_fade_time_ms, peak_fall_speed) = (
            cfg.bars.get_peak_mode_value(),
            cfg.bars.peak_hold_time,
            cfg.bars.peak_fade_time,
            cfg.bars.peak_fall_speed,
        );
        drop(cfg);

        if peak_mode == 0 {
            return;
        }

        // Scale velocities by peak_fall_speed (5 = baseline)
        let speed_scale = peak_fall_speed as f64 / 5.0;
        let peak_falloff_multiplier = 1.0 + (0.05 * speed_scale);
        let peak_constant_velocity = 0.02 * speed_scale;

        let fade_rate = if peak_fade_time_ms > 0 {
            delta_time.as_secs_f64() * 1000.0 / f64::from(peak_fade_time_ms)
        } else {
            0.1
        };

        let peak_hold_duration = Duration::from_millis(u64::from(peak_hold_time_ms));

        let mut display = self.display.lock();
        let mut peaks = self.peaks.lock();

        let safe_len = display
            .peak_bars
            .len()
            .min(display.peak_alphas.len())
            .min(peaks.hold_times.len())
            .min(peaks.velocities.len());

        for i in 0..safe_len {
            apply_peak_decay_step(
                &mut display,
                &mut peaks,
                i,
                None,
                peak_mode,
                fade_rate,
                peak_constant_velocity,
                peak_falloff_multiplier,
                peak_hold_duration,
                delta_time,
            );
        }
    }

    /// Queue a resize request with debouncing
    pub(crate) fn resize(&self, new_bar_count: usize) {
        self.pending_bar_count
            .store(new_bar_count, Ordering::SeqCst);
        *self.last_resize_request.lock() = Some(Instant::now());
    }

    /// Apply pending resize if debounce period has passed
    fn apply_pending_resize(&self) -> bool {
        const RESIZE_DEBOUNCE_MS: u64 = 100;

        let pending = self.pending_bar_count.load(Ordering::SeqCst);
        if pending == 0 {
            return false;
        }

        let current_count = self.display.lock().bars.len();
        if pending == current_count {
            self.pending_bar_count.store(0, Ordering::SeqCst);
            *self.last_resize_request.lock() = None;
            return false;
        }

        let last_request = *self.last_resize_request.lock();
        if let Some(timestamp) = last_request {
            if timestamp.elapsed().as_millis() < u128::from(RESIZE_DEBOUNCE_MS) {
                return false;
            }
        } else {
            return false;
        }

        let visual_count = pending;
        let sample_rate = self.sample_rate.load(Ordering::Relaxed);

        // Store the desired visual count
        self.visual_bar_count.store(visual_count, Ordering::SeqCst);

        // Engine gets the FFT-limited count
        let fft_limit = max_bars_for_sample_rate(sample_rate);
        let fft_count = visual_count.min(fft_limit);

        if let Some(new_engine) = build_spectrum_engine(fft_count, sample_rate, &self.config) {
            *self.engine.lock() = Some(new_engine);
        } else {
            tracing::warn!(
                " [VIZ] Failed to reinit spectrum engine for resize, keeping existing instance"
            );
        }

        // Display buffers are sized to the visual count (interpolation bridges the gap)
        self.display.lock().resize(visual_count);
        self.peaks.lock().resize(visual_count);
        self.effects.lock().resize(visual_count);

        self.pending_bar_count.store(0, Ordering::SeqCst);
        *self.last_resize_request.lock() = None;

        true
    }

    pub(crate) fn is_dirty(&self) -> bool {
        self.display.lock().dirty
    }

    pub(crate) fn clear_dirty(&self) {
        self.display.lock().dirty = false;
        // One frame of trail drain consumed (saturating at 0). Tied to rendered
        // frames since clear_dirty() runs once per prepare().
        self.trail_settle_frames
            .update(Ordering::Relaxed, Ordering::Relaxed, |n| {
                n.saturating_sub(1)
            });
    }

    /// True while the motion trail is still draining after audio stopped — used
    /// to keep the widget redrawing so a paused trail fades out instead of
    /// freezing on screen. Converges to false once the budget runs out.
    pub(crate) fn trail_draining(&self) -> bool {
        self.trail_settle_frames.load(Ordering::Relaxed) > 0
    }

    pub(crate) fn bar_count(&self) -> usize {
        self.display.lock().bars.len()
    }

    /// Get the number of bars the spectrum engine is initialized with (FFT-limited).
    /// This may be less than the visual bar count; interpolation bridges the gap.
    fn fft_bar_count(&self) -> usize {
        let visual = self.visual_bar_count.load(Ordering::Relaxed);
        let sample_rate = self.sample_rate.load(Ordering::Relaxed);
        let fft_limit = max_bars_for_sample_rate(sample_rate);
        visual.min(fft_limit)
    }

    pub(crate) fn target_bar_count(&self) -> usize {
        let pending = self.pending_bar_count.load(Ordering::Relaxed);
        if pending > 0 {
            pending
        } else {
            self.display.lock().bars.len()
        }
    }

    /// Clear the sample buffer for track changes
    pub(crate) fn clear_sample_buffer(&self) {
        self.pending_clear.store(true, Ordering::SeqCst);
    }

    /// Apply pending buffer clear
    fn apply_pending_clear(&self) {
        let bar_count = self.bar_count();

        self.sample_buffer.lock().clear();
        self.display.lock().clear();
        self.horizon.lock().clear();
        self.tunnel.lock().clear();
        self.ripples.lock().clear();
        self.effects.lock().clear(bar_count);
        self.processing.lock().clear(bar_count);

        self.rebuilding_after_clear.store(true, Ordering::SeqCst);
    }

    /// Reset the visualizer state completely.
    ///
    /// Sets atomic flags so the FFT thread handles the actual engine reinitialization
    /// on its next tick().
    pub(crate) fn reset(&self) {
        // Signal buffer clear + engine reinit on the FFT thread
        self.pending_clear.store(true, Ordering::SeqCst);
        self.pending_engine_reinit.store(true, Ordering::SeqCst);
    }

    /// Whether a [`Self::reset`] is still waiting for the FFT thread. Only
    /// deterministic with the feed gate closed: `tick` leaves the flag set.
    #[cfg(test)]
    pub(crate) fn reset_pending(&self) -> bool {
        self.pending_clear.load(Ordering::SeqCst)
    }
}

/// Monstercat filter (ported from cava.c, with Catmull-Rom post-smoothing)
///
/// Exponential decay spreading creates sharp triangular peaks. A light
/// Catmull-Rom pass afterward smooths the kinks where overlapping decays
/// meet without flattening the distinctive monstercat aesthetic.
pub(super) fn monstercat_filter(bars: &mut [f64], monstercat: f64) {
    let number_of_bars = bars.len();
    if number_of_bars == 0 {
        return;
    }

    // Every pair of bars at distance `d` divides by the same power, so the
    // powers are worked out once per call instead of once per pair (cava
    // 505cbf6d): the pairs grow with the square of the bar count.
    let base = monstercat * 1.5_f64;
    let falloff: Vec<f64> = (0..number_of_bars).map(|d| base.powf(d as f64)).collect();

    for z in 0..number_of_bars {
        let bar_value = bars[z];

        for m_y in (0..z).rev() {
            let spread_value = bar_value / falloff[z - m_y];
            if spread_value > bars[m_y] {
                bars[m_y] = spread_value;
            }
        }

        for m_y in (z + 1)..number_of_bars {
            let spread_value = bar_value / falloff[m_y - z];
            if spread_value > bars[m_y] {
                bars[m_y] = spread_value;
            }
        }
    }

    // Light Catmull-Rom post-smoothing to clean up kinks between overlapping decays
    waves_filter(bars, 2);
}

/// Catmull-Rom spline interpolation for a single dimension.
///
/// Given four control values p0..p3 and parameter t in [0, 1],
/// returns the interpolated value at t between p1 and p2.
pub(crate) fn catmull_rom_1d(p0: f64, p1: f64, p2: f64, p3: f64, t: f64) -> f64 {
    let t2 = t * t;
    let t3 = t2 * t;
    0.5 * ((2.0 * p1)
        + (-p0 + p2) * t
        + (2.0 * p0 - 5.0 * p1 + 4.0 * p2 - p3) * t2
        + (-p0 + 3.0 * p1 - 3.0 * p2 + p3) * t3)
}

/// Waves filter — Catmull-Rom spline smoothing for bar values.
///
/// Subsamples the raw bar values into sparse control points (every ~4th bar),
/// then interpolates a smooth C¹-continuous curve back to the full bar count.
/// This produces naturally smooth rolling hills between frequency peaks.
///
/// The spline output is clamped to [0, 1] to prevent overshoot artifacts
/// at sharp peaks (the Catmull-Rom basis can overshoot by design).
fn waves_filter(bars: &mut [f64], step: usize) {
    let n = bars.len();
    if n < 4 {
        return;
    }

    // Subsample: take every `step`th bar as a control point.
    // Higher step = smoother result (fewer control points).
    let step = step.clamp(2, 16);

    // Build sparse control points by direct sampling at each step position.
    // Using the actual bar value (not max within a window) preserves the
    // original amplitude envelope — max-based windowing inflated values,
    // acting as an unwanted multiplier on bar heights.
    let mut control_points: Vec<f64> = Vec::new();
    let mut i = 0;
    while i < n {
        control_points.push(bars[i]);
        i += step;
    }
    // Ensure the last bar is always a control point for accurate endpoint
    if n > 0 && !(n - 1).is_multiple_of(step) {
        control_points.push(bars[n - 1]);
    }

    let cp_count = control_points.len();
    if cp_count < 2 {
        return;
    }

    // Interpolate from sparse control points back to full bar count
    let last_cp = (cp_count - 1) as f64;
    for (i, bar) in bars.iter_mut().enumerate() {
        // Map output index to fractional position along control points
        let pos = i as f64 / (n - 1).max(1) as f64 * last_cp;
        let segment = (pos.floor() as usize).min(cp_count - 2);
        let t = pos - segment as f64;

        // Get four control points, clamping at boundaries
        let p0 = control_points[segment.saturating_sub(1)];
        let p1 = control_points[segment];
        let p2 = control_points[(segment + 1).min(cp_count - 1)];
        let p3 = control_points[(segment + 2).min(cp_count - 1)];

        *bar = catmull_rom_1d(p0, p1, p2, p3, t).clamp(0.0, 1.0);
    }
}

impl std::fmt::Debug for VisualizerState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("VisualizerState")
            .field("bar_count", &self.bar_count())
            .field("dirty", &self.is_dirty())
            .finish()
    }
}

#[cfg(test)]
mod tests {
    //! Unit tests for `apply_peak_decay_step`.
    //!
    //! Pin the math of each `peak_mode` and the invariant clamp so a
    //! refactor of either `tick()` or `decay_peaks()` cannot silently
    //! drift them apart again. Operates on `DisplayBuffers` / `PeakState`
    //! directly — no locks, no FFT, no engine.
    use std::time::Duration;

    use super::*;

    const HOLD: Duration = Duration::from_millis(500);
    const TICK: Duration = VisualizerTiming::TICK_INTERVAL;
    const MONO: NonZero<u16> = NonZero::new(1).unwrap();
    const STEREO: NonZero<u16> = NonZero::new(2).unwrap();
    const SURROUND: NonZero<u16> = NonZero::new(6).unwrap();

    /// The worker's mode cell starts on Bars and hands back every mode it
    /// stores (its `u8` encoding is hand-kept in two matches).
    #[test]
    fn worker_mode_round_trips_every_mode() {
        let cell = WorkerMode::default();
        assert_eq!(cell.load(), VisualizationMode::Bars);
        let every_mode = |mode: VisualizationMode| match mode {
            VisualizationMode::Bars
            | VisualizationMode::Lines
            | VisualizationMode::Scope
            | VisualizationMode::Milkdrop => mode,
        };
        for mode in [
            VisualizationMode::Lines,
            VisualizationMode::Scope,
            VisualizationMode::Milkdrop,
            VisualizationMode::Bars,
        ] {
            cell.store(every_mode(mode));
            assert_eq!(cell.load(), mode);
        }
    }

    /// Pin the typed-struct 60 Hz tick-rate constants so a future agent
    /// who edits `TICK_RATE_HZ` (or the const-fn arithmetic) sees the
    /// downstream values move in lockstep. Integer division on the
    /// nanosecond constant intentionally drops 40 ns of remainder (1e9 /
    /// 60 = 16_666_666 ns with 40 ns leftover).
    #[test]
    fn visualizer_timing_consts_match_60_hz() {
        assert_eq!(VisualizerTiming::TICK_RATE_HZ, 60);
        assert_eq!(VisualizerTiming::TICK_INTERVAL.as_nanos(), 16_666_666_u128);
        assert!((VisualizerTiming::TICK_INTERVAL_MS_F64 - (1000.0 / 60.0)).abs() < 1e-12);
    }

    #[test]
    fn chunk_to_mono_mixes_and_normalizes() {
        // (L=32768, R=0) -> mono 16384 -> ~0.5; (L=-32768, R=-32768) -> -1.0
        let mono = chunk_to_mono(&[32768.0_f64, 0.0, -32768.0, -32768.0]);
        assert_eq!(mono.len(), 2);
        assert!((mono[0] - 0.5).abs() < 1e-3, "got {}", mono[0]);
        assert!((mono[1] + 1.0).abs() < 1e-3, "got {}", mono[1]);
        assert!(chunk_to_mono(&[]).is_empty());
    }

    #[test]
    fn resample_window_picks_window_and_clamps() {
        let mono: Vec<f32> = (0..8).map(|i| i as f32).collect();
        // Window [2..6] resampled to 4 -> samples 2,3,4,5.
        assert_eq!(resample_window(&mono, 2, 4, 4), vec![2.0, 3.0, 4.0, 5.0]);
        // Over-long window clamps to the last sample (no panic).
        let out = resample_window(&mono, 6, 100, 4);
        assert_eq!(out.len(), 4);
        assert!(out.iter().all(|&v| (2.0..=7.0).contains(&v)));
        // Edge cases.
        assert!(resample_window(&mono, 0, 4, 0).is_empty());
        assert_eq!(resample_window(&[], 0, 4, 3), vec![0.0; 3]);
    }

    #[test]
    fn raw_waveform_resamples_full_chunk() {
        // Interleaved-stereo input -> mono per-frame average. The raw waveform
        // resamples the WHOLE chunk to out_len with no trigger, mirror, or
        // detrend: the endpoints are simply the first and last mono samples, so
        // the ring closes on whatever step the audio window happens to leave.
        let samples: Vec<f64> = (0..512)
            .flat_map(|i| [(i as f64 * 0.1).sin() * 16000.0; 2])
            .collect();
        let mono = chunk_to_mono(&samples);
        let wave = raw_waveform(&samples, 128);
        assert_eq!(wave.len(), 128);
        assert!(wave.iter().all(|v| v.is_finite()));
        // Starts at sample 0 (no trigger offset) and is not forced to close.
        assert!((wave[0] - mono[0]).abs() < 1e-6, "starts at sample 0");
        // 512 samples on 128 points: every fourth, up to the end.
        assert_eq!(wave[127], mono[508], "plots the whole chunk");
        // Edge cases stay safe.
        assert_eq!(raw_waveform(&[], 64), vec![0.0; 64]);
        assert!(raw_waveform(&samples, 0).is_empty());
    }

    fn fixtures(peak: f64, alpha: f64, velocity: f64) -> (DisplayBuffers, PeakState) {
        let mut display = DisplayBuffers::new(1);
        let mut peaks = PeakState::new(1);
        display.peak_bars[0] = peak;
        display.peak_alphas[0] = alpha;
        peaks.hold_times[0] = Duration::ZERO;
        peaks.velocities[0] = velocity;
        (display, peaks)
    }

    /// Fade mode (peak_mode = 1): alpha decreases by fade_rate; peak_bars
    /// only zeroes when alpha hits 0. Bars value is untouched by the
    /// decay step itself.
    #[test]
    fn peak_mode_1_fade_decrements_alpha() {
        let (mut display, mut peaks) = fixtures(0.5, 1.0, PEAK_INITIAL_VELOCITY);
        apply_peak_decay_step(
            &mut display,
            &mut peaks,
            0,
            None,
            /* peak_mode */ 1,
            /* fade_rate */ 0.25,
            /* peak_constant_velocity */ 0.02,
            /* peak_falloff_multiplier */ 1.05,
            HOLD,
            TICK,
        );
        assert!((display.peak_alphas[0] - 0.75).abs() < 1e-9);
        assert!((display.peak_bars[0] - 0.5).abs() < 1e-9);
    }

    #[test]
    fn peak_mode_1_fade_zeros_bar_when_alpha_exhausted() {
        let (mut display, mut peaks) = fixtures(0.5, 0.1, PEAK_INITIAL_VELOCITY);
        apply_peak_decay_step(
            &mut display,
            &mut peaks,
            0,
            None,
            1,
            0.25, // alpha drops to -0.15, clamped to 0
            0.02,
            1.05,
            HOLD,
            TICK,
        );
        assert!((display.peak_alphas[0] - 0.0).abs() < 1e-9);
        assert!((display.peak_bars[0] - 0.0).abs() < 1e-9);
    }

    /// Fall mode (peak_mode = 2): subtract constant velocity, floor at 0.
    #[test]
    fn peak_mode_2_fall_subtracts_constant_velocity() {
        let (mut display, mut peaks) = fixtures(0.5, 1.0, PEAK_INITIAL_VELOCITY);
        apply_peak_decay_step(
            &mut display,
            &mut peaks,
            0,
            None,
            2,
            0.25,
            /* peak_constant_velocity */ 0.02,
            1.05,
            HOLD,
            TICK,
        );
        assert!((display.peak_bars[0] - 0.48).abs() < 1e-9);
    }

    #[test]
    fn peak_mode_2_fall_floors_at_zero() {
        let (mut display, mut peaks) = fixtures(0.01, 1.0, PEAK_INITIAL_VELOCITY);
        apply_peak_decay_step(
            &mut display,
            &mut peaks,
            0,
            None,
            2,
            0.25,
            0.02,
            1.05,
            HOLD,
            TICK,
        );
        assert!((display.peak_bars[0] - 0.0).abs() < 1e-9);
    }

    /// Fall_accel mode (peak_mode = 3): subtract velocity, accelerate by
    /// peak_falloff_multiplier each step. Reset to initial velocity on
    /// hitting zero.
    #[test]
    fn peak_mode_3_fall_accel_uses_and_increases_velocity() {
        let (mut display, mut peaks) = fixtures(0.5, 1.0, 0.05);
        apply_peak_decay_step(
            &mut display,
            &mut peaks,
            0,
            None,
            3,
            0.25,
            0.02,
            1.05,
            HOLD,
            TICK,
        );
        // peak_bars[0] = 0.5 - 0.05 = 0.45
        // velocities[0] = 0.05 * 1.05 = 0.0525
        assert!((display.peak_bars[0] - 0.45).abs() < 1e-9);
        assert!((peaks.velocities[0] - 0.0525).abs() < 1e-9);
    }

    #[test]
    fn peak_mode_3_fall_accel_resets_velocity_on_floor() {
        let (mut display, mut peaks) = fixtures(0.01, 1.0, 0.1);
        apply_peak_decay_step(
            &mut display,
            &mut peaks,
            0,
            None,
            3,
            0.25,
            0.02,
            1.05,
            HOLD,
            TICK,
        );
        assert!((display.peak_bars[0] - 0.0).abs() < 1e-9);
        assert!((peaks.velocities[0] - PEAK_INITIAL_VELOCITY).abs() < 1e-9);
    }

    /// Fall_fade mode (peak_mode = 4, the `_` arm): combined constant
    /// fall and alpha fade. Both must hit zero (or the bar floor) for
    /// the peak to fully reset.
    #[test]
    fn peak_mode_4_fall_fade_decrements_both() {
        let (mut display, mut peaks) = fixtures(0.5, 1.0, PEAK_INITIAL_VELOCITY);
        apply_peak_decay_step(
            &mut display,
            &mut peaks,
            0,
            None,
            4,
            0.25,
            0.02,
            1.05,
            HOLD,
            TICK,
        );
        assert!((display.peak_bars[0] - 0.48).abs() < 1e-9);
        assert!((display.peak_alphas[0] - 0.75).abs() < 1e-9);
    }

    #[test]
    fn peak_mode_4_fall_fade_zeros_both_on_alpha_exhaust() {
        let (mut display, mut peaks) = fixtures(0.5, 0.1, PEAK_INITIAL_VELOCITY);
        apply_peak_decay_step(
            &mut display,
            &mut peaks,
            0,
            None,
            4,
            0.25,
            0.02,
            1.05,
            HOLD,
            TICK,
        );
        assert!((display.peak_bars[0] - 0.0).abs() < 1e-9);
        assert!((display.peak_alphas[0] - 0.0).abs() < 1e-9);
    }

    /// Invariant clamp: when the helper is called with `Some(bar)` and
    /// bar > peak_bars (post-decay), peak_bars must be lifted back up to
    /// bar and the hold/velocity/alpha state re-armed. This is the bug
    /// that was missing from the old `decay_peaks()` and only present in
    /// `tick()`.
    #[test]
    fn clamp_lifts_peak_back_up_when_bar_rises_during_fall() {
        let (mut display, mut peaks) = fixtures(0.5, 1.0, PEAK_INITIAL_VELOCITY);
        // Decay step would set peak_bars to 0.48; bar value 0.8 should
        // clamp it back up to 0.8 and re-arm.
        apply_peak_decay_step(
            &mut display,
            &mut peaks,
            0,
            Some(0.8),
            2,
            0.25,
            0.02,
            1.05,
            HOLD,
            TICK,
        );
        // Note: the 0.8 input also exceeds peak_bars (0.5) by more than
        // PEAK_UPDATE_THRESHOLD, so the new-peak path fires first and
        // short-circuits. Either path lands on the same final state.
        assert!((display.peak_bars[0] - 0.8).abs() < 1e-9);
        assert_eq!(peaks.hold_times[0], HOLD);
        assert!((peaks.velocities[0] - PEAK_INITIAL_VELOCITY).abs() < 1e-9);
        assert!((display.peak_alphas[0] - 1.0).abs() < 1e-9);
    }

    /// Tiny rise (within threshold) falls through new-peak detection
    /// and is caught by the clamp instead. Verifies the clamp's role
    /// when output > peak_bars but ≤ peak_bars + PEAK_UPDATE_THRESHOLD.
    #[test]
    fn clamp_handles_sub_threshold_rise_during_fall() {
        let (mut display, mut peaks) = fixtures(0.5, 1.0, PEAK_INITIAL_VELOCITY);
        // bar = 0.5005 — above peak (0.5) by 0.0005, below threshold (0.001).
        // Decay step (mode 2) runs: peak_bars → 0.48. Then clamp fires.
        apply_peak_decay_step(
            &mut display,
            &mut peaks,
            0,
            Some(0.5005),
            2,
            0.25,
            0.02,
            1.05,
            HOLD,
            TICK,
        );
        assert!((display.peak_bars[0] - 0.5005).abs() < 1e-9);
        assert_eq!(peaks.hold_times[0], HOLD);
        assert!((peaks.velocities[0] - PEAK_INITIAL_VELOCITY).abs() < 1e-9);
        assert!((display.peak_alphas[0] - 1.0).abs() < 1e-9);
    }

    /// With `output = None`, the clamp must NOT fire. After one decay
    /// step in fall mode, peak_bars reflects only the decay — there is
    /// no bar value to clamp against. This pins the latent-bug behavior
    /// of `decay_peaks()` so a future agent who wires up real bar values
    /// notices the missing clamp.
    #[test]
    fn none_output_skips_clamp() {
        let (mut display, mut peaks) = fixtures(0.5, 1.0, PEAK_INITIAL_VELOCITY);
        apply_peak_decay_step(
            &mut display,
            &mut peaks,
            0,
            None,
            2,
            0.25,
            0.02,
            1.05,
            HOLD,
            TICK,
        );
        // Only the decay step ran: 0.5 - 0.02 = 0.48. No clamp to 0.8 or
        // anything else — that would require a bar value to clamp against.
        assert!((display.peak_bars[0] - 0.48).abs() < 1e-9);
    }

    /// New-peak detection: when `Some(bar)` is supplied and bar exceeds
    /// peak_bars by more than PEAK_UPDATE_THRESHOLD, the helper short-
    /// circuits — it sets peak_bars = bar, re-arms hold/velocity/alpha,
    /// and skips the decay match entirely.
    #[test]
    fn new_peak_path_short_circuits_decay() {
        let (mut display, mut peaks) = fixtures(0.5, 0.3, 0.07);
        apply_peak_decay_step(
            &mut display,
            &mut peaks,
            0,
            Some(0.9),
            3,
            0.25,
            0.02,
            1.05,
            HOLD,
            TICK,
        );
        // peak_bars set to 0.9; alpha re-armed to 1.0; velocity reset.
        assert!((display.peak_bars[0] - 0.9).abs() < 1e-9);
        assert!((display.peak_alphas[0] - 1.0).abs() < 1e-9);
        assert!((peaks.velocities[0] - PEAK_INITIAL_VELOCITY).abs() < 1e-9);
        assert_eq!(peaks.hold_times[0], HOLD);
    }

    /// Hold countdown: when hold_times[i] > 0 and no new-peak fires, the
    /// hold is decremented by tick_duration and the decay match is
    /// skipped. Verifies the gating between hold-tick and decay branches.
    #[test]
    fn hold_branch_decrements_hold_and_skips_decay() {
        let (mut display, mut peaks) = fixtures(0.5, 1.0, PEAK_INITIAL_VELOCITY);
        peaks.hold_times[0] = Duration::from_millis(100);
        apply_peak_decay_step(
            &mut display,
            &mut peaks,
            0,
            None,
            2,
            0.25,
            0.02,
            1.05,
            HOLD,
            Duration::from_millis(16),
        );
        // peak_bars unchanged (decay skipped); hold decremented by 16ms.
        assert!((display.peak_bars[0] - 0.5).abs() < 1e-9);
        assert_eq!(peaks.hold_times[0], Duration::from_millis(84));
    }

    /// Build a thread-free `VisualizerState` for the feed-gate tests. Uses
    /// `build()` (not `new()`) so no background worker races `tick()`.
    fn test_state() -> VisualizerState {
        let config: SharedVisualizerConfig = Arc::new(RwLock::new(VisualizerConfig::default()));
        VisualizerState::build(8, config, Arc::new(MilkdropShared::new()))
    }

    /// The Monstercat filter divides by a precomputed power per distance.
    /// The bars must come out bit for bit as they did with one `powf` per
    /// pair of bars, from the smallest strength the settings keep up to a
    /// bar count whose last powers overflow to infinity.
    #[test]
    fn monstercat_powers_change_no_bit_of_the_output() {
        #[expect(
            clippy::needless_range_loop,
            reason = "the index loops mirror the monstercat filter before its power table"
        )]
        fn one_powf_per_pair(bars: &mut [f64], monstercat: f64) {
            for z in 0..bars.len() {
                let bar_value = bars[z];
                for m_y in (0..z).rev() {
                    let spread = bar_value / (monstercat * 1.5_f64).powf((z - m_y) as f64);
                    if spread > bars[m_y] {
                        bars[m_y] = spread;
                    }
                }
                for m_y in (z + 1)..bars.len() {
                    let spread = bar_value / (monstercat * 1.5_f64).powf((m_y - z) as f64);
                    if spread > bars[m_y] {
                        bars[m_y] = spread;
                    }
                }
            }
            waves_filter(bars, 2);
        }

        for count in [1_usize, 2, 8, 55, 192, 2048] {
            for strength in [
                crate::visualizer_config::MONSTERCAT_MIN_EFFECTIVE,
                1.0,
                1.5,
                10.0,
            ] {
                let input: Vec<f64> = (0..count)
                    .map(|i| (i * 7919 % 101) as f64 / 101.0)
                    .collect();
                let mut expected = input.clone();
                one_powf_per_pair(&mut expected, strength);
                let mut actual = input;
                monstercat_filter(&mut actual, strength);
                assert!(
                    expected
                        .iter()
                        .zip(&actual)
                        .all(|(e, a)| e.to_bits() == a.to_bits()),
                    "{count} bars at strength {strength}"
                );
            }
        }
    }

    /// Feed-gate regression (FFT worker): when the feed is off, `tick()` must
    /// early-return without draining or processing the sample buffer — the
    /// 60 Hz worker idles instead of running FFTs nobody renders. Re-enabling
    /// resumes processing.
    #[test]
    fn feed_inactive_skips_tick() {
        let state = test_state();
        let chunk = state.cached_chunk_size.load(Ordering::Acquire);
        // More than one chunk, but under the three past which an active tick()
        // takes the surplus along.
        state
            .sample_buffer
            .lock()
            .extend(std::iter::repeat_n(0.25_f64, chunk + 500));
        let before = state.sample_buffer.lock().len();

        // Gate OFF: no update, no drain.
        state.set_feed_active(false);
        assert!(
            !state.tick(),
            "tick() must report no update while the feed is off"
        );
        assert_eq!(
            state.sample_buffer.lock().len(),
            before,
            "an off feed must not drain the sample buffer"
        );

        // Gate ON: processes and drains a chunk.
        state.set_feed_active(true);
        assert!(
            state.tick(),
            "tick() should process a full chunk once re-enabled"
        );
        assert!(
            state.sample_buffer.lock().len() < before,
            "an active tick() must drain at least one chunk"
        );
    }

    /// The Scope Tunnel keeps rings only while Scope's Tunnel is on: a Scope
    /// tick fills the snapshot, switching it off drops it (so switching back
    /// on never shows stale rings), and Bars never fills it.
    #[test]
    fn the_scope_tunnel_fills_only_while_on_in_scope() {
        let state = test_state();
        let cb = state.audio_callback();
        let tick_with_audio = |state: &VisualizerState| {
            cb(&stereo_tone(220.0, 44_100, 0.05), 44_100, STEREO);
            state.tick();
        };

        state.set_mode(VisualizationMode::Scope);
        state.config.write().scope.tunnel = true;
        tick_with_audio(&state);
        let snapshot = state.get_tunnel();
        assert_eq!(
            snapshot.first().copied(),
            Some(1.0),
            "one ring kept on the first Scope tick"
        );

        state.config.write().scope.tunnel = false;
        tick_with_audio(&state);
        assert!(state.get_tunnel().is_empty(), "off: no snapshot");
        assert!(
            state.tunnel.lock().is_empty(),
            "off: the history is dropped"
        );

        state.config.write().scope.tunnel = true;
        state.set_mode(VisualizationMode::Bars);
        tick_with_audio(&state);
        assert!(state.get_tunnel().is_empty(), "the Tunnel is Scope's alone");
    }

    /// Build a thread-free state in MilkDrop mode plus the audio callback that
    /// feeds it, S16-scaled exactly like the engine's visualizer tap.
    fn milkdrop_state() -> (VisualizerState, impl Fn(&[f32], u32, NonZero<u16>)) {
        let state = test_state();
        state.set_mode(VisualizationMode::Milkdrop);
        let cb = state.audio_callback();
        (state, cb)
    }

    /// Interleaved stereo sine at `hz`, `secs` long, S16-scaled (×32767).
    fn stereo_tone(hz: f32, rate: u32, secs: f32) -> Vec<f32> {
        let frames = (rate as f32 * secs) as usize;
        let mut out = Vec::with_capacity(frames * 2);
        for i in 0..frames {
            let v = (std::f32::consts::TAU * hz * i as f32 / rate as f32).sin() * 0.5 * 32767.0;
            out.push(v);
            out.push(v);
        }
        out
    }

    /// The sample buffer holds stereo frames whatever the file's layout, so the
    /// spectrum, the Scope ring and the MilkDrop analyzer all read it the same
    /// way. A mono track plays on both sides; a surround track plays its front
    /// pair, which is what the stereo output keeps of it.
    #[test]
    fn every_channel_layout_is_buffered_as_stereo_frames() {
        let state = test_state();
        let cb = state.audio_callback();
        let drain = || std::mem::take(&mut *state.sample_buffer.lock());

        cb(&[1.0, 2.0, 3.0], 44_100, MONO);
        assert_eq!(drain(), [1.0, 1.0, 2.0, 2.0, 3.0, 3.0]);

        cb(&[1.0, 2.0, 3.0, 4.0], 44_100, STEREO);
        assert_eq!(drain(), [1.0, 2.0, 3.0, 4.0]);

        let frame = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0];
        cb(&[frame, frame].concat(), 44_100, SURROUND);
        assert_eq!(drain(), [1.0, 2.0, 1.0, 2.0]);

        // A stream that stops mid-frame flushes a partial one: dropped, or
        // every later frame would have its channels swapped.
        cb(&[1.0, 2.0, 3.0], 44_100, STEREO);
        assert_eq!(drain(), [1.0, 2.0]);
    }

    /// The same music as a mono file and as a stereo file draws the same bars,
    /// one tick for every 60th of a second of audio.
    #[test]
    fn a_mono_file_draws_the_bars_of_its_stereo_twin() {
        let mono_frames = |tick: usize| -> Vec<f32> {
            (tick * 735..(tick + 1) * 735)
                .map(|i| (std::f32::consts::TAU * 1_000.0 * i as f32 / 44_100.0).sin() * 8_000.0)
                .collect()
        };
        let mono = test_state();
        let stereo = test_state();
        let (mono_cb, stereo_cb) = (mono.audio_callback(), stereo.audio_callback());
        for tick in 0..30 {
            let frames = mono_frames(tick);
            mono_cb(&frames, 44_100, MONO);
            let twin: Vec<f32> = frames.iter().flat_map(|&s| [s, s]).collect();
            stereo_cb(&twin, 44_100, STEREO);
            assert!(mono.tick(), "tick {tick}: 735 mono frames are one chunk");
            assert!(stereo.tick());
        }
        assert_eq!(mono.get_bars(), stereo.get_bars());
        assert!(mono.get_bars().iter().any(|&b| b > 0.01));
    }

    /// The worker ticks a touch under 60 Hz (sleep overshoots), so audio comes
    /// in slightly faster than one chunk a tick takes it. The surplus has to
    /// reach the engine: cutting it out splices the stream, and a splice is a
    /// click that lights bars nowhere near the music.
    #[test]
    fn surplus_audio_is_analysed_instead_of_cut_out() {
        const FRAMES_PER_TICK: usize = 760;
        let config: SharedVisualizerConfig = Arc::new(RwLock::new(VisualizerConfig::default()));
        let state = VisualizerState::build(64, config, Arc::new(MilkdropShared::new()));
        // Lines: no CPU smoothing filter spreads the tone over the other bars.
        state.set_mode(VisualizationMode::Lines);
        let cb = state.audio_callback();
        let tone = stereo_tone(1_000.0, 44_100, 10.0);
        let mut loudest_far_bar = 0.0_f64;
        for (tick, batch) in tone
            .as_chunks::<{ FRAMES_PER_TICK * 2 }>()
            .0
            .iter()
            .enumerate()
        {
            cb(batch, 44_100, STEREO);
            assert!(state.tick());
            // Past the buffer filling up to its cap and the gain settling.
            if tick > 300 {
                let bars = state.get_bars();
                let peak = bars.iter().copied().fold(0.0, f64::max);
                let at = bars.iter().position(|&b| b == peak).unwrap();
                for (i, &bar) in bars.iter().enumerate() {
                    if i.abs_diff(at) > 6 {
                        loudest_far_bar = loudest_far_bar.max(bar / peak);
                    }
                }
            }
        }
        assert!(
            loudest_far_bar < 0.001,
            "a steady tone lights a far bar to {loudest_far_bar:.4} of its peak"
        );
        assert!(
            state.sample_buffer.lock().len() <= state.cached_chunk_size.load(Ordering::Acquire) * 3,
            "the worker still keeps up with real time"
        );
    }

    /// A 16 kHz radio stream carries nothing above 8 kHz, so the default
    /// 10 kHz cutoff is past what it can hold. The engine is built at what the
    /// rate allows; left unbuilt, the last track's engine ran on at its own
    /// rate and every bar stood at the wrong frequency.
    #[test]
    fn a_low_rate_stream_gets_an_engine_at_its_own_rate() {
        let config: SharedVisualizerConfig = Arc::new(RwLock::new(VisualizerConfig::default()));
        for rate in [8_000, 11_025, 16_000, 32_000, 768_000] {
            config.write().higher_cutoff_freq = 22_050;
            assert!(
                build_spectrum_engine(16, rate, &config).is_some(),
                "{rate} Hz"
            );
        }
    }

    /// 22.05 kHz is 735 samples a tick, an odd number: a chunk cut there would
    /// swap left and right on every other tick.
    #[test]
    fn a_chunk_is_whole_stereo_frames_at_every_rate() {
        let state = test_state();
        let cb = state.audio_callback();
        for rate in [
            8_000, 11_025, 22_050, 32_000, 44_100, 48_000, 88_200, 192_000,
        ] {
            cb(&[0.0; 2], rate, STEREO);
            let chunk = state.cached_chunk_size.load(Ordering::Acquire);
            assert!(chunk.is_multiple_of(2), "{rate} Hz: {chunk} samples");
        }
    }

    #[test]
    fn milkdrop_features_follow_pushed_pcm() {
        let (state, cb) = milkdrop_state();
        for batch in stereo_tone(440.0, 44_100, 0.5).chunks(2048) {
            cb(batch, 44_100, STEREO);
        }
        assert!(
            state.tick(),
            "a MilkDrop tick with audio queued reports an update"
        );
        let features = *state.milkdrop.features.lock();
        assert!(
            features.waveform_left_full.iter().any(|v| v.abs() > 1e-3),
            "the analyzer's waveform must carry the pushed tone"
        );
        assert!(
            features.is_silent < 0.5,
            "a -6 dB tone is not silence (is_silent = {})",
            features.is_silent
        );
    }

    #[test]
    fn milkdrop_analyzer_reinits_on_sample_rate_change_and_publishes_the_analysis_rate() {
        let (state, cb) = milkdrop_state();
        cb(&stereo_tone(440.0, 44_100, 0.1), 44_100, STEREO);
        state.tick();
        assert_eq!(state.milkdrop.analysis_rate(), Some(44_100.0));

        cb(&stereo_tone(440.0, 96_000, 0.1), 96_000, STEREO);
        state.tick();
        let expected = particle_audio::Analyzer::new(96_000, 1.0).analysis_sample_rate();
        assert_eq!(state.milkdrop.analysis_rate(), Some(expected));
        assert_ne!(
            expected, 96_000.0,
            "the engine must be told the decimated analysis rate, not the stream rate"
        );
    }

    #[test]
    fn milkdrop_tick_skips_spectrum_work() {
        let (state, cb) = milkdrop_state();
        cb(&stereo_tone(440.0, 44_100, 0.2), 44_100, STEREO);
        state.tick();
        assert_eq!(
            state.processing.lock().processed_samples,
            0,
            "MilkDrop mode must not run the spectrum engine"
        );
        assert!(
            state.display.lock().bars.iter().all(|&b| b == 0.0),
            "MilkDrop mode leaves the bars buffer untouched"
        );
    }

    #[test]
    fn milkdrop_tick_consumes_the_whole_buffer() {
        let (state, cb) = milkdrop_state();
        let chunk = state.cached_chunk_size.load(Ordering::Acquire);
        let tone = stereo_tone(440.0, 44_100, 1.0);
        cb(&tone[..chunk * 3], 44_100, STEREO);
        state.tick();
        assert!(
            state.sample_buffer.lock().is_empty(),
            "MilkDrop feeds the analyzer every buffered sample (no chunk a tick)"
        );
    }

    /// Feed-gate regression (audio callback): when the feed is off, the audio
    /// callback must drop incoming batches so the sample buffer never fills —
    /// closing the async window between the synchronous gate flip and the
    /// engine-side tap gate landing. Re-enabling resumes buffering.
    #[test]
    fn feed_inactive_audio_callback_drops_samples() {
        let state = test_state();
        let cb = state.audio_callback();

        // Gate OFF: incoming batch dropped.
        state.set_feed_active(false);
        cb(&[0.1_f32; 256], 44_100, STEREO);
        assert!(
            state.sample_buffer.lock().is_empty(),
            "an off feed must not buffer incoming audio"
        );

        // Gate ON: batch buffered.
        state.set_feed_active(true);
        cb(&[0.1_f32; 256], 44_100, STEREO);
        assert_eq!(
            state.sample_buffer.lock().len(),
            256,
            "an active feed must buffer the incoming batch"
        );
    }
}
