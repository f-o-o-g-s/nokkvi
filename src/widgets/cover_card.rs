//! The Now Playing card: Over the Cover's Card style (ui-cover-card.md).
//!
//! A floating panel inset over the playing cover, holding the song, the seek
//! bar with its times, the transport and the volume. It is built from the
//! player bar's own view data and sends the bar's messages, so every press
//! goes through the bar's handlers. Where it goes and when it shows is the
//! lifted bar's (`update/bar_over_cover.rs`); this file only draws it.
//!
//! Three grounds ([`CardGround`]): a shade of the cover's main colour
//! (Tinted: dark in dark mode, light in light mode), the whole cover blurred
//! (Frosted, with a small sharp cover beside the rows) and the theme's raised
//! surface (Theme). The ground is what keeps the text legible: it keeps the
//! theme's colours on Tinted and Theme, and takes the theme's main text
//! colour alone on a picture ([`Ink`]).
//!
//! Edges: the buttons sit [`BUTTON_INSET`] px inside the text's inset, so
//! their glyphs (centred in a wider button) line up with the title, the
//! times and the volume slider on one left and one right edge.

use iced::{
    Alignment, Border, Color, Element, Length, Point, Rectangle, Shadow, Size, Theme, Vector,
    Widget as _,
    font::Weight,
    widget::{Space, Stack, button, column, container, image, mouse_area, row, text},
};
pub(crate) use nokkvi_data::types::player_settings::{CoverCardPosition, CoverCardSurface};

use super::player_bar::{PlayerBarMessage, PlayerBarViewData, fixed_centered, svg_icon};
use crate::{
    app_message::{ContextMenuId, OpenMenu},
    theme,
    widgets::{
        self,
        context_menu::StripContextEntry,
        cover_frost::{self, CardPictures},
        hover_overlay::HoverOverlay,
        text_measure::{TextFace, text_width},
    },
};

/// The widest the card is drawn, whatever the cover's width.
const CARD_MAX_WIDTH: f32 = 520.0;
/// ... and the widest on Frosted, which has the small cover beside the rows.
const FROSTED_MAX_WIDTH: f32 = 616.0;
/// Under this cover width the card drops the album and keeps the volume's
/// icon alone (the wheel anywhere on the card still sets the volume).
const COMPACT_COVER_WIDTH: f32 = 440.0;
/// Under this cover width the card's padding tightens.
const TIGHT_COVER_WIDTH: f32 = 400.0;
/// Under this cover width shuffle and repeat leave the transport row for the
/// ellipsis menu: the row keeps the transport centred with the volume icon
/// beside it, and the title its room.
const NARROW_COVER_WIDTH: f32 = 360.0;

const SEEK_ROW: f32 = 20.0;

/// The seek row's elapsed and remaining times.
const TIME_SIZE: f32 = 11.5;
const SUBTITLE_SIZE: f32 = 13.0;
/// Heart, kebab, shuffle and repeat.
const SMALL_BUTTON: f32 = 28.0;
const SMALL_ICON: f32 = 16.0;
const SKIP_ICON: f32 = 20.0;
const PLAY_ICON: f32 = 22.0;
const VOLUME_LENGTH: f32 = 88.0;
/// ... and on Frosted, whose rows share the card with the small cover.
const FROSTED_VOLUME_LENGTH: f32 = 70.0;
/// Between the volume's icon and its slider.
const VOLUME_GAP: f32 = 2.0;
/// Between the transport's buttons, and between shuffle and repeat.
const TRANSPORT_GAP: f32 = 8.0;
const MODES_GAP: f32 = 4.0;
/// The least clear space on Frosted between the transport and the buttons at
/// either side of it: with less, repeat read as one more transport button.
const SIDE_CLEAR: f32 = 12.0;
/// Between the rows on the full Frosted card: they spread over the height of
/// the small cover beside them.
const FROSTED_ROW_GAP: f32 = 15.0;
/// Between the rows' text and the small cover.
const TILE_GAP: f32 = 18.0;
/// The kebab's button width (see `song_row`).
const KEBAB_WIDTH: f32 = 18.0;
/// How much closer to the card's edge a button sits than the text: a 16 px
/// glyph centred in a 28 px button starts 6 px inside it.
const BUTTON_INSET: f32 = (SMALL_BUTTON - SMALL_ICON) / 2.0;

/// The card's rows and buttons over a cover of one width.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Metrics {
    song_row: f32,
    transport_row: f32,
    row_gap: f32,
    /// The title's size: a step over the queue rows beside the cover, so
    /// the card reads as the song, not one more row.
    title: f32,
    play: f32,
    skip: f32,
}

impl Metrics {
    /// The full card, or in a compact room ([`CardRoom::compact`]) a shorter
    /// one: it covers a third of a small cover instead of two fifths. A flat
    /// play button is a step smaller than a round one, whose corners it
    /// fills.
    fn for_room(room: CardRoom) -> Self {
        if room.compact() {
            Self::compact()
        } else {
            Self {
                play: if theme::is_rounded_for_player() {
                    Self::FULL.play
                } else {
                    44.0
                },
                ..Self::FULL
            }
        }
    }

    /// The full card, its play button round ([`Self::for_room`] gives a
    /// flat one).
    const FULL: Self = Self {
        song_row: 42.0,
        transport_row: 48.0,
        row_gap: 8.0,
        title: 17.0,
        play: 48.0,
        skip: 36.0,
    };

    fn compact() -> Self {
        Self {
            song_row: 36.0,
            transport_row: 40.0,
            row_gap: 6.0,
            title: 15.5,
            play: 40.0,
            skip: 32.0,
        }
    }

    /// These rows on Frosted, [`FROSTED_ROW_GAP`] apart.
    const fn frosted(self) -> Self {
        Self {
            row_gap: FROSTED_ROW_GAP,
            ..self
        }
    }

    /// The three rows' height, gaps included.
    const fn rows_height(self) -> f32 {
        self.song_row + SEEK_ROW + self.transport_row + 2.0 * self.row_gap
    }

    /// The card's height with these rows inside `padding`.
    const fn height(self, padding: f32) -> f32 {
        2.0 * padding + self.rows_height()
    }

    /// The width the transport row needs with `side` px on its wider side,
    /// [`SIDE_CLEAR`] of the transport: its two sides are as wide as each
    /// other, so the transport stays centred between them.
    fn transport_needs(self, side: f32) -> f32 {
        2.0 * self.skip + self.play + 2.0 * TRANSPORT_GAP + 2.0 * (side + SIDE_CLEAR)
    }
}

/// The width of shuffle and repeat on their side of the transport row.
const MODES_SIDE: f32 = 2.0 * SMALL_BUTTON + MODES_GAP;

/// The width of the volume's icon and a slider `length` long on theirs.
const fn volume_side(length: f32) -> f32 {
    SMALL_BUTTON + VOLUME_GAP + length + BUTTON_INSET
}

/// The card's inset from the cover's sides, as a share of its width, held
/// between [`SIDE_MARGIN_MIN`] and [`SIDE_MARGIN_MAX`].
const SIDE_MARGIN: f32 = 0.04;
const SIDE_MARGIN_MIN: f32 = 16.0;
const SIDE_MARGIN_MAX: f32 = 32.0;

fn card_margin(cover_width: f32) -> f32 {
    (SIDE_MARGIN * cover_width).clamp(SIDE_MARGIN_MIN, SIDE_MARGIN_MAX)
}

/// The card's usual inset from the cover edge it sits on: 5 % of the
/// cover's width, held between 16 and 40 px, a step over the sides' so the
/// card reads as placed on the cover, not docked to its edge.
fn usual_gutter(cover_width: f32) -> f32 {
    (0.05 * cover_width).clamp(16.0, 40.0)
}

/// The least the card leaves between itself and the cover's edges, top and
/// bottom, on a cover too short for its usual gutters; a cover shorter than
/// the compact card and these has no room for it ([`card_fits`]).
const CARD_MIN_GUTTER: f32 = 12.0;

/// The card's padding, and the tighter one of a narrow or short cover's.
const PADDING: f32 = 16.0;
const TIGHT_PADDING: f32 = 12.0;

/// The small cover's place on the card.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Tile {
    side: f32,
    /// Above the rows, centred (a stacked pane's), not at the card's right.
    above: bool,
}

impl Tile {
    const fn beside(side: f32) -> Self {
        Self { side, above: false }
    }

    const fn above(side: f32) -> Self {
        Self { side, above: true }
    }
}

/// The card over one cover on one surface: what its size and its drawing
/// both read, so the two can't disagree on a step.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Body {
    m: Metrics,
    padding: f32,
    width: f32,
    /// The small cover: as tall as the rows beside them, or above them as
    /// wide as they are. `None` where it has none.
    tile: Option<Tile>,
    /// The volume slider's length, or `None` for its icon alone.
    slider: Option<f32>,
}

impl Body {
    /// The rows' inset from the card's sides: the padding less
    /// [`BUTTON_INSET`], where the buttons' glyphs line up with the text.
    fn rows_inset(padding: f32) -> f32 {
        padding - BUTTON_INSET
    }

    /// The width the rows get on a card `width` wide with `beside` px of a
    /// small cover at their right, its gap included: from the glyphs' inset
    /// on one side to the other's. The steps and the drawing both read it.
    fn rows_width(width: f32, padding: f32, beside: f32) -> f32 {
        width - 2.0 * Self::rows_inset(padding) - beside
    }

    /// What a small cover beside the rows takes of the card's width, its gap
    /// included; 0 for one above them, or none.
    fn beside(&self) -> f32 {
        self.tile
            .filter(|tile| !tile.above)
            .map_or(0.0, |tile| TILE_GAP + tile.side)
    }

    /// The height of the rows and a small cover above them.
    fn group_height(&self) -> f32 {
        self.m.rows_height() + self.above_the_rows()
    }

    /// The height a small cover above the rows takes, its gap included.
    fn above_the_rows(&self) -> f32 {
        self.tile
            .filter(|tile| tile.above)
            .map_or(0.0, |tile| tile.side + TILE_GAP)
    }
}

/// What the card is fitted to.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum CardRoom {
    /// A cover it floats over, inset from its edges and no wider than its
    /// cap.
    Cover(Size),
    /// A pane of its own, which it fills. `stacked`: the small cover goes
    /// above the rows (a pane at least as tall as wide, or too narrow for it
    /// beside every control; [`in_pane`] decides).
    Pane { size: Size, stacked: bool },
}

impl CardRoom {
    /// The cover whose width steps the card takes ([`COMPACT_COVER_WIDTH`]
    /// and the rest): the one under it, or in a pane the one a card this
    /// wide would be inset in.
    fn cover_width(self) -> f32 {
        match self {
            Self::Cover(cover) => cover.width,
            // [`card_margin`] undone: the share, held to its bounds.
            Self::Pane { size, .. } => (size.width / (1.0 - 2.0 * SIDE_MARGIN))
                .max(size.width + 2.0 * SIDE_MARGIN_MIN)
                .min(size.width + 2.0 * SIDE_MARGIN_MAX),
        }
    }

    /// Under [`COMPACT_COVER_WIDTH`]: the compact rows, no album in the
    /// subtitle, and the volume as its icon alone. The width alone decides
    /// it: a short cover takes the compact rows and keeps both ([`rows_for`]).
    fn compact(self) -> bool {
        self.cover_width() < COMPACT_COVER_WIDTH
    }

    /// Under [`NARROW_COVER_WIDTH`]: shuffle and repeat leave the transport
    /// row for the ellipsis menu.
    fn narrow(self) -> bool {
        self.cover_width() < NARROW_COVER_WIDTH
    }

