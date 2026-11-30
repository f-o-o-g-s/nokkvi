//! Pure-Rust spectrum analyzer engine using RustFFT.
//!
//! Drop-in replacement for the vendored cava C library. Implements the same
//! dual-band FFT pipeline (bass + mid/treble), logarithmic frequency mapping,
//! auto-sensitivity, gravity falloff, and integral smoothing, ported from
//! cavacore.c.
//!
//! The input is interleaved stereo and the output is one set of bars. Like
//! cava, each channel is transformed on its own, so a sound with opposite
//! phases left and right is not cancelled the way a downmix would cancel it.
//! Unlike cava, which smooths two sets of bars and averages them for display,
//! the channels are averaged per band, ahead of the gain and the smoothing:
//! the auto-sensitivity then fills the height with the bars that are drawn.

use std::sync::Arc;

use num_complex::Complex;
use rustfft::FftPlanner;
use tracing::debug;

/// Errors during spectrum engine initialization.
#[derive(Debug, thiserror::Error)]
pub enum SpectrumError {
    #[error("invalid bar count {0}: must be >= 1 and <= {1} for sample rate {2}")]
    InvalidBarCount(usize, usize, u32),

    #[error("invalid sample rate {0}: must be at least 1")]
    InvalidSampleRate(u32),

    #[error("invalid cutoff: lower ({0}) must be < higher ({1}) and higher <= rate/2 ({2})")]
    InvalidCutoff(u32, u32, u32),
}

/// Compute FFT buffer size for a given sample rate (matches cava_init()).
fn fft_buffer_size_for_rate(rate: u32) -> usize {
    let base = 512;
    if rate > 705_600 {
        base * 128
    } else if rate > 300_000 {
        base * 64
    } else if rate > 150_000 {
        base * 32
    } else if rate > 75_000 {
        base * 16
    } else if rate > 32_500 {
        base * 8
    } else if rate > 16_250 {
        base * 4
    } else if rate > 8_125 {
        base * 2
    } else {
        base
    }
}

/// Maximum number of bars the FFT can meaningfully produce for a given sample rate.
/// The treble (smaller) buffer is the bottleneck: max_bars = treble_buffer_size / 2.
pub fn max_bars_for_sample_rate(sample_rate: u32) -> usize {
    fft_buffer_size_for_rate(sample_rate) / 2
}

/// Precompute Hann window coefficients for a given size.
fn hann_window(size: usize) -> Vec<f64> {
    (0..size)
        .map(|i| 0.5 * (1.0 - (2.0 * std::f64::consts::PI * i as f64 / (size - 1) as f64).cos()))
        .collect()
}

/// Pure-Rust spectrum analyzer engine.
///
/// Implements cava's full DSP pipeline:
/// 1. Input buffering (sliding window)
/// 2. Dual-band FFT (bass at 2× resolution, treble at 1×)
/// 3. Logarithmic frequency band mapping with per-bar EQ
/// 4. Auto-sensitivity (adaptive gain control)
/// 5. Gravity falloff + integral smoothing
pub struct SpectrumEngine {
    // FFT plans (Send + Sync — no thread-safety workaround needed)
    bass_fft: Arc<dyn rustfft::Fft<f64>>,
    treble_fft: Arc<dyn rustfft::Fft<f64>>,

    // Precomputed Hann window coefficients
    bass_window: Vec<f64>,
    treble_window: Vec<f64>,

    // Input sliding buffer, newest frame first (cavacore.c input_buffer): one
    // stereo frame per entry, left in `re` and right in `im`
    input_buffer: Vec<Complex<f64>>,

    // FFT working buffers (reused across calls — zero per-frame allocation);
    // bass is 2 × treble (8192 and 4096 frames at 44.1kHz)
    bass_complex: Vec<Complex<f64>>,
    treble_complex: Vec<Complex<f64>>,
    bass_scratch: Vec<Complex<f64>>,
    treble_scratch: Vec<Complex<f64>>,

    // Frequency band mapping (cavacore.c lines 178-296)
    lower_cutoffs: Vec<usize>,
    upper_cutoffs: Vec<usize>,
    eq: Vec<f64>,
    bass_cut_off_bar: usize,

