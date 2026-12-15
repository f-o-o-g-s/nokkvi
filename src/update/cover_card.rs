//! The Now Playing card's ground (Over the Cover, style Card): the playing
//! cover blurred once per cover, its colour lifted and its lightness pressed
//! into a band the theme's text reads on (the Frosted surface, cropped to the
//! card at draw time), and the cover's main colour (the Tinted surface).
//!
//! Level-set from the 100 ms playback tick like the lyrics frost: idempotent,
//! one compare when the slot already holds this cover.

use std::time::{Duration, Instant};

use iced::{Color, Task, advanced::image::Id, color::Oklch, widget::image::Handle};
use nokkvi_data::types::player_settings::{CoverCardSurface, OverCoverStyle};

use crate::{
    Nokkvi,
    app_message::{ArtworkMessage, Message},
    state::{CardFrost, CoverCardFrost},
};

/// The longest side the cover is shrunk to before the blur. The card draws a
/// crop of it stretched over a few hundred pixels, so detail past this is
/// blurred away anyway, and a small image blurs fast.
const CARD_FROST_SIDE: u32 = 400;

/// The blur at [`CARD_FROST_SIDE`]: heavy enough that the card reads as
/// glass, light enough that the cover's shapes still move under it.
const CARD_FROST_SIGMA: f32 = 13.0;

/// How much the frost lifts the cover's colour (Oklch chroma), and the most
/// it ends with: the band below is dark (or light), and a cover's colour at
/// its own chroma there reads as grey.
const FROST_CHROMA_LIFT: f32 = 1.5;
/// ... on orange and yellow hues, which a lift at a low lightness turns rust
/// and olive.
const FROST_WARM_LIFT: f32 = 1.2;
const FROST_CHROMA_MAX: f32 = 0.16;

/// The band the frost's Oklch lightness is pressed into: `base + span · L`.
/// Dark mode: 0.14..0.34, where the theme's light text reads at 4.5:1 or
/// better; light mode: 0.84..0.96.
const DARK_BAND: (f32, f32) = (0.14, 0.20);
const LIGHT_BAND: (f32, f32) = (0.84, 0.12);

/// Oklch lightness of the Tinted ground in dark mode: dark enough for the
/// theme's light text at every hue.
const TINT_DARK_L: f32 = 0.27;
/// ... and in light mode, under the theme's dark text.
const TINT_LIGHT_L: f32 = 0.90;
/// The most chroma a Tinted ground keeps on orange and yellow hues: more
/// turns them rust and olive at those lightnesses (a warm charcoal instead).
const TINT_WARM_CHROMA: f32 = 0.045;

/// The share of the frost's height, from the bottom, whose worst pixels set
/// the legibility guard: about the band a card covers on a cover that fills
/// its host.
const LOW_BAND: f32 = 0.35;

/// How long a new cover's ground takes to fade in over the Theme ground.
pub(crate) const GROUND_FADE: Duration = Duration::from_millis(200);

/// How far `hue` (Oklch, radians) sits in the warm range, 40-120 degrees,
/// with a 10 degree ramp at each end so a gradient across its edge shows no
/// step: 0 outside, 1 inside.
fn warm_weight(hue: f32) -> f32 {
    let deg = hue.to_degrees().rem_euclid(360.0);
    let up = ((deg - 30.0) / 10.0).clamp(0.0, 1.0);
    let down = ((130.0 - deg) / 10.0).clamp(0.0, 1.0);
    up.min(down)
}

