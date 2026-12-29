//! Rodio-based audio output manager.
//!
//! Replaces the PipeWire-specific `AudioOutput` with a cross-platform rodio/cpal
//! implementation. Uses a shared `Mixer` (from the app-wide `MixerDeviceSink`)
//! to add streaming sources. All audio (music + SFX) flows through one cpal stream.

use std::{
    num::NonZero,
    sync::{Arc, atomic::AtomicBool},
};

use anyhow::Result;
use ringbuf::{HeapRb, traits::Split};
use rodio::mixer::Mixer;
use tokio::sync::Notify;
use tracing::{debug, info, warn};

use super::{
    NormalizationConfig,
    streaming_source::{
        GainSwitch, SharedVisualizerCallback, StreamHandle, StreamSettings, StreamingSource,
        gain_switch_queue,
    },
};

/// Default ring buffer capacity in samples.
/// 48000 Hz × 2 channels × ~52 seconds = 5,000,000 samples.
/// Large buffer size allows massive network jitter pre-buffering for internet radios.
pub const RING_BUFFER_CAPACITY: usize = 5_000_000;

/// A handle to an active audio stream on the mixer.
///
/// Holds the producer side of the ring buffer (for feeding decoded audio)
/// and the control handle (for volume, position, stop).
pub struct ActiveStream {
    /// Push decoded f32 samples here. The `StreamingSource` on the mixer reads from the other end.
    pub producer: ringbuf::HeapProd<f32>,
    /// Control handle for volume, position tracking, and stop.
    pub handle: StreamHandle,
    /// Sample rate that this stream was created with.
    pub sample_rate: u32,
    /// Channel count that this stream was created with.
    pub channels: u16,
    /// Whether this stream was BUILT bit-perfect (DSP bypassed). Fixed at
    /// construction, so the honest badge can stamp the promoted stream's own
    /// fact instead of the live setting, which may have flipped since.
    pub bit_perfect: bool,
    /// Bookkeeping on the writer side (boxed: it rides inside the renderer's
    /// `CrossfadeState::Active` too).
    writer: Box<WriterState>,
}

/// A stream's state on the writer side: its normalization and a cut frame.
struct WriterState {
    /// The normalization the stream was built with. Its chain (AGC or not)
    /// is fixed for the stream's life; a static gain can still change at a
    /// gapless join ([`ActiveStream::schedule_norm_gain`]).
    norm: NormalizationConfig,
    /// Samples pushed into the ring since the stream was built: the ring
    /// index the next sample written takes, where a gain switch scheduled
    /// now applies from.
    written: u64,
    /// Normalization gain applied to the samples being written now.
    write_gain: f32,
    /// Producer end of the source's gain-switch queue.
    switches: ringbuf::HeapProd<GainSwitch>,
    /// The start of a frame whose other channels the next write brings
    /// ([`ActiveStream::write_samples`]). Empty between whole frames.
    cut_frame: Vec<f32>,
}

impl ActiveStream {
    /// Wrap a stream's ring producer and control handle. `gain_switches` is
    /// the producer end of the queue whose consumer the source was built
    /// with ([`StreamingSource::with_normalization`]), and `norm` the
    /// normalization it was built at.
    pub(crate) fn new(
        producer: ringbuf::HeapProd<f32>,
        handle: StreamHandle,
        sample_rate: u32,
        channels: u16,
        bit_perfect: bool,
        norm: NormalizationConfig,
        gain_switches: ringbuf::HeapProd<GainSwitch>,
    ) -> Self {
        Self {
            producer,
            handle,
            sample_rate,
            channels,
            bit_perfect,
            writer: Box::new(WriterState {
                norm,
                written: 0,
                write_gain: norm.stream_gain().unwrap_or(1.0),
                switches: gain_switches,
                cut_frame: Vec::new(),
            }),
        }
    }