    // Smoothing state (cavacore.c lines 404-438)
    fall: Vec<f64>,
    mem: Vec<f64>,
    peak: Vec<f64>,
    prev_out: Vec<f64>,

    // Auto-sensitivity state (cavacore.c lines 398-452)
    sens: f64,
    sens_init: bool,
    auto_sensitivity: bool,

    // Framerate tracking
    noise_reduction: f64,
    framerate: f64,
    frame_skip: u32,
    bar_count: usize,
    sample_rate: u32,
}

// RustFFT's Arc<dyn Fft> is Send + Sync, and all other fields are plain data.
// SpectrumEngine is used behind Arc<Mutex<>> in state.rs.
unsafe impl Send for SpectrumEngine {}

impl SpectrumEngine {
    /// Create a new spectrum engine with the given parameters.
    ///
    /// Parameters match the cava Builder API:
    /// - `bar_count`: Number of output bars (must be >= 1 and <= max_bars_for_sample_rate)
    /// - `sample_rate`: Input sample rate in Hz (at least 1)
    /// - `auto_sensitivity`: If true, output is dynamically scaled to [0, 1]
    /// - `noise_reduction`: 0.0 (fast/noisy) to 1.0 (slow/smooth)
    /// - `lower_cutoff`: Lower frequency bound in Hz
    /// - `higher_cutoff`: Upper frequency bound in Hz (must be <= sample_rate / 2)
    pub fn new(
        bar_count: usize,
        sample_rate: u32,
        auto_sensitivity: bool,
        noise_reduction: f64,
        lower_cutoff: u32,
        higher_cutoff: u32,
    ) -> Result<Self, SpectrumError> {
        // Validation (matches cavacore.c sanity checks)
        if sample_rate < 1 {
            return Err(SpectrumError::InvalidSampleRate(sample_rate));
        }

        let treble_buffer_size = fft_buffer_size_for_rate(sample_rate);
        let bass_buffer_size = treble_buffer_size * 2;
        let max_bars = treble_buffer_size / 2;

        if bar_count < 1 || bar_count > max_bars {
            return Err(SpectrumError::InvalidBarCount(
                bar_count,
                max_bars,
                sample_rate,
            ));
        }

        if lower_cutoff < 1 || higher_cutoff < 1 || lower_cutoff >= higher_cutoff {
            return Err(SpectrumError::InvalidCutoff(
                lower_cutoff,
                higher_cutoff,
                sample_rate / 2,
            ));
        }

        if higher_cutoff > sample_rate / 2 {
            return Err(SpectrumError::InvalidCutoff(
                lower_cutoff,
                higher_cutoff,
                sample_rate / 2,
            ));
        }

        // Create FFT plans
        let mut planner = FftPlanner::new();
        let bass_fft = planner.plan_fft_forward(bass_buffer_size);
        let treble_fft = planner.plan_fft_forward(treble_buffer_size);

        // Precompute Hann windows
        let bass_window = hann_window(bass_buffer_size);
        let treble_window = hann_window(treble_buffer_size);

        // Input buffer: one bass window of stereo frames
        let input_buffer = vec![Complex::new(0.0, 0.0); bass_buffer_size];

        // FFT scratch buffers
        let bass_complex = vec![Complex::new(0.0, 0.0); bass_buffer_size];
        let treble_complex = vec![Complex::new(0.0, 0.0); treble_buffer_size];
        let bass_scratch = vec![Complex::new(0.0, 0.0); bass_fft.get_inplace_scratch_len()];
        let treble_scratch = vec![Complex::new(0.0, 0.0); treble_fft.get_inplace_scratch_len()];

        // Compute frequency band mapping (cavacore.c lines 178-296)
        let (lower_cutoffs, upper_cutoffs, eq, bass_cut_off_bar) = Self::compute_band_mapping(
            bar_count,
            sample_rate,
            bass_buffer_size,
            treble_buffer_size,
            lower_cutoff,
            higher_cutoff,
        );

        // Smoothing state
        let fall = vec![0.0; bar_count];
        let mem = vec![0.0; bar_count];
        let peak = vec![0.0; bar_count];
        let prev_out = vec![0.0; bar_count];

        debug!(
            "📊 SpectrumEngine initialized: {} bars, {}Hz, bass_fft={}, treble_fft={}, bass_cutoff_bar={}",
            bar_count, sample_rate, bass_buffer_size, treble_buffer_size, bass_cut_off_bar
        );

        Ok(Self {
            bass_fft,
            treble_fft,
            bass_window,
            treble_window,
            input_buffer,
            bass_complex,
            treble_complex,
            bass_scratch,
            treble_scratch,
            lower_cutoffs,
            upper_cutoffs,
            eq,
            bass_cut_off_bar,
            fall,
            mem,
            peak,
            prev_out,
            sens: 1.0,
            sens_init: true,
            auto_sensitivity,
            noise_reduction,
            framerate: 75.0,
            frame_skip: 1,
            bar_count,
            sample_rate,
        })
    }

