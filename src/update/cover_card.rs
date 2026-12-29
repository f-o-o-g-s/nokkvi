//! What the Now Playing card (on a cover in Over the Cover's Card style, or in
//! a Now Playing Card pane) takes from the playing cover: Tinted's ground, its
//! main colour, darkened (lightened under dark text), and its two pictures, the
//! small sharp copy every surface draws and the whole cover blurred, Frosted's
//! ground.
//!
//! Both are level-set from the 100 ms playback tick like the dynamic accent,
//! and read the way the accent reads it: the cover's palette off the UI
//! thread through the shared `cover_job`, once per cover (a tint read from
//! either cached size settles it), and not at all where the accent has read
//! that cover already (its palette is the card's too).
//!
//! The pictures are made the same way, with one more step: the thumbnail's go
//! up first, and once the full-size cover is cached the small cover alone is
//! made again from it ([`frost_work`]). Both are made on every surface: the
//! frost is 2 ms of the job from a thumbnail and 5 from a 1000 px cover, once
//! per cover, and a pick of Frosted then shows it at once.

use std::time::{Duration, Instant};

use iced::{Color, Task, advanced::image::Id, color::Oklch, widget::image::Handle};
use nokkvi_data::types::player_settings::{CoverCardSurface, OverCoverStyle};

use crate::{
    Nokkvi,
    app_message::{ArtworkMessage, Message},
    state::{
        ACCENT_HOLD_TICKS, CoverCardFrost, CoverCardFrostRead, CoverCardFrostSource, CoverCardTint,
        FrostWork,
    },
    theme::CoverPalette,
    update::{
        bar_over_cover::CardSite,
        components::cover_job::{CoverJob, cover_job},
    },
    widgets::{
        cover_card::{CardCover, CardRoom, PaneForm, draws_small_cover},
        cover_frost::{self, CardPictures, CardShape},
    },
};

/// Oklch lightness of the Tinted ground under a theme's light text: dark
/// enough for it at every hue.
const TINT_DARK_L: f32 = 0.27;
/// ... and under dark text.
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

/// The card's two tones of a cover's palette, `(dark, light)`: the one for
/// light text and the one for dark ([`tone_under`]).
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
    Read(Id, Option<CoverJob<CoverPalette>>),
}

/// The colour the ground made from `cover` for text in `ink` is dimmed
/// toward (raised, under dark text): the Tinted ground's tone of that cover,
/// so a white cover's card keeps its hue where black would leave a grey slab.
/// Black (white) for a cover with no colour to read.
pub(crate) fn frost_toward(cover: &image::DynamicImage, ink: Color) -> Color {
    let thumb = cover.thumbnail(64, 64).to_rgba8();
    let palette = crate::theme::palette_from_rgba(thumb.width(), thumb.height(), thumb.as_raw());
    match palette.as_ref().map(tones) {
        Some(tones) => tone_under(ink, tones),
        None if cover_frost::ink_is_light(ink) => Color::BLACK,
        None => Color::WHITE,
    }
}

/// The one of a cover's two tones ([`tones`]) that text in `ink` reads on. It
/// goes by the text and never by the light / dark mode: six shipped themes
/// have no light colours, so their text is near white in light mode too.
pub(crate) fn tone_under(ink: Color, (dark, light): (Color, Color)) -> Color {
    if cover_frost::ink_is_light(ink) {
        dark
    } else {
        light
    }
}

/// What `best`, the playing cover's best cached source, still has to give
/// over what the slot `held` was made from.
fn frost_work(held: Option<&CoverCardFrost>, best: &CoverCardFrostSource) -> FrostWork {
    let Some((frost, held)) = held
        .and_then(|frost| Some((frost, frost.source.as_ref()?)))
        .filter(|(_, held)| held.owner == best.owner && held.ink == best.ink)
    else {
        return FrostWork::Both;
    };
    let new_cover = matches!((held.mini, best.mini), (Some(was), Some(now)) if was != now);
    let blurrier = held.large && !best.large;
    if new_cover || (held.shape != best.shape && !blurrier) {
        FrostWork::Both
    } else if held.id == best.id || blurrier {
        FrostWork::Nothing
    } else if best.large && !held.large && frost.pictures.is_some() {
        FrostWork::Tile
    } else {
        FrostWork::Both
    }
}