    /// Write decoded f32 samples to the stream.
    /// Returns the number of samples actually taken (may be less if the ring buffer is full).
    ///
    /// The ring only ever gets whole frames, so nothing that empties or cuts
    /// it leaves a channel behind to shift every sample after it. A part of a
    /// frame at the end of `samples` is taken and held (`cut_frame`) until the
    /// next write brings the rest. (The decoder hands over whole frames of
    /// the output's format, a stream that changes format while it plays
    /// included.)
    pub fn write_samples(&mut self, samples: &[f32]) -> usize {
        use ringbuf::traits::{Observer, Producer};

        let channels = usize::from(self.channels).max(1);
        let mut rest = samples;
        if !self.writer.cut_frame.is_empty() {
            let (head, tail) =
                rest.split_at(rest.len().min(channels - self.writer.cut_frame.len()));
            if self.writer.cut_frame.len() + head.len() == channels
                && self.producer.vacant_len() < channels
            {
                return 0;
            }
            self.writer.cut_frame.extend_from_slice(head);
            if self.writer.cut_frame.len() < channels {
                return samples.len();
            }
            self.writer.written += self.producer.push_slice(&self.writer.cut_frame) as u64;
            self.writer.cut_frame.clear();
            rest = tail;
        }
        let whole = rest.len() - rest.len() % channels;
        let room = self.producer.vacant_len();
        let written = self
            .producer
            .push_slice(&rest[..whole.min(room - room % channels)]);
        self.writer.written += written as u64;
        if written < whole {
            return samples.len() - rest.len() + written;
        }
        self.writer.cut_frame.extend_from_slice(&rest[whole..]);
        samples.len()
    }

    /// Play every sample written from now on at normalization `gain`: queue
    /// a switch at the ring index the next sample written takes, so playback
    /// changes gain exactly where the next track starts (a gapless join). A
    /// no-op when the gain is unchanged. Only a stream that
    /// [`NormalizationConfig::can_follow`]s the next track's normalization
    /// should be asked.
    pub(crate) fn schedule_norm_gain(&mut self, gain: f32) {
        use ringbuf::traits::Producer;
        let writer = &mut *self.writer;
        if gain.to_bits() == writer.write_gain.to_bits() {
            return;
        }
        if writer.switches.try_push((writer.written, gain)).is_ok() {
            debug!(
                "🔊 [RODIO] Gain switch at ring sample {}: {:.3}× → {:.3}× ({:+.2} dB)",
                writer.written,
                writer.write_gain,
                gain,
                20.0 * gain.max(f32::MIN_POSITIVE).log10()
            );
            writer.write_gain = gain;
        } else {
            warn!(
                "🔊 [RODIO] Gain-switch queue full; the next track keeps {:.3}× instead of {:.3}×",
                writer.write_gain, gain
            );
        }
    }

    /// Whether this stream can play a track that resolves to `next` by a
    /// gain switch alone ([`NormalizationConfig::can_follow`] from the
    /// normalization it was built with).
    pub(crate) fn can_follow(&self, next: NormalizationConfig) -> bool {
        self.writer.norm.can_follow(next)
    }

    /// Normalization gain applied to the samples being written now.
    #[cfg(test)]
    pub(crate) fn write_gain(&self) -> f32 {
        self.writer.write_gain
    }

    /// Check how many samples can be written without blocking.
    pub fn available_space(&self) -> usize {
        use ringbuf::traits::Observer;
        self.producer.vacant_len()
    }

    /// Set the stream volume (0.0–1.0).
    pub fn set_volume(&self, vol: f32) {
        self.handle.set_volume(vol);
    }

    /// Set the fade multiplier (0.0–1.0). The crossfade tick writes the raw
    /// curve coefficient here; it is applied linearly in the source (never
    /// re-curved through the perceptual volume taper).
    pub fn set_fade_coeff(&self, fade: f32) {
        self.handle.set_fade_coeff(fade);
    }

    /// Get playback position in milliseconds.
    pub fn position_ms(&self) -> u64 {
        self.handle
            .position_ms(self.sample_rate, self.channels as u32)
    }

    /// Reset position counter (e.g., after seek).
    pub fn reset_position(&self) {
        self.handle.reset_position();
    }

    /// Reset the position for the track whose first sample is the next one
    /// written (a gapless join): everything still in the ring is the
    /// outgoing's tail, so the position starts once that has played.
    pub fn reset_position_at_join(&mut self) {
        use ringbuf::traits::Observer;
        self.drop_cut_frame();
        self.handle
            .reset_position_at_join(self.producer.occupied_len() as u64);
    }

    /// Let go of a part of a frame the last track ended on: the next sample
    /// written is another track's first, and completing the old frame with it
    /// would move all of that track one channel over.
    pub fn drop_cut_frame(&mut self) {
        self.writer.cut_frame.clear();
    }

    /// Stop and remove this stream from the mixer.
    pub fn stop(&self) {
        self.handle.stop();
    }

