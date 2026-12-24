//! The visualizer inside the card (Placement `now_playing_card`). Scope and
//! MilkDrop fill the card's own cover. Bars and Lines stand on an edge:
//! over the card's own cover where that sits above the controls, else behind
//! the controls, dimmed to what the small text stays legible over.
//!
//! Both are fitted to the card's own body, so a pane of any size takes them:
//! the band is a share of the cover it stands on, or of the card.

use super::*;
use crate::widgets::visualizer::{VisualizationMode, Visualizer};

/// What the card draws of the visualizer (`Nokkvi::card_visualizer`).
#[derive(Clone)]
pub(crate) struct CardVisualizer {
    pub viz: Visualizer,
    /// Bars and Lines stand on an edge and go to either [`Spot`]; Scope and
    /// MilkDrop fill a picture, so they only ever go on the card's cover.
    pub mode: VisualizationMode,
    /// The Card Visualizer Height setting.
    pub height_percent: f32,
    /// Draw Over the Card's Cover, for a card whose cover sits above the
    /// controls.
    pub over_cover: bool,
    /// Every colour the bars, the line and the peaks take
    /// (`widgets::visualizer::drawn_shades`).
    pub colors: Vec<Color>,
    /// How many times its own size the card is drawn (`widgets::scaled`).
    pub scale: f32,
    /// How far a card that slides over a cover has come in, 0..=1. The
    /// finished picture is put at the top left of what the clip leaves of its
    /// canvas, so on a card leaving through the top the bars would stand
    /// still, cut at the bottom: it fades with the slide instead. MilkDrop
    /// takes no strength and slides along.
    pub shown: f32,
}

/// Where in the card the visualizer is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Spot {
    /// On the card's own cover, at full strength.
    OverCover,
    /// Between the ground and the cover and controls.
    Behind,
}

impl CardVisualizer {
    /// `None` for a Scope or MilkDrop in a card with no room for its cover:
    /// `Nokkvi::visualizer_slots` sends them over the big cover then.
    pub(super) fn spot(&self, tile: Option<Tile>) -> Option<Spot> {
        if self.mode.fills_panel() {
            return tile.map(|_| Spot::OverCover);
        }
        Some(if self.over_cover && tile.is_some_and(|tile| tile.above) {
            Spot::OverCover
        } else {
            Spot::Behind
        })
    }

    /// The layer over a cover `side` px square.
    pub(super) fn over<'a>(&self, side: f32, radius: f32) -> Element<'a, PlayerBarMessage> {
        if self.mode.fills_panel() {
            return self.picture(side, radius);
        }
        self.band(Spot::OverCover, Size::new(side, side), radius, self.shown)
    }

    /// How far in from the edges of a cover with corners of `radius` a
    /// picture stands. MilkDrop is opaque and takes the whole cover, corners
    /// cut to its own (a frame of a light cover showed round it); the Scope
    /// is drawn on the cover, inside the rim and just far enough in that a
    /// square canvas keeps within round corners.
    pub(super) fn picture_inset(&self, radius: f32) -> f32 {
        if self.mode == VisualizationMode::Milkdrop {
            0.0
        } else {
            RIM.max(radius * (1.0 - std::f32::consts::FRAC_1_SQRT_2))
        }
    }

    /// Scope or MilkDrop on a cover `side` px square.
    fn picture<'a>(&self, side: f32, radius: f32) -> Element<'a, PlayerBarMessage> {
        let inset = self.picture_inset(radius);
        let canvas = (side - 2.0 * inset).max(0.0);
        let viz = self
            .viz
            .clone()
            .mode(self.mode)
            .window_height(canvas * self.scale)
            .width(canvas * self.scale)
            .drawn_at(self.scale)
            .rounded(radius * self.scale)
            .strength(self.shown);
        let viz = if self.is_miniature(canvas) {
            viz.miniature()
        } else {
            viz
        };
        container(viz.view())
            .padding(inset)
            .width(Length::Fixed(side))
            .height(Length::Fixed(side))
            .boxed()
    }

    /// Whether a canvas `side` px square, in the card's own px, is drawn too
    /// small for the Scope's figures.
    pub(super) fn is_miniature(&self, side: f32) -> bool {
        side * self.scale < MINIATURE
    }