/// The slot once `read`, a finished job for the cover playing now in the text
/// colour and shape in force, lands on what it `held`, at `now`. A
/// new cover fades in over the one before it; another reading of the cover
/// on screen changes its pictures in place, keeps the ground it has where only
/// a sharper source came, and never puts a thumbnail back over the full-size
/// cover. A small cover made alone lands only where the slot still holds the
/// ground it was made to go with.
fn merge_frost(
    held: Option<CoverCardFrost>,
    read: CoverCardFrostRead,
    now: Instant,
) -> Option<CoverCardFrost> {
    let CoverCardFrostRead {
        source,
        ground,
        tile,
        work: made,
    } = read;
    match held {
        Some(held)
            if held
                .source
                .as_ref()
                .is_some_and(|s| s.owner == source.owner) =>
        {
            Some(match frost_work(Some(&held), &source) {
                FrostWork::Nothing => held,
                // The slot needs a ground this job did not make (another
                // shape or text colour, a changed cover): the next tick
                // asks for both.
                FrostWork::Both if made == FrostWork::Tile => held,
                work @ (FrostWork::Tile | FrostWork::Both) => {
                    let (had_ground, had_tile) = held
                        .pictures
                        .map_or((None, None), |p| (Some(p.ground), Some(p.tile)));
                    let ground = if work == FrostWork::Tile {
                        had_ground.or(ground)
                    } else {
                        ground.or(had_ground)
                    };
                    CoverCardFrost {
                        source: Some(source),
                        pictures: pictures(ground, tile.or(had_tile)),
                        ..held
                    }
                }
            })
        }
        // Another cover's slot: a small cover alone has no ground to come
        // in with, and stored with no pictures it would read as a cover
        // that did not decode.
        before if made == FrostWork::Tile => before,
        before => Some(CoverCardFrost {
            source: Some(source),
            pictures: pictures(ground, tile),
            under: before.and_then(|frost| frost.pictures),
            arrived: now,
        }),
    }
}

/// Make what `work` asks of `cover`, decoded from the job's start at
/// `started` (the log line is the job's whole cost).
fn make_frost(
    cover: &image::DynamicImage,
    shape: CardShape,
    ink: Color,
    work: FrostWork,
    started: Instant,
) -> (Option<Handle>, Handle) {
    let ground = (work != FrostWork::Tile)
        .then(|| cover_frost::ground(cover, shape, ink, frost_toward(cover, ink)));
    let tile = cover_frost::tile(cover, shape);
    tracing::debug!(
        width = cover.width(),
        height = cover.height(),
        ?work,
        ?shape,
        took = ?started.elapsed(),
        "Now Playing card: frosted a cover"
    );
    (ground, tile)
}

impl Nokkvi {
    /// Whether the lifted player bar is drawn as the Now Playing card.
    pub(crate) fn cover_card_style(&self) -> bool {
        self.settings.player_bar_over_cover
            && self.effective_over_cover_style() == OverCoverStyle::Card
    }

    /// Whether the card is what the player bar is right now: lifted in the
    /// Card style, on a cover (withheld by the layout editor too, so its
    /// ground is ready when it comes back), a pane's own panel, docked in the
    /// bar's place, or Theater Mode's. The card's ground is read and made only
    /// then.
    fn cover_card_in_use(&self) -> bool {
        match self.card_site() {
            Some(CardSite::Pane(_) | CardSite::Dock(_) | CardSite::Theater(_)) => true,
            Some(CardSite::Cover(_)) | None => {
                self.cover_card_style()
                    && self.layout.player_dock == crate::theme::PlayerDock::Lifted
            }
        }
    }