    /// Silence the stream (zero residual resampler buffer), then stop and remove from mixer.
    /// Takes `self` by value since callers always `.take()` the stream from its `Option` first.
    pub fn silence_and_stop(self) {
        self.set_volume(0.0);
        // Bit-perfect streams apply only `fade_coeff` (the `volume` atomic is
        // ignored there), so zero the fade too for silencing parity.
        self.set_fade_coeff(0.0);
        self.stop();
    }

    /// Pause the stream — emits silence, position freezes.
    pub fn pause(&self) {
        self.handle.pause();
    }

    /// Resume the stream — resumes pulling audio from ring buffer.
    pub fn resume(&self) {
        self.handle.resume();
    }

    /// Toggle whether this stream feeds the shared visualizer callback.
    pub fn set_feeds_visualizer(&self, feeds: bool) {
        self.handle.set_feeds_visualizer(feeds);
    }
}

/// The audio output manager for music playback.
///
/// Uses a shared `Mixer` from the app-wide `MixerDeviceSink` (owned by the
/// SFX engine). This ensures all audio goes through a single cpal output stream,
/// avoiding conflicts with ALSA/PipeWire when multiple streams are opened.
pub struct RodioOutput {
    /// Shared mixer — add sources here to play them through the device.
    mixer: Mixer,
    /// Shared visualizer callback slot. All streams read from this; updated dynamically.
    visualizer_callback: SharedVisualizerCallback,
    /// Shared master visualizer on/off gate. Cloned into every stream so the
    /// renderer can suppress the per-sample tap on all of them at once when
    /// the user turns the visualizer off.
    viz_enabled: Arc<AtomicBool>,
}

impl RodioOutput {
    /// Create a new audio output using a shared mixer.
    ///
    /// The `mixer` should come from the app-wide `MixerDeviceSink` (typically
    /// owned by the SFX engine). The `viz_callback` is the shared visualizer
    /// callback slot owned by the renderer.
    pub fn new(
        mixer: Mixer,
        viz_callback: SharedVisualizerCallback,
        viz_enabled: Arc<AtomicBool>,
    ) -> Result<Self> {
        info!("🔊 [RODIO] Music output initialized (shared mixer)");

        Ok(Self {
            mixer,
            visualizer_callback: viz_callback,
            viz_enabled,
        })
    }