    /// Compute logarithmic frequency band mapping and per-bar EQ.
    ///
    /// Faithful port of cavacore.c lines 178-296.
    fn compute_band_mapping(
        bar_count: usize,
        sample_rate: u32,
        bass_buffer_size: usize,
        treble_buffer_size: usize,
        lower_cutoff: u32,
        higher_cutoff: u32,
    ) -> (Vec<usize>, Vec<usize>, Vec<f64>, usize) {
        let bass_cut_off_freq: f32 = 100.0;

        // Frequency constant for logarithmic distribution
        let frequency_constant = (lower_cutoff as f64 / higher_cutoff as f64).log10()
            / (1.0 / (bar_count as f64 + 1.0) - 1.0);

        let mut cut_off_frequency = vec![0.0_f32; bar_count + 1];
        let mut relative_cut_off = vec![0.0_f32; bar_count + 1];
        let mut lower_cutoffs = vec![0_usize; bar_count + 1];
        let mut upper_cutoffs = vec![0_usize; bar_count + 1];

        let mut bass_cut_off_bar: usize = 0;
        let mut first_bar: bool;

        let min_bandwidth = sample_rate as f32 / bass_buffer_size as f32;

        for n in 0..bar_count + 1 {
            let bar_distribution_coefficient = -frequency_constant
                + (n as f64 + 1.0) / (bar_count as f64 + 1.0) * frequency_constant;
            cut_off_frequency[n] =
                higher_cutoff as f32 * 10.0_f64.powf(bar_distribution_coefficient) as f32;

            if n > 0 && cut_off_frequency[n - 1] >= cut_off_frequency[n] {
                cut_off_frequency[n] = cut_off_frequency[n - 1] + min_bandwidth;
            }

            // Nyquist-relative frequency
            relative_cut_off[n] = cut_off_frequency[n] / (sample_rate as f32 / 2.0);

            if cut_off_frequency[n] < bass_cut_off_freq {
                // BASS band — uses larger FFT buffer
                lower_cutoffs[n] = (relative_cut_off[n] * (bass_buffer_size as f32 / 2.0)) as usize;
                bass_cut_off_bar += 1;
                first_bar = bass_cut_off_bar <= 1;

                if lower_cutoffs[n] > bass_buffer_size / 2 {
                    lower_cutoffs[n] = bass_buffer_size / 2;
                }
            } else {
                // MID + TREBLE band — uses smaller FFT buffer
                lower_cutoffs[n] =
                    (relative_cut_off[n] * (treble_buffer_size as f32 / 2.0)).ceil() as usize;

                if n == bass_cut_off_bar {
                    first_bar = true;
                    if n > 0 {
                        upper_cutoffs[n - 1] =
                            (relative_cut_off[n] * (bass_buffer_size as f32 / 2.0)) as usize;
                        // Saturating sub to avoid underflow
                        upper_cutoffs[n - 1] = upper_cutoffs[n - 1].saturating_sub(1);
                    }
                } else {
                    first_bar = false;
                }

                if lower_cutoffs[n] > treble_buffer_size / 2 {
                    lower_cutoffs[n] = treble_buffer_size / 2;
                }
            }

            if n > 0 {
                if !first_bar {
                    upper_cutoffs[n - 1] = lower_cutoffs[n].saturating_sub(1);

                    // Push spectrum up if exponential gets clumped in bass
                    if lower_cutoffs[n] <= lower_cutoffs[n - 1] {
                        let max_bin = if n < bass_cut_off_bar {
                            bass_buffer_size / 2
                        } else {
                            treble_buffer_size / 2
                        };

                        if lower_cutoffs[n - 1] + 1 < max_bin + 1 {
                            lower_cutoffs[n] = lower_cutoffs[n - 1] + 1;
                            upper_cutoffs[n - 1] = lower_cutoffs[n] - 1;
                        }
                    }
                } else if upper_cutoffs[n - 1] < lower_cutoffs[n - 1] {
                    upper_cutoffs[n - 1] = lower_cutoffs[n - 1] + 1;
                }
            }

            // Recalculate actual cutoff frequency from quantized bin position
            if n < bass_cut_off_bar {
                relative_cut_off[n] = lower_cutoffs[n] as f32 / (bass_buffer_size as f32 / 2.0);
            } else {
                relative_cut_off[n] = lower_cutoffs[n] as f32 / (treble_buffer_size as f32 / 2.0);
            }
            cut_off_frequency[n] = relative_cut_off[n] * (sample_rate as f32 / 2.0);
        }

        // Compute per-bar EQ (cavacore.c lines 278-295)
        let mut eq = vec![0.0_f64; bar_count];
        for n in 0..bar_count {
            // Normalize the huge FFT magnitudes
            eq[n] = 1.0 / 2.0_f64.powi(28);

            // Boost higher frequencies
            eq[n] *= (cut_off_frequency[n + 1] as f64).powf(0.85);

            // Divide by log2 of the relevant buffer size
            if n < bass_cut_off_bar {
                eq[n] /= (bass_buffer_size as f64).log2();
            } else {
                eq[n] /= (treble_buffer_size as f64).log2();
            }

            // Average over the number of bins in this bar
            let bin_count = upper_cutoffs[n] as f64 - lower_cutoffs[n] as f64 + 1.0;
            if bin_count > 0.0 {
                eq[n] /= bin_count;
            }
        }

        (lower_cutoffs, upper_cutoffs, eq, bass_cut_off_bar)
    }

