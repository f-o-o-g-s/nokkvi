//! Sound Effects Engine (rodio-based)
//!
//! Low-latency polyphonic SFX player for UI navigation sounds.
//! Uses rodio's built-in mixer for voice polyphony — each play() call
//! creates a `SamplesBuffer` and adds it directly to the mixer.
//! No background thread needed; rodio handles mixing in the cpal callback.
//!
//! The built-in sounds are synthesized at startup (`sfx_synth`); nokkvi ships
//! no audio files for them. A WAV the user drops into `~/.config/nokkvi/sfx/`
//! under a sound's filename replaces that sound.

use std::{
    cell::Cell,
    path::Path,
    sync::{
        Arc, OnceLock,
        atomic::{AtomicBool, AtomicU32, Ordering},
    },
    time::{Duration, Instant},
};

use anyhow::{Result, anyhow};
use md5::{Digest, Md5};
use rodio::{DeviceSinkBuilder, MixerDeviceSink, buffer::SamplesBuffer};
use symphonia::core::{formats::probe::Hint, io::MediaSourceStream};

use super::{load_f32, sfx_synth, store_f32};
use crate::audio::{music_bridge::MusicOutputBridge, symphonia_registry};

/// Sound effect types
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SfxType {
    Tab,
    Enter,
    Backspace,
    ViewSelect,
    ExpandCollapse,
    Escape,
}

impl SfxType {
    /// The filename a user's replacement for this sound goes under.
    const fn override_filename(self) -> &'static str {
        match self {
            Self::Tab => "tab_nav.wav",
            Self::Enter => "enter.wav",
            Self::Backspace => "backspace_nav.wav",
            Self::ViewSelect => "view_select.wav",
            Self::ExpandCollapse => "expand_collapse.wav",
            Self::Escape => "escape.wav",
        }
    }
}

/// The sound files nokkvi shipped through v0.34.1 and copied into the sfx
/// dir on first launch, by filename, byte length and MD5. Their source was
/// never established, so they were replaced by synthesized sounds; a copy
/// that still matches byte for byte was written by nokkvi, not the user, and
/// is removed so the new sound plays. A file the user replaced differs and
/// stays.
const RETIRED_STOCK_FILES: [(&str, u64, [u8; 16]); 6] = [
    (
        "tab_nav.wav",
        62_300,
        hex16("084ca70709acd5e01e2adf03418c8c67"),
    ),
    (
        "enter.wav",
        36_956,
        hex16("c1e9b4693d5d196f5b17e81ace00d080"),
    ),
    (
        "backspace_nav.wav",
        34_652,
        hex16("af6caa17ab9a2585aafc50888fb67531"),
    ),
    (
        "view_select.wav",
        18_528,
        hex16("85036c60c0fc2c94f38f20eb1251fe52"),
    ),
    (
        "expand_collapse.wav",
        8_142,
        hex16("036fd0f24d4ab5034973783a9201c409"),
    ),
    (
        "escape.wav",
        46_172,
        hex16("2212a0a6386b5071cb0950983a27cf6b"),
    ),
];

/// Parse 32 hex digits at compile time (a malformed literal fails the build).
const fn hex16(hex: &str) -> [u8; 16] {
    const fn nibble(c: u8) -> u8 {
        match c {
            b'0'..=b'9' => c - b'0',
            b'a'..=b'f' => c - b'a' + 10,
            _ => panic!("not a lowercase hex digit"),
        }
    }
    let bytes = hex.as_bytes();
    assert!(bytes.len() == 32, "an MD5 is 32 hex digits");
    let mut out = [0_u8; 16];
    let mut i = 0;
    while i < 16 {
        out[i] = nibble(bytes[2 * i]) << 4 | nibble(bytes[2 * i + 1]);
        i += 1;
    }
    out
}