    /// Create a new audio stream on the mixer.
    ///
    /// Returns an `ActiveStream` that you can feed decoded f32 samples into.
    /// The stream is immediately active on the output's mixer.
    ///
    /// - `sample_rate`: Sample rate of the decoded audio.
    /// - `channels`: Channel count of the decoded audio.
    /// - `norm`: Resolved normalization decision for this stream
    ///   (off, AGC at target level, or static linear gain).
    /// - `consumed_notify`: Notify primitive fired every ~512 consumed samples.
    ///   The decode loop awaits this to avoid busy-sleeping when the ring is full.
    /// - `settings`: the per-stream choices, see [`StreamSettings`]. A
    ///   crossfade incoming stream passes `feeds_visualizer: false`, then
    ///   calls `ActiveStream::set_feeds_visualizer(true)` after promotion to
    ///   primary.
    pub fn create_stream(
        &self,
        sample_rate: u32,
        channels: u16,
        norm: super::NormalizationConfig,
        consumed_notify: Arc<Notify>,
        settings: StreamSettings,
    ) -> ActiveStream {
        let bit_perfect = settings.bit_perfect;
        let initial_volume = settings.initial_volume;
        // Create lock-free ring buffer
        let rb = HeapRb::<f32>::new(RING_BUFFER_CAPACITY);
        let (producer, consumer) = rb.split();

        let channels_nz = NonZero::new(channels).unwrap_or(NonZero::new(2).expect("2 is nonzero"));
        let sample_rate_nz =
            NonZero::new(sample_rate).unwrap_or(NonZero::new(44100).expect("44100 is nonzero"));

        // Create the streaming source with initial volume
        let (source, handle) = StreamingSource::new(
            consumer,
            channels_nz,
            sample_rate_nz,
            self.visualizer_callback.clone(),
            self.viz_enabled.clone(),
            consumed_notify,
            settings,
        );
        // A static gain (ReplayGain / fallback dB; Off is unity) is applied
        // inside the source, where a gapless join can change it at the next
        // track's first sample (`ActiveStream::schedule_norm_gain`).
        let (gain_switches, switch_reader) = gain_switch_queue();
        let source = source.with_normalization(norm.stream_gain().unwrap_or(1.0), switch_reader);

        // Bit-perfect: add the source to the mixer with NO post-processing —
        // no AGC, no static gain, no peak limiter. The StreamingSource itself
        // also bypasses EQ and software volume (see its `next`), so the decoded
        // PCM reaches the mixer untouched. User volume is applied at the
        // PipeWire node instead. Safe to drop the limiter: a lossless source is
        // already within full scale.
        if bit_perfect {
            self.mixer.add(source);
            debug!(
                "🔊 [RODIO] Created BIT-PERFECT stream (DSP bypassed): {}ch, {}Hz",
                channels, sample_rate
            );
            return ActiveStream::new(
                producer,
                handle,
                sample_rate,
                channels,
                bit_perfect,
                norm,
                gain_switches,
            );
        }

        // Pre-mixer chain. The peak limiter sits at the end of every variant so
        // any AGC overshoot or static-gain boost (applied in the source) is
        // clamped before mixing.
        use rodio::source::{AutomaticGainControlSettings, LimitSettings, Source};
        match norm {
            super::NormalizationConfig::Off => {
                self.mixer
                    .add(source.limit(LimitSettings::dynamic_content()));
                debug!(
                    "🔊 [RODIO] Created stream: {}ch, {}Hz, vol={:.2}",
                    channels, sample_rate, initial_volume
                );
            }
            super::NormalizationConfig::Agc { target_level } => {
                let agc_settings = AutomaticGainControlSettings {
                    target_level,
                    ..AutomaticGainControlSettings::default()
                };
                self.mixer.add(
                    source
                        .automatic_gain_control(agc_settings)
                        .limit(LimitSettings::dynamic_content()),
                );
                debug!(
                    "🔊 [RODIO] Created stream with AGC (target={:.1}): {}ch, {}Hz, vol={:.2}",
                    target_level, channels, sample_rate, initial_volume
                );
            }
            super::NormalizationConfig::Static(gain) => {
                self.mixer
                    .add(source.limit(LimitSettings::dynamic_content()));
                debug!(
                    "🔊 [RODIO] Created stream with static gain ({:.3}× ≈ {:+.2} dB): {}ch, {}Hz, vol={:.2}",
                    gain,
                    20.0 * gain.max(f32::MIN_POSITIVE).log10(),
                    channels,
                    sample_rate,
                    initial_volume
                );
            }
        }

        ActiveStream::new(
            producer,
            handle,
            sample_rate,
            channels,
            bit_perfect,
            norm,
            gain_switches,
        )
    }
}

#[cfg(test)]
mod tests {
    use rodio::mixer::MixerSource;

    use super::*;

    /// A music output on a device-less mixer, plus the mixer's source end
    /// (what the audio device would pull).
    fn output() -> (RodioOutput, MixerSource) {
        let (mixer, source) = rodio::mixer::mixer(
            NonZero::new(2).expect("2 is nonzero"),
            NonZero::new(48_000).expect("48000 is nonzero"),
        );
        let output = RodioOutput::new(
            mixer,
            Arc::new(parking_lot::RwLock::new(None)),
            Arc::new(AtomicBool::new(true)),
        )
        .expect("a detached output builds");
        (output, source)
    }

    fn stream(output: &RodioOutput, norm: NormalizationConfig) -> ActiveStream {
        stream_at(output, 48_000, norm)
    }

    fn stream_at(output: &RodioOutput, rate: u32, norm: NormalizationConfig) -> ActiveStream {
        output.create_stream(rate, 2, norm, Arc::new(Notify::new()), settings())
    }

    fn settings() -> StreamSettings {
        StreamSettings {
            initial_volume: 1.0,
            initial_fade: 1.0,
            eq_state: None,
            feeds_visualizer: false,
            smooth_starts: false, // no onset ramp: the first sample is already at full level
            bit_perfect: false,
        }
    }

    /// Pull `n` samples of output, starting from the stream's first sample.
    fn played(mixed: &mut MixerSource, n: usize) -> Vec<f32> {
        let mut out = Vec::with_capacity(n);
        let mut started = false;
        for _ in 0..(n + 4_096) {
            let sample = mixed.next().expect("the mixer never ends");
            started |= sample != 0.0;
            if started {
                out.push(sample);
                if out.len() == n {
                    break;
                }
            }
        }
        out
    }

