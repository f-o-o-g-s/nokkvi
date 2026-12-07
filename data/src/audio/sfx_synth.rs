//! The UI sound effects, synthesized from code.
//!
//! Every sound is a short score of notes on a few classic synth voices
//! (band-limited pulse and saw, triangle, sine, white noise), shaped by an
//! envelope and a resonant filter sweep, then placed in a small room. The page
//! up/down sort sound is a record scratch: a horn stab pressed into a buffer
//! and read back along a hand's push-pull path. The recipes in [`recipe`] are
//! the sounds' only source: nothing is sampled, and nokkvi ships no audio
//! files for them. Rendering is deterministic (a fixed-seed noise source), so
//! every launch plays the same sounds.

use super::sfx_engine::SfxType;

/// The rate [`render`] produces samples at.
pub(crate) const SAMPLE_RATE: u32 = 48_000;
const SR: f32 = SAMPLE_RATE as f32;

/// A [`Wave::Noise`] note at this frequency redraws every sample: white noise.
const WHITE: f32 = SR;

// Note frequencies (equal temperament, A4 = 440 Hz).
const D3: f32 = 146.83;
const C4: f32 = 261.63;
const D4: f32 = 293.66;
const F4: f32 = 349.23;
const G4: f32 = 392.00;
const A4: f32 = 440.00;
const C5: f32 = 523.25;
const D5: f32 = 587.33;
const E5: f32 = 659.26;
const C6: f32 = 1046.50;

/// Render one UI sound as mono f32 samples at [`SAMPLE_RATE`].
pub(crate) fn render(sfx: SfxType) -> Vec<f32> {
    mix(&recipe(sfx))
}

fn recipe(sfx: SfxType) -> Recipe {
    use Wave::{Noise, Pulse, Saw, Triangle};
    match sfx {
        // Moving through a list (frequent): one crisp swish that swells and
        // cuts, like a fast hi-hat sweep.
        SfxType::Tab => Recipe {
            notes: vec![
                Note::new(0.0, 0.1, Noise, WHITE, WHITE, 1.0, 0.2)
                    .attack(0.035)
                    .release(0.025)
                    .bp(2200.0, 9500.0, 2.2),
                Note::new(0.075, 0.03, Noise, WHITE, WHITE, 0.35, 0.01).hp(8000.0, 8000.0, 0.8),
            ],
            scratch: None,
            space: Some(Space::Room {
                decay: 0.3,
                mix: 0.2,
            }),
            peak: 0.71,
        },
        // Play / confirm: a rave chord stab on a kick and a clap, with a
        // swish riding up.
        SfxType::Enter => {
            let stab = |f: f32, gain: f32| {
                Note::new(0.0, 0.3, Saw, f, f, gain, 0.14)
                    .attack(0.002)
                    .release(0.06)
                    .unison(7, 22.0)
                    .lp(9000.0, 1100.0, 1.8)
            };
            let mut notes = vec![
                stab(C4, 0.35),
                stab(G4, 0.3),
                stab(D5, 0.25),
                stab(E5, 0.22),
                Note::new(0.0, 0.32, Noise, WHITE, WHITE, 0.3, 0.3)
                    .attack(0.05)
                    .release(0.08)
                    .bp(1500.0, 11000.0, 1.5),
            ];
            notes.extend(kick(0.7));
            notes.extend(clap(0.0, 0.5));
            Recipe {
                notes,
                scratch: None,
                space: Some(Space::Room {
                    decay: 0.5,
                    mix: 0.2,
                }),
                peak: 0.84,
            }
        }
        // Sort (page up/down) and settings changes: an uneven push-pull
        // scratch on a horn stab; the pulls are cut short by the crossfader.
        SfxType::Backspace => Recipe {
            notes: vec![],
            scratch: Some(Scratch {
                source: horn_stab(0.4),
                strokes: vec![
                    Stroke {
                        dur: 0.048,
                        to: 0.10,
                        open: 1.0,
                    },
                    Stroke {
                        dur: 0.04,
                        to: 0.025,
                        open: 0.55,
                    },
                    Stroke {
                        dur: 0.058,
                        to: 0.13,
                        open: 1.0,
                    },
                    Stroke {
                        dur: 0.075,
                        to: 0.0,
                        open: 0.45,
                    },
                ],
                // The stab's snare hit peaks well above its body; driving the
                // soft clip brings the body up to the other sounds' loudness.
                gain: 2.2,
                surface: 0.02,
                wobble: 0.0015,
            }),
            space: Some(Space::Room {
                decay: 0.25,
                mix: 0.12,
            }),
            peak: 0.9,
        },
        // View switch: soft, low and quiet, a triangle with a small lift.
        SfxType::ViewSelect => Recipe {
            notes: vec![
                Note::new(0.0, 0.14, Triangle, C5, C5 * 1.06, 0.8, 0.07),
                Note::new(0.0, 0.08, Pulse(0.125), C6, C6 * 1.06, 0.08, 0.04),
            ],
            scratch: None,
            space: Some(Space::Echo {
                delay: 0.09,
                feedback: 0.2,
                mix: 0.25,
            }),
            peak: 0.27,
        },
        // Expand: a rising resonant "zip" swish.
        SfxType::ExpandCollapse => Recipe {
            notes: vec![
                Note::new(0.0, 0.13, Noise, WHITE, WHITE, 1.0, 0.3)
                    .attack(0.02)
                    .release(0.04)
                    .bp(700.0, 6000.0, 6.0),
                Note::new(0.0, 0.13, Saw, E5, E5 * 2.0, 0.08, 0.3)
                    .attack(0.02)
                    .release(0.04)
                    .unison(3, 12.0)
                    .lp(1500.0, 6000.0, 1.0),
            ],
            scratch: None,
            space: Some(Space::Room {
                decay: 0.25,
                mix: 0.15,
            }),
            peak: 0.73,
        },
        // Back / cancel: the expand zip turned downward, a falling swish.
        SfxType::Escape => Recipe {
            notes: vec![
                Note::new(0.0, 0.03, Noise, WHITE, WHITE, 0.3, 0.01).hp(8000.0, 8000.0, 0.8),
                Note::new(0.0, 0.24, Noise, WHITE, WHITE, 1.0, 0.3)
                    .attack(0.004)
                    .release(0.07)
                    .bp(7000.0, 800.0, 5.0),
                Note::new(0.0, 0.24, Saw, E5 * 2.0, E5, 0.08, 0.3)
                    .attack(0.004)
                    .release(0.07)
                    .unison(3, 12.0)
                    .lp(6000.0, 1500.0, 1.0),
            ],
            scratch: None,
            space: Some(Space::Room {
                decay: 0.3,
                mix: 0.18,
            }),
            peak: 0.56,
        },
    }
}