/// Written to the sfx dir (when missing) so the folder explains itself.
const SFX_DIR_README: &str = "\
nokkvi's UI sounds are built in. To replace one, put a WAV file here
under that sound's name and restart nokkvi:

  tab_nav.wav          moving through a list, switching tabs
  enter.wav            play / confirm
  backspace_nav.wav    changing the sort (Page Up / Page Down), settings changes
  view_select.wav      switching views
  expand_collapse.wav  expanding a row
  escape.wav           back / cancel / close

Delete a file to get the built-in sound back.
";

/// Sound effects engine using rodio's mixer for polyphonic playback.
///
/// Each `play()` call creates a lightweight `SamplesBuffer` and adds it
/// to the device's mixer. The mixer handles polyphonic mixing in the
/// cpal audio callback — no background thread needed.
pub struct SfxEngine {
    /// Shared atomic volume (0.0–1.0) — applied to each new voice at play time.
    volume: Arc<AtomicU32>,
    /// Whether SFX are enabled.
    enabled: Arc<AtomicBool>,
    // Pre-loaded audio samples (shared via Arc for zero-copy)
    tab_samples: Arc<Vec<f32>>,
    enter_samples: Arc<Vec<f32>>,
    backspace_samples: Arc<Vec<f32>>,
    view_select_samples: Arc<Vec<f32>>,
    expand_collapse_samples: Arc<Vec<f32>>,
    escape_samples: Arc<Vec<f32>>,
    /// Bridge to the renderer-owned music sink. SFX voices are added to the
    /// current music mixer (so they share the one music stream and the device
    /// can switch rate), and the now-playing title + user volume are mirrored
    /// to the music node through here. The renderer publishes into it whenever
    /// it (re)builds the sink; empty until the renderer's first sink build.
    bridge: Arc<MusicOutputBridge>,
    // Throttle: last play timestamps
    last_tab_play: Cell<Instant>,
    last_view_select_play: Cell<Instant>,
}

impl SfxEngine {
    /// Sample rate for SFX playback (48kHz is native for most devices)
    const SAMPLE_RATE: u32 = sfx_synth::SAMPLE_RATE;

    /// Create the SFX engine: each sound is the user's override from the sfx
    /// dir when one loads, otherwise the built-in synthesized sound.
    pub fn new() -> Self {
        let sfx_dir = match crate::utils::paths::get_sfx_dir() {
            Ok(dir) => {
                Self::prepare_sfx_dir(&dir);
                Some(dir)
            }
            Err(e) => {
                tracing::warn!("🔊 SfxEngine: Could not create sfx config dir: {e}");
                None
            }
        };
        let load = |sfx: SfxType| Self::load_sfx(sfx_dir.as_deref(), sfx);

        tracing::info!("🔊 SfxEngine: Loaded 6 sound effects (rodio mode)");

        // The music sink (and its mixer) is owned by the renderer, which
        // (re)builds it at each track's native rate. SFX voices are added to
        // that one mixer via the bridge, so there is a single music stream the
        // device can switch rate on. Empty until the renderer's first build.
        Self {
            volume: Arc::new(AtomicU32::new(0.68_f32.to_bits())),
            enabled: Arc::new(AtomicBool::new(true)),
            tab_samples: load(SfxType::Tab),
            enter_samples: load(SfxType::Enter),
            backspace_samples: load(SfxType::Backspace),
            view_select_samples: load(SfxType::ViewSelect),
            expand_collapse_samples: load(SfxType::ExpandCollapse),
            escape_samples: load(SfxType::Escape),
            bridge: Arc::new(MusicOutputBridge::new()),
            last_tab_play: Cell::new(Instant::now() - Duration::from_millis(100)),
            last_view_select_play: Cell::new(Instant::now() - Duration::from_millis(100)),
        }
    }

    /// The bridge to the renderer-owned music sink. Handed to the audio engine
    /// at login so the renderer can publish its mixer + IPC forwarder into it.
    pub fn music_bridge(&self) -> Arc<MusicOutputBridge> {
        Arc::clone(&self.bridge)
    }