    /// The width the card may take, up to `cap` on a cover.
    fn card_width(self, cap: f32) -> f32 {
        match self {
            Self::Cover(cover) => (cover.width - 2.0 * card_margin(cover.width)).clamp(0.0, cap),
            Self::Pane { size, .. } => size.width,
        }
    }

    /// Whether a card `height` tall fits, with its usual gutters on a cover.
    fn fits(self, height: f32) -> bool {
        match self {
            Self::Cover(cover) => cover.height >= height + 2.0 * usual_gutter(cover.width),
            Self::Pane { size, .. } => size.height >= height,
        }
    }

    /// Where `body`'s rows (with a small cover above them) start, from the
    /// card's top: at its padding on a cover; centred in a pane, which the
    /// card fills. The drawing and [`rows_in_pane`] both read it.
    fn group_top(self, body: &Body) -> f32 {
        match self {
            Self::Cover(_) => body.padding,
            Self::Pane { size, .. } => ((size.height - body.group_height()) / 2.0).max(0.0),
        }
    }

    /// The card's padding in it, before a short one tightens it.
    fn padding(self) -> f32 {
        if self.cover_width() < TIGHT_COVER_WIDTH {
            TIGHT_PADDING
        } else {
            PADDING
        }
    }
}

/// `full` and its padding in `room`: the tight padding under
/// [`TIGHT_COVER_WIDTH`]; a room too short for that card (a cover along the
/// window's bottom) takes the compact rows and the tight padding whatever
/// its width, so the card still sits on it.
fn rows_for(room: CardRoom, full: Metrics) -> (Metrics, f32) {
    let padding = room.padding();
    if room.fits(full.height(padding)) {
        (full, padding)
    } else {
        (Metrics::compact(), TIGHT_PADDING)
    }
}

/// The card in a stacked pane of its own, its small cover above the rows: as
/// wide as they are, or as tall as they leave it, and never smaller than it is
/// drawn beside them. `None` where the pane is too short for that.
fn stacked_body(room: CardRoom) -> Option<Body> {
    let CardRoom::Pane { size, .. } = room else {
        return None;
    };
    let usual = Metrics::for_room(room).frosted();
    let slider = {
        let rows = Body::rows_width(size.width, room.padding(), 0.0);
        let fits = rows >= usual.transport_needs(volume_side(FROSTED_VOLUME_LENGTH));
        (fits && !room.compact()).then_some(FROSTED_VOLUME_LENGTH)
    };
    [(usual, room.padding()), (Metrics::compact(), TIGHT_PADDING)]
        .into_iter()
        .find_map(|(m, padding)| {
            let rows = m.rows_height();
            let side =
                (size.width - 2.0 * padding).min(size.height - 2.0 * padding - TILE_GAP - rows);
            (side >= rows).then_some(Body {
                m,
                padding,
                width: size.width,
                tile: Some(Tile::above(side)),
                slider,
            })
        })
}

/// The card in `room` on `surface`. The cover's width picks the full rows
/// or the compact ones, and keeps the album and the volume slider
/// ([`COMPACT_COVER_WIDTH`]). On Frosted the rows share the card with the
/// small cover while that leaves them room, and the small cover gives way
/// before the controls do: first the volume slider goes to its icon (under a
/// 598 px cover), then the small cover (under 498 px), which leaves Tinted's
/// card. In a stacked pane it goes above the rows instead ([`stacked_body`]).
fn card_body(room: CardRoom, surface: CoverCardSurface) -> Body {
    let rows_alone = |cap: f32, volume: f32| {
        let (m, padding) = rows_for(room, Metrics::for_room(room));
        Body {
            m,
            padding,
            width: room.card_width(cap),
            tile: None,
            slider: (!room.compact()).then_some(volume),
        }
    };
    match surface {
        CoverCardSurface::Tinted | CoverCardSurface::Theme => {
            rows_alone(CARD_MAX_WIDTH, VOLUME_LENGTH)
        }
        CoverCardSurface::Frosted => {
            if let CardRoom::Pane { stacked: true, .. } = room
                && let Some(body) = stacked_body(room)
            {
                return body;
            }
            let full = Metrics::for_room(room).frosted();
            let (m, padding) = rows_for(room, full);
            let width = room.card_width(FROSTED_MAX_WIDTH);
            let tile = m.rows_height();
            let rows = Body::rows_width(width, padding, TILE_GAP + tile);
            if room.compact() || rows < m.transport_needs(MODES_SIDE) {
                return rows_alone(FROSTED_MAX_WIDTH, FROSTED_VOLUME_LENGTH);
            }
            let fits_slider = rows >= m.transport_needs(volume_side(FROSTED_VOLUME_LENGTH));
            Body {
                m,
                padding,
                width,
                tile: Some(Tile::beside(tile)),
                slider: fits_slider.then_some(FROSTED_VOLUME_LENGTH),
            }
        }
    }
}

/// Whether the card in `room` on `surface` draws its small cover: what asks
/// for the playing cover at full size for it.
pub(crate) fn draws_small_cover(room: CardRoom, surface: CoverCardSurface) -> bool {
    card_body(room, surface).tile.is_some()
}

/// The card's size over `cover` on `surface`.
fn card_size(cover: Size, surface: CoverCardSurface) -> Size {
    let body = card_body(CardRoom::Cover(cover), surface);
    Size::new(body.width, body.m.height(body.padding))
}

/// The space a card pane leaves between its edges and the card, on every
/// side: the slot list's row cards' inset, so the card reads as one more card
/// beside or under the rows, never as a slab against the window's edges.
const PANE_MARGIN: f32 = widgets::slot_list::SLOT_CARD_INSET;

/// The least pane the card takes as a panel of its own: the compact rows in
/// the tight padding, as wide as the card on the narrowest cover it sits on
/// (`CARD_MIN_COVER_WIDTH`), and [`PANE_MARGIN`] around them.
pub(crate) const PANE_MIN_CARD: Size =
    Size::new(228.0 + 2.0 * PANE_MARGIN, 132.0 + 2.0 * PANE_MARGIN);

/// The card drawn in its pane, at the scale [`in_pane`] gives: inside the
/// [`PANE_MARGIN`] that `in_pane` fits it to.
pub(crate) fn pane_frame<'a, M: 'a>(card: impl iced::Widget<M> + 'a) -> Element<'a, M> {
    container(card).padding(PANE_MARGIN).boxed()
}

/// What a `pane` leaves the card inside its [`PANE_MARGIN`].
fn inside_margin(pane: Size) -> Size {
    Size::new(
        (pane.width - 2.0 * PANE_MARGIN).max(0.0),
        (pane.height - 2.0 * PANE_MARGIN).max(0.0),
    )
}

/// The card as a `pane`'s own panel: the room it is fitted to there, at its
/// own size, and how many times that size it is drawn. It is drawn as large
/// as the pane has room for with every control and, on Frosted, the small
/// cover: every size on the card is a constant, so in a big pane it would be
/// small print in the middle (as the player bar in its pane,
/// `player_bar::pane_scale`). The card takes the pane inside its
/// [`PANE_MARGIN`]; the caller draws it there ([`pane_frame`]).
pub(crate) fn in_pane(pane: Size, surface: CoverCardSurface) -> (CardRoom, f32) {
    let pane = inside_margin(pane);
    let drawn = |whole: Size, stacked: bool| {
        let scale = (pane.width / whole.width).min(pane.height / whole.height);
        let scale = if scale.is_finite() {
            scale.clamp(1.0, widgets::player_bar::PANE_SCALE_MAX)
        } else {
            1.0
        };
        let size = Size::new(pane.width / scale, pane.height / scale);
        (CardRoom::Pane { size, stacked }, scale)
    };
    let wide = match surface {
        CoverCardSurface::Tinted | CoverCardSurface::Theme => {
            Size::new(PANE_FULL_WIDTH, Metrics::FULL.height(PADDING))
        }
        CoverCardSurface::Frosted => {
            // The cover goes above the rows where it would cost them a
            // control beside them, and in a pane at least as tall as it is
            // wide, where the card would be a strip across its middle.
            if pane.width < PANE_FROSTED_FULL_WIDTH || pane.height >= pane.width {
                let stacked = drawn(PANE_STACKED_FULL, true);
                if stacked_body(stacked.0).is_some() {
                    return stacked;
                }
            }
            Size::new(
                PANE_FROSTED_FULL_WIDTH,
                Metrics::FULL.frosted().height(PADDING),
            )
        }
    };
    drawn(wide, false)
}

/// Where the card's rows sit in a `pane` it fills on `surface`: their top
/// from the pane's top, and their height, in the pane's own pixels (the card
/// drawn at its scale, [`in_pane`]). What rides on the player bar (the
/// toasts, the bottom band) rides on them: the card's ground fills the pane,
/// whose top edge can be the window's.
pub(crate) fn rows_in_pane(pane: Size, surface: CoverCardSurface) -> (f32, f32) {
    let (room, scale) = in_pane(pane, surface);
    let body = card_body(room, surface);
    let group_top = room.group_top(&body);
    (
        PANE_MARGIN + (group_top + body.above_the_rows()) * scale,
        body.m.rows_height() * scale,
    )
}

/// The narrowest card that draws every control: just over the one on a
/// [`COMPACT_COVER_WIDTH`] cover, and on Frosted the one whose rows leave the
/// small cover and the volume slider their room.
const PANE_FULL_WIDTH: f32 = 406.0;
const PANE_FROSTED_FULL_WIDTH: f32 = 550.0;
/// The least stacked card with every control whose cover is as wide as its
/// rows: the full rows on Frosted and the padding under a cover
/// [`PANE_FULL_WIDTH`] less the padding. The card is drawn larger than its own
/// size only where the pane has room for that, so a bigger pane makes the
/// cover bigger first.
const PANE_STACKED_FULL: Size = Size::new(
    PANE_FULL_WIDTH,
    PANE_FULL_WIDTH + TILE_GAP + Metrics::FULL.frosted().rows_height(),
);

/// The card's inset from the cover edge it sits on: its usual gutter, or on
/// a cover too short for that, what the card leaves of the cover's height
/// split in two, down to [`CARD_MIN_GUTTER`].
fn card_gutter(cover: Size, surface: CoverCardSurface) -> f32 {
    let spare = (cover.height - card_size(cover, surface).height) / 2.0;
    usual_gutter(cover.width).min(spare.max(CARD_MIN_GUTTER))
}

/// Whether the card has room on `cover` with its gutters (its width floor
/// is the host rule's, `CARD_MIN_COVER_WIDTH`): the same on every surface,
/// since a short cover takes the compact rows on each ([`rows_for`]).
pub(crate) fn card_fits(cover: Size) -> bool {
    cover.height >= Metrics::compact().height(TIGHT_PADDING) + 2.0 * CARD_MIN_GUTTER
}

/// Where the card on `surface` sits on `cover` at `position` (the one in force:
/// `Nokkvi::cover_card_place`), shown: centred side to side, and
/// [`card_gutter`] below the cover's top edge (Top), centred on its height
/// (Middle) or [`card_gutter`] above its bottom edge (Bottom).
pub(crate) fn card_rect(
    cover: Rectangle,
    position: CoverCardPosition,
    surface: CoverCardSurface,
) -> Rectangle {
    card_slid_rect(cover, position, surface, 0.0)
}

/// [`card_rect`] moved `offset` of the way out of sight (0 at rest, 1 gone),
/// not cut to anything: Bottom down past the cover's bottom edge by its
/// height and its gutter; Top up past its top edge by those and its
/// shadow's reach, since the shadow falls down into the cover (stopped on
/// the edge, a gone card left it drawn there); Middle down out of its slot
/// ([`card_clip`]), by its height and its shadow's reach twice, so the
/// shadow leaves the slot with it. The one place the slide moves the card:
/// the drawing and the pointer's tests both read it.
pub(crate) fn card_slid_rect(
    cover: Rectangle,
    position: CoverCardPosition,
    surface: CoverCardSurface,
    offset: f32,
) -> Rectangle {
    let size = card_size(cover.size(), surface);
    let gutter = card_gutter(cover.size(), surface);
    let y = match position {
        CoverCardPosition::Top => cover.y + gutter - offset * (size.height + gutter + card_halo()),
        CoverCardPosition::Middle => {
            cover.y
                + (cover.height - size.height) / 2.0
                + offset * (size.height + 2.0 * card_halo())
        }
        CoverCardPosition::Bottom => {
            cover.y + cover.height - gutter - size.height + offset * (size.height + gutter)
        }
    };
    Rectangle {
        x: cover.x + (cover.width - size.width) / 2.0,
        y,
        width: size.width,
        height: size.height,
    }
}

/// What the card on `surface` at `position` on `cover` is clipped to, in
/// window coordinates: the cover on an edge (it slides out through that edge); in
/// the middle its own slot, its resting rect grown by its shadow's reach
/// ([`card_halo`]) and cut to the cover, so it rises into its place from
/// under it and passes over nothing else on the cover. The layer's scissor,
/// its pointer gate and the pointer's tests all read it.
pub(crate) fn card_clip(
    cover: Rectangle,
    position: CoverCardPosition,
    surface: CoverCardSurface,
) -> Rectangle {
    match position {
        CoverCardPosition::Top | CoverCardPosition::Bottom => cover,
        CoverCardPosition::Middle => {
            let rest = card_rect(cover, position, surface);
            let halo = card_halo();
            let slot = Rectangle {
                x: rest.x - halo,
                y: rest.y - halo,
                width: rest.width + 2.0 * halo,
                height: rest.height + 2.0 * halo,
            };
            slot.intersection(&cover).unwrap_or(Rectangle {
                height: 0.0,
                ..rest
            })
        }
    }
}

/// How far the card's shadow reaches past its edges on any side: its blur
/// and its offset (iced grows a shadow's quad by both), read from
/// [`card_shadow`] so the slot follows a change to it.
fn card_halo() -> f32 {
    let shadow = card_shadow();
    shadow.blur_radius + shadow.offset.x.abs().max(shadow.offset.y.abs())
}

/// What the card is drawn on. A cover's ground fades in over the Theme
/// ground when it arrives (`shown`, 0..=1).
#[derive(Debug, Clone)]
pub(crate) enum CardGround {
    /// One colour from the cover.
    Tinted { color: Color, shown: f32 },
    /// The cover itself, blurred; its sharp twin is drawn beside the rows.
    Frosted(Box<FrostedCover>),
    /// The theme's raised surface.
    Theme,
}

/// The cover a Frosted card draws, as its ground and as its small cover.
#[derive(Debug, Clone)]
pub(crate) struct FrostedCover {
    /// The cover before it, while `over` fades in on top.
    pub under: Option<CardPictures>,
    /// `None` while the cover is on its way, or where there is none: the
    /// Theme ground and a glyph in the small cover's place.
    pub over: Option<CardPictures>,
    /// How far `over` has faded in, 0..=1.
    pub shown: f32,
    /// A station plays: its glyph stands in for a missing picture.
    pub station: bool,
}

impl FrostedCover {
    /// How much of `under` is drawn: all of it under a cover fading in (two
    /// half-drawn pictures would let the Theme ground through), and fading
    /// out where no cover follows it.
    fn under_shown(&self) -> f32 {
        if self.over.is_some() {
            1.0
        } else {
            1.0 - self.shown
        }
    }

    /// The two pictures drawn and how much of each: the cover before, then
    /// the one fading in over it. The ground and the small cover both draw
    /// these, so the two fade as one.
    fn layers(&self) -> [(Option<&CardPictures>, f32); 2] {
        [
            (self.under.as_ref(), self.under_shown()),
            (self.over.as_ref(), self.shown),
        ]
    }

    /// How much of the glyph standing in for a picture is drawn.
    fn glyph_shown(&self) -> f32 {
        match (&self.under, &self.over) {
            (Some(_), Some(_)) => 0.0,
            (None, Some(_)) => 1.0 - self.shown,
            (Some(_), None) => self.shown,
            (None, None) => 1.0,
        }
    }
}

/// The share of the text's colour an unfilled track takes on the frost. Kept
/// low for the filled part's sake: the ground may be as bright as the small
/// text allows, where a 30 % track came within 1.02:1 of the accent (Tomorrow's
/// Harvest under Svalbard) and the playhead was lost; at 20 % it is 1.25:1
/// there and 1.5 to 3:1 on most covers, and the track still shows.
const FROSTED_TRACK: f32 = 0.20;

/// The colours the card's text, icons and tracks are drawn in.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Ink {
    /// The title, previous and next.
    main: Color,
    /// The subtitle, the times and the small icons.
    small: Color,
    /// Previous and next with nothing to skip through.
    dimmed: Color,
    /// The seek bar's unplayed part.
    unplayed: Color,
    /// The volume slider's unfilled track.
    rail: Color,
    /// A station's inert seek line.
    line: Color,
}