    /// Sum both channels' magnitudes over an inclusive range of bins and return
    /// their average.
    ///
    /// The FFT input holds left in `re` and right in `im`, so one complex
    /// transform carries both spectra: a real signal's spectrum mirrors itself
    /// (`L[n - k] = conj(L[k])`), which makes the mirrored half enough to take
    /// the two apart again: `L = (X[k] + conj(X[n - k])) / 2`, and `R` is their
    /// difference over `2i`. The magnitudes are all a bar needs.
    fn channel_average(spectrum: &[Complex<f64>], lower: usize, upper: usize) -> f64 {
        let size = spectrum.len();
        let upper = upper.min(size - 1);
        (lower..=upper)
            .map(|k| {
                let bin = spectrum[k];
                let mirror = spectrum[(size - k) % size].conj();
                ((bin + mirror).norm() + (bin - mirror).norm()) / 4.0
            })
            .sum()
    }

    /// Process input samples and produce bar values in `output`.
    ///
    /// Port of `cava_execute()` from cavacore.c. Input is interleaved stereo f64
    /// PCM (left, right); a trailing half frame is ignored, and of more than a
    /// window's worth only the newest is kept. Output slice must be at least
    /// `bar_count` long.
    pub fn execute(&mut self, input: &[f64], output: &mut [f64]) {
        let frames = input.as_chunks::<2>().0;
        let new_frames = frames.len().min(self.input_buffer.len());
        let frames = &frames[frames.len() - new_frames..];

        let mut silence = true;

        if new_frames > 0 {
            // Update framerate estimate
            self.framerate -= self.framerate / 64.0;
            self.framerate +=
                (self.sample_rate as f64 * self.frame_skip as f64 / new_frames as f64) / 64.0;
            self.frame_skip = 1;

            // Shift input buffer (sliding window)
            let buf_len = self.input_buffer.len();
            self.input_buffer
                .copy_within(..buf_len - new_frames, new_frames);

            // Insert new frames (reversed, matching cavacore.c)
            let newest_first = self.input_buffer[..new_frames].iter_mut().rev();
            for (slot, &[left, right]) in newest_first.zip(frames) {
                *slot = Complex::new(left, right);
                if left != 0.0 || right != 0.0 {
                    silence = false;
                }
            }
        } else {
            self.frame_skip += 1;
        }

        // Window the newest frames into the bass and treble FFT buffers
        for (windowed, window) in [
            (&mut self.bass_complex, &self.bass_window),
            (&mut self.treble_complex, &self.treble_window),
        ] {
            for ((out, gain), frame) in windowed.iter_mut().zip(window).zip(&self.input_buffer) {
                *out = *frame * *gain;
            }
        }

        // Execute FFTs
        self.bass_fft
            .process_with_scratch(&mut self.bass_complex, &mut self.bass_scratch);
        self.treble_fft
            .process_with_scratch(&mut self.treble_complex, &mut self.treble_scratch);

        // Frequency band mapping — sum magnitudes within each bar's bin range,
        // then apply the per-bar EQ
        for (n, bar) in output.iter_mut().enumerate().take(self.bar_count) {
            let spectrum = if n < self.bass_cut_off_bar {
                &self.bass_complex
            } else {
                &self.treble_complex
            };
            *bar = Self::channel_average(spectrum, self.lower_cutoffs[n], self.upper_cutoffs[n])
                * self.eq[n];
        }

        // Apply auto-sensitivity
        if self.auto_sensitivity {
            for bar in output.iter_mut().take(self.bar_count) {
                *bar *= self.sens;
            }
        }

        // Smoothing (gravity falloff + integral), scaled to the tick rate so the
        // motion takes the same time at any rate (cava 01bdbd52)
        let mut overshoot = false;
        let framerate_mod = 66.0 / self.framerate;
        let gravity_mod = framerate_mod.powf(2.5) * 2.0 / self.noise_reduction;
        let integral_mod = framerate_mod.powf(0.1);

        for n in 0..self.bar_count {
            // Gravity falloff
            if output[n] < self.prev_out[n] && self.noise_reduction > 0.1 {
                output[n] = self.peak[n] * (1.0 - (self.fall[n] * self.fall[n] * gravity_mod));
                if output[n] < 0.0 {
                    output[n] = 0.0;
                }
                self.fall[n] += 0.028;
            } else {
                self.peak[n] = output[n];
                self.fall[n] = 0.0;
            }
            self.prev_out[n] = output[n];

            // Integral smoothing
            output[n] += self.mem[n] * self.noise_reduction / integral_mod;
            self.mem[n] = output[n];

            if self.auto_sensitivity && output[n] > 1.0 {
                overshoot = true;
                output[n] = 1.0;
            }
        }

        // Auto-sensitivity adjustment, at the same speed whatever the tick rate
        if self.auto_sensitivity {
            if overshoot {
                self.sens *= 1.0 - 0.02 * framerate_mod;
                self.sens_init = false;
            } else if !silence {
                self.sens *= 1.0 + 0.001 * framerate_mod;
                if self.sens_init {
                    self.sens *= 1.0 + 0.1 * framerate_mod;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_max_bars_for_sample_rate() {
        // Standard sample rates
        assert_eq!(max_bars_for_sample_rate(44100), 2048); // 4096 / 2
        assert_eq!(max_bars_for_sample_rate(48000), 2048);
        assert_eq!(max_bars_for_sample_rate(96000), 4096);
        assert_eq!(max_bars_for_sample_rate(8000), 256);
        assert_eq!(max_bars_for_sample_rate(705_600), 16_384);
        assert_eq!(max_bars_for_sample_rate(768_000), 32_768);
    }

    #[test]
    fn test_hann_window_symmetry() {
        let window = hann_window(256);
        assert_eq!(window.len(), 256);

        // Hann window is symmetric
        for i in 0..128 {
            assert!(
                (window[i] - window[255 - i]).abs() < 1e-10,
                "Window not symmetric at index {i}"
            );
        }

        // Endpoints should be ~0
        assert!(window[0].abs() < 1e-10);
        assert!(window[255].abs() < 1e-10);

        // Middle should be ~1
        assert!((window[127] - 1.0).abs() < 0.01);
    }

    #[test]
    fn test_silence_produces_zeros() {
        let mut engine =
            SpectrumEngine::new(16, 44100, true, 0.77, 50, 10000).expect("init failed");
        let input = vec![0.0; 2048];
        let mut output = vec![0.0; 16];

        engine.execute(&input, &mut output);

        for (i, val) in output.iter().enumerate() {
            assert!(
                *val == 0.0,
                "Bar {i} should be 0 for silent input, got {val}"
            );
        }
    }

    #[test]
    fn test_engine_new_validates_params() {
        // Invalid sample rate
        assert!(SpectrumEngine::new(16, 0, true, 0.77, 50, 10000).is_err());

        // Too many bars
        assert!(SpectrumEngine::new(99999, 44100, true, 0.77, 50, 10000).is_err());

        // Invalid cutoffs
        assert!(SpectrumEngine::new(16, 44100, true, 0.77, 10000, 9000).is_err());

        // Cutoff above Nyquist
        assert!(SpectrumEngine::new(16, 30000, true, 0.77, 50, 16000).is_err());

        // No upper limit: DXD and the 705.6 / 768 kHz rates above it work
        for rate in [352_800, 384_000, 705_600, 768_000] {
            assert!(
                SpectrumEngine::new(16, rate, true, 0.77, 50, 10000).is_ok(),
                "{rate} Hz"
            );
        }

        // Valid params should succeed
        assert!(SpectrumEngine::new(16, 44100, true, 0.77, 50, 10000).is_ok());
    }

    #[test]
    fn test_band_mapping_coverage() {
        let engine = SpectrumEngine::new(32, 44100, true, 0.77, 50, 10000).expect("init failed");

        // Every bar should have lower <= upper
        for n in 0..32 {
            assert!(
                engine.lower_cutoffs[n] <= engine.upper_cutoffs[n],
                "Bar {n}: lower {} > upper {}",
                engine.lower_cutoffs[n],
                engine.upper_cutoffs[n]
            );
        }

        // EQ values should all be positive
        for (n, eq_val) in engine.eq.iter().enumerate() {
            assert!(*eq_val > 0.0, "EQ[{n}] should be positive, got {eq_val}");
        }
    }

    /// Interleaved stereo sine: `frames` frames starting at frame `start`, each
    /// channel scaled by its own gain (a negative gain is the opposite phase).
    fn stereo_sine(hz: f64, start: usize, frames: usize, left: f64, right: f64) -> Vec<f64> {
        (start..start + frames)
            .flat_map(|i| {
                let s = (2.0 * std::f64::consts::PI * hz * i as f64 / 44_100.0).sin() * 8_000.0;
                [s * left, s * right]
            })
            .collect()
    }

    /// The bars after a second of `hz` at 60 ticks a second, gain untouched.
    fn bars_for(hz: f64, left: f64, right: f64) -> (SpectrumEngine, Vec<f64>) {
        let mut engine =
            SpectrumEngine::new(64, 44_100, false, 0.77, 50, 10_000).expect("init failed");
        let mut output = vec![0.0; 64];
        for tick in 0..60 {
            engine.execute(&stereo_sine(hz, tick * 735, 735, left, right), &mut output);
        }
        (engine, output)
    }

    fn tallest(bars: &[f64]) -> usize {
        bars.iter()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(b.1))
            .map_or(0, |(i, _)| i)
    }

    /// The cutoff settings name real frequencies: a tone stands on the bar
    /// whose bins cover it. The engine once read stereo as one mono stream,
    /// which put every tone an octave low.
    #[test]
    fn a_tone_stands_on_the_bar_that_covers_its_frequency() {
        for hz in [60.0, 100.0, 440.0, 1_000.0, 4_000.0, 8_000.0] {
            let (engine, bars) = bars_for(hz, 1.0, 1.0);
            let bar = tallest(&bars);
            let fft_size = if bar < engine.bass_cut_off_bar {
                engine.bass_complex.len()
            } else {
                engine.treble_complex.len()
            };
            let bin_hz = 44_100.0 / fft_size as f64;
            // One bin of slack: a tone between two bins peaks on either.
            let low = (engine.lower_cutoffs[bar] as f64 - 1.0) * bin_hz;
            let high = (engine.upper_cutoffs[bar] as f64 + 1.0) * bin_hz;
            assert!(
                (low..=high).contains(&hz),
                "{hz} Hz stands on bar {bar}, which covers {low:.0}..{high:.0} Hz"
            );
        }
    }

    /// Each channel is analysed on its own and the two are averaged, so a tone
    /// with opposite phases left and right stands as tall as one in phase (a
    /// downmix would cancel it), and a tone in one channel stands half as tall.
    #[test]
    fn out_of_phase_and_one_sided_tones_stand_on_the_same_bar() {
        let (_, both) = bars_for(1_000.0, 1.0, 1.0);
        let (_, opposite) = bars_for(1_000.0, 1.0, -1.0);
        let (_, left) = bars_for(1_000.0, 1.0, 0.0);
        let (_, right) = bars_for(1_000.0, 0.0, 1.0);
        let bar = tallest(&both);
        for (name, bars, share) in [
            ("opposite", &opposite, 1.0),
            ("left", &left, 0.5),
            ("right", &right, 0.5),
        ] {
            assert_eq!(tallest(bars), bar, "{name}");
            let expected = both[bar] * share;
            assert!(
                (bars[bar] - expected).abs() < expected * 1e-6,
                "{name}: {} instead of {expected}",
                bars[bar]
            );
        }
    }

    /// The frame rate that scales the fall and the gain counts frames, not
    /// samples: 735 stereo frames a tick at 44.1 kHz is 60 ticks a second.
    #[test]
    fn the_frame_rate_estimate_counts_frames() {
        let mut engine =
            SpectrumEngine::new(16, 44_100, true, 0.77, 50, 10_000).expect("init failed");
        let mut output = vec![0.0; 16];
        for tick in 0..600 {
            engine.execute(&stereo_sine(440.0, tick * 735, 735, 1.0, 1.0), &mut output);
        }
        assert!(
            (engine.framerate - 60.0).abs() < 0.1,
            "estimated {} frames a second",
            engine.framerate
        );
    }

    /// After a stall the worker hands over more than one window of audio: the
    /// bars then show the end of it, not the start.
    #[test]
    fn more_than_a_window_of_audio_shows_its_newest_end() {
        let mut engine =
            SpectrumEngine::new(64, 44_100, false, 0.77, 50, 10_000).expect("init failed");
        let mut output = vec![0.0; 64];
        let mut input = stereo_sine(200.0, 0, 44_100, 1.0, 1.0);
        input.extend(stereo_sine(4_000.0, 0, 8_192, 1.0, 1.0));
        engine.execute(&input, &mut output);
        let (_, expected) = bars_for(4_000.0, 1.0, 1.0);
        assert_eq!(tallest(&output), tallest(&expected));
    }

    /// cava's own reference (`blueprint_200MHz` in cavacore_test.c as of
    /// 505cbf6d): its 200 Hz sine, 512 frames a call for 300 calls, ten bars.
    /// Within the 2% cava allows itself.
    #[test]
    fn a_200_hz_sine_matches_the_cavacore_blueprint() {
        const BLUEPRINT: [f64; 10] = [0.0, 0.0, 0.994, 0.004, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0];
        let mut engine =
            SpectrumEngine::new(10, 44_100, true, 0.77, 50, 10_000).expect("init failed");
        let mut output = vec![0.0; 10];
        for call in 0..300 {
            let gain = 20_000.0 / 8_000.0;
            engine.execute(
                &stereo_sine(200.0, call * 512, 512, gain, gain),
                &mut output,
            );
        }
        for (bar, (value, expected)) in output.iter().zip(BLUEPRINT).enumerate() {
            let rounded = (value * 1_000.0).round() / 1_000.0;
            assert!(
                (rounded - expected).abs() <= expected * 0.02,
                "bar {bar}: {rounded} instead of {expected}"
            );
        }
    }

    #[test]
    fn test_auto_sensitivity_ramp() {
        let mut engine =
            SpectrumEngine::new(16, 44100, true, 0.77, 50, 10000).expect("init failed");

        // A constant, very quiet sine: the fast ramp should raise the gain.
        let mut output = vec![0.0; 16];
        let initial_sens = engine.sens;
        for tick in 0..100 {
            engine.execute(
                &stereo_sine(440.0, tick * 735, 735, 1e-7, 1e-7),
                &mut output,
            );
        }

        assert!(
            engine.sens > initial_sens,
            "Sensitivity {} should be > initial {}",
            engine.sens,
            initial_sens
        );
    }
}