    /// Remove the retired stock copies and write the README when missing.
    fn prepare_sfx_dir(dir: &Path) {
        Self::remove_retired_stock_copies(dir, &RETIRED_STOCK_FILES);
        let readme = dir.join("README.txt");
        if !readme.exists()
            && let Err(e) = std::fs::write(&readme, SFX_DIR_README)
        {
            tracing::warn!("🔊 SfxEngine: Failed to write {}: {e}", readme.display());
        }
    }

    /// Delete each file in `dir` that is byte-identical (length, then MD5)
    /// to one of `stock`: the copies earlier versions seeded, never a file
    /// the user put there.
    fn remove_retired_stock_copies(dir: &Path, stock: &[(&str, u64, [u8; 16])]) {
        for (filename, len, md5) in stock {
            let path = dir.join(filename);
            let same_len = std::fs::metadata(&path).is_ok_and(|m| m.len() == *len);
            if !same_len {
                continue;
            }
            let Ok(bytes) = std::fs::read(&path) else {
                continue;
            };
            if Md5::digest(&bytes).as_slice() != md5 {
                continue;
            }
            match std::fs::remove_file(&path) {
                Ok(()) => tracing::info!(
                    "🔊 SfxEngine: Removed the old stock {filename} from the sfx dir; \
                     the built-in sound replaces it"
                ),
                Err(e) => tracing::warn!("🔊 SfxEngine: Failed to remove old {filename}: {e}"),
            }
        }
    }

    /// Load one sound: the user's override in `sfx_dir` when it decodes,
    /// otherwise the built-in synthesized sound.
    fn load_sfx(sfx_dir: Option<&Path>, sfx: SfxType) -> Arc<Vec<f32>> {
        let filename = sfx.override_filename();
        if let Some(user_path) = sfx_dir.map(|dir| dir.join(filename))
            && user_path.exists()
        {
            match Self::load_wav(&user_path) {
                Ok((samples, _)) => {
                    tracing::info!("🔊 SfxEngine: Using {filename} from the sfx dir");
                    return Arc::new(samples);
                }
                Err(e) => tracing::warn!(
                    "🔊 SfxEngine: Failed to load {filename} from the sfx dir, \
                     using the built-in sound: {e}"
                ),
            }
        }
        Self::built_in(sfx)
    }

    /// The built-in sound, synthesized when first asked for and shared from
    /// then on. The app asks once; the tests build an engine with every app
    /// they make, and rendering the six took each of them 40 ms unoptimized.
    fn built_in(sfx: SfxType) -> Arc<Vec<f32>> {
        static RENDERED: [OnceLock<Arc<Vec<f32>>>; 6] = [const { OnceLock::new() }; 6];
        let slot = match sfx {
            SfxType::Tab => 0,
            SfxType::Enter => 1,
            SfxType::Backspace => 2,
            SfxType::ViewSelect => 3,
            SfxType::ExpandCollapse => 4,
            SfxType::Escape => 5,
        };
        Arc::clone(RENDERED[slot].get_or_init(|| Arc::new(sfx_synth::render(sfx))))
    }

    /// Load a WAV file from disk as mono f32 samples at 48kHz
    fn load_wav(path: &Path) -> Result<(Vec<f32>, u32)> {
        let file = std::fs::File::open(path)?;
        let mss = MediaSourceStream::new(Box::new(file), Default::default());
        Self::decode_wav_stream(mss, path.file_name().and_then(|n| n.to_str()))
    }