/// A 909-style kick: a fast sine drop with a click on top.
fn kick(gain: f32) -> [Note; 2] {
    [
        Note::new(0.0, 0.16, Wave::Sine, 150.0, 45.0, gain, 0.07).release(0.03),
        Note::new(0.0, 0.006, Wave::Noise, WHITE, WHITE, gain * 0.4, 0.003).hp(2000.0, 2000.0, 0.7),
    ]
}

/// A hand clap: three quick noise slaps, then a short tail.
fn clap(at: f32, gain: f32) -> [Note; 4] {
    let slap = |t: f32| {
        Note::new(at + t, 0.012, Wave::Noise, WHITE, WHITE, gain, 0.004).bp(1300.0, 1300.0, 1.6)
    };
    [
        slap(0.0),
        slap(0.01),
        slap(0.02),
        Note::new(at + 0.03, 0.12, Wave::Noise, WHITE, WHITE, gain * 0.8, 0.04)
            .release(0.03)
            .bp(1200.0, 1000.0, 1.4),
    ]
}

/// The scratch record: a D minor horn stab with a snare hit under it.
fn horn_stab(len: f32) -> Vec<Note> {
    let horn = |f: f32, gain: f32| {
        Note::new(0.0, len, Wave::Saw, f, f * 0.99, gain, 0.25)
            .attack(0.012)
            .release(0.06)
            .unison(3, 9.0)
            .vibrato(5.0, 12.0)
            .lp(450.0, 450.0, 1.1)
            .env_filter(2.6)
    };
    vec![
        horn(D4, 0.4),
        horn(F4, 0.33),
        horn(A4, 0.3),
        horn(D3, 0.3),
        Note::new(0.0, 0.09, Wave::Noise, WHITE, WHITE, 0.35, 0.03)
            .release(0.02)
            .bp(2200.0, 1800.0, 0.9),
    ]
}