impl Ink {
    /// The theme's own tiers on Tinted and Theme. On Frosted they are too dim
    /// for a picture (the ground would have to go near black under them), so
    /// everything takes the theme's main text colour, at a share of it. The
    /// tracks take that colour everywhere, so they pick up the ground's hue
    /// (a fixed grey read dirty on a coloured card).
    fn on(surface: CoverCardSurface) -> Self {
        let main = theme::fg0();
        let at = |a: f32| Color { a, ..main };
        match surface {
            CoverCardSurface::Tinted | CoverCardSurface::Theme => {
                let light = theme::is_light_mode();
                let by_mode = |dark: f32, in_light: f32| at(if light { in_light } else { dark });
                Self {
                    main,
                    small: theme::fg2(),
                    dimmed: theme::fg4(),
                    unplayed: by_mode(0.38, 0.32),
                    rail: by_mode(0.18, 0.14),
                    line: at(0.20),
                }
            }
            CoverCardSurface::Frosted => Self {
                main,
                small: cover_frost::small_ink(main),
                dimmed: at(0.40),
                unplayed: at(FROSTED_TRACK),
                rail: at(FROSTED_TRACK),
                line: at(FROSTED_TRACK),
            },
        }
    }
}

/// What the card draws from.
pub(crate) struct CoverCardData<'a> {
    pub bar: &'a PlayerBarViewData,
    /// Whether the playing song is starred (the heart); `None` where no song
    /// plays (a station, nothing queued), which has nothing to star.
    pub starred: Option<bool>,
    /// The song row's own menu (the strip's song actions, under
    /// `ContextMenuId::CoverCardSong`): whether it is open, and where.
    pub song_menu: (bool, Option<Point>),
    /// A local music path is set (the song menu's Show in File Manager).
    pub has_local_path: bool,
    pub ground: CardGround,
    /// The cover under it, or its pane: with the surface, it picks the
    /// card's size, its rows and its steps ([`card_body`]).
    pub room: CardRoom,
    /// The Card Surface in force ([`CoverCardData::ground`] can still be
    /// Theme on another surface, at that surface's size).
    pub surface: CoverCardSurface,
    /// It sits along the top of its cover, or its pane in the top half of
    /// the window: its ⋯ opens below itself (`PlayerModesMenu::prefer_below`),
    /// not up out of the cover or the window.
    pub at_top: bool,
}

/// The card's corners: player chrome, so they round under Rounded Mode's
/// player-only setting too, as its buttons do.
fn radius() -> iced::border::Radius {
    theme::ui_radius_lg_player()
}

/// The small cover's corners, a step under the card's.
fn tile_radius() -> iced::border::Radius {
    theme::ui_radius_md_player()
}

/// The 1 px rim around the card and its small cover, lighter at the top for
/// nokkvi's bevel (iced has no per-side border colour, so the top highlight
/// is a line of its own, inset by the corner radius).
#[derive(Debug, Clone, Copy)]
struct Rim {
    edge: Color,
    top: Color,
}

impl Rim {
    /// On Frosted it is glass over a picture, so it is stronger, and it
    /// follows the text's lightness, as the ground does.
    fn on(surface: CoverCardSurface) -> Self {
        let (dark_ground, edge, top) = match surface {
            CoverCardSurface::Tinted | CoverCardSurface::Theme => {
                (!theme::is_light_mode(), 0.10, 0.16)
            }
            CoverCardSurface::Frosted => (cover_frost::ink_is_light(theme::fg0()), 0.16, 0.34),
        };
        if dark_ground {
            Self {
                edge: faded(Color::WHITE, edge),
                top: faded(Color::WHITE, top),
            }
        } else {
            Self {
                edge: faded(Color::BLACK, 0.10),
                top: faded(Color::WHITE, 0.55),
            }
        }
    }
}

fn card_shadow() -> Shadow {
    Shadow {
        color: Color {
            a: if theme::is_light_mode() { 0.22 } else { 0.45 },
            ..Color::BLACK
        },
        offset: Vector::new(0.0, 6.0),
        blur_radius: 24.0,
    }
}

fn tile_shadow() -> Shadow {
    Shadow {
        color: faded(
            Color::BLACK,
            if theme::is_light_mode() { 0.25 } else { 0.50 },
        ),
        offset: Vector::new(0.0, 4.0),
        blur_radius: 14.0,
    }
}

/// A solid layer the card's size: the shadow (iced draws one only under a
/// solid background), and the whole ground for Tinted and Theme.
fn solid_layer<'a>(size: Size, fill: Color, shadow: bool) -> Element<'a, PlayerBarMessage> {
    container(Space::new())
        .width(Length::Fixed(size.width))
        .height(Length::Fixed(size.height))
        .style(move |_: &Theme| container::Style {
            background: Some(fill.into()),
            border: Border {
                radius: radius(),
                ..Default::default()
            },
            shadow: if shadow {
                card_shadow()
            } else {
                Shadow::default()
            },
            ..Default::default()
        })
        .boxed()
}

/// The rim of something `size` big with `corners`, and the highlight along
/// its top edge.
fn rim_layer<'a>(
    size: Size,
    corners: iced::border::Radius,
    rim: Rim,
) -> Element<'a, PlayerBarMessage> {
    let inset = corners.top_left.max(4.0);
    let highlight = container(Space::new())
        .width(Length::Fixed((size.width - 2.0 * inset).max(0.0)))
        .height(Length::Fixed(1.0))
        .style(move |_: &Theme| container::Style {
            background: Some(rim.top.into()),
            ..Default::default()
        });
    container(container(highlight).padding([0.0, inset]))
        .width(Length::Fixed(size.width))
        .height(Length::Fixed(size.height))
        .style(move |_: &Theme| container::Style {
            border: Border {
                color: rim.edge,
                width: 1.0,
                radius: corners,
            },
            ..Default::default()
        })
        .boxed()
}

/// A picture stretched over `size` with `corners`, `shown` of the way in; a
/// placeholder where there is none, so the layers over it keep their place.
fn picture_layer<'a>(
    picture: Option<image::Handle>,
    size: Size,
    corners: iced::border::Radius,
    shown: f32,
) -> Element<'a, PlayerBarMessage> {
    match picture {
        Some(handle) => image(handle)
            .width(Length::Fixed(size.width))
            .height(Length::Fixed(size.height))
            .content_fit(iced::ContentFit::Fill)
            .border_radius(corners)
            .opacity(shown)
            .boxed(),
        None => Space::new().boxed(),
    }
}

fn faded(color: Color, shown: f32) -> Color {
    Color {
        a: color.a * shown,
        ..color
    }
}