    /// A static ReplayGain gain is applied to the stream from its first
    /// sample.
    #[test]
    fn static_gain_applies_from_the_first_sample() {
        let (output, mut mixed) = output();
        let mut active = stream(&output, NormalizationConfig::Static(0.5));
        active.write_samples(&[0.2; 1_000]);

        let out = played(&mut mixed, 1_000);

        assert!(
            (out[0] - 0.1).abs() < 1e-4,
            "0.2 at gain 0.5, got {}",
            out[0]
        );
        assert!((out[999] - 0.1).abs() < 1e-4, "got {}", out[999]);
    }

    /// A gain scheduled after a track's last sample is written changes the
    /// level exactly where the next track's first sample plays: the gapless
    /// join keeps one stream and still gives each track its own gain.
    #[test]
    fn scheduled_gain_lands_where_the_next_track_starts() {
        let (output, mut mixed) = output();
        let mut active = stream(&output, NormalizationConfig::Static(0.5));
        active.write_samples(&[0.2; 2_000]);
        active.schedule_norm_gain(0.25);
        active.write_samples(&[0.2; 2_000]);

        let out = played(&mut mixed, 4_000);

        assert!(
            out[..2_000].iter().all(|s| (s - 0.1).abs() < 1e-4),
            "the outgoing track keeps its gain to its last sample"
        );
        assert!(
            out[2_000] < 0.0999,
            "the next track's first sample starts the switch"
        );
        assert!(
            (out[3_999] - 0.05).abs() < 1e-4,
            "the next track settles at its own gain, got {}",
            out[3_999]
        );
        assert!((active.write_gain() - 0.25).abs() < f32::EPSILON);
    }

    /// Stereo frames with a right channel twice as loud as the left.
    fn stereo_frames(frames: usize) -> Vec<f32> {
        [0.1, 0.2].repeat(frames)
    }

    /// Pull `n` more samples of output onto `out`.
    fn pull(mixed: &mut MixerSource, n: usize, out: &mut Vec<f32>) {
        out.extend((0..n).map(|_| mixed.next().unwrap_or(0.0)));
    }

    /// Every output frame carries [`stereo_frames`] the right way round or
    /// silence, whatever level a resampled edge has. Returns how many frames
    /// carry sound.
    fn frames_in_place(out: &[f32], case: &str) -> usize {
        let mut heard = 0;
        for (at, frame) in out.as_chunks::<2>().0.iter().enumerate() {
            let [left, right] = *frame;
            assert!(
                (right - 2.0 * left).abs() < 1e-3,
                "{case}: frame {at} is {frame:?}, the right is not twice the left"
            );
            heard += usize::from(right > 0.0);
        }
        heard
    }

    /// A seek opens an empty stream the device already pulls from, so the
    /// first sound can come between a frame's two channels. Played from there
    /// on, left and right had changed places until the next stream.
    #[test]
    fn sound_that_comes_mid_frame_keeps_its_channels() {
        for silent in 0..4 {
            let case = format!("first sound after {silent} samples");
            let (output, mut mixed) = output();
            let mut active = stream(&output, NormalizationConfig::Off);
            let mut out = Vec::new();
            pull(&mut mixed, silent, &mut out);
            active.write_samples(&stereo_frames(500));
            pull(&mut mixed, 1_010, &mut out);
            assert_eq!(frames_in_place(&out, &case), 500, "{case}: nothing is lost");
        }
    }

    /// A ring that runs dry, and is filled again between two channels.
    #[test]
    fn a_refilled_stream_keeps_its_channels() {
        for silent in 0..4 {
            let case = format!("refilled after {silent} silent samples");
            let (output, mut mixed) = output();
            let mut active = stream(&output, NormalizationConfig::Off);
            let mut out = Vec::new();
            active.write_samples(&stereo_frames(50));
            pull(&mut mixed, 100 + silent, &mut out);
            active.write_samples(&stereo_frames(50));
            pull(&mut mixed, 110, &mut out);
            assert_eq!(
                frames_in_place(&out, &case),
                100,
                "{case}: nothing is lost or repeated"
            );
        }
    }

    /// Pause and Play each land anywhere in a frame.
    #[test]
    fn a_pause_mid_frame_keeps_the_channels() {
        for before in [100, 101] {
            for paused in [100, 101] {
                let case = format!("paused after {before} samples for {paused}");
                let (output, mut mixed) = output();
                let mut active = stream(&output, NormalizationConfig::Off);
                let mut out = Vec::new();
                active.write_samples(&stereo_frames(500));
                pull(&mut mixed, before, &mut out);
                active.pause();
                pull(&mut mixed, paused, &mut out);
                active.resume();
                pull(&mut mixed, 1_000, &mut out);
                assert_eq!(
                    frames_in_place(&out, &case),
                    500,
                    "{case}: nothing is lost or repeated"
                );
            }
        }
    }