    /// The layer behind the controls of a card `size` big.
    pub(super) fn behind<'a>(
        &self,
        size: Size,
        radius: f32,
        ground: CardGround,
        small: Color,
    ) -> Element<'a, PlayerBarMessage> {
        let share = legible_share(ground, &self.colors, small);
        self.band(Spot::Behind, size, radius, share * self.shown)
    }

    /// The visualizer as it goes on a `size` box, `width` px of it wide.
    /// Behind text it is a plain one: the effects that add light over the
    /// bars know nothing of the share the text needs.
    pub(super) fn sized(&self, spot: Spot, size: Size, width: f32, strength: f32) -> Visualizer {
        let viz = match spot {
            Spot::OverCover => self.viz.clone(),
            Spot::Behind => self.viz.clone().plain(),
        };
        viz.mode(self.mode)
            .window_height(size.height * self.scale)
            .width(width * self.scale)
            .drawn_at(self.scale)
            .strength(strength)
    }

    /// The visualizer standing on the bottom edge of a `size` box, inside its
    /// rim and clear of its round corners.
    fn band<'a>(
        &self,
        spot: Spot,
        size: Size,
        radius: f32,
        strength: f32,
    ) -> Element<'a, PlayerBarMessage> {
        let inset = radius.max(RIM);
        let width = (size.width - 2.0 * inset).max(0.0);
        let room = (size.height - 2.0 * RIM).max(0.0);
        let band = room * self.height_percent.clamp(0.0, 1.0);
        let viz = self.sized(spot, size, width, strength);
        // The Horizon's far rows crest above the band (over the cover only).
        let headroom = viz.horizon_headroom(band).min(room - band);
        container(
            container(viz.headroom(headroom).view())
                .width(Length::Fixed(width))
                .height(Length::Fixed(band + headroom)),
        )
        .padding(iced::Padding::default().horizontal(inset).bottom(RIM))
        .width(Length::Fixed(size.width))
        .height(Length::Fixed(size.height))
        .align_y(Alignment::End)
        .boxed()
    }
}

/// The rim's width, which the visualizer stays inside.
const RIM: f32 = 1.0;

/// The side, in the px it is drawn at, under which the Scope on the card's
/// cover is its ring alone. The Tunnel's lines and the Echo keep their width
/// in pixels, so on a cover this small they run together: at 224 px, with
/// both turned up, they burnt its middle to a white disc. A wide pane's cover
/// is 280 px at most and has room for them.
const MINIATURE: f32 = 240.0;

/// The contrast the small text keeps over a Tinted or Theme card's bars: as
/// over Frosted's picture.
const OVER_BARS: f32 = cover_frost::SMALL_TEXT_CONTRAST;
/// ... and over a Frosted card's, whose ground may already be as bright as
/// the small text allows: bars held to that would not show at all there.
const OVER_FROSTED_BARS: f32 = 3.0;
/// The least of themselves the bars keep, on a palette whose small text has
/// no contrast to spare.
pub(super) const LEAST_SHARE: f32 = 0.10;
/// The most of themselves they keep: text can pass its contrast over bars
/// this strong and still be work to read across their edges.
pub(super) const MOST_SHARE: f32 = 0.40;
/// The steps the share is looked for in.
const SHARE_STEP: f32 = 0.025;

/// The most of themselves bars in `colors` may be drawn at behind text in
/// `small`, on `ground`: up to the first strength at which one of them would
/// take the text under its contrast, and never past [`MOST_SHARE`].
pub(super) fn legible_share(ground: CardGround, colors: &[Color], small: Color) -> f32 {
    let (ground, floor) = match ground {
        CardGround::Tinted { color, .. } => (color, OVER_BARS),
        CardGround::Theme => (theme::bg1(), OVER_BARS),
        CardGround::Frosted => (cover_frost::brightest_ground(small), OVER_FROSTED_BARS),
    };
    let reads = |share: f32| {
        colors.iter().all(|bar| {
            let mix = |g: f32, b: f32| g + (b - g) * share;
            let under = Color::from_rgb(
                mix(ground.r, bar.r),
                mix(ground.g, bar.g),
                mix(ground.b, bar.b),
            );
            cover_frost::small_text_contrast(under, small) >= floor
        })
    };
    let steps = (MOST_SHARE / SHARE_STEP).round() as u16;
    let kept = (1..=steps)
        .map(|step| f32::from(step) * SHARE_STEP)
        .take_while(|share| reads(*share))
        .last()
        .unwrap_or(0.0);
    kept.max(LEAST_SHARE)
}
