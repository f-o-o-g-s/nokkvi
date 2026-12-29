//! Turns decoded audio into the format the output already runs in.
//!
//! A stream's output (its ring, the mixer source, the clock) is built once, in
//! the format the stream opens in. What the decoder reads can change after
//! that: a chained Ogg starts a link at another sample rate or channel count,
//! or a station comes back in another format after a reconnect. That part is
//! converted here, inside the decoder, so nothing behind it has to notice. A
//! song with more than two channels is mixed to stereo here as well, from its
//! first sample on: the device is always stereo.

use symphonia::core::audio::{ChannelLabel, Channels, Position, layouts};
use tracing::{debug, info};

use super::{AudioFormat, SampleFormat};

/// The f32 samples a decoder decodes: their format, and which speaker each
/// channel is meant for.
#[derive(Clone, PartialEq)]
pub(super) struct Decoded {
    format: AudioFormat,
    channels: Channels,
}

impl Decoded {
    pub(super) fn new(sample_rate: u32, channels: Channels) -> Self {
        Self {
            format: AudioFormat::new(SampleFormat::F32, sample_rate, channels.count() as u32),
            channels,
        }
    }

    pub(super) fn sample_rate(&self) -> u32 {
        self.format.sample_rate()
    }

    /// The device plays two channels, so more than those are mixed.
    fn is_downmixed(&self) -> bool {
        self.format.channel_count() > 2
    }

    /// The format an output for these samples is built in: their own, in
    /// stereo where they are mixed.
    fn output(&self) -> AudioFormat {
        if self.is_downmixed() {
            AudioFormat::new(SampleFormat::F32, self.sample_rate(), 2)
        } else {
            self.format.clone()
        }
    }
}

/// What the decoder decodes now, and what turns it into the output's format.
pub(super) struct LinkFormat {
    decoded: Decoded,
    /// `None` while both formats are the same: samples pass untouched.
    converter: Option<FormatConverter>,
}

impl LinkFormat {
    /// No stream is open.
    pub(super) fn closed() -> Self {
        Self {
            decoded: Decoded {
                format: AudioFormat::invalid(),
                channels: Channels::None,
            },
            converter: None,
        }
    }

    /// A stream opens in `decoded`: the link, and the format of its output.
    pub(super) fn open(decoded: Decoded) -> (Self, AudioFormat) {
        let output = decoded.output();
        if decoded.is_downmixed() {
            debug!(
                "🔊 [DECODER] {} channels, mixed to stereo",
                decoded.format.channel_count()
            );
        }
        let converter = FormatConverter::between(&decoded, &output);
        (Self { decoded, converter }, output)
    }

    /// What the decoder decodes now.
    pub(super) fn decoded(&self) -> &Decoded {
        &self.decoded
    }

    /// Whether the open part of the stream is mixed down to stereo.
    pub(super) fn is_downmixed(&self) -> bool {
        self.decoded.is_downmixed()
    }