    /// Decode a WAV stream to mono f32 samples at 48kHz
    fn decode_wav_stream(mss: MediaSourceStream, label: Option<&str>) -> Result<(Vec<f32>, u32)> {
        let mut hint = Hint::new();
        hint.with_extension("wav");

        // `gapless: false`: WAV declares no encoder delay or padding, so there
        // is nothing to trim. See `symphonia_registry::probe_and_make_decoder`.
        let (mut format, mut decoder, track_id) =
            symphonia_registry::probe_and_make_decoder(mss, &hint, false)?;

        let (sample_rate, channels) = {
            let params = decoder.codec_params();
            (
                params.sample_rate.unwrap_or(48000),
                params.channels.as_ref().map_or(2, |c| c.count()),
            )
        };

        let mut samples = Vec::new();
        let mut interleaved = Vec::new();

        loop {
            match format.next_packet() {
                Ok(Some(packet)) => {
                    if packet.track_id != track_id {
                        continue;
                    }
                    match decoder.decode(&packet) {
                        Ok(decoded) => {
                            decoded.copy_to_vec_interleaved::<f32>(&mut interleaved);

                            // Convert to mono by averaging channels
                            for chunk in interleaved.chunks(channels) {
                                let mono: f32 = chunk.iter().sum::<f32>() / channels as f32;
                                samples.push(mono);
                            }
                        }
                        Err(e) => {
                            tracing::warn!("🔊 SfxEngine: Decode error: {}", e);
                        }
                    }
                }
                Ok(None) => break,
                Err(e) => {
                    tracing::warn!("🔊 SfxEngine: Format error: {}", e);
                    break;
                }
            }
        }

        // Resample to 48kHz if needed (simple linear interpolation)
        let samples = if sample_rate != Self::SAMPLE_RATE {
            Self::resample(&samples, sample_rate, Self::SAMPLE_RATE)
        } else {
            samples
        };

        tracing::trace!(
            "🔊 SfxEngine: Loaded {:?} ({} samples, {}Hz)",
            label.unwrap_or("unknown"),
            samples.len(),
            Self::SAMPLE_RATE
        );

        Ok((samples, Self::SAMPLE_RATE))
    }

    /// Simple linear resampling
    fn resample(samples: &[f32], from_rate: u32, to_rate: u32) -> Vec<f32> {
        let ratio = from_rate as f64 / to_rate as f64;
        let new_len = (samples.len() as f64 / ratio) as usize;
        let mut result = Vec::with_capacity(new_len);

        for i in 0..new_len {
            let src_pos = i as f64 * ratio;
            let src_idx = src_pos as usize;
            let frac = src_pos - src_idx as f64;

            let s0 = samples.get(src_idx).copied().unwrap_or(0.0);
            let s1 = samples.get(src_idx + 1).copied().unwrap_or(s0);

            result.push(s0 + (s1 - s0) * frac as f32);
        }

        result
    }

    /// Play a sound effect (non-blocking, <5ms latency)
    ///
    /// Creates a mono `SamplesBuffer`, applies volume, duplicates to stereo,
    /// and adds it to the rodio mixer. The mixer handles polyphonic mixing.
    pub fn play(&self, sfx: SfxType) {
        if !self.enabled.load(Ordering::Relaxed) {
            return;
        }

        // Throttle SFX to prevent overwhelming system with rapid key-repeat or view cycling
        const THROTTLE_MS: u64 = 40;
        let now = Instant::now();
        match sfx {
            SfxType::Tab => {
                if now.duration_since(self.last_tab_play.get()) < Duration::from_millis(THROTTLE_MS)
                {
                    return; // Skip if within throttle window
                }
                self.last_tab_play.set(now);
            }
            SfxType::ViewSelect => {
                if now.duration_since(self.last_view_select_play.get())
                    < Duration::from_millis(THROTTLE_MS)
                {
                    return; // Skip if within throttle window
                }
                self.last_view_select_play.set(now);
            }
            _ => {}
        }

        let mono_samples = match sfx {
            SfxType::Tab => Arc::clone(&self.tab_samples),
            SfxType::Enter => Arc::clone(&self.enter_samples),
            SfxType::Backspace => Arc::clone(&self.backspace_samples),
            SfxType::ViewSelect => Arc::clone(&self.view_select_samples),
            SfxType::ExpandCollapse => Arc::clone(&self.expand_collapse_samples),
            SfxType::Escape => Arc::clone(&self.escape_samples),
        };

        let vol = load_f32(&self.volume);

        // Create stereo samples with volume applied
        let mut stereo = Vec::with_capacity(mono_samples.len() * 2);
        for &sample in mono_samples.iter() {
            let s = sample * vol;
            stereo.push(s); // Left
            stereo.push(s); // Right
        }

        // Add the voice to the current music mixer (published by the renderer).
        // The SamplesBuffer declares its own 48kHz rate, so rodio resamples it to
        // the music mixer's rate when the track is hi-res — SFX quality is not a
        // concern. `None` before the renderer's first sink build (SFX silent
        // until the first track), or if no audio device is available.
        let Some(mixer) = self.bridge.mixer() else {
            return;
        };
        use std::num::NonZero;
        let channels_nz = NonZero::new(2u16).expect("2 is nonzero");
        let sample_rate_nz = NonZero::new(Self::SAMPLE_RATE).expect("48000 is nonzero");
        let buffer = SamplesBuffer::new(channels_nz, sample_rate_nz, stereo);

        // mixer().add() adds the source to the mixer — polyphony is automatic
        mixer.add(buffer);
    }