    /// The ring only ever holds whole frames, so a write cut short (a full
    /// ring) and then given up by a seek leaves no channel behind.
    #[test]
    fn a_full_stream_takes_whole_frames() {
        let (output, _mixed) = output();
        let mut active = output.create_stream(
            48_000,
            6,
            NormalizationConfig::Off,
            Arc::new(Notify::new()),
            settings(),
        );
        let written = active.write_samples(&vec![0.1; RING_BUFFER_CAPACITY + 6]);
        assert_eq!(written % 6, 0);
        assert_eq!(written, RING_BUFFER_CAPACITY - RING_BUFFER_CAPACITY % 6);
        assert_eq!(active.write_samples(&[0.1; 6]), 0, "no room for a frame");
    }

    /// Writes that end inside a frame, of any length, lose nothing and move no
    /// channel.
    #[test]
    fn a_frame_cut_between_writes_stays_whole() {
        for cut in [1, 3, 5, 7, 101] {
            let case = format!("written {cut} samples at a time");
            let (output, mut mixed) = output();
            let mut active = stream(&output, NormalizationConfig::Off);
            for part in stereo_frames(500).chunks(cut) {
                assert_eq!(active.write_samples(part), part.len(), "{case}");
            }
            let mut out = Vec::new();
            pull(&mut mixed, 1_100, &mut out);
            assert_eq!(frames_in_place(&out, &case), 500, "{case}");
        }
    }

    /// The other half of a cut frame waits for room like any write: refused
    /// whole, so the caller offers it again.
    #[test]
    fn a_cut_frame_waits_for_room() {
        let (output, mut mixed) = output();
        let mut active = stream(&output, NormalizationConfig::Off);
        assert_eq!(active.write_samples(&[0.1]), 1);
        assert_eq!(active.write_samples(&[0.2]), 1);
        let rest = vec![0.0; RING_BUFFER_CAPACITY - 2];
        assert_eq!(active.write_samples(&rest), rest.len());
        assert_eq!(active.write_samples(&[0.1]), 1, "held, not in the ring");
        assert_eq!(active.write_samples(&[0.2, 0.1, 0.2]), 0, "no room");
        let mut out = Vec::new();
        pull(&mut mixed, 100, &mut out);
        assert_eq!(active.write_samples(&[0.2, 0.1, 0.2]), 3);
        assert_eq!(frames_in_place(&out, "before"), 1);
    }

    /// The device pulls on its own thread and runs the ring dry before every
    /// write, at a rate that is played as it is and at one that is resampled.
    #[test]
    fn a_stream_filled_while_the_device_pulls_keeps_its_channels() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        const WRITES: usize = 40;
        const FRAMES: usize = 200;
        const PULLED_BETWEEN: usize = 2 * FRAMES; // frames, more than a write gives

        for rate in [48_000, 44_100] {
            let (output, mut mixed) = output();
            let mut active = stream_at(&output, rate, NormalizationConfig::Off);
            let pulled = Arc::new(AtomicUsize::new(0));
            let done = Arc::new(AtomicBool::new(false));
            // However long the writer is held up, the device goes on pulling
            // and keeps the frames with sound in them.
            let device = std::thread::spawn({
                let (pulled, done) = (pulled.clone(), done.clone());
                move || {
                    let mut heard = Vec::new();
                    let mut frame = Vec::with_capacity(2);
                    while !done.load(Ordering::Acquire) {
                        frame.clear();
                        pull(&mut mixed, 2, &mut frame);
                        if frame != [0.0, 0.0] {
                            heard.extend_from_slice(&frame);
                        }
                        pulled.fetch_add(1, Ordering::Release);
                    }
                    heard
                }
            });
            let run_dry = || {
                let target = pulled.load(Ordering::Acquire) + PULLED_BETWEEN;
                while pulled.load(Ordering::Acquire) < target {
                    std::thread::yield_now();
                }
            };
            for _ in 0..WRITES {
                run_dry();
                active.write_samples(&stereo_frames(FRAMES));
            }
            run_dry();
            done.store(true, Ordering::Release);
            let out = device.join().expect("the device thread ends");
            let heard = frames_in_place(&out, &format!("{rate} Hz"));
            assert!(
                heard >= WRITES * FRAMES,
                "{rate} Hz: {heard} frames heard, sound was lost"
            );
        }
    }
}
