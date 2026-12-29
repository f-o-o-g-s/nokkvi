//! Turns decoded audio into the format the output already runs in.
//!
//! A stream's output (its ring, the mixer source, the clock) is built once, in
//! the format the stream opens in. What the decoder reads can change after
//! that: a chained Ogg starts a link at another sample rate or channel count,
//! or a station comes back in another format after a reconnect. That part is
//! converted here, inside the decoder, so nothing behind it has to notice.

use tracing::info;

use super::AudioFormat;

/// What the decoder decodes now, and what turns it into the output's format.
pub(super) struct LinkFormat {
    decoded: AudioFormat,
    /// `None` while both formats are the same: samples pass untouched.
    converter: Option<FormatConverter>,
}

impl LinkFormat {
    pub(super) fn new(decoded: AudioFormat) -> Self {
        Self {
            decoded,
            converter: None,
        }
    }

    /// The format the decoder decodes now.
    pub(super) fn decoded(&self) -> &AudioFormat {
        &self.decoded
    }

    /// From here on the decoder decodes `decoded` for an output in `output`.
    /// Starts a new converter, unless the two formats stay as they were.
    pub(super) fn follow(&mut self, decoded: AudioFormat, output: &AudioFormat) {
        let output_kept = self
            .converter
            .as_ref()
            .map_or(&self.decoded == output, |c| &c.output == output);
        if self.decoded == decoded && output_kept {
            return;
        }
        self.converter = FormatConverter::between(&decoded, output);
        if self.converter.is_some() {
            info!(
                "🔁 [DECODER] The stream goes on in {} Hz, {}ch: converting to the output's {} Hz, {}ch",
                decoded.sample_rate(),
                decoded.channel_count(),
                output.sample_rate(),
                output.channel_count()
            );
        }
        self.decoded = decoded;
    }

    /// The next samples don't follow the last ones (a seek).
    pub(super) fn restart(&mut self) {
        if let Some(converter) = &mut self.converter {
            converter.last_frame.clear();
            converter.phase = 0;
        }
    }

    /// How many output frames `frames` decoded ones come to.
    pub(super) fn output_frames(&self, frames: u64) -> u64 {
        self.converter
            .as_ref()
            .map_or(frames, |c| frames.saturating_mul(c.to_rate) / c.from_rate)
    }

    /// `decoded` (interleaved f32 bytes, whole frames) in the output's
    /// format; `None` when it is in that format already.
    pub(super) fn convert(&mut self, decoded: &[u8]) -> Option<Vec<u8>> {
        self.converter.as_mut().map(|c| c.convert(decoded))
    }
}

/// Channel mapping and linear resampling, frame by frame. Linear is what
/// rodio's mixer resamples with too, on the way to the device.
struct FormatConverter {
    output: AudioFormat,
    from_channels: usize,
    to_channels: usize,
    from_rate: u64,
    to_rate: u64,
    /// The last frame taken, in the output's channels; empty before the
    /// first one.
    last_frame: Vec<f32>,
    /// How far past `last_frame` the next output frame lies, in
    /// `1 / to_rate` of a decoded frame.
    phase: u64,
}

impl FormatConverter {
    /// `None` when there is nothing to convert, or a format isn't known.
    fn between(decoded: &AudioFormat, output: &AudioFormat) -> Option<Self> {
        if decoded == output || !decoded.is_valid() || !output.is_valid() {
            return None;
        }
        Some(Self {
            output: output.clone(),
            from_channels: decoded.channel_count() as usize,
            to_channels: output.channel_count() as usize,
            from_rate: u64::from(decoded.sample_rate()),
            to_rate: u64::from(output.sample_rate()),
            last_frame: Vec::with_capacity(output.channel_count() as usize),
            phase: 0,
        })
    }

    /// Channel `to` of the output for one decoded frame: a mono source goes
    /// to both front channels, a mono output gets the mean of all of them,
    /// and otherwise each channel keeps its place (a missing one is silent,
    /// one too many is dropped, as rodio does).
    fn mapped(&self, frame: &[f32], to: usize) -> f32 {
        if self.to_channels == 1 {
            frame.iter().sum::<f32>() / frame.len() as f32
        } else if self.from_channels == 1 && to < 2 {
            frame[0]
        } else {
            frame.get(to).copied().unwrap_or(0.0)
        }
    }