    /// Set volume (0.0-1.0)
    pub fn set_volume(&mut self, volume: f32) {
        store_f32(&self.volume, volume.clamp(0.0, 1.0));
    }

    /// Get current volume
    pub fn volume(&self) -> f32 {
        load_f32(&self.volume)
    }

    /// Enable/disable sound effects
    pub fn set_enabled(&mut self, enabled: bool) {
        self.enabled.store(enabled, Ordering::Relaxed);
    }

    /// Check if enabled
    pub fn enabled(&self) -> bool {
        self.enabled.load(Ordering::Relaxed)
    }

    /// Update the music node's PipeWire description (now-playing title; only
    /// affects NativePipeWire mode). Routed through the bridge to the
    /// renderer-owned sink.
    pub fn set_output_title(&self, title: String) {
        self.bridge.set_title(title);
    }

    /// Mirror the user's volume to the music node (only affects NativePipeWire mode).
    ///
    /// PipeWire shells (pavucontrol, Quickshell) display `cbrt(linear_volume)`
    /// as the percentage. To make the shell match Nokkvi's slider position,
    /// we send `val³` so the shell's `cbrt(val³) = val`. The cubic curve
    /// also provides natural perceptual volume feel — the same curve
    /// PulseAudio was designed around. No-op for cpal/ALSA fallback.
    pub fn set_output_volume(&self, volume: f32) {
        let v = volume.clamp(0.0, 1.0);
        self.bridge.set_volume(v * v * v);
    }
}

impl Default for SfxEngine {
    fn default() -> Self {
        Self::new()
    }
}