/// The card's layers under its content, always [`GROUND_LAYERS`] of them
/// (a `Stack` matches its children's state by position, so the content on
/// top keeps its marquee and a drag of its slider as the ground changes):
/// the Theme ground with the shadow, then the cover's colour faded in by
/// `shown`, or the frosted cover over the one before it (or placeholders),
/// then the rim.
fn ground_layers<'a>(
    ground: &CardGround,
    size: Size,
    rim: Rim,
) -> [Element<'a, PlayerBarMessage>; GROUND_LAYERS] {
    let (under, over) = match ground {
        CardGround::Tinted { color, shown } => (
            solid_layer(size, faded(*color, *shown), false),
            Space::new().boxed(),
        ),
        CardGround::Frosted(cover) => {
            let [under, over] = cover.layers().map(|(pictures, shown)| {
                picture_layer(pictures.map(|p| p.ground.clone()), size, radius(), shown)
            });
            (under, over)
        }
        CardGround::Theme => (Space::new().boxed(), Space::new().boxed()),
    };
    [
        solid_layer(size, theme::bg1(), true),
        under,
        over,
        rim_layer(size, radius(), rim),
    ]
}

/// How many layers [`ground_layers`] returns.
const GROUND_LAYERS: usize = 4;

/// The sharp cover beside the rows, `side` px square: its shadow and the
/// glyph that stands in for a missing picture, the pictures as the ground
/// fades them, and the rim. Each is a layer of its own: iced draws a layer's
/// boxes before its pictures, so a rim on the picture's own layer would hide
/// under it.
fn small_cover<'a>(side: f32, ground: &CardGround, rim: Rim) -> Element<'a, PlayerBarMessage> {
    let size = Size::new(side, side);
    let frosted = match ground {
        CardGround::Frosted(cover) => Some(cover.as_ref()),
        CardGround::Tinted { .. } | CardGround::Theme => None,
    };
    let glyph = if frosted.is_some_and(|cover| cover.station) {
        "assets/icons/radio-tower.svg"
    } else {
        "assets/icons/disc-3.svg"
    };
    let glyph_color = faded(theme::fg4(), frosted.map_or(1.0, FrostedCover::glyph_shown));
    let base = container(svg_icon(glyph, side * TILE_GLYPH, glyph_color))
        .center_x(Length::Fixed(side))
        .center_y(Length::Fixed(side))
        .style(|_: &Theme| container::Style {
            background: Some(theme::bg2().into()),
            border: Border {
                radius: tile_radius(),
                ..Default::default()
            },
            shadow: tile_shadow(),
            ..Default::default()
        });
    let [under, over] =
        frosted
            .map_or([(None, 0.0); 2], FrostedCover::layers)
            .map(|(pictures, shown)| {
                picture_layer(pictures.map(|p| p.tile.clone()), size, tile_radius(), shown)
            });
    Stack::with_children([
        base.boxed(),
        under,
        over,
        rim_layer(size, tile_radius(), rim),
    ])
    .width(Length::Fixed(side))
    .height(Length::Fixed(side))
    .boxed()
}

/// The missing picture's glyph, as a share of the small cover's side.
const TILE_GLYPH: f32 = 0.30;

/// A flat icon button: no fill unless `on`, the hover wash from
/// `HoverOverlay`.
fn icon_button<'a>(
    icon: &'static str,
    side: f32,
    icon_size: f32,
    color: Color,
    on: bool,
    message: PlayerBarMessage,
) -> Element<'a, PlayerBarMessage> {
    let face = fixed_centered(svg_icon(icon, icon_size, color).boxed(), side, side);
    let btn = button(face)
        .padding(0)
        .style(move |_: &Theme, _| button::Style {
            background: on.then(|| theme::accent_fill().into()),
            border: Border {
                radius: theme::ui_radius_pill_player(),
                ..Default::default()
            },
            ..Default::default()
        })
        .on_press(message);
    HoverOverlay::new(btn)
        .border_radius(theme::ui_radius_pill_player())
        .on_accent_surface(on)
        .boxed()
}

/// A shuffle or repeat toggle: an accent pill while on, so the state never
/// rests on the icon's colour alone (the macOS 26 lesson: a red cover made
/// colour-only toggles read as on).
fn mode_toggle<'a>(
    icon: &'static str,
    on: bool,
    ink: Ink,
    message: PlayerBarMessage,
) -> Element<'a, PlayerBarMessage> {
    let color = if on {
        theme::on_accent_fill()
    } else {
        ink.small
    };
    icon_button(icon, SMALL_BUTTON, SMALL_ICON, color, on, message)
}

/// The play / pause button: the card's one filled button.
fn play_button(bar: &PlayerBarViewData, side: f32) -> Element<'static, PlayerBarMessage> {
    let (icon, message) = if bar.playback_playing {
        ("assets/icons/pause.svg", PlayerBarMessage::Pause)
    } else {
        ("assets/icons/play.svg", PlayerBarMessage::Play)
    };
    let face = fixed_centered(
        svg_icon(icon, PLAY_ICON, theme::on_accent_fill()).boxed(),
        side,
        side,
    );
    let btn = button(face)
        .padding(0)
        .style(|_: &Theme, _| {
            let fill = theme::accent_fill();
            button::Style {
                background: Some(fill.into()),
                border: Border {
                    color: theme::highlight_border(fill, 0.45),
                    width: 1.0,
                    radius: theme::ui_radius_pill_player(),
                },
                shadow: Shadow {
                    color: Color {
                        a: 0.30,
                        ..Color::BLACK
                    },
                    offset: Vector::new(0.0, 2.0),
                    blur_radius: 6.0,
                },
                ..Default::default()
            }
        })
        .on_press(message);
    HoverOverlay::new(btn)
        .border_radius(theme::ui_radius_pill_player())
        .on_accent_surface(true)
        .boxed()
}

/// The title and, under it, the artist and album (a station: its name and
/// the stream's title).
fn song_lines(bar: &PlayerBarViewData, compact: bool) -> (String, String) {
    let join = |parts: &[&str]| {
        parts
            .iter()
            .filter(|p| !p.is_empty())
            .copied()
            .collect::<Vec<_>>()
            .join(" · ")
    };
    match &bar.radio_name {
        Some(station) => (
            station.clone(),
            join(&[bar.track_artist.as_str(), bar.track_title.as_str()]),
        ),
        None => {
            let album = if compact {
                ""
            } else {
                bar.track_album.as_str()
            };
            (
                bar.track_title.clone(),
                join(&[bar.track_artist.as_str(), album]),
            )
        }
    }
}

/// A menu trigger's face: the glyph, on an accent pill while its menu is
/// open (the card's on state), `size` big.
fn menu_face(
    icon: &'static str,
    size: Size,
    color: Color,
    open: bool,
) -> Element<'static, PlayerBarMessage> {
    let color = if open { theme::on_accent_fill() } else { color };
    container(svg_icon(icon, SMALL_ICON, color))
        .center_x(Length::Fixed(size.width))
        .center_y(Length::Fixed(size.height))
        .style(move |_: &Theme| container::Style {
            background: open.then(|| theme::accent_fill().into()),
            border: Border {
                radius: theme::ui_radius_pill_player(),
                ..Default::default()
            },
            ..Default::default()
        })
        .boxed()
}

/// A menu trigger that draws nothing (`trigger`) over its `face`, under the
/// card's hover wash.
fn menu_button(
    face: Element<'static, PlayerBarMessage>,
    trigger: Element<'static, PlayerBarMessage>,
    size: Size,
) -> Element<'static, PlayerBarMessage> {
    HoverOverlay::new(
        Stack::with_children([face, trigger])
            .width(Length::Fixed(size.width))
            .height(Length::Fixed(size.height)),
    )
    .border_radius(theme::ui_radius_pill_player())
    .boxed()
}

/// The ellipsis: the player bar's modes menu (`OpenMenu::PlayerModes`)
/// listing every mode the card draws no button for
/// (`player_bar::card_mode_rows`), shuffle and repeat too on a narrow card,
/// hung from the button itself: above it, or `below` it on a card along the
/// top of its cover. A narrow button: its dots sit in the middle
/// of the glyph's box, so a full-width one left them short of the right
/// edge the times and the volume slider end on.
fn modes_menu(
    bar: &PlayerBarViewData,
    narrow: bool,
    below: bool,
    ink: Ink,
) -> Element<'static, PlayerBarMessage> {
    use crate::widgets::player_modes_menu::PlayerModesMenu;
    let size = Size::new(KEBAB_WIDTH, SMALL_BUTTON);
    let open = bar.player_modes_open;
    let trigger = PlayerModesMenu::new(
        widgets::player_bar::card_mode_rows(bar, narrow),
        |open| PlayerBarMessage::SetOpenMenu(open.then_some(OpenMenu::PlayerModes)),
        open,
    )
    .bare(size)
    .prefer_below(below);
    menu_button(
        menu_face("assets/icons/ellipsis-vertical.svg", size, ink.small, open),
        trigger.boxed(),
        size,
    )
}

/// The app menu's button (`OpenMenu::Hamburger`), as the player bar draws
/// it where no navigation does: its glyph, or private mode's in the accent.
fn app_menu_button(bar: &PlayerBarViewData, ink: Ink) -> Element<'static, PlayerBarMessage> {
    use crate::widgets::hamburger_menu::HamburgerMenu;
    let size = Size::new(SMALL_BUTTON, SMALL_BUTTON);
    let open = bar.hamburger_open;
    let (icon, color) = if bar.private_mode {
        ("assets/icons/hat-glasses.svg", theme::accent())
    } else {
        ("assets/icons/menu.svg", ink.small)
    };
    let trigger = HamburgerMenu::new(
        widgets::player_bar::app_menu_message,
        |open| PlayerBarMessage::SetOpenMenu(open.then_some(OpenMenu::Hamburger)),
        open,
        bar.is_light_mode,
    )
    .close_to_tray(bar.show_close_to_tray)
    .private_mode(bar.private_mode)
    .bare()
    .chassis(size.width, size.height);
    menu_button(menu_face(icon, size, color, open), trigger.boxed(), size)
}

fn song_row(
    data: &CoverCardData<'_>,
    compact: bool,
    narrow: bool,
    m: Metrics,
    ink: Ink,
) -> Element<'static, PlayerBarMessage> {
    let bar = data.bar;
    let (title, subtitle) = song_lines(bar, compact);
    let lines = column![
        widgets::marquee_text::marquee_text(title)
            .size(m.title)
            .font(theme::weighted_ui_font(Weight::Semibold))
            .color(ink.main),
        widgets::marquee_text::marquee_text(subtitle)
            .size(SUBTITLE_SIZE)
            .color(ink.small),
    ]
    .spacing(2)
    .padding(iced::Padding::default().left(BUTTON_INSET))
    .width(Length::Fill);
    // A right press on the song opens the song's menu, as on the bar's
    // strip; elsewhere on the card it opens the card's own (`app_view`).
    // A station has no song menu: the press goes to the card's.
    let lines = widgets::context_menu::wrap_strip_context_menu_as(
        ContextMenuId::CoverCardSong,
        lines.boxed(),
        bar.radio_name.is_some(),
        data.has_local_path,
        data.starred.unwrap_or(false),
        data.song_menu,
        PlayerBarMessage::StripContextAction,
        PlayerBarMessage::SetOpenMenu,
        Vec::new(),
    );
    // A heart only where a song plays: a station or nothing queued has
    // nothing to star (`starred` is `None`).
    let heart: Option<Element<'static, PlayerBarMessage>> = data.starred.map(|starred| {
        let (icon, color) = if starred {
            ("assets/icons/heart-filled.svg", theme::love_color())
        } else {
            ("assets/icons/heart.svg", ink.small)
        };
        icon_button(
            icon,
            SMALL_BUTTON,
            SMALL_ICON,
            color,
            false,
            PlayerBarMessage::StripContextAction(StripContextEntry::ToggleStar),
        )
    });
    // Where the bar would carry the app menu (no navigation draws it), the
    // card carries it in the bar's place, or it is out of reach.
    let app_menu = bar.layout.app_menu.then(|| app_menu_button(bar, ink));
    iced::widget::Row::<Element<'static, PlayerBarMessage>>::new()
        .push(lines)
        .extend(heart)
        .extend(app_menu)
        .push(modes_menu(bar, narrow, data.at_top, ink))
        .spacing(4)
        .align_y(Alignment::Center)
        .height(Length::Fixed(m.song_row))
        .boxed()
}