#[derive(Clone, Copy)]
enum Wave {
    /// Band-limited pulse; the value is the duty cycle (0.5 = square).
    Pulse(f32),
    /// Band-limited sawtooth.
    Saw,
    Triangle,
    Sine,
    /// Sample-and-hold noise, redrawn at the note's frequency (at
    /// [`WHITE`] it is plain white noise).
    Noise,
}

#[derive(Clone, Copy)]
enum FilterKind {
    Low,
    Band,
    High,
}

/// A resonant state-variable filter whose cutoff sweeps exponentially from
/// `c0` to `c1` over the note.
#[derive(Clone, Copy)]
struct Filter {
    kind: FilterKind,
    c0: f32,
    c1: f32,
    q: f32,
    /// Octaves the cutoff rises at full envelope (a brass "blat").
    env_oct: f32,
}

#[derive(Clone, Copy)]
struct Note {
    /// Start time in seconds.
    at: f32,
    /// Length in seconds, release included.
    len: f32,
    wave: Wave,
    /// Start and end frequency; the sweep between them is exponential.
    f0: f32,
    f1: f32,
    gain: f32,
    /// Linear attack, then exponential decay with this time constant, then a
    /// linear release over the note's last `release` seconds.
    attack: f32,
    decay: f32,
    release: f32,
    /// Unison: this many copies spread evenly across ±`detune` cents.
    voices: u8,
    detune: f32,
    filter: Option<Filter>,
    /// Pitch vibrato: ±`vib_cents` at `vib_hz`.
    vib_hz: f32,
    vib_cents: f32,
}

impl Note {
    const fn new(at: f32, len: f32, wave: Wave, f0: f32, f1: f32, gain: f32, decay: f32) -> Self {
        Self {
            at,
            len,
            wave,
            f0,
            f1,
            gain,
            attack: 0.001,
            decay,
            release: 0.004,
            voices: 1,
            detune: 0.0,
            filter: None,
            vib_hz: 0.0,
            vib_cents: 0.0,
        }
    }

    const fn attack(mut self, seconds: f32) -> Self {
        self.attack = seconds;
        self
    }

    const fn release(mut self, seconds: f32) -> Self {
        self.release = seconds;
        self
    }

    const fn unison(mut self, voices: u8, cents: f32) -> Self {
        self.voices = voices;
        self.detune = cents;
        self
    }

    const fn vibrato(mut self, hz: f32, cents: f32) -> Self {
        self.vib_hz = hz;
        self.vib_cents = cents;
        self
    }

    const fn filter(mut self, kind: FilterKind, c0: f32, c1: f32, q: f32) -> Self {
        self.filter = Some(Filter {
            kind,
            c0,
            c1,
            q,
            env_oct: 0.0,
        });
        self
    }

    const fn lp(self, c0: f32, c1: f32, q: f32) -> Self {
        self.filter(FilterKind::Low, c0, c1, q)
    }

    const fn bp(self, c0: f32, c1: f32, q: f32) -> Self {
        self.filter(FilterKind::Band, c0, c1, q)
    }

    const fn hp(self, c0: f32, c1: f32, q: f32) -> Self {
        self.filter(FilterKind::High, c0, c1, q)
    }

    /// Open the filter with the envelope; call after the filter is set.
    const fn env_filter(mut self, octaves: f32) -> Self {
        if let Some(f) = &mut self.filter {
            f.env_oct = octaves;
        }
        self
    }
}

enum Space {
    /// Discrete repeats, each darker than the last.
    Echo { delay: f32, feedback: f32, mix: f32 },
    /// A short, smooth room with no audible repeats.
    Room { decay: f32, mix: f32 },
}

/// One hand movement of the record under the needle: move to `to` seconds
/// into the source over `dur` seconds, speeding up and slowing down like a
/// hand (a half-cosine path). `open` is the share of the stroke heard before
/// the crossfader cuts it (1.0 = all of it; less gives the clipped "chirp").
#[derive(Clone, Copy)]
struct Stroke {
    dur: f32,
    to: f32,
    open: f32,
}

/// A record scratch: `source` is pressed into a buffer, then read back along
/// the path `strokes` draw, so pitch and level follow the record's speed.
struct Scratch {
    source: Vec<Note>,
    strokes: Vec<Stroke>,
    gain: f32,
    /// Level of the record's own hiss and crackle, which scratch along with
    /// the music.
    surface: f32,
    /// How far, in seconds of record, the hand's path wanders.
    wobble: f32,
}

struct Recipe {
    notes: Vec<Note>,
    scratch: Option<Scratch>,
    space: Option<Space>,
    /// Peak level of the finished sound.
    peak: f32,
}