/// Attempt to open the preferred audio sink under the given PipeWire node name
/// at `rate` Hz. When `request_native_rate` is set, the PipeWire stream also
/// asks (politely, via `node.rate`) for the device clock to follow `rate` —
/// used by the bit-perfect music sink so PipeWire switches the DAC to the
/// track's native rate.
pub(crate) fn open_preferred_sink(
    #[cfg_attr(
        not(target_os = "linux"),
        expect(unused_variables, reason = "PipeWire-only parameters on Linux")
    )]
    node_name: &str,
    #[cfg_attr(
        not(target_os = "linux"),
        expect(unused_variables, reason = "PipeWire-only parameters on Linux")
    )]
    rate: u32,
    #[cfg_attr(
        not(target_os = "linux"),
        expect(unused_variables, reason = "PipeWire-only parameters on Linux")
    )]
    request_native_rate: bool,
) -> Result<ActiveSink> {
    #[cfg(target_os = "linux")]
    {
        // For native PipeWire environments, we spin up our own isolated stream graph
        // This ensures desktop volume and node metadata correctly identifies Nokkvi
        // without patching rodio.
        let (mixer_controller, mixer_source) = rodio::mixer::mixer(
            // SAFETY: 2 is a trivially non-zero compile-time constant; `rate`
            // comes from the decoder (>0) with the default music-sink rate as the
            // fallback (the same const `ActiveSink::rate()`'s cpal arm reports, so
            // a rate==0 caller and the cpal arm can't drift).
            std::num::NonZeroU16::new(2).expect("2 is non-zero"),
            std::num::NonZeroU32::new(rate).unwrap_or(
                std::num::NonZeroU32::new(crate::audio::renderer::MUSIC_SINK_DEFAULT_RATE)
                    .expect("MUSIC_SINK_DEFAULT_RATE is non-zero"),
            ),
        );

        match crate::audio::pipewire_output::NativePipeWireSink::new(
            mixer_controller,
            Box::new(mixer_source),
            node_name.to_owned(),
            rate,
            request_native_rate,
        ) {
            Ok(sink) => {
                tracing::info!("🔊 Audio output: native PipeWire Custom Sink");
                return Ok(ActiveSink::NativePipewire(sink));
            }
            Err(e) => {
                tracing::warn!(
                    "🔊 Native PipeWire device found but stream failed, falling back to ALSA: {e}"
                );
            }
        }
    }

    // Fallback: default host (ALSA on Linux, CoreAudio on macOS, WASAPI on Windows)
    let sink = DeviceSinkBuilder::open_default_sink()
        .map_err(|e| anyhow!("Failed to open audio output: {e}"))?;
    #[cfg(target_os = "linux")]
    tracing::info!("🔊 Audio output: Default OS Host (ALSA via PipeWire compatibility block)");
    #[cfg(not(target_os = "linux"))]
    tracing::info!("🔊 Audio output: system default");
    Ok(ActiveSink::Cpal(sink))
}

pub enum ActiveSink {
    Cpal(MixerDeviceSink),
    #[cfg(target_os = "linux")]
    NativePipewire(crate::audio::pipewire_output::NativePipeWireSink),
}

impl ActiveSink {
    pub fn mixer(&self) -> rodio::mixer::Mixer {
        match self {
            Self::Cpal(c) => c.mixer().clone(),
            #[cfg(target_os = "linux")]
            Self::NativePipewire(p) => p.mixer(),
        }
    }

    /// The sample rate this sink runs at. The cpal fallback always uses 48 kHz
    /// (it never participates in native-rate switching, which is PipeWire-only).
    pub fn rate(&self) -> u32 {
        match self {
            Self::Cpal(_) => crate::audio::renderer::MUSIC_SINK_DEFAULT_RATE,
            #[cfg(target_os = "linux")]
            Self::NativePipewire(p) => p.rate(),
        }
    }

    /// Build a lock-free forwarder that mirrors title/volume to this sink's
    /// PipeWire node, for the music output bridge. `None` on cpal (no node
    /// volume). Keeps the PipeWire sender types encapsulated here.
    pub fn command_forwarder(&self) -> Option<crate::audio::music_bridge::MusicCommandFn> {
        match self {
            Self::Cpal(_) => None,
            #[cfg(target_os = "linux")]
            Self::NativePipewire(p) => {
                use crate::audio::music_bridge::MusicCommand;
                let (title_tx, volume_tx) = p.controls();
                // A closed channel means the PipeWire thread already ended.
                Some(Box::new(move |cmd| {
                    let delivered = match cmd {
                        MusicCommand::SetTitle(t) => title_tx.send(t).is_ok(),
                        MusicCommand::SetVolume(v) => volume_tx.send(v).is_ok(),
                    };
                    if !delivered {
                        tracing::trace!("🔊 PipeWire thread gone; dropped a sink control");
                    }
                }))
            }
        }
    }

    pub fn log_on_drop(&mut self, enabled: bool) {
        match self {
            Self::Cpal(c) => c.log_on_drop(enabled),
            #[cfg(target_os = "linux")]
            Self::NativePipewire(_) => {}
        }
    }