    /// From here on the decoder decodes `decoded` for an output in `output`.
    /// Starts a new converter, unless the two formats stay as they were.
    pub(super) fn follow(&mut self, decoded: Decoded, output: &AudioFormat) {
        let output_kept = self
            .converter
            .as_ref()
            .map_or(&self.decoded.format == output, |c| &c.output == output);
        if self.decoded == decoded && output_kept {
            return;
        }
        self.converter = FormatConverter::between(&decoded, output);
        if self.converter.is_some() {
            info!(
                "🔁 [DECODER] The stream goes on in {} Hz, {}ch: converting to the output's {} Hz, {}ch",
                decoded.sample_rate(),
                decoded.format.channel_count(),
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

/// How loud each decoded channel plays in `[left, right]`: a mono source on
/// both, stereo as it is, and more channels as a stereo mix.
fn stereo_weights(channels: &Channels) -> Vec<[f32; 2]> {
    match channels.count() {
        1 => vec![[1.0, 1.0]],
        2 => vec![[1.0, 0.0], [0.0, 1.0]],
        count => {
            let sum = |weights: &[[f32; 2]], side: usize| -> f32 {
                weights.iter().map(|weight| weight[side]).sum()
            };
            // Nobody says where the channels belong (or it is all bass): all
            // of them on both sides, so that none goes missing.
            let mut weights = speakers(channels)
                .map(|speakers| speakers.into_iter().map(weight_of).collect::<Vec<_>>())
                .filter(|weights| sum(weights, 0) > 0.0 && sum(weights, 1) > 0.0)
                .unwrap_or_else(|| vec![[1.0, 1.0]; count]);
            // The weights of a side come to 1, so the mix never peaks above
            // the loudest channel. It costs level (5.1 plays its front 7.7 dB
            // lower), but the limiter can't stand in for it: a bit-perfect
            // stream has none, and would clip. It also keeps ReplayGain's
            // peak, the highest of any channel, a true bound for the mix.
            let loudest = sum(&weights, 0).max(sum(&weights, 1));
            for weight in weights.iter_mut().flatten() {
                *weight /= loudest;
            }
            weights
        }
    }
}

/// The speaker of each of more than two channels, in the order the samples
/// come in; `None` when that can't be told.
fn speakers(channels: &Channels) -> Option<Vec<Position>> {
    // What FLAC and WAV mean by a bare channel count.
    let usual = |count: usize| {
        let layout = match count {
            3 => layouts::CHANNEL_LAYOUT_3P0,
            4 => layouts::CHANNEL_LAYOUT_4P0_QUAD,
            5 => layouts::CHANNEL_LAYOUT_5P0,
            6 => layouts::CHANNEL_LAYOUT_5P1,
            7 => layouts::CHANNEL_LAYOUT_6P1,
            8 => layouts::CHANNEL_LAYOUT_7P1,
            _ => return None,
        };
        match layout {
            Channels::Positioned(positions) => Some(positions.iter().collect()),
            _ => None,
        }
    };
    match channels {
        // Symphonia's stand-in for a WAV that names no speakers is the first
        // `count` of its list. With five or seven that is no real layout (a
        // back left without a back right): only the count is known. With four
        // it is the same as a real 3.1, and taken for that.
        Channels::Positioned(positions) if matches!(positions.bits(), 0x1f | 0x7f) => {
            usual(channels.count())
        }
        Channels::Positioned(positions) => Some(positions.iter().collect()),
        Channels::Discrete(count) => usual(usize::from(*count)),
        Channels::Custom(labels) => labels
            .iter()
            .map(|label| match label {
                ChannelLabel::Positioned(position) => Some(*position),
                _ => None,
            })
            .collect(),
        _ => None,
    }
}

/// The weight of one speaker in the stereo mix of ITU-R BS.775: the front pair
/// as it is, the centre and the surrounds at -3 dB, a surround that belongs to
/// neither side at -3 dB more on each, and the LFE left out.
fn weight_of(speaker: Position) -> [f32; 2] {
    const MINUS_3_DB: f32 = std::f32::consts::FRAC_1_SQRT_2;
    const LEFT: Position = Position::REAR_LEFT
        .union(Position::SIDE_LEFT)
        .union(Position::FRONT_LEFT_CENTER)
        .union(Position::FRONT_LEFT_WIDE)
        .union(Position::TOP_FRONT_LEFT)
        .union(Position::TOP_REAR_LEFT)
        .union(Position::TOP_SIDE_LEFT)
        .union(Position::BOTTOM_FRONT_LEFT);
    const RIGHT: Position = Position::REAR_RIGHT
        .union(Position::SIDE_RIGHT)
        .union(Position::FRONT_RIGHT_CENTER)
        .union(Position::FRONT_RIGHT_WIDE)
        .union(Position::TOP_FRONT_RIGHT)
        .union(Position::TOP_REAR_RIGHT)
        .union(Position::TOP_SIDE_RIGHT)
        .union(Position::BOTTOM_FRONT_RIGHT);
    const LFE: Position = Position::LFE1.union(Position::LFE2);

    if speaker == Position::FRONT_LEFT {
        [1.0, 0.0]
    } else if speaker == Position::FRONT_RIGHT {
        [0.0, 1.0]
    } else if speaker == Position::FRONT_CENTER {
        [MINUS_3_DB; 2]
    } else if LFE.contains(speaker) {
        [0.0; 2]
    } else if LEFT.contains(speaker) {
        [MINUS_3_DB, 0.0]
    } else if RIGHT.contains(speaker) {
        [0.0, MINUS_3_DB]
    } else {
        [0.5; 2]
    }
}

/// Channel mapping and linear resampling, frame by frame. Linear is what
/// rodio's mixer resamples with too, on the way to the device.
struct FormatConverter {
    output: AudioFormat,
    /// Each decoded channel's share of left and right ([`stereo_weights`]).
    weights: Vec<[f32; 2]>,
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
    fn between(decoded: &Decoded, output: &AudioFormat) -> Option<Self> {
        if &decoded.format == output || !decoded.format.is_valid() || !output.is_valid() {
            return None;
        }
        Some(Self {
            output: output.clone(),
            weights: stereo_weights(&decoded.channels),
            to_channels: output.channel_count() as usize,
            from_rate: u64::from(decoded.sample_rate()),
            to_rate: u64::from(output.sample_rate()),
            last_frame: Vec::with_capacity(output.channel_count() as usize),
            phase: 0,
        })
    }

    /// One decoded frame in the output's channels: stereo, or the mean of
    /// both sides for a mono output.
    fn mapped(&self, frame: &[f32]) -> impl Iterator<Item = f32> + use<> {
        let mut sides = [0.0_f32; 2];
        for (sample, weight) in frame.iter().zip(&self.weights) {
            for (side, weight) in sides.iter_mut().zip(weight) {
                *side += sample * weight;
            }
        }
        if self.to_channels == 1 {
            sides[0] = f32::midpoint(sides[0], sides[1]);
        }
        sides.into_iter().take(self.to_channels)
    }

    fn convert(&mut self, decoded: &[u8]) -> Vec<u8> {
        const SAMPLE: usize = std::mem::size_of::<f32>();
        let from_channels = self.weights.len();
        let frames = (decoded.len() / SAMPLE / from_channels) as u64;
        let out_frames = (frames * self.to_rate).div_ceil(self.from_rate) as usize + 1;
        let mut out = Vec::with_capacity(out_frames * self.to_channels * SAMPLE);
        let samples: Vec<f32> = decoded
            .as_chunks::<SAMPLE>()
            .0
            .iter()
            .map(|bytes| f32::from_ne_bytes(*bytes))
            .collect();
        for frame in samples.chunks_exact(from_channels) {
            let next = self.mapped(frame);
            if self.from_rate == self.to_rate {
                // Frame for frame, so a mixed song keeps its exact length and
                // its gapless joins.
                out.extend(next.flat_map(f32::to_ne_bytes));
                continue;
            }
            let next: Vec<f32> = next.collect();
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

    fn format(rate: u32, channels: u32) -> AudioFormat {
        AudioFormat::new(SampleFormat::F32, rate, channels)
    }

    fn decoded(rate: u32, channels: u32) -> Decoded {
        Decoded::new(rate, Channels::Discrete(channels as u16))
    }

    /// `input` converted in pieces of `piece` frames.
    fn converted(from: (u32, u32), to: (u32, u32), input: &[f32], piece: usize) -> Vec<f32> {
        let (mut link, output) = LinkFormat::open(decoded(to.0, to.1));
        link.follow(decoded(from.0, from.1), &output);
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
        let (mut link, output) = LinkFormat::open(decoded(44_100, 2));
        assert_eq!(output, format(44_100, 2));
        assert!(link.convert(&[1, 2, 3, 4]).is_none());
        link.follow(decoded(48_000, 1), &output);
        assert!(link.convert(&[1, 2, 3, 4]).is_some());
        link.follow(decoded(44_100, 2), &output);
        assert!(link.convert(&[1, 2, 3, 4]).is_none());
        // The output changes under the same decoded format (a reconnect).
        link.follow(decoded(44_100, 2), &format(48_000, 1));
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
    fn mono_and_stereo_turn_into_each_other() {
        for (from, to, input, expected) in [
            (1, 2, vec![0.1, 0.2], vec![0.1, 0.1, 0.2, 0.2]),
            (2, 1, vec![0.25, 0.75, 1.0, 0.5], vec![0.5, 0.75]),
        ] {
            assert_eq!(
                converted((48_000, from), (48_000, to), &input, 1),
                expected,
                "{from} to {to} channels"
            );
        }
    }

    /// Every layout by its speakers' weights, before they are brought to a
    /// sum of 1: the pair whole, `M` (-3 dB) for the centre and a surround
    /// on its side, 0.5 on each side for one behind the listener.
    #[test]
    fn every_layout_mixes_by_its_speakers() {
        const M: f32 = std::f32::consts::FRAC_1_SQRT_2;
        const FL: [f32; 2] = [1.0, 0.0];
        const FR: [f32; 2] = [0.0, 1.0];
        const C: [f32; 2] = [M, M];
        const LFE: [f32; 2] = [0.0, 0.0];
        const L: [f32; 2] = [M, 0.0];
        const R: [f32; 2] = [0.0, M];
        const BACK: [f32; 2] = [0.5, 0.5];
        const ALL: [f32; 2] = [1.0, 1.0];
        let bare = |count| Channels::Positioned(Position::from_count(count).unwrap());
        for (name, channels, speakers) in [
            ("3.0", layouts::CHANNEL_LAYOUT_3P0, vec![FL, FR, C]),
            ("2.1", layouts::CHANNEL_LAYOUT_2P1, vec![FL, FR, LFE]),
            ("quad", layouts::CHANNEL_LAYOUT_4P0_QUAD, vec![FL, FR, L, R]),
            ("4.0", layouts::CHANNEL_LAYOUT_4P0, vec![FL, FR, C, BACK]),
            ("5.0", layouts::CHANNEL_LAYOUT_5P0, vec![FL, FR, C, L, R]),
            (
                "5.1",
                layouts::CHANNEL_LAYOUT_5P1,
                vec![FL, FR, C, LFE, L, R],
            ),
            (
                "5.1 side",
                layouts::CHANNEL_LAYOUT_5P1_SIDE,
                vec![FL, FR, C, LFE, L, R],
            ),
            (
                "6.1",
                layouts::CHANNEL_LAYOUT_6P1,
                vec![FL, FR, C, LFE, BACK, L, R],
            ),
            (
                "7.1",
                layouts::CHANNEL_LAYOUT_7P1,
                vec![FL, FR, C, LFE, L, R, L, R],
            ),
            ("a bare 4", Channels::Discrete(4), vec![FL, FR, L, R]),
            ("a WAV's bare 5", bare(5), vec![FL, FR, C, L, R]),
            ("a WAV's bare 7", bare(7), vec![FL, FR, C, LFE, BACK, L, R]),
            (
                "labels in an order of their own",
                Channels::Custom(
                    [Position::LFE1, Position::FRONT_RIGHT, Position::FRONT_LEFT]
                        .map(ChannelLabel::Positioned)
                        .into(),
                ),
                vec![LFE, FR, FL],
            ),
            ("no map", Channels::Discrete(9), vec![ALL; 9]),
            ("ambisonic", Channels::Ambisonic(1), vec![ALL; 4]),
            (
                "bass alone",
                Channels::Custom([ChannelLabel::Positioned(Position::LFE1); 3].into()),
                vec![ALL; 3],
            ),
        ] {
            let weights = stereo_weights(&channels);
            let sum = |side: usize| speakers.iter().map(|s| s[side]).sum::<f32>();
            assert_eq!(weights.len(), speakers.len(), "{name}");
            for (weight, speaker) in weights.iter().zip(&speakers) {
                for side in 0..2 {
                    let expected = speaker[side] / sum(side);
                    assert!(
                        (weight[side] - expected).abs() < 1e-6,
                        "{name}: {weights:?}"
                    );
                }
            }
        }
    }

    /// Every channel at full scale at once comes out at full scale, and no
    /// frame is held back or lost, wherever the packets are cut.
    #[test]
    fn a_mix_never_clips_and_keeps_every_frame() {
        for count in 3..=9 {
            let mut input = vec![1.0_f32; 20 * count as usize];
            input[..10 * count as usize].fill(-1.0);
            let (mut link, output) = LinkFormat::open(decoded(48_000, count));
            assert_eq!(output, format(48_000, 2));
            let mut heard: Vec<f32> = Vec::new();
            for part in input.chunks(7 * count as usize) {
                let bytes: Vec<u8> = part.iter().flat_map(|s| s.to_ne_bytes()).collect();
                let bytes = link.convert(&bytes).expect("a mix");
                heard.extend(
                    bytes
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .map(|b| f32::from_ne_bytes(*b)),
                );
            }
            assert_eq!(heard.len(), 40, "{count} channels");
            for (i, sample) in heard.iter().enumerate() {
                let expected = if i < 20 { -1.0 } else { 1.0 };
                assert!(
                    (sample - expected).abs() < 1e-6,
                    "{count} channels: {sample}"
                );
            }
        }
    }

    #[test]
    fn frames_are_counted_at_the_outputs_rate() {
        let (mut link, output) = LinkFormat::open(decoded(44_100, 2));
        assert_eq!(link.output_frames(480), 480);
        link.follow(decoded(48_000, 2), &output);
        assert_eq!(link.output_frames(480), 441);
    }

    /// A seek starts a new run: no blend from the old place into the new.
    #[test]
    fn a_seek_leaves_the_last_frame_behind() {
        let (mut link, output) = LinkFormat::open(decoded(48_000, 1));
        link.follow(decoded(24_000, 1), &output);
        let bytes = |samples: [f32; 2]| samples.map(f32::to_ne_bytes).concat();
        assert!(link.convert(&bytes([1.0, 1.0])).is_some());
        link.restart();
        let after = link.convert(&bytes([0.0, 0.0])).unwrap();
        assert_eq!(after, bytes([0.0, 0.0]));
    }
}