/// PolyBLEP correction for a unit step at phase 0, `dt` = phase step.
fn poly_blep(t: f32, dt: f32) -> f32 {
    if t < dt {
        let x = t / dt;
        2.0 * x - x * x - 1.0
    } else if t > 1.0 - dt {
        let x = (t - 1.0) / dt;
        x * x + 2.0 * x + 1.0
    } else {
        0.0
    }
}

/// xorshift32 mapped to -1..1: deterministic, so every launch sounds the same.
fn next_random(rng: &mut u32) -> f32 {
    *rng ^= *rng << 13;
    *rng ^= *rng >> 17;
    *rng ^= *rng << 5;
    (*rng as f32 / u32::MAX as f32) * 2.0 - 1.0
}

/// Topology-preserving state-variable filter, one sample at a time.
#[derive(Default)]
struct Svf {
    ic1: f32,
    ic2: f32,
}

impl Svf {
    fn tick(&mut self, x: f32, cutoff: f32, q: f32, kind: FilterKind) -> f32 {
        let g = (std::f32::consts::PI * cutoff.min(SR * 0.45) / SR).tan();
        let k = 1.0 / q;
        let a1 = 1.0 / (1.0 + g * (g + k));
        let a2 = g * a1;
        let a3 = g * a2;
        let v3 = x - self.ic2;
        let v1 = a1 * self.ic1 + a2 * v3;
        let v2 = self.ic2 + a2 * self.ic1 + a3 * v3;
        self.ic1 = 2.0 * v1 - self.ic1;
        self.ic2 = 2.0 * v2 - self.ic2;
        match kind {
            FilterKind::Low => v2,
            FilterKind::Band => v1,
            FilterKind::High => x - k * v1 - v2,
        }
    }
}

fn oscillator(wave: Wave, phase: f32, dt: f32, held: &mut f32, rng: &mut u32) -> f32 {
    match wave {
        Wave::Pulse(duty) => {
            let mut s = if phase < duty { 1.0 } else { -1.0 };
            s += poly_blep(phase, dt);
            s -= poly_blep((phase - duty).rem_euclid(1.0), dt);
            s
        }
        Wave::Saw => 2.0 * phase - 1.0 - poly_blep(phase, dt),
        Wave::Triangle => 4.0 * (phase - 0.5).abs() - 1.0,
        Wave::Sine => (std::f32::consts::TAU * phase).sin(),
        Wave::Noise => {
            if phase + dt >= 1.0 || dt >= 1.0 {
                *held = next_random(rng);
            }
            *held
        }
    }
}

fn render_note(note: &Note, out: &mut [f32], rng: &mut u32) {
    let start = (note.at * SR) as usize;
    let len = (note.len * SR) as usize;
    let release = ((note.release * SR) as usize).max(1);
    let ratio = note.f1 / note.f0;
    let voices = usize::from(note.voices.max(1));
    // Each unison voice's pitch multiplier; random start phases keep the
    // voices from starting as one phasey click.
    let detunes: Vec<f32> = (0..voices)
        .map(|v| {
            if voices == 1 {
                0.0
            } else {
                note.detune * (2.0 * v as f32 / (voices - 1) as f32 - 1.0)
            }
        })
        .map(|cents| 2.0_f32.powf(cents / 1200.0))
        .collect();
    let mut phases: Vec<f32> = (0..voices)
        .map(|v| if v == 0 { 0.0 } else { next_random(rng).abs() })
        .collect();
    let mut held = 0.0_f32;
    let mut svf = Svf::default();
    let voice_gain = 1.0 / (voices as f32).sqrt();

    for i in 0..len {
        let Some(slot) = out.get_mut(start + i) else {
            break;
        };
        let t = i as f32 / SR;
        let progress = i as f32 / len as f32;
        let vib = (std::f32::consts::TAU * note.vib_hz * t).sin() * note.vib_cents / 1200.0;
        let freq = note.f0 * ratio.powf(progress) * 2.0_f32.powf(vib);

        let env = {
            let attack = (t / note.attack).min(1.0);
            let decay = (-(t - note.attack).max(0.0) / note.decay).exp();
            let tail = ((len - i) as f32 / release as f32).min(1.0);
            attack * decay * tail
        };

        let mut sample = 0.0;
        for (phase, mult) in phases.iter_mut().zip(&detunes) {
            let dt = freq * mult / SR;
            sample += oscillator(note.wave, *phase, dt, &mut held, rng);
            *phase = (*phase + dt).fract();
        }
        sample *= voice_gain;

        if let Some(f) = note.filter {
            let cutoff = f.c0 * (f.c1 / f.c0).powf(progress) * 2.0_f32.powf(f.env_oct * env);
            sample = svf.tick(sample, cutoff, f.q, f.kind);
        }
        *slot += sample * env * note.gain;
    }
}