/// The width of the seek row's time boxes: the widest either time can be
/// for this song (every digit a 0), so the track holds still as the numbers
/// move and stays centred; on a station, also the LIVE tag's.
fn time_box_width(elapsed: &str, length: &str, live: bool) -> f32 {
    let face = TextFace::new(TIME_SIZE, theme::ui_font());
    let times = text_width(
        &widgets::progress_bar::widest_time_template(elapsed, &format!("-{length}")),
        face,
    );
    let tag = if live {
        text_width(
            "LIVE",
            TextFace::new(LIVE_SIZE, theme::weighted_ui_font(Weight::Bold)),
        ) + 2.0 * LIVE_PAD
    } else {
        0.0
    };
    times.max(tag).ceil()
}

const LIVE_SIZE: f32 = 11.0;
const LIVE_PAD: f32 = 8.0;

fn time_label(
    label: String,
    width: f32,
    align: Alignment,
    ink: Ink,
) -> Element<'static, PlayerBarMessage> {
    container(
        text(label)
            .size(TIME_SIZE)
            .font(theme::ui_font())
            .color(ink.small),
    )
    .width(Length::Fixed(width))
    .align_x(align)
    .boxed()
}

/// A station's seek row: how long it has been listened to, an inert line
/// where a song's track would be, and LIVE where its time left would be.
fn live_row(bar: &PlayerBarViewData, ink: Ink) -> Element<'static, PlayerBarMessage> {
    let (elapsed, length) = widgets::player_bar::seek_times(bar.playback_position, 0, true);
    let width = time_box_width(&elapsed, &length, true);
    let live = container(
        text("LIVE")
            .size(LIVE_SIZE)
            .font(theme::weighted_ui_font(Weight::Bold))
            .color(theme::on_accent_fill()),
    )
    .padding([1.0, LIVE_PAD])
    .style(|_: &Theme| container::Style {
        background: Some(theme::accent_fill().into()),
        border: Border {
            radius: theme::ui_radius_pill_player(),
            ..Default::default()
        },
        ..Default::default()
    });
    let line = container(Space::new())
        .width(Length::Fill)
        .height(Length::Fixed(2.0))
        .style(move |_: &Theme| container::Style {
            background: Some(ink.line.into()),
            border: Border {
                radius: theme::ui_radius_pill_player(),
                ..Default::default()
            },
            ..Default::default()
        });
    row![
        time_label(elapsed, width, Alignment::Start, ink),
        line,
        container(live)
            .width(Length::Fixed(width))
            .align_x(Alignment::End),
    ]
    .spacing(10)
    .align_y(Alignment::Center)
    .height(Length::Fixed(SEEK_ROW))
    .boxed()
}

/// The seek row's right-hand time: what is left of the song, counting down;
/// with nothing loaded (no length) the length itself, 0:00, as the docked
/// bar shows then.
fn remaining_time(position: u32, duration: u32) -> String {
    let left = widgets::player_bar::clock(duration.saturating_sub(position));
    if duration == 0 {
        left
    } else {
        format!("-{left}")
    }
}

/// Previous and next's colour: dimmed with nothing to skip through, by the
/// docked bar's rule ([`widgets::player_bar::skip_buttons_lit`]).
fn skip_color(bar: &PlayerBarViewData, ink: Ink) -> Color {
    if widgets::player_bar::skip_buttons_lit(bar) {
        ink.main
    } else {
        ink.dimmed
    }
}

fn seek_row(bar: &PlayerBarViewData, ink: Ink) -> Element<'static, PlayerBarMessage> {
    if bar.is_radio {
        return live_row(bar, ink);
    }
    let position = bar.playback_position;
    let duration = bar.playback_duration;
    let (elapsed, length) = widgets::player_bar::seek_times(position, duration, false);
    let remaining = remaining_time(position, duration);
    // The times are the card's own labels outside the track, so they line
    // up with the title and the buttons (the seek bar's own caps sit inset
    // in the track).
    let width = time_box_width(&elapsed, &length, false);
    row![
        time_label(elapsed, width, Alignment::Start, ink),
        widgets::progress_bar::progress_bar(
            position as f32,
            duration as f32,
            PlayerBarMessage::Seek,
        )
        .style(theme::active_seekbar_style())
        .waveform(bar.waveform.clone())
        .is_playing(bar.playback_playing)
        .hide_handle(!bar.seekable)
        .interactive(bar.seekable)
        .unplayed(Some(ink.unplayed))
        .width(Length::Fill)
        .height(SEEK_ROW),
        time_label(remaining, width, Alignment::End, ink),
    ]
    .spacing(10)
    .align_y(Alignment::Center)
    .height(Length::Fixed(SEEK_ROW))
    .boxed()
}

fn transport_row(
    bar: &PlayerBarViewData,
    slider: Option<f32>,
    narrow: bool,
    m: Metrics,
    ink: Ink,
) -> Element<'static, PlayerBarMessage> {
    let repeat_icon = if bar.is_repeat_queue_mode {
        "assets/icons/repeat-2.svg"
    } else {
        "assets/icons/repeat-1.svg"
    };
    // A station has no queue to shuffle or repeat: the toggles go, and the
    // Fill sides keep the transport centred. A narrow card has them in its
    // ellipsis menu.
    let modes: Element<'static, PlayerBarMessage> = if bar.is_radio || narrow {
        Space::new().boxed()
    } else {
        row![
            mode_toggle(
                "assets/icons/shuffle.svg",
                bar.is_random_mode,
                ink,
                PlayerBarMessage::ToggleRandom,
            ),
            mode_toggle(
                repeat_icon,
                bar.is_repeat_mode || bar.is_repeat_queue_mode,
                ink,
                PlayerBarMessage::ToggleRepeat,
            ),
        ]
        .spacing(MODES_GAP)
        .align_y(Alignment::Center)
        .boxed()
    };
    let skip_color = skip_color(bar, ink);
    let transport = row![
        icon_button(
            "assets/icons/skip-back.svg",
            m.skip,
            SKIP_ICON,
            skip_color,
            false,
            PlayerBarMessage::PrevTrack,
        ),
        play_button(bar, m.play),
        icon_button(
            "assets/icons/skip-forward.svg",
            m.skip,
            SKIP_ICON,
            skip_color,
            false,
            PlayerBarMessage::NextTrack,
        ),
    ]
    .spacing(TRANSPORT_GAP)
    .align_y(Alignment::Center);
    let volume_icon = fixed_centered(
        svg_icon("assets/icons/volume-2.svg", SMALL_ICON, ink.small).boxed(),
        SMALL_BUTTON,
        SMALL_BUTTON,
    );
    let volume: Element<'static, PlayerBarMessage> = match slider {
        None => volume_icon.boxed(),
        Some(length) => row![
            volume_icon,
            widgets::volume_slider(bar.volume, PlayerBarMessage::VolumeChanged)
                .on_release(PlayerBarMessage::VolumeCommitted)
                .on_scroll(PlayerBarMessage::ScrollVolume)
                .horizontal(true)
                .length(length)
                .track_color(ink.rail),
        ]
        .spacing(VOLUME_GAP)
        .padding(iced::Padding::default().right(BUTTON_INSET))
        .align_y(Alignment::Center)
        .boxed(),
    };
    // Equal Fill sides keep the transport centred on the card whatever the
    // two sides hold.
    row![
        container(modes)
            .width(Length::Fill)
            .align_x(Alignment::Start),
        transport,
        container(volume)
            .width(Length::Fill)
            .align_x(Alignment::End),
    ]
    .align_y(Alignment::Center)
    .height(Length::Fixed(m.transport_row))
    .boxed()
}

/// The card.
pub(crate) fn cover_card(data: CoverCardData<'_>) -> Element<'static, PlayerBarMessage> {
    let compact = data.room.compact();
    let narrow = data.room.narrow();
    let body = card_body(data.room, data.surface);
    let Body {
        m,
        padding,
        tile,
        slider,
        ..
    } = body;
    // In a pane the card is the pane, its rows (with a small cover above
    // them) centred in what is left over.
    let size = match data.room {
        CardRoom::Cover(cover) => card_size(cover, data.surface),
        CardRoom::Pane { size, .. } => size,
    };
    let top = data.room.group_top(&body);
    let ink = Ink::on(data.surface);
    let rim = Rim::on(data.surface);
    let rows = column![
        song_row(&data, compact, narrow, m, ink),
        container(seek_row(data.bar, ink)).padding([0.0, BUTTON_INSET]),
        transport_row(data.bar, slider, narrow, m, ink),
    ]
    .spacing(m.row_gap)
    .width(Length::Fill);
    // The rows, then the small cover, each a layer of its own whatever the
    // card holds and wherever the cover sits: the rows keep their place in
    // the tree through every step, so none rebuilds them (a marquee, a drag
    // of a slider).
    let layer = |content: Element<'static, PlayerBarMessage>, padding: iced::Padding| {
        container(content)
            .padding(padding)
            .width(Length::Fixed(size.width))
            .height(Length::Fixed(size.height))
    };
    let side = Body::rows_inset(padding);
    let beside = body.beside();
    let rows = layer(
        rows.boxed(),
        iced::Padding::default()
            .top(top + body.above_the_rows())
            .left(side)
            .right(side + beside),
    );
    let small = match tile {
        Some(Tile { side, above }) => layer(
            small_cover(side, &data.ground, rim),
            iced::Padding::default()
                .top(top)
                .horizontal(if above { 0.0 } else { padding }),
        )
        .align_x(if above {
            Alignment::Center
        } else {
            Alignment::End
        })
        .boxed(),
        None => Space::new().boxed(),
    };
    let layers = ground_layers(&data.ground, size, rim)
        .into_iter()
        .chain([rows.boxed(), small]);
    // The wheel anywhere on the card sets the volume, as anywhere on the
    // docked bar (the same message; the slider takes its own wheel first).
    // A hidden card gets no cursor from its layer's gate, so the wheel there
    // reaches the cover.
    mouse_area(
        Stack::with_children(layers)
            .width(Length::Fixed(size.width))
            .height(Length::Fixed(size.height)),
    )
    .on_scroll(widgets::player_bar::wheel_volume)
    .boxed()
}

#[cfg(test)]
mod tests {
    use iced::Point;
    use nokkvi_data::types::player_settings::RoundedMode;

    use super::*;
    use crate::theme::RoundedModeGuard;

    const TINTED: CoverCardSurface = CoverCardSurface::Tinted;

    impl CardRoom {
        /// A wide pane, at the card's own size.
        const fn pane(size: Size) -> Self {
            Self::Pane {
                size,
                stacked: false,
            }
        }

        const fn size(self) -> Size {
            match self {
                Self::Cover(size) | Self::Pane { size, .. } => size,
            }
        }
    }

    fn square(side: f32) -> Size {
        Size::new(side, side)
    }