    /// Whether this sink supports native PipeWire volume.
    pub fn has_native_volume(&self) -> bool {
        match self {
            Self::Cpal(_) => false,
            #[cfg(target_os = "linux")]
            Self::NativePipewire(_) => true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [SfxType; 6] = [
        SfxType::Tab,
        SfxType::Enter,
        SfxType::Backspace,
        SfxType::ViewSelect,
        SfxType::ExpandCollapse,
        SfxType::Escape,
    ];

    #[test]
    fn retired_stock_list_names_every_override_file_once() {
        let mut stock: Vec<&str> = RETIRED_STOCK_FILES.iter().map(|(n, ..)| *n).collect();
        let mut names: Vec<&str> = ALL.iter().map(|s| s.override_filename()).collect();
        stock.sort_unstable();
        names.sort_unstable();
        assert_eq!(stock, names);
    }

    #[test]
    fn hex16_parses_an_md5() {
        assert_eq!(
            hex16("000102030405060708090a0b0c0d0eff"),
            [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 255]
        );
    }

    #[test]
    fn only_byte_identical_stock_copies_are_removed() {
        let dir = tempfile::TempDir::new().unwrap();
        let stock_bytes = b"the old stock sound".to_vec();
        let stock: [(&str, u64, [u8; 16]); 3] = [
            (
                "enter.wav",
                stock_bytes.len() as u64,
                Md5::digest(&stock_bytes).into(),
            ),
            (
                "escape.wav",
                stock_bytes.len() as u64,
                Md5::digest(&stock_bytes).into(),
            ),
            (
                "tab_nav.wav",
                stock_bytes.len() as u64,
                Md5::digest(&stock_bytes).into(),
            ),
        ];
        // A seeded copy, a same-length replacement and a longer replacement.
        std::fs::write(dir.path().join("enter.wav"), &stock_bytes).unwrap();
        std::fs::write(dir.path().join("escape.wav"), b"the new users sound").unwrap();
        std::fs::write(
            dir.path().join("tab_nav.wav"),
            b"a longer replacement sound",
        )
        .unwrap();

        SfxEngine::remove_retired_stock_copies(dir.path(), &stock);

        assert!(
            !dir.path().join("enter.wav").exists(),
            "the stock copy stays"
        );
        assert!(
            dir.path().join("escape.wav").exists(),
            "a same-length replacement went"
        );
        assert!(
            dir.path().join("tab_nav.wav").exists(),
            "a replacement went"
        );
    }

    #[test]
    fn a_user_wav_replaces_the_built_in_sound() {
        let dir = tempfile::TempDir::new().unwrap();
        let replacement = sfx_synth::render(SfxType::Tab);
        std::fs::write(
            dir.path().join("enter.wav"),
            sfx_synth::wav_bytes(&replacement),
        )
        .unwrap();

        let loaded = SfxEngine::load_sfx(Some(dir.path()), SfxType::Enter);

        assert_eq!(loaded.len(), replacement.len());
        let worst = loaded
            .iter()
            .zip(&replacement)
            .fold(0.0_f32, |m, (a, b)| m.max((a - b).abs()));
        assert!(worst < 1e-4, "decoded WAV is off by {worst}");
    }

    /// Every app a test makes has an engine: rendering its sounds each time
    /// was most of what the UI tests took.
    #[test]
    fn the_built_in_sounds_are_rendered_once() {
        for sfx in ALL {
            let (first, again) = (
                SfxEngine::load_sfx(None, sfx),
                SfxEngine::load_sfx(None, sfx),
            );
            assert!(Arc::ptr_eq(&first, &again), "{sfx:?} was rendered again");
        }
    }

    #[test]
    fn a_missing_or_broken_override_falls_back_to_the_built_in_sound() {
        let dir = tempfile::TempDir::new().unwrap();
        std::fs::write(dir.path().join("escape.wav"), b"not a wav").unwrap();
        for sfx in ALL {
            assert_eq!(
                *SfxEngine::load_sfx(Some(dir.path()), sfx),
                sfx_synth::render(sfx),
                "{sfx:?}"
            );
        }
        assert_eq!(
            *SfxEngine::load_sfx(None, SfxType::Tab),
            sfx_synth::render(SfxType::Tab)
        );
    }
}