    fn convert(&mut self, decoded: &[u8]) -> Vec<u8> {
        const SAMPLE: usize = std::mem::size_of::<f32>();
        let frames = (decoded.len() / SAMPLE / self.from_channels) as u64;
        let out_frames = (frames * self.to_rate).div_ceil(self.from_rate) as usize + 1;
        let mut out = Vec::with_capacity(out_frames * self.to_channels * SAMPLE);
        let samples: Vec<f32> = decoded
            .as_chunks::<SAMPLE>()
            .0
            .iter()
            .map(|bytes| f32::from_ne_bytes(*bytes))
            .collect();
        for frame in samples.chunks_exact(self.from_channels) {
            let next: Vec<f32> = (0..self.to_channels)
                .map(|to| self.mapped(frame, to))
                .collect();
            if self.last_frame.is_empty() {
                self.last_frame = next;
                continue;
            }
            while self.phase < self.to_rate {
                let along = self.phase as f32 / self.to_rate as f32;
                for (last, next) in self.last_frame.iter().zip(&next) {
                    out.extend_from_slice(&(last + (next - last) * along).to_ne_bytes());
                }
                self.phase += self.from_rate;
            }
            self.phase -= self.to_rate;
            self.last_frame = next;
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::SampleFormat;

    fn format(rate: u32, channels: u32) -> AudioFormat {
        AudioFormat::new(SampleFormat::F32, rate, channels)
    }

    /// `input` converted in pieces of `piece` frames.
    fn converted(from: (u32, u32), to: (u32, u32), input: &[f32], piece: usize) -> Vec<f32> {
        let mut link = LinkFormat::new(format(to.0, to.1));
        link.follow(format(from.0, from.1), &format(to.0, to.1));
        let mut out = Vec::new();
        for part in input.chunks(piece * from.1 as usize) {
            let bytes: Vec<u8> = part.iter().flat_map(|s| s.to_ne_bytes()).collect();
            let bytes = link.convert(&bytes).expect("another format");
            out.extend(
                bytes
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|b| f32::from_ne_bytes(*b)),
            );
        }
        out
    }

    #[test]
    fn the_outputs_own_format_passes_untouched() {
        let output = format(44_100, 2);
        let mut link = LinkFormat::new(output.clone());
        assert!(link.convert(&[1, 2, 3, 4]).is_none());
        link.follow(format(48_000, 1), &output);
        assert!(link.convert(&[1, 2, 3, 4]).is_some());
        link.follow(output.clone(), &output);
        assert!(link.convert(&[1, 2, 3, 4]).is_none());
        // The output changes under the same decoded format (a reconnect).
        link.follow(output, &format(48_000, 1));
        assert!(link.convert(&[1, 2, 3, 4]).is_some());
    }

    /// Every packet picks up where the last one stopped, wherever they were
    /// cut: a ramp stays one, at the new rate and without a step.
    #[test]
    fn packets_join_without_a_step() {
        let ramp: Vec<f32> = (0..4_800).map(|i| i as f32).collect();
        let whole = converted((48_000, 1), (44_100, 1), &ramp, ramp.len());
        assert!((4_409..=4_410).contains(&whole.len()), "{}", whole.len());
        for (i, sample) in whole.iter().enumerate() {
            let expected = i as f32 * 48_000.0 / 44_100.0;
            assert!((sample - expected).abs() < 0.01, "{i}: {sample}");
        }
        for piece in [1, 7, 1_152] {
            assert_eq!(converted((48_000, 1), (44_100, 1), &ramp, piece), whole);
        }
    }

    #[test]
    fn channels_keep_their_places() {
        for (from, to, input, expected) in [
            (1, 2, vec![0.1, 0.2, 0.3], vec![0.1, 0.1, 0.2, 0.2]),
            (2, 1, vec![0.25, 0.75, 1.0, 0.5, 0.0, 0.0], vec![0.5, 0.75]),
            (2, 4, vec![0.1, 0.2, 0.0, 0.0], vec![0.1, 0.2, 0.0, 0.0]),
            (
                4,
                2,
                vec![0.1, 0.2, 0.3, 0.4, 0., 0., 0., 0.],
                vec![0.1, 0.2],
            ),
            (1, 4, vec![0.1, 0.0], vec![0.1, 0.1, 0.0, 0.0]),
        ] {
            assert_eq!(
                converted((48_000, from), (48_000, to), &input, 1),
                expected,
                "{from} to {to} channels"
            );
        }
    }

    #[test]
    fn frames_are_counted_at_the_outputs_rate() {
        let output = format(44_100, 2);
        let mut link = LinkFormat::new(output.clone());
        assert_eq!(link.output_frames(480), 480);
        link.follow(format(48_000, 2), &output);
        assert_eq!(link.output_frames(480), 441);
    }

    /// A seek starts a new run: no blend from the old place into the new.
    #[test]
    fn a_seek_leaves_the_last_frame_behind() {
        let output = format(48_000, 1);
        let mut link = LinkFormat::new(output.clone());
        link.follow(format(24_000, 1), &output);
        let bytes = |samples: [f32; 2]| samples.map(f32::to_ne_bytes).concat();
        assert!(link.convert(&bytes([1.0, 1.0])).is_some());
        link.restart();
        let after = link.convert(&bytes([0.0, 0.0])).unwrap();
        assert_eq!(after, bytes([0.0, 0.0]));
    }
}