    /// A card pane takes the steps of the cover a card that wide sits on,
    /// whose margin is held between its bounds: a 330 px card sits on a 362
    /// px cover (16 px each side), so shuffle and repeat stay on its row as
    /// they do there.
    #[test]
    fn a_card_pane_takes_the_steps_of_the_cover_its_card_would_sit_on() {
        for card in [
            228.0, 300.0, 330.0, 367.0, 368.0, 404.8, 500.0, 736.0, 800.0,
        ] {
            let cover = CardRoom::pane(Size::new(card, 300.0)).cover_width();
            let back = cover - 2.0 * card_margin(cover);
            assert!(
                (back - card).abs() < 0.01,
                "{card} px card: {cover} px cover"
            );
        }
        let steps = |room: CardRoom| (room.narrow(), room.compact(), room.padding());
        assert_eq!(
            steps(CardRoom::pane(Size::new(330.0, 300.0))),
            steps(CardRoom::Cover(Size::new(362.0, 300.0)))
        );
    }

    #[test]
    fn the_side_margin_and_the_gutter_follow_the_cover() {
        assert_eq!(card_margin(300.0), 16.0);
        assert_eq!(card_margin(600.0), 24.0);
        assert_eq!(card_margin(1200.0), 32.0);
        assert_eq!(card_gutter(square(300.0), TINTED), 16.0);
        assert!((card_gutter(square(712.0), TINTED) - 35.6).abs() < 0.01);
        assert_eq!(card_gutter(square(1200.0), TINTED), 40.0);
    }

    /// A strip of a cover along the window's bottom (1587 x 160 on the
    /// owner's 712 px window) takes the compact rows and the tight padding,
    /// and gutters cut to what is left: the card sits on it rather than
    /// floating over it and the list above.
    #[test]
    fn a_short_wide_cover_takes_the_compact_card_with_tighter_gutters() {
        let strip = Rectangle::new(Point::new(0.0, 552.0), Size::new(1587.0, 160.0));
        assert!(card_fits(strip.size()));
        assert_eq!(card_size(strip.size(), TINTED).height, 132.0);
        assert_eq!(card_size(strip.size(), TINTED).width, CARD_MAX_WIDTH);
        let card = card_rect(strip, CoverCardPosition::Bottom, TINTED);
        assert!((card.y - (strip.y + 14.0)).abs() < 0.01, "{card:?}");
        assert!(card.y + card.height <= strip.y + strip.height);
        // Shorter than the compact card and the least gutters: no room.
        assert!(!card_fits(Size::new(
            1587.0,
            132.0 + 2.0 * CARD_MIN_GUTTER - 1.0
        )));
        // A tall cover keeps the full card and its usual gutter.
        assert_eq!(card_size(Size::new(1587.0, 712.0), TINTED).height, 158.0);
        assert_eq!(card_gutter(Size::new(1587.0, 712.0), TINTED), 40.0);
    }

    /// On the owner's 712 px cover the Frosted card is the mock-up's: 616 x
    /// 172 with a 140 px cover as tall as the rows, where Tinted's stays 520
    /// x 158 with no small cover.
    #[test]
    fn the_frosted_card_has_a_small_cover_as_tall_as_its_rows() {
        let cover = square(712.0);
        let body = card_body(CardRoom::Cover(cover), CoverCardSurface::Frosted);
        assert_eq!(
            card_size(cover, CoverCardSurface::Frosted),
            Size::new(616.0, 172.0)
        );
        assert_eq!(body.tile, Some(Tile::beside(140.0)));
        assert_eq!(body.slider, Some(FROSTED_VOLUME_LENGTH));
        for surface in [CoverCardSurface::Tinted, CoverCardSurface::Theme] {
            let body = card_body(CardRoom::Cover(cover), surface);
            assert_eq!(card_size(cover, surface), Size::new(520.0, 158.0));
            assert_eq!((body.tile, body.slider), (None, Some(VOLUME_LENGTH)));
        }
    }

    /// The small cover gives way before the controls do: under 598 px the
    /// volume keeps its icon alone, under 498 px the small cover goes and the
    /// slider is back, and under 440 px the card is Tinted's compact one.
    #[test]
    fn the_small_cover_gives_way_before_the_controls_do() {
        let _guard = crate::theme::THEME_MODE_LOCK.lock();
        let _mode = RoundedModeGuard::set(RoundedMode::On);
        let at = |width: f32| {
            let body = card_body(CardRoom::Cover(square(width)), CoverCardSurface::Frosted);
            (body.tile.is_some(), body.slider.is_some())
        };
        let steps = [598.0, 597.0, 498.0, 497.0, 440.0, 439.0].map(at);
        let compact = card_size(square(439.0), CoverCardSurface::Frosted);
        assert_eq!(
            steps,
            [
                (true, true),
                (true, false),
                (true, false),
                (false, true),
                (false, true),
                (false, false),
            ]
        );
        assert_eq!(compact, card_size(square(439.0), TINTED));
    }

    /// At every width each side of the transport has room for what it holds,
    /// so nothing runs into the transport or the small cover; on Frosted each
    /// side also stays clear of the transport, which at the last width of a
    /// step read as one row of buttons with repeat in it.
    #[test]
    fn the_transport_row_always_fits_the_rows() {
        for width in 260..1200 {
            for height in [160.0, 200.0, 712.0] {
                for surface in [CoverCardSurface::Tinted, CoverCardSurface::Frosted] {
                    let cover = Size::new(width as f32, height);
                    let body = card_body(CardRoom::Cover(cover), surface);
                    let room = Body::rows_width(body.width, body.padding, body.beside());
                    let modes = if CardRoom::Cover(cover).narrow() {
                        0.0
                    } else {
                        MODES_SIDE
                    };
                    let side = body.slider.map_or(SMALL_BUTTON, volume_side).max(modes);
                    let m = body.m;
                    let transport = 2.0 * m.skip + m.play + 2.0 * TRANSPORT_GAP;
                    let clear = (room - transport) / 2.0 - side;
                    let least = if surface == CoverCardSurface::Frosted {
                        12.0
                    } else {
                        0.0
                    };
                    assert!(
                        clear >= least,
                        "{surface} on {cover:?}: {clear} clear of {body:?}"
                    );
                }
            }
        }
    }

    /// In a pane of its own the card fills it, and grows with it while every
    /// control (and Frosted's small cover) keeps its room; a pane smaller
    /// than the full card takes the steps a cover's width takes.
    #[test]
    fn a_card_in_a_pane_fills_it_and_grows_with_it() {
        let _guard = crate::theme::THEME_MODE_LOCK.lock();
        let _mode = RoundedModeGuard::set(RoundedMode::On);
        for surface in [CoverCardSurface::Tinted, CoverCardSurface::Frosted] {
            for width in (PANE_MIN_CARD.width as u32..1900).step_by(7) {
                for height in [
                    PANE_MIN_CARD.height,
                    158.0,
                    172.0,
                    300.0,
                    420.0,
                    600.0,
                    900.0,
                    1400.0,
                ] {
                    let pane = Size::new(width as f32, height);
                    let (room, scale) = in_pane(pane, surface);
                    assert!((1.0..=2.0).contains(&scale));
                    let own = room.size();
                    let inside = inside_margin(pane);
                    assert!((own.width * scale - inside.width).abs() < 0.01);
                    assert!((own.height * scale - inside.height).abs() < 0.01);
                    let body = card_body(room, surface);
                    assert_eq!(body.width, own.width, "{surface} in {pane:?}");
                    let group = body.group_height();
                    assert!(
                        group + 2.0 * body.padding <= own.height + 0.01,
                        "{surface} in {pane:?}: {body:?}"
                    );
                    if scale > 1.0 {
                        assert!(body.slider.is_some(), "{surface} in {pane:?}");
                        assert_eq!(
                            body.tile.is_some(),
                            surface == CoverCardSurface::Frosted,
                            "{pane:?}"
                        );
                    }
                }
            }
        }
        // The narrowest pane with every control, on each surface: a hair
        // narrower and one goes (or, on Frosted, the cover moves above).
        let frosted = card_body(
            CardRoom::pane(Size::new(PANE_FROSTED_FULL_WIDTH, 172.0)),
            CoverCardSurface::Frosted,
        );
        let narrower = card_body(
            CardRoom::pane(Size::new(PANE_FROSTED_FULL_WIDTH - 1.0, 172.0)),
            CoverCardSurface::Frosted,
        );
        assert_eq!(
            (frosted.tile, frosted.slider),
            (Some(Tile::beside(140.0)), Some(FROSTED_VOLUME_LENGTH))
        );
        assert_eq!(narrower.slider, None);
        assert_eq!(
            PANE_MIN_CARD.height,
            Metrics::compact().height(TIGHT_PADDING) + 2.0 * PANE_MARGIN
        );
        assert_eq!(
            PANE_MIN_CARD.width,
            card_size(square(260.0), TINTED).width + 2.0 * PANE_MARGIN,
            "the card on the narrowest cover, and the margin"
        );
    }

    /// The narrowest card pane with every control on Tinted and Theme is just
    /// over the card on a [`COMPACT_COVER_WIDTH`] cover, so it takes that
    /// cover's steps, not the compact ones under it.
    #[test]
    fn the_full_pane_card_is_just_over_the_card_on_the_compact_step() {
        let on_cover = card_size(Size::new(COMPACT_COVER_WIDTH, 712.0), TINTED).width;
        assert!(
            on_cover < PANE_FULL_WIDTH && PANE_FULL_WIDTH - on_cover < 2.0,
            "{on_cover}"
        );
        let full = CardRoom::pane(Size::new(PANE_FULL_WIDTH, Metrics::FULL.height(PADDING)));
        assert!(!full.compact());
        assert!(card_body(full, TINTED).slider.is_some());
    }

    /// A card pane leaves the slot list's row inset around the card on every
    /// side (the owner: a card hugging the window's edges over
    /// the Queue "looks funny" beside its inset rows), in either corner mode,
    /// and the rows it reports for the toasts sit inside that margin.
    #[test]
    fn a_card_pane_leaves_the_rows_inset_around_the_card() {
        assert_eq!(PANE_MARGIN, widgets::slot_list::SLOT_CARD_INSET);
        for surface in [TINTED, CoverCardSurface::Frosted, CoverCardSurface::Theme] {
            for pane in [
                Size::new(587.0, 158.0),
                Size::new(1587.0, 300.0),
                Size::new(346.0, 668.0),
            ] {
                let (room, scale) = in_pane(pane, surface);
                let drawn = room.size() * scale;
                assert!(
                    (pane.width - drawn.width - 2.0 * PANE_MARGIN).abs() < 0.01,
                    "{surface} {pane:?}"
                );
                assert!(
                    (pane.height - drawn.height - 2.0 * PANE_MARGIN).abs() < 0.01,
                    "{surface} {pane:?}"
                );
                let (top, height) = rows_in_pane(pane, surface);
                assert!(
                    top >= PANE_MARGIN && top + height <= pane.height - PANE_MARGIN,
                    "{surface} {pane:?}"
                );
            }
        }
    }