    /// The shape of the card: tall where its pane stacks it, a strip where it
    /// draws its three columns, lower ones for a short card
    /// ([`in_pane`](crate::widgets::cover_card::in_pane)), square where the
    /// card in its pane (inside the pane's margin: the ground is squeezed to
    /// the card) is about as tall as wide ([`CardShape::beside_in`]), else
    /// wide.
    fn cover_card_shape(&self) -> CardShape {
        match self.card_site().map(|site| site.room()) {
            Some(CardRoom::Pane { size, form }) => match form {
                PaneForm::Stacked => CardShape::Tall,
                PaneForm::Wide => CardShape::Strip,
                PaneForm::Short(_) => CardShape::Low,
                PaneForm::ShortWide => CardShape::LowStrip,
                PaneForm::Beside => CardShape::beside_in(size),
            },
            Some(CardRoom::Cover(_) | CardRoom::PlainCover(_)) | None => CardShape::Wide,
        }
    }

    /// Whether the card draws its small cover somewhere: that is then the
    /// playing cover on screen, whatever sits under the card. A card too
    /// narrow for it (under a 498 px cover) makes its pictures from the
    /// thumbnail: Frosted's ground is the same to a few levels, and the small
    /// cover is there at once when the card gets wider.
    pub(crate) fn card_small_cover_on_screen(&self) -> bool {
        self.cover_card_in_use()
            && self
                .card_site()
                .is_some_and(|site| draws_small_cover(site.room()))
    }

    /// The card's work for this tick: whatever it still needs of the playing
    /// cover, its colour on Tinted and its pictures on every surface.
    pub(crate) fn cover_card_ground_task(&mut self) -> Task<Message> {
        if !self.cover_card_in_use() {
            self.forget_another_songs_frost();
        }
        let work = [
            self.cover_card_tint_task(),
            self.cover_card_large_task(),
            self.cover_card_frost_task(),
        ];
        Task::batch(work.into_iter().flatten())
    }

    /// Ask for the playing cover at full size while the card draws its small
    /// cover and it is not cached: the card came up, moved to a pane that
    /// loads none, or grew wide enough for the small cover. Once per cover,
    /// and again only for a new thumbnail of it (the server's cover changed).
    pub(crate) fn cover_card_large_task(&mut self) -> Option<Task<Message>> {
        if !self.card_small_cover_on_screen() {
            return None;
        }
        let cover = self.playing_cover()?;
        let ask = (cover.owner, cover.mini.map(Handle::id));
        if cover.large.is_some() || self.artwork.cover_card_large_asked.as_ref() == Some(&ask) {
            return None;
        }
        self.artwork.cover_card_large_asked = Some(ask);
        match self.active_playback.radio_station() {
            Some(station) => {
                let station = station.id.clone();
                Some(self.handle_load_radio_large(station))
            }
            None => self.theater_large_art_task(),
        }
    }

    /// Settle the card's pictures for the playing cover while it is in use
    /// (lifted, or in a pane), on every surface and at any width: nothing while the slot, or the job on its way,
    /// has what the best cached source gives ([`frost_work`]).
    pub(crate) fn cover_card_frost_task(&mut self) -> Option<Task<Message>> {
        if !self.cover_card_in_use() {
            return None;
        }
        self.drop_a_stale_frost();
        let cover = self.playing_cover()?;
        let handle = cover.large.or(cover.mini)?;
        let source = CoverCardFrostSource {
            id: handle.id(),
            large: cover.large.is_some(),
            mini: cover.mini.map(Handle::id),
            ink: crate::theme::fg0(),
            shape: self.cover_card_shape(),
            owner: cover.owner,
        };
        if self
            .artwork
            .cover_card_frost_pending
            .as_ref()
            .is_some_and(|(pending, _)| *pending == source)
        {
            return None;
        }
        let work = frost_work(self.artwork.cover_card_frost.as_ref(), &source);
        if work == FrostWork::Nothing {
            return None;
        }
        let (ink, shape) = (source.ink, source.shape);
        let job = cover_job(
            handle,
            move |bytes| {
                let started = Instant::now();
                let cover = image::load_from_memory(bytes).ok()?;
                Some(make_frost(&cover, shape, ink, work, started))
            },
            move |width, height, pixels| {
                let started = Instant::now();
                let cover = image::RgbaImage::from_raw(width, height, pixels.to_vec())?;
                Some(make_frost(&cover.into(), shape, ink, work, started))
            },
        );
        let Some(job) = job else {
            // Nothing to decode: no picture, and no read again. Landed as
            // both pictures failing, whatever was owed.
            self.handle_cover_card_frost_ready(CoverCardFrostRead {
                source,
                ground: None,
                tile: None,
                work: FrostWork::Both,
            });
            return None;
        };
        self.artwork.cover_card_frost_pending = Some((source.clone(), work));
        Some(Task::perform(
            async move { tokio::task::spawn_blocking(job).await.ok().flatten() },
            move |made| {
                let (ground, tile) = made.map_or((None, None), |(g, t)| (g, Some(t)));
                Message::Artwork(ArtworkMessage::CoverCardFrostReady(Box::new(
                    CoverCardFrostRead {
                        source,
                        ground,
                        tile,
                        work,
                    },
                )))
            },
        ))
    }