fn srgb_to_linear(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn linear_to_srgb(c: f32) -> f32 {
    if c <= 0.003_130_8 {
        12.92 * c
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    }
}

/// Oklab of a linear-light sRGB triple.
fn oklab(r: f32, g: f32, b: f32) -> (f32, f32, f32) {
    let l = (0.412_221_46 * r + 0.536_332_55 * g + 0.051_445_995 * b).cbrt();
    let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
    let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
    (
        0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s,
        1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s,
        0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s,
    )
}

/// Linear-light sRGB of an Oklab triple (unclipped).
fn linear_rgb(l: f32, a: f32, b: f32) -> [f32; 3] {
    let l_ = l + 0.396_337_78 * a + 0.215_803_76 * b;
    let m_ = l - 0.105_561_346 * a - 0.063_854_17 * b;
    let s_ = l - 0.089_484_18 * a - 1.291_485_5 * b;
    let (l3, m3, s3) = (l_ * l_ * l_, m_ * m_ * m_, s_ * s_ * s_);
    [
        4.076_741_7 * l3 - 3.307_711_6 * m3 + 0.230_969_94 * s3,
        -1.268_438 * l3 + 2.609_757_4 * m3 - 0.341_319_38 * s3,
        -0.004_196_086 * l3 - 0.703_418_6 * m3 + 1.707_614_7 * s3,
    ]
}

fn fits(rgb: [f32; 3]) -> bool {
    const EPS: f32 = 1e-4;
    rgb.iter().all(|c| (-EPS..=1.0 + EPS).contains(c))
}

/// One frost pixel: the blurred cover's colour, its chroma lifted and its
/// lightness pressed into `band`, brought into sRGB by giving up chroma
/// (never lightness or hue). Returns linear-light RGB.
fn frost_pixel(rgb: [u8; 3], band: (f32, f32)) -> [f32; 3] {
    let [r, g, b] = rgb.map(|c| srgb_to_linear(f32::from(c) / 255.0));
    let (l, a, bb) = oklab(r, g, b);
    let c = a.hypot(bb);
    let target_l = band.0 + band.1 * l.clamp(0.0, 1.0);
    if c < 1e-5 {
        return linear_rgb(target_l, 0.0, 0.0);
    }
    let hue = bb.atan2(a);
    let lift = FROST_CHROMA_LIFT + (FROST_WARM_LIFT - FROST_CHROMA_LIFT) * warm_weight(hue);
    let target_c = (c * lift).min(FROST_CHROMA_MAX);
    let (ua, ub) = (a / c, bb / c);
    let at = |chroma: f32| linear_rgb(target_l, ua * chroma, ub * chroma);
    let full = at(target_c);
    if fits(full) {
        return full;
    }
    let (mut lo, mut hi) = (0.0_f32, target_c);
    for _ in 0..10 {
        let mid = f32::midpoint(lo, hi);
        if fits(at(mid)) {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    at(lo)
}

/// The frost in one mode's band, and the luminance at `percentile` across
/// its bottom [`LOW_BAND`].
fn frost_in_band(blurred: &image::RgbaImage, band: (f32, f32), percentile: f32) -> (Vec<u8>, f32) {
    let (w, h) = blurred.dimensions();
    let low_from = ((1.0 - LOW_BAND) * h as f32) as u32;
    let mut out = Vec::with_capacity((w * h * 4) as usize);
    let mut low = Vec::new();
    for (_, y, px) in blurred.enumerate_pixels() {
        let [r, g, b, _] = px.0;
        let lin = frost_pixel([r, g, b], band).map(|c| c.clamp(0.0, 1.0));
        if y >= low_from {
            low.push(0.2126 * lin[0] + 0.7152 * lin[1] + 0.0722 * lin[2]);
        }
        out.extend(lin.map(|c| (linear_to_srgb(c) * 255.0).round() as u8));
        out.push(255);
    }
    low.sort_by(f32::total_cmp);
    let worst = if low.is_empty() {
        0.0
    } else {
        low[((low.len() - 1) as f32 * percentile).round() as usize]
    };
    (out, worst)
}

/// The cover's colour at Oklch lightness `l` for the Tinted ground, its
/// chroma held to [`TINT_WARM_CHROMA`] on warm hues.
fn tint_at(seed: crate::theme::AccentSeed, l: f32) -> Color {
    let Oklch { l, c, h, a } = seed.tone(l).into_oklch();
    let w = warm_weight(h);
    let c = c + (c.min(TINT_WARM_CHROMA) - c) * w;
    Color::from_oklch(Oklch { l, c, h, a })
}

/// Decode → shrink → read the main colour → blur → press into each mode's
/// band. Blocking; `frost: None` when the bytes do not decode.
fn make_frost(owner: String, source_id: Id, bytes: &[u8], sigma: f32) -> CoverCardFrost {
    let Ok(img) = image::load_from_memory(bytes) else {
        return CoverCardFrost {
            owner,
            source_id,
            frost: None,
            tint: None,
            arrived: Instant::now(),
        };
    };
    let small = img.thumbnail(CARD_FROST_SIDE, CARD_FROST_SIDE);
    let rgba = small.to_rgba8();
    let tint = crate::theme::palette_from_rgba(rgba.width(), rgba.height(), rgba.as_raw()).map(
        |palette| {
            let seed = palette.primary();
            (tint_at(seed, TINT_DARK_L), tint_at(seed, TINT_LIGHT_L))
        },
    );
    let blurred = small.fast_blur(sigma).to_rgba8();
    let (w, h) = blurred.dimensions();
    let (dark, dark_worst) = frost_in_band(&blurred, DARK_BAND, 0.95);
    let (light, light_worst) = frost_in_band(&blurred, LIGHT_BAND, 0.05);
    CoverCardFrost {
        owner,
        source_id,
        frost: Some(CardFrost {
            dark: Handle::from_rgba(w, h, dark),
            light: Handle::from_rgba(w, h, light),
            width: w,
            height: h,
            dark_worst,
            light_worst,
        }),
        tint,
        arrived: Instant::now(),
    }
}

/// The veil over the frost: `base` at least, more where the frost's worst
/// pixel (`worst`, relative luminance) would leave `text` under 4.5:1 once
/// veiled with `veil`; at most 0.85.
pub(crate) fn frost_veil_alpha(worst: f32, text: Color, veil: Color, base: f32) -> f32 {
    let y_text = crate::theme::relative_luminance(text);
    let y_veil = crate::theme::relative_luminance(veil);
    // The ground luminance at which `text` reads at exactly 4.5:1.
    let target = if y_text > y_veil {
        (y_text + 0.05) / 4.5 - 0.05
    } else {
        4.5 * (y_text + 0.05) - 0.05
    };
    let span = worst - y_veil;
    let needed = if span.abs() < 1e-6 {
        0.0
    } else {
        (worst - target) / span
    };
    needed.clamp(base, 0.85)
}

impl Nokkvi {
    /// Whether the lifted player bar is drawn as the Now Playing card.
    pub(crate) fn cover_card_style(&self) -> bool {
        self.settings.player_bar_over_cover
            && self.settings.player_bar_over_cover_style == OverCoverStyle::Card
    }

    /// Start the card's frost job when the card is lifted on a surface that
    /// reads the cover and the slot holds another cover (or none).
    pub(crate) fn cover_card_frost_task(&mut self) -> Option<Task<Message>> {
        if !self.cover_card_style()
            || !self.layout.bar_lifted
            || self.settings.player_bar_card_surface == CoverCardSurface::Theme
        {
            return None;
        }
        let cover = self.playing_cover()?;
        let source = cover.large.or(cover.mini)?;
        let source_id = source.id();
        let owner = cover.owner;
        if self
            .artwork
            .cover_card_frost
            .as_ref()
            .is_some_and(|f| f.owner == owner && f.source_id == source_id)
        {
            return None;
        }
        let pending = (owner.clone(), source_id);
        if self.artwork.cover_card_frost_pending.as_ref() == Some(&pending) {
            return None;
        }
        let Handle::Bytes(_, bytes) = source else {
            return None;
        };
        let bytes = bytes.clone();
        self.artwork.cover_card_frost_pending = Some(pending);
        Some(Task::perform(
            async move {
                tokio::task::spawn_blocking(move || {
                    make_frost(owner, source_id, &bytes, CARD_FROST_SIGMA)
                })
                .await
                .ok()
            },
            |frost| match frost {
                Some(frost) => {
                    Message::Artwork(ArtworkMessage::CoverCardFrostReady(Box::new(frost)))
                }
                None => Message::NoOp,
            },
        ))
    }

    /// Store a finished frost. One for a cover no longer playing is dropped
    /// unless it is the job the guard waits on (a slow job from a skipped
    /// track never overwrites a fresher slot). A sharper source for the cover
    /// already shown keeps its arrival, so the ground does not fade in again.
    pub(crate) fn handle_cover_card_frost_ready(&mut self, mut frost: CoverCardFrost) {
        let pending = (frost.owner.clone(), frost.source_id);
        if self.artwork.cover_card_frost_pending.as_ref() == Some(&pending) {
            self.artwork.cover_card_frost_pending = None;
        } else if self.playing_cover().map(|c| c.owner) != Some(frost.owner.clone()) {
            return;
        }
        frost.arrived = match &self.artwork.cover_card_frost {
            Some(old) if old.owner == frost.owner => old.arrived,
            _ => Instant::now(),
        };
        self.artwork.cover_card_frost = Some(frost);
    }

    /// The card's frost for the cover playing now, if made.
    pub(crate) fn cover_card_frost(&self) -> Option<&CoverCardFrost> {
        let owner = self.playing_cover()?.owner;
        self.artwork
            .cover_card_frost
            .as_ref()
            .filter(|f| f.owner == owner)
    }

    /// How far the playing cover's ground has faded in over the Theme
    /// ground, 0..=1.
    pub(crate) fn cover_card_ground_shown(&self, now: Instant) -> f32 {
        self.cover_card_frost().map_or(0.0, |f| {
            (now.saturating_duration_since(f.arrived).as_secs_f32() / GROUND_FADE.as_secs_f32())
                .clamp(0.0, 1.0)
        })
    }

    /// The card's ground is fading in (a frame demand while it does).
    pub(crate) fn cover_card_fading(&self, now: Instant) -> bool {
        self.cover_card_style()
            && self.layout.bar_lifted
            && self.settings.player_bar_card_surface != CoverCardSurface::Theme
            && self.cover_card_ground_shown(now) < 1.0
            && self.cover_card_frost().is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn oklch_of(lin: [f32; 3]) -> (f32, f32) {
        let (l, a, b) = oklab(lin[0], lin[1], lin[2]);
        (l, a.hypot(b))
    }

    #[test]
    fn the_frost_presses_every_colour_into_the_band() {
        for rgb in [
            [255, 255, 255],
            [0, 0, 0],
            [220, 30, 40],
            [20, 40, 200],
            [240, 200, 20],
        ] {
            let (l, _) = oklch_of(frost_pixel(rgb, DARK_BAND));
            assert!((0.135..=0.345).contains(&l), "{rgb:?} dark: L {l}");
            let (l, _) = oklch_of(frost_pixel(rgb, LIGHT_BAND));
            assert!((0.835..=0.965).contains(&l), "{rgb:?} light: L {l}");
        }
    }

    #[test]
    fn the_frost_lifts_the_colour_and_stays_in_srgb() {
        // A muted slate blue: its chroma grows by the lift, in gamut (blue
        // holds chroma at a low lightness; a teal there is held by sRGB).
        let slate = [80_u8, 90, 110];
        let [r, g, b] = slate.map(|c| srgb_to_linear(f32::from(c) / 255.0));
        let (_, a0, b0) = oklab(r, g, b);
        let c0 = a0.hypot(b0);
        let px = frost_pixel(slate, DARK_BAND);
        assert!(fits(px));
        let (_, c) = oklch_of(px);
        assert!(c > c0 * 1.2, "chroma {c} from {c0}");
        // A saturated red ends at the cap or the gamut's edge, never over.
        let (_, c) = oklch_of(frost_pixel([230, 20, 30], DARK_BAND));
        assert!(c <= FROST_CHROMA_MAX + 0.002);
    }

    #[test]
    fn warm_hues_ramp_in_and_out() {
        let at = |deg: f32| warm_weight(deg.to_radians());
        assert_eq!(at(10.0), 0.0);
        assert_eq!(at(35.0), 0.5);
        assert_eq!(at(80.0), 1.0);
        assert_eq!(at(125.0), 0.5);
        assert_eq!(at(200.0), 0.0);
    }

    #[test]
    fn a_warm_tint_is_held_to_a_charcoal() {
        let orange = crate::theme::AccentSeed::from_color(Color::from_rgb8(230, 120, 20));
        let Oklch { c, .. } = tint_at(orange, TINT_DARK_L).into_oklch();
        assert!(c <= TINT_WARM_CHROMA + 0.003, "chroma {c}");
        let blue = crate::theme::AccentSeed::from_color(Color::from_rgb8(30, 60, 220));
        let Oklch { c, .. } = tint_at(blue, TINT_DARK_L).into_oklch();
        assert!(c > TINT_WARM_CHROMA, "a cool hue keeps its chroma ({c})");
    }

    #[test]
    fn the_veil_rises_only_where_the_text_needs_it() {
        let text = Color::from_rgb8(0x9B, 0xAA, 0xA7);
        let veil = Color::from_rgb8(0x16, 0x1F, 0x1E);
        // A dark frost: the base veil.
        assert_eq!(frost_veil_alpha(0.03, text, veil, 0.25), 0.25);
        // A bright one: enough veil that the text reads at 4.5:1.
        let a = frost_veil_alpha(0.2, text, veil, 0.25);
        assert!(a > 0.25 && a <= 0.85);
        let y_veil = crate::theme::relative_luminance(veil);
        let ground = 0.2 * (1.0 - a) + y_veil * a;
        let y_text = crate::theme::relative_luminance(text);
        assert!((y_text + 0.05) / (ground + 0.05) >= 4.49);
        // Light mode: dark text, a light veil, a dark worst pixel.
        let dark_text = Color::from_rgb8(0x50, 0x5a, 0x58);
        let light_veil = Color::from_rgb8(0xee, 0xf0, 0xee);
        let a = frost_veil_alpha(0.3, dark_text, light_veil, 0.30);
        assert!(a > 0.30, "{a}");
        assert_eq!(frost_veil_alpha(0.8, dark_text, light_veil, 0.30), 0.30);
    }
}