fn notes_end(notes: &[Note]) -> f32 {
    notes.iter().map(|n| n.at + n.len).fold(0.0_f32, f32::max)
}

fn render_scratch(scratch: &Scratch, out: &mut [f32], rng: &mut u32) {
    let mut record = vec![0.0_f32; ((notes_end(&scratch.source) + 0.05) * SR) as usize];
    for note in &scratch.source {
        render_note(note, &mut record, rng);
    }
    // Surface noise pressed into the record: soft hiss plus sparse crackle.
    let mut hiss = 0.0_f32;
    for s in &mut record {
        hiss = 0.35 * next_random(rng) + 0.65 * hiss;
        let crackle = if next_random(rng) > 0.9993 {
            next_random(rng) * 6.0
        } else {
            0.0
        };
        *s += (hiss * 0.5 + crackle) * scratch.surface;
    }
    let read = |pos: f32| {
        let x = (pos * SR).max(0.0);
        let i = x as usize;
        let a = record.get(i).copied().unwrap_or(0.0);
        let b = record.get(i + 1).copied().unwrap_or(0.0);
        a + (b - a) * x.fract()
    };

    let mut cursor = 0;
    let mut pos = 0.0_f32;
    // A smoothed random walk for the hand's wobble.
    let mut drift = 0.0_f32;
    let mut drift_target = 0.0_f32;
    let fader_ramp = 0.002 * SR;
    for stroke in &scratch.strokes {
        let from = pos;
        let distance = stroke.to - from;
        let n = (stroke.dur * SR) as usize;
        let cut_at = stroke.open * n as f32;
        for i in 0..n {
            let u = i as f32 / n as f32;
            let arc = std::f32::consts::PI * u;
            pos = from + distance * (1.0 - arc.cos()) / 2.0;
            // Record speed, where 1.0 is normal playback.
            let speed = (distance / stroke.dur * std::f32::consts::FRAC_PI_2 * arc.sin()).abs();
            let fader = ((cut_at - i as f32) / fader_ramp).clamp(0.0, 1.0);
            if i % 240 == 0 {
                drift_target = next_random(rng) * scratch.wobble;
            }
            drift += (drift_target - drift) * 0.002;
            // A cartridge's output rises with the record's speed.
            let level = speed.min(1.0).sqrt();
            if let Some(slot) = out.get_mut(cursor + i) {
                *slot += read(pos + drift) * level * fader * scratch.gain;
            }
        }
        cursor += n;
    }
}

/// A small Schroeder room: four damped combs into two all-passes.
fn room(input: &[f32], decay: f32) -> Vec<f32> {
    const COMBS: [f32; 4] = [0.0297, 0.0371, 0.0411, 0.0437];
    const ALLPASSES: [(f32, f32); 2] = [(0.005, 0.7), (0.0017, 0.7)];
    let mut wet = vec![0.0_f32; input.len()];
    for delay in COMBS {
        let d = (delay * SR) as usize;
        // Feedback that makes the comb fall 60 dB in `decay` seconds.
        let g = 10.0_f32.powf(-3.0 * delay / decay);
        let mut buf = vec![0.0_f32; input.len()];
        let mut damp = 0.0_f32;
        for i in 0..input.len() {
            let back = if i >= d { buf[i - d] } else { 0.0 };
            damp = 0.55 * back + 0.45 * damp;
            buf[i] = input[i] + damp * g;
            wet[i] += back * 0.25;
        }
    }
    for (delay, g) in ALLPASSES {
        let d = (delay * SR) as usize;
        let mut buf = vec![0.0_f32; wet.len()];
        for i in 0..wet.len() {
            let back = if i >= d { buf[i - d] } else { 0.0 };
            buf[i] = wet[i] + back * g;
            wet[i] = back - buf[i] * g;
        }
    }
    wet
}