    /// A tall pane stacks the Frosted card: the cover above the rows, as wide
    /// as they are while the pane's height allows, the two centred together.
    /// A wide pane keeps it beside them, and a pane with room for neither has
    /// no small cover.
    #[test]
    fn a_tall_pane_puts_the_small_cover_above_the_rows() {
        let body = |width, height| {
            let (room, _) = in_pane(Size::new(width, height), CoverCardSurface::Frosted);
            card_body(room, CoverCardSurface::Frosted)
        };
        // The owner's window split in four: the tall pane was an empty strip
        // of frost with the rows in its middle.
        let tall = body(346.0, 668.0);
        let inside = inside_margin(Size::new(346.0, 668.0)).width;
        assert_eq!(tall.tile, Some(Tile::above(inside - 2.0 * TIGHT_PADDING)));
        // Shorter: the cover takes what the rows leave.
        let squat = body(420.0, 420.0);
        let inside = inside_margin(Size::new(420.0, 420.0)).height;
        let side = inside - 2.0 * PADDING - TILE_GAP - squat.m.rows_height();
        assert_eq!(squat.tile, Some(Tile::above(side)));
        assert!(squat.slider.is_some(), "no control goes for the cover");
        // Too short for a cover as tall as the rows: the card beside them.
        assert_eq!(body(346.0, 200.0).tile, None);
        // A card with every control and the cover beside them fits: wide.
        for (width, height) in [
            (1200.0, 172.0 + 2.0 * PANE_MARGIN),
            (700.0, 668.0),
            (PANE_FROSTED_FULL_WIDTH + 2.0 * PANE_MARGIN, 500.0),
        ] {
            let tile = body(width, height).tile.expect("a small cover");
            assert!(!tile.above, "{width} x {height}");
        }
        // ... unless the pane is at least as tall as it is wide, where the
        // card would be a strip across its middle (553 x 668 was, beside a
        // 538 px pane that stacked with a cover four times its size).
        for (width, height) in [(640.0, 1300.0), (553.0, 668.0), (668.0, 668.0)] {
            let tile = body(width, height).tile.expect("a small cover");
            assert!(tile.above, "{width} x {height}");
        }
        // The other surfaces have no small cover, in any pane.
        let (room, _) = in_pane(Size::new(346.0, 668.0), TINTED);
        assert_eq!(card_body(room, TINTED).tile, None);
    }

    /// Over a cover the card never stacks, however tall that is.
    #[test]
    fn the_card_over_a_cover_never_stacks() {
        for width in (260..1200).step_by(9) {
            for height in [160.0, 400.0, 712.0, 1400.0] {
                let cover = Size::new(width as f32, height);
                let body = card_body(CardRoom::Cover(cover), CoverCardSurface::Frosted);
                assert!(body.tile.is_none_or(|tile| !tile.above), "{cover:?}");
            }
        }
    }

    /// Frosted sits everywhere Tinted sits: a cover has room for the card or
    /// not, whatever the surface.
    #[test]
    fn every_surface_fits_the_same_covers() {
        for width in [260.0, 380.0, 420.0, 471.0, 572.0, 712.0, 1587.0] {
            for height in 100..400 {
                let cover = Size::new(width, height as f32);
                for surface in [
                    CoverCardSurface::Tinted,
                    CoverCardSurface::Frosted,
                    CoverCardSurface::Theme,
                ] {
                    assert_eq!(
                        card_fits(cover),
                        cover.height >= card_size(cover, surface).height + 2.0 * CARD_MIN_GUTTER,
                        "{surface} on {cover:?}"
                    );
                }
            }
        }
        // A strip of a cover: the compact rows, the small cover as tall.
        let strip = card_body(
            CardRoom::Cover(Size::new(1587.0, 160.0)),
            CoverCardSurface::Frosted,
        );
        assert_eq!(strip.tile, Some(Tile::beside(108.0)));
        assert_eq!(strip.m, Metrics::compact());
    }

    /// The slide moves the resting card by its height and gutter, down from
    /// the bottom edge or up past the top one; the middle card drops out of
    /// its slot, its shadow with it.
    #[test]
    fn the_slide_takes_the_card_out_past_its_edge() {
        let cover = Rectangle::new(Point::new(0.0, 0.0), square(712.0));
        let rest = card_rect(cover, CoverCardPosition::Bottom, TINTED);
        let gone = card_slid_rect(cover, CoverCardPosition::Bottom, TINTED, 1.0);
        assert!((gone.y - (cover.y + cover.height)).abs() < 0.01);
        assert_eq!(gone.size(), rest.size());
        // Top goes until its shadow, which falls down into the cover, has
        // left it too: stopped on the edge, it left the shadow drawn along
        // the cover's top (iced draws a container whose bounds overlap its
        // clip by any amount, and f32 sums leave a few 1e-5 px on some
        // sizes, such as this 559 px square).
        let gone = card_slid_rect(cover, CoverCardPosition::Top, TINTED, 1.0);
        assert!((gone.y + gone.height + card_halo() - cover.y).abs() < 0.01);
        let odd = Rectangle::new(Point::new(0.0, 240.0), square(559.0));
        let gone = card_slid_rect(odd, CoverCardPosition::Top, TINTED, 1.0);
        assert!(gone.intersection(&odd).is_none(), "{gone:?} on {odd:?}");

        let slot = card_clip(cover, CoverCardPosition::Middle, TINTED);
        let gone = card_slid_rect(cover, CoverCardPosition::Middle, TINTED, 1.0);
        assert!(
            (gone.y - card_halo() - (slot.y + slot.height)).abs() < 0.01,
            "the card's shadow has left its slot: {gone:?} {slot:?}"
        );
        let half = card_slid_rect(cover, CoverCardPosition::Middle, TINTED, 0.5);
        let rest = card_rect(cover, CoverCardPosition::Middle, TINTED);
        assert!(half.y > rest.y && half.y < slot.y + slot.height);
    }

    /// Top and Bottom sit their gutter in from their edge; Middle centred on
    /// the cover's height. All three keep the width and the centring.
    #[test]
    fn the_three_positions_place_the_card_on_the_cover() {
        let cover = Rectangle::new(Point::new(100.0, 50.0), Size::new(900.0, 900.0));
        let card = card_rect(cover, CoverCardPosition::Bottom, TINTED);
        assert_eq!(card.width, CARD_MAX_WIDTH);
        assert!((card.center_x() - cover.center_x()).abs() < 0.01);
        assert!((cover.y + cover.height - (card.y + card.height) - 40.0).abs() < 0.01);
        let top = card_rect(cover, CoverCardPosition::Top, TINTED);
        assert!((top.y - (cover.y + 40.0)).abs() < 0.01);
        let middle = card_rect(cover, CoverCardPosition::Middle, TINTED);
        assert!((middle.center_y() - cover.center_y()).abs() < 0.01);
        for card in [top, middle] {
            assert_eq!(card.size(), top.size());
            assert_eq!(card.x, top.x);
        }
    }

    /// The card is clipped to the cover on its edges and to its own slot in
    /// the middle: its rest rect grown by its shadow's reach, cut to the
    /// cover, so it rises from under its own place and sweeps nothing.
    #[test]
    fn the_middle_card_is_clipped_to_its_slot_and_the_edges_to_the_cover() {
        let cover = Rectangle::new(Point::new(100.0, 50.0), Size::new(700.0, 700.0));
        for position in [CoverCardPosition::Top, CoverCardPosition::Bottom] {
            assert_eq!(card_clip(cover, position, TINTED), cover);
        }
        let rest = card_rect(cover, CoverCardPosition::Middle, TINTED);
        let slot = card_clip(cover, CoverCardPosition::Middle, TINTED);
        let halo = card_halo();
        assert!(halo > 0.0);
        assert!((slot.y - (rest.y - halo)).abs() < 0.01);
        assert!((slot.height - (rest.height + 2.0 * halo)).abs() < 0.01);
        assert!((slot.x - (rest.x - halo)).abs() < 0.01);
        // A short cover cuts the slot to itself.
        let strip = Rectangle::new(Point::new(0.0, 552.0), Size::new(1587.0, 160.0));
        let slot = card_clip(strip, CoverCardPosition::Middle, TINTED);
        assert!(slot.y >= strip.y && slot.y + slot.height <= strip.y + strip.height + 0.01);
        let rest = card_rect(strip, CoverCardPosition::Middle, TINTED);
        assert!((rest.center_y() - strip.center_y()).abs() < 0.01);
        assert!(rest.y >= strip.y && rest.y + rest.height <= strip.y + strip.height);
    }

    #[test]
    fn a_narrow_cover_keeps_a_margin_each_side() {
        let cover = Rectangle::new(Point::ORIGIN, Size::new(420.0, 420.0));
        let card = card_rect(cover, CoverCardPosition::Bottom, TINTED);
        assert!((card.width - (420.0 - 2.0 * card_margin(420.0))).abs() < 0.01);
    }

    /// The card on screen: laid out by the software renderer as the window
    /// lays it out (no GPU needed), and pressed or wheeled.
    mod on_screen {
        use iced::{
            Event, Point, Rectangle, Size,
            advanced::{
                Layout, Shell, Widget as _, layout,
                renderer::{Headless, Settings},
                shell::{Bus, Waker},
                widget::Tree,
            },
            mouse, window,
        };

        use super::{super::*, TINTED};
        use crate::widgets::{
            player_bar::mode_descriptor_tests::sample_data, pointer_gate::PointerGate,
        };

        async fn software_renderer() -> iced::Renderer {
            <iced::Renderer as Headless>::new(Settings::default(), Some("tiny-skia"))
                .await
                .expect("the software renderer needs no GPU")
        }

        /// A song playing 20 s into 3:20, with a queue behind it.
        fn playing_bar() -> PlayerBarViewData {
            let mut bar = sample_data();
            bar.track_title = "A Song".to_owned();
            bar.track_artist = "An Artist".to_owned();
            bar.has_queue = true;
            bar.playback_duration = 200;
            bar.playback_position = 20;
            bar
        }

        /// What `events` at `at` (card coordinates) send to the card drawn
        /// for `cover` from `bar`, behind the layer's gate `live` or not.
        fn card_events(
            renderer: &iced::Renderer,
            bar: &PlayerBarViewData,
            starred: Option<bool>,
            cover: Size,
            live: bool,
            events: &[Event],
            at: Point,
        ) -> Vec<PlayerBarMessage> {
            let ground = CardGround::Theme;
            card_on(
                renderer, bar, starred, ground, TINTED, cover, live, events, at,
            )
        }

