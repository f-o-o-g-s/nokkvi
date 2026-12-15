//! The Now Playing card's Tinted ground (Over the Cover, style Card): the
//! playing cover's main colour, darkened (lightened in light mode), read once
//! per cover off the UI thread.
//!
//! Level-set from the 100 ms playback tick like the lyrics frost: idempotent,
//! one compare when the slot already holds this cover.

use std::time::{Duration, Instant};

use iced::{Color, Task, advanced::image::Id, color::Oklch, widget::image::Handle};
use nokkvi_data::types::player_settings::{CoverCardSurface, OverCoverStyle};

use crate::{
    Nokkvi,
    app_message::{ArtworkMessage, Message},
    state::CoverCardTint,
};

/// The longest side the cover is shrunk to before its colour is read: the
/// palette needs the cover's areas, not its detail.
const TINT_READ_SIDE: u32 = 400;

/// Oklch lightness of the Tinted ground in dark mode: dark enough for the
/// theme's light text at every hue.
const TINT_DARK_L: f32 = 0.27;
/// ... and in light mode, under the theme's dark text.
const TINT_LIGHT_L: f32 = 0.90;
/// The most chroma the ground keeps on orange and yellow hues: more turns
/// them rust and olive at those lightnesses (a warm charcoal instead).
const TINT_WARM_CHROMA: f32 = 0.045;

/// How long a new cover's colour takes to fade in over the Theme ground.
pub(crate) const GROUND_FADE: Duration = Duration::from_millis(200);

/// How far `hue` (Oklch, radians) sits in the warm range, 40-120 degrees,
/// with a 10 degree ramp at each end so two covers either side of an edge
/// do not land far apart: 0 outside, 1 inside.
fn warm_weight(hue: f32) -> f32 {
    let deg = hue.to_degrees().rem_euclid(360.0);
    let up = ((deg - 30.0) / 10.0).clamp(0.0, 1.0);
    let down = ((130.0 - deg) / 10.0).clamp(0.0, 1.0);
    up.min(down)
}

/// The cover's colour at Oklch lightness `l` for the ground, its chroma held
/// to [`TINT_WARM_CHROMA`] on warm hues.
fn tint_at(seed: crate::theme::AccentSeed, l: f32) -> Color {
    let Oklch { l, c, h, a } = seed.tone(l).into_oklch();
    let w = warm_weight(h);
    let c = c + (c.min(TINT_WARM_CHROMA) - c) * w;
    Color::from_oklch(Oklch { l, c, h, a })
}

/// Decode → shrink → read the main colour. Blocking; `tint: None` when the
/// bytes do not decode.
fn read_tint(owner: String, source_id: Id, bytes: &[u8]) -> CoverCardTint {
    let tint = image::load_from_memory(bytes).ok().and_then(|img| {
        let rgba = img.thumbnail(TINT_READ_SIDE, TINT_READ_SIDE).to_rgba8();
        crate::theme::palette_from_rgba(rgba.width(), rgba.height(), rgba.as_raw()).map(|palette| {
            let seed = palette.primary();
            (tint_at(seed, TINT_DARK_L), tint_at(seed, TINT_LIGHT_L))
        })
    });
    CoverCardTint {
        owner,
        source_id,
        tint,
        arrived: Instant::now(),
    }
}

impl Nokkvi {
    /// Whether the lifted player bar is drawn as the Now Playing card.
    pub(crate) fn cover_card_style(&self) -> bool {
        self.settings.player_bar_over_cover
            && self.settings.player_bar_over_cover_style == OverCoverStyle::Card
    }

    /// Start the card's tint job when the card is lifted on the Tinted
    /// surface and the slot holds another cover (or none).
    pub(crate) fn cover_card_tint_task(&mut self) -> Option<Task<Message>> {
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
            .cover_card_tint
            .as_ref()
            .is_some_and(|t| t.owner == owner && t.source_id == source_id)
        {
            return None;
        }
        let pending = (owner.clone(), source_id);
        if self.artwork.cover_card_tint_pending.as_ref() == Some(&pending) {
            return None;
        }
        let Handle::Bytes(_, bytes) = source else {
            return None;
        };
        let bytes = bytes.clone();
        self.artwork.cover_card_tint_pending = Some(pending);
        Some(Task::perform(
            async move {
                tokio::task::spawn_blocking(move || read_tint(owner, source_id, &bytes))
                    .await
                    .ok()
            },
            |tint| match tint {
                Some(tint) => Message::Artwork(ArtworkMessage::CoverCardTintReady(Box::new(tint))),
                None => Message::NoOp,
            },
        ))
    }

    /// Store a finished tint. One for a cover no longer playing is dropped
    /// unless it is the job the guard waits on (a slow job from a skipped
    /// track never overwrites a fresher slot). A sharper source for the cover
    /// already shown keeps its arrival, so the ground does not fade in again.
    pub(crate) fn handle_cover_card_tint_ready(&mut self, mut tint: CoverCardTint) {
        let pending = (tint.owner.clone(), tint.source_id);
        if self.artwork.cover_card_tint_pending.as_ref() == Some(&pending) {
            self.artwork.cover_card_tint_pending = None;
        } else if self.playing_cover().map(|c| c.owner) != Some(tint.owner.clone()) {
            return;
        }
        tint.arrived = match &self.artwork.cover_card_tint {
            Some(old) if old.owner == tint.owner => old.arrived,
            _ => Instant::now(),
        };
        self.artwork.cover_card_tint = Some(tint);
    }

    /// The card's tint for the cover playing now, if read.
    pub(crate) fn cover_card_tint(&self) -> Option<&CoverCardTint> {
        let owner = self.playing_cover()?.owner;
        self.artwork
            .cover_card_tint
            .as_ref()
            .filter(|t| t.owner == owner)
    }

    /// How far the playing cover's colour has faded in over the Theme
    /// ground, 0..=1.
    pub(crate) fn cover_card_ground_shown(&self, now: Instant) -> f32 {
        self.cover_card_tint().map_or(0.0, |t| {
            (now.saturating_duration_since(t.arrived).as_secs_f32() / GROUND_FADE.as_secs_f32())
                .clamp(0.0, 1.0)
        })
    }

    /// The card's ground is fading in (a frame demand while it does).
    pub(crate) fn cover_card_fading(&self, now: Instant) -> bool {
        self.cover_card_style()
            && self.layout.bar_lifted
            && self.settings.player_bar_card_surface == CoverCardSurface::Tinted
            && self.cover_card_tint().is_some_and(|t| t.tint.is_some())
            && self.cover_card_ground_shown(now) < 1.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