fn mix(recipe: &Recipe) -> Vec<f32> {
    let scratch_end = recipe
        .scratch
        .as_ref()
        .map_or(0.0, |s| s.strokes.iter().map(|st| st.dur).sum());
    let dry_end = notes_end(&recipe.notes).max(scratch_end);
    let tail = match recipe.space {
        Some(Space::Echo { delay, .. }) => delay * 6.0,
        Some(Space::Room { decay, .. }) => decay,
        None => 0.0,
    };
    let mut out = vec![0.0_f32; ((dry_end + tail) * SR) as usize + 1];
    let mut rng = 0x9E37_79B9_u32;
    for note in &recipe.notes {
        render_note(note, &mut out, &mut rng);
    }
    if let Some(scratch) = &recipe.scratch {
        render_scratch(scratch, &mut out, &mut rng);
    }

    match recipe.space {
        Some(Space::Echo {
            delay,
            feedback,
            mix,
        }) => {
            let d = (delay * SR) as usize;
            let mut wet = vec![0.0_f32; out.len()];
            for i in d..out.len() {
                // Feedback through a gentle one-pole low-pass, so each repeat darkens.
                let fed = out[i - d] + wet[i - d] * feedback;
                wet[i] = 0.6 * fed + 0.4 * wet[i - 1];
            }
            for (o, w) in out.iter_mut().zip(&wet) {
                *o += w * mix;
            }
        }
        Some(Space::Room { decay, mix }) => {
            let wet = room(&out, decay);
            for (o, w) in out.iter_mut().zip(&wet) {
                *o += w * mix;
            }
        }
        None => {}
    }

    // Soft clip, then set the peak.
    for s in &mut out {
        *s = s.tanh();
    }
    let peak = out.iter().fold(0.0_f32, |m, s| m.max(s.abs()));
    if peak > 0.0 {
        let g = recipe.peak / peak;
        for s in &mut out {
            *s *= g;
        }
    }

    // Trim the silent tail (below -60 dBFS) and close with a 3 ms fade.
    let end = out
        .iter()
        .rposition(|s| s.abs() > 1e-3)
        .map_or(0, |p| p + 1);
    out.truncate(end);
    let fade = ((0.003 * SR) as usize).min(out.len());
    let n = out.len();
    for (k, s) in out[n - fade..].iter_mut().enumerate() {
        *s *= 1.0 - (k as f32 + 1.0) / fade as f32;
    }
    out
}

/// Encode mono samples at [`SAMPLE_RATE`] as a 16-bit PCM WAV file, for tests
/// that need a real WAV (the user-override path, the decoder probe).
#[cfg(test)]
pub(crate) fn wav_bytes(samples: &[f32]) -> Vec<u8> {
    let data_len = (samples.len() * 2) as u32;
    let mut out = Vec::with_capacity(44 + samples.len() * 2);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16_u32.to_le_bytes());
    out.extend_from_slice(&1_u16.to_le_bytes()); // PCM
    out.extend_from_slice(&1_u16.to_le_bytes()); // mono
    out.extend_from_slice(&SAMPLE_RATE.to_le_bytes());
    out.extend_from_slice(&(SAMPLE_RATE * 2).to_le_bytes());
    out.extend_from_slice(&2_u16.to_le_bytes());
    out.extend_from_slice(&16_u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    for s in samples {
        out.extend_from_slice(&((s.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes());
    }
    out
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
    fn every_sound_renders_finite_audio_at_its_peak() {
        for sfx in ALL {
            let samples = render(sfx);
            let ms = samples.len() as f32 / SR * 1000.0;
            assert!((50.0..=1000.0).contains(&ms), "{sfx:?} lasts {ms} ms");
            assert!(samples.iter().all(|s| s.is_finite()), "{sfx:?} has NaN/inf");
            let peak = samples.iter().fold(0.0_f32, |m, s| m.max(s.abs()));
            let want = recipe(sfx).peak;
            assert!(
                (peak - want).abs() < 0.01,
                "{sfx:?} peaks at {peak}, recipe says {want}"
            );
        }
    }

    #[test]
    fn every_sound_ends_on_silence() {
        for sfx in ALL {
            let samples = render(sfx);
            let last = samples.last().copied().unwrap_or(1.0);
            assert!(last.abs() < 1e-3, "{sfx:?} ends at {last}, which clicks");
        }
    }

    #[test]
    fn rendering_is_deterministic() {
        for sfx in ALL {
            assert_eq!(render(sfx), render(sfx), "{sfx:?} differs between renders");
        }
    }
}