        /// [`card_events`] on `ground`, at `surface`'s size.
        #[expect(
            clippy::too_many_arguments,
            reason = "what is drawn and what is done to it, for one test each"
        )]
        fn card_on(
            renderer: &iced::Renderer,
            bar: &PlayerBarViewData,
            starred: Option<bool>,
            ground: CardGround,
            surface: CoverCardSurface,
            cover: Size,
            live: bool,
            events: &[Event],
            at: Point,
        ) -> Vec<PlayerBarMessage> {
            let size = card_size(cover, surface);
            let mut card = PointerGate::new(
                cover_card(CoverCardData {
                    bar,
                    starred,
                    song_menu: (false, None),
                    has_local_path: false,
                    ground,
                    room: CardRoom::Cover(cover),
                    surface,
                    at_top: false,
                }),
                live,
            );
            let mut tree = Tree::new(&card);
            tree.diff(&mut card);
            card.layout(&mut tree, renderer, &layout::Limits::new(Size::ZERO, size));
            static HEADLESS: window::Headless = window::Headless;
            let mut bus = Bus::new();
            let laid_out = Layout::new(tree.size);
            for event in events {
                let mut shell = Shell::new(&HEADLESS, Waker::noop(), &mut bus);
                card.update(
                    &mut tree,
                    event,
                    laid_out,
                    mouse::Cursor::Available(at),
                    renderer,
                    &mut shell,
                    &Rectangle::with_size(size),
                );
            }
            bus.drain().map(|(message, _)| message).collect()
        }

        /// What one wheel notch at `at` sends to the playing song's card.
        fn wheel_at(
            renderer: &iced::Renderer,
            cover: Size,
            live: bool,
            at: Point,
        ) -> Vec<PlayerBarMessage> {
            card_events(
                renderer,
                &playing_bar(),
                Some(false),
                cover,
                live,
                &[Event::Mouse(mouse::Event::WheelScrolled {
                    delta: mouse::ScrollDelta::Lines { x: 0.0, y: 1.0 },
                })],
                at,
            )
        }

        /// The volume steps one wheel notch makes, read from what was sent.
        fn volume_steps(sent: &[PlayerBarMessage]) -> Vec<f32> {
            sent.iter()
                .filter_map(|message| match message {
                    PlayerBarMessage::ScrollVolume(step) => Some(*step),
                    _ => None,
                })
                .collect()
        }

        /// The wheel anywhere on the shown card sets the volume by the bar's
        /// own step, as anywhere on the docked bar: on the title, on the seek
        /// row's elapsed time, on the card's padding, and on the volume
        /// slider once (the slider takes it, the card adds no second step).
        #[tokio::test]
        async fn the_wheel_anywhere_on_the_card_sets_the_volume() {
            let renderer = software_renderer().await;
            let cover = Size::new(712.0, 712.0);
            let size = card_size(cover, TINTED);
            let Body { m, padding, .. } = card_body(CardRoom::Cover(cover), TINTED);
            let step = crate::widgets::volume_slider::wheel_step(mouse::ScrollDelta::Lines {
                x: 0.0,
                y: 1.0,
            });
            let seek_y = padding + m.song_row + m.row_gap + SEEK_ROW / 2.0;
            let spots = [
                ("the title", Point::new(padding + 30.0, padding + 10.0)),
                ("the elapsed time", Point::new(padding + 3.0, seek_y)),
                ("the padding", Point::new(4.0, size.height / 2.0)),
                (
                    "the volume slider",
                    Point::new(
                        size.width - padding - VOLUME_LENGTH / 2.0,
                        size.height - padding - m.transport_row / 2.0,
                    ),
                ),
            ];
            for (name, at) in spots {
                assert_eq!(
                    volume_steps(&wheel_at(&renderer, cover, true, at)),
                    vec![step],
                    "the wheel on {name} at {at:?} on a {size:?} card"
                );
            }
            // The compact card's volume is its icon alone; the wheel there
            // still sets it.
            let compact = Size::new(400.0, 400.0);
            let small = card_size(compact, TINTED);
            let Body { m, padding, .. } = card_body(CardRoom::Cover(compact), TINTED);
            let icon = Point::new(
                small.width - padding - SMALL_BUTTON / 2.0,
                small.height - padding - m.transport_row / 2.0,
            );
            assert_eq!(
                volume_steps(&wheel_at(&renderer, compact, true, icon)),
                vec![step]
            );
        }

        /// On Frosted the small cover is part of the card: the wheel on it
        /// sets the volume, and so it does with no picture landed yet.
        #[tokio::test]
        async fn the_wheel_on_the_small_cover_sets_the_volume() {
            let renderer = software_renderer().await;
            let cover = Size::new(712.0, 712.0);
            let size = card_size(cover, CoverCardSurface::Frosted);
            let step = crate::widgets::volume_slider::wheel_step(mouse::ScrollDelta::Lines {
                x: 0.0,
                y: 1.0,
            });
            let picture = || CardPictures {
                ground: image::Handle::from_rgba(1, 1, vec![90, 20, 20, 255]),
                tile: image::Handle::from_rgba(1, 1, vec![200, 40, 40, 255]),
            };
            for over in [None, Some(picture())] {
                let sent = card_on(
                    &renderer,
                    &playing_bar(),
                    Some(false),
                    CardGround::Frosted(Box::new(FrostedCover {
                        under: None,
                        over,
                        shown: 1.0,
                        station: false,
                    })),
                    CoverCardSurface::Frosted,
                    cover,
                    true,
                    &[Event::Mouse(mouse::Event::WheelScrolled {
                        delta: mouse::ScrollDelta::Lines { x: 0.0, y: 1.0 },
                    })],
                    Point::new(size.width - PADDING - 70.0, size.height / 2.0),
                );
                assert_eq!(volume_steps(&sent), vec![step]);
            }
        }

        /// A drag of the volume outlives a pane that stacks the card under it
        /// and another surface picked: the rows keep their place in the tree,
        /// so the release still commits the volume.
        #[tokio::test]
        async fn a_volume_drag_outlives_a_step_of_the_card() {
            let renderer = software_renderer().await;
            let bar = playing_bar();
            let card = |pane: Size, surface| {
                let (room, _) = in_pane(pane, surface);
                let card = cover_card(CoverCardData {
                    bar: &bar,
                    starred: Some(false),
                    song_menu: (false, None),
                    has_local_path: false,
                    ground: CardGround::Theme,
                    room,
                    surface,
                    at_top: false,
                });
                (card, room)
            };
            let frosted = CoverCardSurface::Frosted;
            let wide = Size::new(600.0, 172.0 + 2.0 * PANE_MARGIN);
            for (pane, surface) in [(Size::new(420.0, 420.0), frosted), (wide, TINTED)] {
                let (mut before, room) = card(wide, frosted);
                let mut tree = Tree::new(&before);
                tree.diff(&mut before);
                let size = room.size();
                let limits = layout::Limits::new(Size::ZERO, size);
                before.layout(&mut tree, &renderer, &limits);
                let Body { m, padding, .. } = card_body(room, frosted);
                let on_slider = Point::new(
                    size.width - padding - m.rows_height() - TILE_GAP - FROSTED_VOLUME_LENGTH / 2.0,
                    size.height - padding - m.transport_row / 2.0,
                );
                static HEADLESS: window::Headless = window::Headless;
                let mut bus = Bus::new();
                let [press, release] = click();
                let mut shell = Shell::new(&HEADLESS, Waker::noop(), &mut bus);
                before.update(
                    &mut tree,
                    &press,
                    Layout::new(size),
                    mouse::Cursor::Available(on_slider),
                    &renderer,
                    &mut shell,
                    &Rectangle::with_size(size),
                );
                let (mut after, room) = card(pane, surface);
                tree.diff(&mut after);
                let size = room.size();
                let limits = layout::Limits::new(Size::ZERO, size);
                after.layout(&mut tree, &renderer, &limits);
                let mut shell = Shell::new(&HEADLESS, Waker::noop(), &mut bus);
                after.update(
                    &mut tree,
                    &release,
                    Layout::new(size),
                    mouse::Cursor::Available(on_slider),
                    &renderer,
                    &mut shell,
                    &Rectangle::with_size(size),
                );
                let sent: Vec<_> = bus.drain().map(|(message, _)| message).collect();
                assert!(
                    matches!(sent.last(), Some(PlayerBarMessage::VolumeCommitted(_))),
                    "to {pane:?} on {surface}: {sent:?}"
                );
            }
        }

        /// The heart's centre on the full card over `cover`: left of the ⋯,
        /// at the song row's middle.
        fn heart_spot(cover: Size) -> Point {
            let size = card_size(cover, TINTED);
            let Body { m, padding, .. } = card_body(CardRoom::Cover(cover), TINTED);
            let right = size.width - Body::rows_inset(padding);
            Point::new(
                right - KEBAB_WIDTH - 4.0 - SMALL_BUTTON / 2.0,
                padding + m.song_row / 2.0,
            )
        }

        fn click() -> [Event; 2] {
            [
                Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
                Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
            ]
        }

        fn stars(sent: &[PlayerBarMessage]) -> usize {
            sent.iter()
                .filter(|message| {
                    matches!(
                        message,
                        PlayerBarMessage::StripContextAction(StripContextEntry::ToggleStar)
                    )
                })
                .count()
        }

        /// The heart stars the playing song; with no song playing (nothing
        /// queued) the card draws none, and a click there stars nothing (it
        /// toasted "No track is currently playing").
        #[tokio::test]
        async fn the_heart_is_there_only_for_a_song() {
            let renderer = software_renderer().await;
            let cover = Size::new(712.0, 712.0);
            let at = heart_spot(cover);
            let sent = card_events(
                &renderer,
                &playing_bar(),
                Some(false),
                cover,
                true,
                &click(),
                at,
            );
            assert_eq!(stars(&sent), 1, "{sent:?}");
            let sent = card_events(&renderer, &sample_data(), None, cover, true, &click(), at);
            assert_eq!(stars(&sent), 0, "{sent:?}");
        }

        /// A hidden card is inert (its layer's `PointerGate`): the wheel over
        /// where it sits reaches the cover, not the volume.
        #[tokio::test]
        async fn the_wheel_over_a_hidden_card_sets_nothing() {
            let renderer = software_renderer().await;
            let cover = Size::new(712.0, 712.0);
            let Body { padding, .. } = card_body(CardRoom::Cover(cover), TINTED);
            assert!(
                volume_steps(&wheel_at(
                    &renderer,
                    cover,
                    false,
                    Point::new(padding + 30.0, padding + 10.0)
                ))
                .is_empty()
            );
        }
    }

    /// A cover fades in over the one before it, which stays whole under it,
    /// and the glyph shows only where no picture does.
    #[test]
    fn a_new_cover_fades_in_over_the_last_one() {
        let picture = || {
            Some(CardPictures {
                ground: image::Handle::from_rgba(1, 1, vec![0; 4]),
                tile: image::Handle::from_rgba(1, 1, vec![0; 4]),
            })
        };
        let drawn = |under, over| {
            let cover = FrostedCover {
                under,
                over,
                shown: 0.25,
                station: false,
            };
            (cover.under_shown(), cover.glyph_shown())
        };
        assert_eq!(drawn(picture(), picture()), (1.0, 0.0));
        assert_eq!(drawn(None, picture()).1, 0.75, "the first cover");
        assert_eq!(drawn(picture(), None), (0.75, 0.25), "no cover follows");
        assert_eq!(drawn(None, None).1, 1.0);
    }

    /// The text takes the theme's main colour on a picture, its own tiers on
    /// the other grounds.
    #[test]
    fn the_small_text_is_brighter_on_a_picture() {
        let _guard = crate::theme::THEME_MODE_LOCK.lock();
        assert_eq!(Ink::on(TINTED).small, theme::fg2());
        assert_eq!(Ink::on(CoverCardSurface::Theme).dimmed, theme::fg4());
        let frosted = Ink::on(CoverCardSurface::Frosted);
        assert_eq!(frosted.small, cover_frost::small_ink(theme::fg0()));
        assert_eq!(frosted.main, theme::fg0());
    }

    /// A song's seek row counts down what is left; with nothing loaded it
    /// reads 0:00 at both ends, as the docked bar does (it read -0:00).
    #[test]
    fn the_remaining_time_counts_down_a_song_and_reads_0_00_with_none() {
        assert_eq!(remaining_time(20, 200), "-3:00");
        assert_eq!(remaining_time(0, 0), "0:00");
    }

    /// Previous and next are dimmed while there is nothing to skip to (no
    /// queue, no station), by the docked bar's own rule.
    #[test]
    fn the_skip_buttons_are_lit_by_the_bars_rule() {
        let _guard = crate::theme::THEME_MODE_LOCK.lock();
        let mut bar = widgets::player_bar::mode_descriptor_tests::sample_data();
        let ink = Ink::on(TINTED);
        assert!(!widgets::player_bar::skip_buttons_lit(&bar));
        assert_eq!(skip_color(&bar, ink), theme::fg4(), "dimmed");
        bar.has_queue = true;
        assert!(widgets::player_bar::skip_buttons_lit(&bar));
        assert_eq!(skip_color(&bar, ink), theme::fg0(), "lit");
        bar.has_queue = false;
        bar.is_radio = true;
        assert!(widgets::player_bar::skip_buttons_lit(&bar));
        assert_eq!(skip_color(&bar, ink), theme::fg0(), "a station");
    }

    #[test]
    fn a_small_cover_takes_the_shorter_card() {
        // 2 x 12 padding + 36 + 20 + 40 + 2 x 6 against 2 x 16 + 42 + 20 + 48
        // + 2 x 8: a third of a 372 px cover, not two fifths.
        assert_eq!(card_size(square(372.0), TINTED).height, 132.0);
        assert_eq!(card_size(square(712.0), TINTED).height, 158.0);
    }
}