    /// Whether the slot holds another cover than the playing one.
    fn frost_is_another_covers(&self) -> bool {
        let source = self
            .artwork
            .cover_card_frost
            .as_ref()
            .and_then(|frost| frost.source.as_ref());
        source.is_some_and(|source| {
            self.playing_cover()
                .is_none_or(|cover| cover.owner != source.owner)
        })
    }

    /// Let the last cover's pictures go once the playing one has none for
    /// [`ACCENT_HOLD_TICKS`]: a cover takes a moment to arrive, but a song
    /// without one must not keep the last song's. They fade out to the glyph
    /// that stands in for them.
    fn drop_a_stale_frost(&mut self) {
        if !self.frost_is_another_covers() {
            self.artwork.cover_card_frost_stale = 0;
            return;
        }
        let ticks = self.artwork.cover_card_frost_stale.saturating_add(1);
        if ticks <= ACCENT_HOLD_TICKS {
            self.artwork.cover_card_frost_stale = ticks;
            return;
        }
        self.artwork.cover_card_frost_stale = 0;
        if let Some(frost) = &mut self.artwork.cover_card_frost {
            *frost = CoverCardFrost {
                source: None,
                under: frost.pictures.take(),
                pictures: None,
                arrived: Instant::now(),
            };
        }
    }

    /// Drop the slot at a song change while no card is in use, which makes no
    /// pictures for the new song: the card coming back (the bar lifted again)
    /// would show the old song's beside the new title until its own was made.
    fn forget_another_songs_frost(&mut self) {
        if self.frost_is_another_covers() {
            self.artwork.cover_card_frost = None;
            self.artwork.cover_card_frost_stale = 0;
        }
    }

    /// Store a finished read of the pictures. It clears the guard when it is the job
    /// the guard waits on, and lands only for the cover playing now, the text
    /// colour in force and the card's shape ([`merge_frost`]).
    pub(crate) fn handle_cover_card_frost_ready(&mut self, read: CoverCardFrostRead) {
        let job = (read.source.clone(), read.work);
        if self.artwork.cover_card_frost_pending.as_ref() == Some(&job) {
            self.artwork.cover_card_frost_pending = None;
        }
        if self.playing_cover().map(|c| c.owner).as_ref() != Some(&read.source.owner)
            || read.source.ink != crate::theme::fg0()
            || read.source.shape != self.cover_card_shape()
        {
            return;
        }
        let held = self.artwork.cover_card_frost.take();
        self.artwork.cover_card_frost = merge_frost(held, read, Instant::now());
    }

    /// The playing cover as the card draws it at `now`, small and as
    /// Frosted's ground: the slot's, fading in over the one before it.
    pub(crate) fn cover_card_cover(&self, now: Instant) -> CardCover {
        let station = self.active_playback.is_radio();
        let Some(frost) = &self.artwork.cover_card_frost else {
            return CardCover {
                under: None,
                over: None,
                shown: 1.0,
                station,
            };
        };
        let shown = fade_in(frost.arrived, now);
        CardCover {
            under: frost.under.clone().filter(|_| shown < 1.0),
            over: frost.pictures.clone(),
            shown,
            station,
        }
    }

