//! The Now Playing card's Tinted ground (Over the Cover, style Card): the
//! playing cover's main colour, darkened (lightened in light mode).
//!
//! Level-set from the 100 ms playback tick like the dynamic accent, and read
//! the way the accent reads it: the cover's palette off the UI thread through
//! the shared `cover_job`, once per cover (a tint read from either cached
//! size settles it), and not at all where the accent has read that cover
//! already (its palette is the card's too).

use std::time::{Duration, Instant};

use iced::{Color, Task, advanced::image::Id, color::Oklch, widget::image::Handle};
use nokkvi_data::types::player_settings::{CoverCardSurface, OverCoverStyle};

use crate::{
    Nokkvi,
    app_message::{ArtworkMessage, Message},
    state::CoverCardTint,
    theme::CoverPalette,
    update::components::cover_job::cover_job,
};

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

/// The card's two tones of a cover's palette: `(dark mode, light mode)`.
fn tones(palette: &CoverPalette) -> (Color, Color) {
    let seed = palette.primary();
    (tint_at(seed, TINT_DARK_L), tint_at(seed, TINT_LIGHT_L))
}

/// What one tick decided for the card's tint, worked out while the artwork
/// caches are borrowed.
enum TintStep {
    /// The slot, or the job on its way, holds this cover already.
    Keep,
    /// The accent's palette for this cover, read from a cached handle.
    FromAccent(Id, Option<CoverPalette>),
    /// Read this handle; `None` when it holds no pixels (a path handle).
    Read(
        Id,
        Option<crate::update::components::cover_job::CoverJob<CoverPalette>>,
    ),
}

impl Nokkvi {
    /// Whether the lifted player bar is drawn as the Now Playing card.
    pub(crate) fn cover_card_style(&self) -> bool {
        self.settings.player_bar_over_cover
            && self.settings.player_bar_over_cover_style == OverCoverStyle::Card
    }

    /// Settle the card's tint for the playing cover when the card is lifted
    /// on the Tinted surface: nothing while the slot (or the job on its
    /// way) holds this cover from either cached size, the accent's palette
    /// where it read this cover, else a read of the mini (which decodes
    /// fastest; either size carries the same colour).
    pub(crate) fn cover_card_tint_task(&mut self) -> Option<Task<Message>> {
        if !self.cover_card_style() || !self.layout.bar_lifted {
            return None;
        }
        match self.settings.player_bar_card_surface {
            CoverCardSurface::Tinted => {}
            CoverCardSurface::Frosted | CoverCardSurface::Theme => return None,
        }
        let cover = self.playing_cover()?;
        let preferred = cover.mini.or(cover.large)?;
        let ids = [cover.mini.map(Handle::id), cover.large.map(Handle::id)];
        let cached = |id: &Id| ids.contains(&Some(*id));
        let held = |slot: Option<(&String, &Id)>| {
            slot.is_some_and(|(owner, id)| *owner == cover.owner && cached(id))
        };
        let step = if held(
            self.artwork
                .cover_card_tint
                .as_ref()
                .map(|t| (&t.owner, &t.source_id)),
        ) || held(
            self.artwork
                .cover_card_tint_pending
                .as_ref()
                .map(|(o, id)| (o, id)),
        ) {
            TintStep::Keep
        } else if let Some((source, palette)) = self.dynamic_accent.seeds.peek(&cover.owner)
            && cached(source)
        {
            TintStep::FromAccent(*source, palette.clone())
        } else {
            TintStep::Read(
                preferred.id(),
                cover_job(
                    preferred,
                    crate::theme::palette_from_encoded,
                    crate::theme::palette_from_rgba,
                ),
            )
        };
        let owner = cover.owner;
        match step {
            TintStep::Keep => None,
            TintStep::FromAccent(source_id, palette) => {
                self.store_cover_card_tint(CoverCardTint {
                    owner,
                    source_id,
                    tint: palette.as_ref().map(tones),
                    arrived: Instant::now(),
                });
                None
            }
            // Nothing to decode: the Theme ground, and no read again.
            TintStep::Read(source_id, None) => {
                self.store_cover_card_tint(CoverCardTint {
                    owner,
                    source_id,
                    tint: None,
                    arrived: Instant::now(),
                });
                None
            }
            TintStep::Read(source_id, Some(job)) => {
                self.artwork.cover_card_tint_pending = Some((owner.clone(), source_id));
                Some(Task::perform(
                    async move { tokio::task::spawn_blocking(job).await.ok().flatten() },
                    move |palette| {
                        Message::Artwork(ArtworkMessage::CoverCardTintReady(Box::new(
                            CoverCardTint {
                                owner: owner.clone(),
                                source_id,
                                tint: palette.as_ref().map(tones),
                                arrived: Instant::now(),
                            },
                        )))
                    },
                ))
            }
        }
    }

    /// Store a finished read. It clears the guard when it is the job the
    /// guard waits on, and lands only for the cover playing now: a read for
    /// a song skipped past (or skipped back from) never takes the slot from
    /// the playing one's, whose own read the next tick starts if it needs
    /// one. A failed read lands as no tint (the Theme ground).
    pub(crate) fn handle_cover_card_tint_ready(&mut self, tint: CoverCardTint) {
        let pending = (tint.owner.clone(), tint.source_id);
        if self.artwork.cover_card_tint_pending.as_ref() == Some(&pending) {
            self.artwork.cover_card_tint_pending = None;
        }
        if self.playing_cover().map(|c| c.owner) != Some(tint.owner.clone()) {
            return;
        }
        self.store_cover_card_tint(tint);
    }

    /// Put `tint` in the slot. Another reading of the cover already shown
    /// keeps its arrival, so the ground does not fade in again.
    fn store_cover_card_tint(&mut self, mut tint: CoverCardTint) {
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
        if !self.cover_card_style() || !self.layout.bar_lifted {
            return false;
        }
        match self.settings.player_bar_card_surface {
            CoverCardSurface::Tinted => {
                self.cover_card_tint().is_some_and(|t| t.tint.is_some())
                    && self.cover_card_ground_shown(now) < 1.0
            }
            CoverCardSurface::Frosted | CoverCardSurface::Theme => false,
        }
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
