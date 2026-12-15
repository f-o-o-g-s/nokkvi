//! The Now Playing card's ground (Over the Cover, style Card): the playing
//! cover blurred once per cover at a fixed heavy sigma (the Frosted surface,
//! cropped to the card at draw time), and the cover's main colour (the
//! Tinted surface, and the Frosted card's look while its blur is made).
//!
//! Level-set from the 100 ms playback tick like the lyrics frost: idempotent,
//! one compare when the slot already holds this cover.

use iced::{Task, advanced::image::Id, widget::image::Handle};
use nokkvi_data::types::player_settings::{CoverCardSurface, OverCoverStyle};

use crate::{
    Nokkvi,
    app_message::{ArtworkMessage, Message},
    state::CoverCardFrost,
};

/// The longest side the cover is shrunk to before the blur. The card draws a
/// crop of it stretched over a few hundred pixels, so detail past this is
/// blurred away anyway, and a small image blurs fast.
const CARD_FROST_SIDE: u32 = 400;

/// The blur at [`CARD_FROST_SIDE`]: heavier than the lyrics' Heavy (28 at
/// 800 px is 14 here), so the card reads as frosted glass, not a soft cover.
const CARD_FROST_SIGMA: f32 = 18.0;

/// Oklch lightness of the Tinted ground in dark mode: dark enough for the
/// theme's light text at every hue.
const TINT_DARK_L: f32 = 0.27;
/// ... and in light mode, under the theme's dark text.
const TINT_LIGHT_L: f32 = 0.90;

/// The share of the frost's height, from the bottom, whose lightness sets the
/// veil: about the band a card covers on a cover that fills its host.
const LOW_BAND: f32 = 0.35;

/// The mean lightness of `img`'s bottom `share` of rows: the cube root of the
/// mean relative luminance (close to Oklab's L), 0 black .. 1 white.
fn band_lightness(img: &image::RgbaImage, share: f32) -> f32 {
    let (w, h) = img.dimensions();
    let first = ((1.0 - share) * h as f32) as u32;
    let linear = |c: u8| {
        let c = f32::from(c) / 255.0;
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    let (mut sum, mut n) = (0.0_f32, 0_u32);
    for y in first.min(h)..h {
        for x in (0..w).step_by(4) {
            let [r, g, b, _] = img.get_pixel(x, y).0;
            sum += 0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b);
            n += 1;
        }
    }
    if n == 0 { 0.0 } else { (sum / n as f32).cbrt() }
}

/// Decode → shrink → read the main colour → blur. Blocking; `frost: None`
/// when the bytes do not decode.
fn make_frost(owner: String, source_id: Id, bytes: &[u8]) -> CoverCardFrost {
    let Ok(img) = image::load_from_memory(bytes) else {
        return CoverCardFrost {
            owner,
            source_id,
            frost: None,
            low_lightness: 0.0,
            tint: None,
        };
    };
    let small = img.thumbnail(CARD_FROST_SIDE, CARD_FROST_SIDE);
    let rgba = small.to_rgba8();
    let tint = crate::theme::palette_from_rgba(rgba.width(), rgba.height(), rgba.as_raw()).map(
        |palette| {
            let seed = palette.primary();
            (seed.tone(TINT_DARK_L), seed.tone(TINT_LIGHT_L))
        },
    );
    let blurred = small.fast_blur(CARD_FROST_SIGMA).to_rgba8();
    let (w, h) = blurred.dimensions();
    let low_lightness = band_lightness(&blurred, LOW_BAND);
    CoverCardFrost {
        owner,
        source_id,
        frost: Some((Handle::from_rgba(w, h, blurred.into_raw()), w, h)),
        low_lightness,
        tint,
    }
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
                tokio::task::spawn_blocking(move || make_frost(owner, source_id, &bytes))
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
    /// track never overwrites a fresher slot).
    pub(crate) fn handle_cover_card_frost_ready(&mut self, frost: CoverCardFrost) {
        let pending = (frost.owner.clone(), frost.source_id);
        if self.artwork.cover_card_frost_pending.as_ref() == Some(&pending) {
            self.artwork.cover_card_frost_pending = None;
        } else if self.playing_cover().map(|c| c.owner) != Some(frost.owner.clone()) {
            return;
        }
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
}