    /// Settle the card's tint for the playing cover while a Tinted card is
    /// in use (lifted, or in a pane): nothing while the slot (or the job on
    /// its way) holds this cover from either cached size, the accent's
    /// palette where it read this cover, else a read of the mini (which
    /// decodes fastest; either size carries the same colour).
    pub(crate) fn cover_card_tint_task(&mut self) -> Option<Task<Message>> {
        if !self.cover_card_in_use() {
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
        self.cover_card_tint()
            .map_or(0.0, |t| fade_in(t.arrived, now))
    }

    /// The card's tint or its cover is fading in (a frame demand while it
    /// does).
    pub(crate) fn cover_card_fading(&self, now: Instant) -> bool {
        if !self.cover_card_in_use() {
            return false;
        }
        let frost = self.artwork.cover_card_frost.as_ref();
        let cover = frost.is_some_and(|frost| fade_in(frost.arrived, now) < 1.0);
        let tint = self.settings.player_bar_card_surface == CoverCardSurface::Tinted
            && self.cover_card_tint().is_some_and(|t| t.tint.is_some())
            && self.cover_card_ground_shown(now) < 1.0;
        cover || tint
    }
}

/// How far a cover that arrived at `arrived` has faded in, 0..=1.
fn fade_in(arrived: Instant, now: Instant) -> f32 {
    (now.saturating_duration_since(arrived).as_secs_f32() / GROUND_FADE.as_secs_f32())
        .clamp(0.0, 1.0)
}

/// Both pictures, or none.
fn pictures(ground: Option<Handle>, tile: Option<Handle>) -> Option<CardPictures> {
    Some(CardPictures {
        ground: ground?,
        tile: tile?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Title and small text read on the Tinted ground in every shipped
    /// palette, whatever its light mode is made of.
    #[test]
    fn the_text_reads_on_a_tinted_card_in_every_palette() {
        let covers = [(200, 40, 40), (40, 90, 200), (60, 160, 70), (128, 128, 128)];
        let mut bad = Vec::new();
        for (name, mode, theme) in crate::theme::tests::all_builtin_palettes() {
            let worst = |ink| {
                covers
                    .iter()
                    .map(|(r, g, b)| {
                        let seed =
                            crate::theme::AccentSeed::from_color(Color::from_rgb8(*r, *g, *b));
                        let tones = (tint_at(seed, TINT_DARK_L), tint_at(seed, TINT_LIGHT_L));
                        cover_frost::small_text_contrast(tone_under(theme.fg0, tones), ink)
                    })
                    .fold(f32::MAX, f32::min)
            };
            let (title, small) = (worst(theme.fg0), worst(theme.fg2));
            // everforest/light's own text is that pale on any light ground.
            if title < 4.0 || small < 2.9 {
                bad.push(format!("{name}/{mode}: title {title:.2}, small {small:.2}"));
            }
        }
        assert!(bad.is_empty(), "{}:\n{}", bad.len(), bad.join("\n"));
    }

    fn picture() -> Handle {
        Handle::from_rgba(1, 1, vec![0, 0, 0, 255])
    }

    /// A read of `owner`'s cover from `read` (its thumbnail `mini`, or the
    /// full-size cover where `large`), cut for `shape`.
    fn source(
        owner: &str,
        read: &Handle,
        large: bool,
        mini: &Handle,
        shape: CardShape,
    ) -> CoverCardFrostSource {
        CoverCardFrostSource {
            owner: owner.to_owned(),
            id: read.id(),
            large,
            mini: Some(mini.id()),
            ink: Color::WHITE,
            shape,
        }
    }

    fn slot(source: CoverCardFrostSource, arrived: Instant) -> CoverCardFrost {
        CoverCardFrost {
            source: Some(source),
            pictures: pictures(Some(picture()), Some(picture())),
            under: pictures(Some(picture()), Some(picture())),
            arrived,
        }
    }

    fn read(source: CoverCardFrostSource, work: FrostWork) -> CoverCardFrostRead {
        CoverCardFrostRead {
            source,
            ground: (work != FrostWork::Tile).then(picture),
            tile: Some(picture()),
            work,
        }
    }

    /// The pictures' ids: the handles say which job made them.
    fn ids(pictures: Option<&CardPictures>) -> Option<(Id, Id)> {
        pictures.map(|p| (p.ground.id(), p.tile.id()))
    }

    #[test]
    fn a_new_cover_fades_in_over_the_one_before_it() {
        let (then, now) = (Instant::now(), Instant::now() + Duration::from_secs(5));
        let (a, b) = (picture(), picture());
        let held = slot(source("a", &a, false, &a, CardShape::Wide), then);
        let shown = ids(held.pictures.as_ref());
        let next = read(source("b", &b, false, &b, CardShape::Wide), FrostWork::Both);
        let made = (
            next.ground.as_ref().map(Handle::id),
            next.tile.as_ref().map(Handle::id),
        );
        let merged = merge_frost(Some(held), next, now).expect("the new cover");
        assert_eq!(merged.source.map(|s| s.owner).as_deref(), Some("b"));
        assert_eq!(ids(merged.under.as_ref()), shown);
        assert_eq!(
            ids(merged.pictures.as_ref()),
            made.0.zip(made.1),
            "the job's own pictures"
        );
        assert_eq!(merged.arrived, now);
        // A cover that did not decode lands as no pictures, over the last.
        let held = slot(source("a", &a, false, &a, CardShape::Wide), then);
        let failed = CoverCardFrostRead {
            ground: None,
            tile: None,
            ..read(source("b", &b, false, &b, CardShape::Wide), FrostWork::Both)
        };
        let merged = merge_frost(Some(held), failed, now).expect("the failed cover");
        assert!(merged.pictures.is_none() && merged.under.is_some());
    }

    #[test]
    fn a_small_cover_made_alone_needs_its_covers_ground() {
        let (a, b) = (picture(), picture());
        let then = Instant::now();
        let held = slot(source("a", &a, false, &a, CardShape::Wide), then);
        let shown = ids(held.pictures.as_ref());
        let late = read(source("b", &b, true, &b, CardShape::Wide), FrostWork::Tile);
        let merged = merge_frost(Some(held), late, then).expect("the slot as it was");
        assert_eq!(merged.source.map(|s| s.owner).as_deref(), Some("a"));
        assert_eq!(ids(merged.pictures.as_ref()), shown);
        let late = read(source("b", &b, true, &b, CardShape::Wide), FrostWork::Tile);
        assert!(merge_frost(None, late, then).is_none());
    }

    #[test]
    fn a_sharper_small_cover_keeps_the_thumbnails_ground() {
        let (mini, large) = (picture(), picture());
        let then = Instant::now();
        let held = slot(source("a", &mini, false, &mini, CardShape::Wide), then);
        let ground = held.pictures.as_ref().map(|p| p.ground.id());
        let under = ids(held.under.as_ref());
        let sharp = read(
            source("a", &large, true, &mini, CardShape::Wide),
            FrostWork::Tile,
        );
        let tile = sharp.tile.as_ref().map(Handle::id);
        let merged =
            merge_frost(Some(held), sharp, then + Duration::from_secs(5)).expect("the same cover");
        assert_eq!(ids(merged.pictures.as_ref()), ground.zip(tile));
        assert_eq!(merged.source.map(|s| s.large), Some(true));
        assert_eq!((merged.arrived, ids(merged.under.as_ref())), (then, under));
    }

    #[test]
    fn the_slot_stays_where_a_job_made_less_than_it_owes() {
        let (mini, large) = (picture(), picture());
        let then = Instant::now();
        // Another shape is owed both pictures: a small cover alone leaves
        // the slot as it was, and the next tick asks for both.
        let held = slot(source("a", &mini, false, &mini, CardShape::Wide), then);
        let shown = ids(held.pictures.as_ref());
        let square = read(
            source("a", &large, true, &mini, CardShape::Square),
            FrostWork::Tile,
        );
        let merged = merge_frost(Some(held), square, then).expect("the slot");
        assert_eq!(ids(merged.pictures.as_ref()), shown);
        assert_eq!(merged.source.map(|s| s.shape), Some(CardShape::Wide));
        // Never a thumbnail's pictures over the full-size cover's.
        let held = slot(source("a", &large, true, &mini, CardShape::Wide), then);
        let shown = ids(held.pictures.as_ref());
        let blurrier = read(
            source("a", &mini, false, &mini, CardShape::Wide),
            FrostWork::Both,
        );
        let merged = merge_frost(Some(held), blurrier, then).expect("the slot");
        assert_eq!(ids(merged.pictures.as_ref()), shown);
        assert_eq!(merged.source.map(|s| s.large), Some(true));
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
}
