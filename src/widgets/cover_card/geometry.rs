//! The card's geometry: its rows' sizes, its body in a room (a cover or a
//! pane), its width steps, and its place, slide and clip on a cover.

use iced::widget::column;
use nokkvi_data::types::pane_layout::ChromeEdge;

use super::*;
use crate::widgets::pane_lines::{PANE_LINE, PANE_LINE_INSET};

/// The card's rows and buttons over a cover of one width.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Metrics {
    pub(super) song_row: f32,
    pub(super) transport_row: f32,
    pub(super) row_gap: f32,
    /// The title's size: a step over the queue rows beside the cover, so
    /// the card reads as the song, not one more row.
    pub(super) title: f32,
    pub(super) play: f32,
    pub(super) skip: f32,
}

impl Metrics {
    /// The full card, or in a compact room ([`CardRoom::compact`]) a shorter
    /// one: it covers a third of a small cover instead of two fifths. A flat
    /// play button is a step smaller than a round one, whose corners it
    /// fills.
    fn for_room(room: CardRoom) -> Self {
        if room.compact() {
            Self::COMPACT
        } else {
            Self::full()
        }
    }

    /// The full card's.
    fn full() -> Self {
        Self {
            play: if theme::is_rounded_for_player() {
                Self::FULL.play
            } else {
                44.0
            },
            ..Self::FULL
        }
    }

    /// The full card, its play button round ([`Self::full`] gives a flat
    /// one).
    pub(super) const FULL: Self = Self {
        song_row: 42.0,
        transport_row: 48.0,
        row_gap: 8.0,
        title: 17.0,
        play: 48.0,
        skip: 36.0,
    };

    /// The shorter card. Its row gaps are tight so the song row can hold both
    /// its lines (`the_song_row_holds_both_its_lines`) at the same height.
    pub(super) const COMPACT: Self = Self {
        song_row: 40.0,
        transport_row: 40.0,
        row_gap: 4.0,
        title: 15.5,
        play: 40.0,
        skip: 32.0,
    };

    /// These rows with the small cover beside or above them,
    /// [`COVER_ROW_GAP`] apart.
    const fn with_cover(self) -> Self {
        Self {
            row_gap: COVER_ROW_GAP,
            ..self
        }
    }

    /// The three rows' height, gaps included.
    pub(super) const fn rows_height(self) -> f32 {
        self.song_row + SEEK_ROW + self.transport_row + 2.0 * self.row_gap
    }

    /// The card's height with these rows inside `padding`.
    pub(super) const fn height(self, padding: f32) -> f32 {
        2.0 * padding + self.rows_height()
    }

    /// The width the transport row needs with `side` px on its wider side,
    /// [`SIDE_CLEAR`] of the transport: its two sides are as wide as each
    /// other, so the transport stays centred between them.
    fn transport_needs(self, side: f32) -> f32 {
        self.transport_width() + 2.0 * (side + SIDE_CLEAR)
    }

    /// Previous, play and next.
    const fn transport_width(self) -> f32 {
        2.0 * self.skip + self.play + 2.0 * TRANSPORT_GAP
    }
}

/// The width of shuffle and repeat on their side of the transport row.
pub(super) const MODES_SIDE: f32 = 2.0 * SMALL_BUTTON + MODES_GAP;

/// The width of the volume's icon and a slider `length` long on theirs.
pub(super) const fn volume_side(length: f32) -> f32 {
    SMALL_BUTTON + VOLUME_GAP + length + BUTTON_INSET
}

/// The card's inset from the cover's sides, as a share of its width, held
/// between [`SIDE_MARGIN_MIN`] and [`SIDE_MARGIN_MAX`].
const SIDE_MARGIN: f32 = 0.04;
const SIDE_MARGIN_MIN: f32 = 16.0;
const SIDE_MARGIN_MAX: f32 = 32.0;

pub(super) fn card_margin(cover_width: f32) -> f32 {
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
pub(super) const CARD_MIN_GUTTER: f32 = 12.0;

/// The card's padding, and the tighter one of a narrow or short cover's.
pub(super) const PADDING: f32 = 16.0;
pub(super) const TIGHT_PADDING: f32 = 12.0;

/// The small cover's place on the card.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Tile {
    pub(super) side: f32,
    /// Above the rows, centred (a stacked pane's), not at the card's right.
    pub(super) above: bool,
}

impl Tile {
    pub(super) const fn beside(side: f32) -> Self {
        Self { side, above: false }
    }

    pub(super) const fn above(side: f32) -> Self {
        Self { side, above: true }
    }
}

/// The card in one room: what its size and its drawing both read, so the two
/// can't disagree on a step. The same on every Card Surface, which picks only
/// what the card is drawn on.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Body {
    pub(super) m: Metrics,
    /// From the card's left and right edges to its text.
    pub(super) padding: f32,
    /// From its top and bottom edges to what it holds, and from its right
    /// edge to a small cover there: the padding, or less on a short card.
    pub(super) inset: f32,
    pub(super) width: f32,
    /// The small cover: as tall as the rows beside them, or above them as
    /// wide as they are. `None` where it has none.
    pub(super) tile: Option<Tile>,
    /// The volume slider's length, or `None` for its icon alone.
    pub(super) slider: Option<f32>,
    /// The wide form's three columns; `None` on every other card, whose rows
    /// stand one under another.
    pub(super) columns: Option<Columns>,
    /// What a short card's one line over its seek row holds; `None` on a tall
    /// card, and on a short one wide enough for the columns.
    pub(super) short: Option<ShortLine>,
}

/// The wide card's lines, from the top of its group: how tall it is, and the
/// middles of its two lines.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Lines {
    height: f32,
    /// The transport between shuffle and repeat, and the mode keys.
    upper: f32,
    /// The seek row, and the volume.
    lower: f32,
    /// Where the song's heart and stars are.
    song: SongLines,
    /// From the card's edges to its small cover ([`Body::inset`]), and from
    /// that cover to the right column.
    inset: f32,
    to_cover: f32,
}

/// Where the wide card has the song's stars and heart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SongLines {
    /// On the lower line, under the song on the upper one.
    Under,
    /// On the upper line after the song, which stands on the card's middle: a
    /// short card has no line to spare under it. The song's room is the one
    /// it has at the step, however wide the card, so they are with the song
    /// and stand still from one song to the next ([`Columns::song_end`]).
    Beside,
}

/// The wide card at the dock's height, the tall card's least.
const WIDE_LINES: Lines = Lines {
    height: PANE_MIN_CARD.height,
    upper: 52.0,
    lower: 94.0,
    song: SongLines::Under,
    inset: TIGHT_PADDING,
    to_cover: 16.0,
};

/// ... and at the short dock's: the short card's rows ([`short_body`]), so
/// neither moves up or down as the card widens past the step.
const SHORT_WIDE_LINES: Lines = Lines {
    height: SHORT_CARD,
    upper: SHORT_INSET + Metrics::COMPACT.song_row / 2.0,
    lower: SHORT_CARD - SHORT_INSET - SEEK_ROW / 2.0,
    song: SongLines::Beside,
    inset: SHORT_INSET,
    to_cover: TILE_GAP - BUTTON_INSET,
};

/// The wide card: the song at the left, the transport over the seek row in
/// the middle, the mode keys over the volume at the right, and the small cover
/// at the card's right end. A tall card stretched this far is a title at one
/// end and its cover a screen away from it, over a seek row that reads as a
/// divider.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Columns {
    pub(super) lines: Lines,
    /// The middle column's width, centred on the card.
    pub(super) middle: f32,
    /// The width at either side of it: the song's column, and what the keys
    /// and the volume share with the small cover.
    pub(super) side: f32,
}

/// The middle column takes a third of the card, up to this. The narrowest wide
/// card gives it 380 px ([`wide_step`]).
const MIDDLE_MAX: f32 = 860.0;
/// Between two columns.
const COLUMN_GAP: f32 = 24.0;
/// Between the heart's button and the quality line beside it.
const QUALITY_GAP: f32 = 8.0;
/// The most keys that can stand in the wide card's row: every mode's.
const ROW_KEYS: usize = 2 * COLUMN_KEYS;

/// The width of a full row of keys, each `key` wide.
const fn key_row(key: f32) -> f32 {
    ROW_KEYS as f32 * key + (ROW_KEYS - 1) as f32 * KEY_GAP
}

/// What the app menu takes of the keys' line beside them.
const fn app_menu_beside_keys(app_menu: bool) -> f32 {
    if app_menu {
        SMALL_BUTTON + KEY_GAP
    } else {
        0.0
    }
}

/// The narrowest wide card: the one whose right column holds every mode key
/// at its smaller size, and the app menu where the card carries it, by a
/// middle column of a third of the card ([`Columns::on`]). A narrower one is
/// tall.
pub(super) const fn wide_step(app_menu: bool) -> f32 {
    let cover = WIDE_LINES.height - 2.0 * WIDE_LINES.inset;
    let right = key_row(KEY_WIDTH) + app_menu_beside_keys(app_menu);
    3.0 * (right + WIDE_LINES.to_cover + cover + COLUMN_GAP + TIGHT_PADDING)
}

impl Columns {
    fn on(width: f32, lines: Lines) -> Self {
        let middle = (width / 3.0).min(MIDDLE_MAX);
        Self {
            lines,
            middle,
            side: (width - 2.0 * TIGHT_PADDING - middle) / 2.0 - COLUMN_GAP,
        }
    }

    /// How far the song's text goes where its heart stands beside it, from
    /// the text's left edge: up to the heart at the end of the column of the
    /// narrowest wide card.
    fn song_end(self) -> f32 {
        let at_the_step = Self::on(wide_step(false), self.lines).side;
        at_the_step.min(self.side) - SMALL_BUTTON - SONG_ROW_GAP
    }

    /// The small cover's side: as tall as the card inside its inset.
    pub(super) fn cover(self) -> f32 {
        self.lines.height - 2.0 * self.lines.inset
    }

    /// The side of a mode key: as large as a button of the card where the
    /// right column has the width for a row of them. The tall card's column,
    /// on a short one too, whose smaller cover leaves more: a window dragged
    /// lower changes no key.
    pub(super) fn key(self, app_menu: bool) -> f32 {
        let cover = WIDE_LINES.height - 2.0 * WIDE_LINES.inset;
        let right = self.side - cover - WIDE_LINES.to_cover;
        if right - app_menu_beside_keys(app_menu) >= key_row(SMALL_BUTTON) {
            SMALL_BUTTON
        } else {
            KEY_WIDTH
        }
    }
}

impl Body {
    /// The height of what the card holds, inside its inset: its rows, or
    /// the wide card's lines, or the short one's line and seek row.
    pub(super) fn rows_height(&self) -> f32 {
        match (self.columns, self.short) {
            (Some(columns), _) => columns.cover(),
            (None, Some(_)) => SHORT_CARD - 2.0 * SHORT_INSET,
            (None, None) => self.m.rows_height(),
        }
    }

    /// The rows' inset from the card's sides: the padding less
    /// [`BUTTON_INSET`], where the buttons' glyphs line up with the text.
    pub(super) fn rows_inset(padding: f32) -> f32 {
        padding - BUTTON_INSET
    }

    /// The width the rows get on a card `width` wide with `beside` px of a
    /// small cover at their right, its gap included: from the glyphs' inset
    /// on one side to the other's. The steps and the drawing both read it.
    pub(super) fn rows_width(width: f32, padding: f32, beside: f32) -> f32 {
        width - 2.0 * Self::rows_inset(padding) - beside
    }

    /// What a small cover beside the rows takes of the card's width inside its
    /// padding, its gap included; 0 for one above them, or none.
    pub(super) fn beside(&self) -> f32 {
        self.tile.filter(|tile| !tile.above).map_or(0.0, |tile| {
            TILE_GAP + tile.side - (self.padding - self.inset)
        })
    }

    /// The width of the rows, from the glyphs' inset on one side to the
    /// other's, with no mode key beside them.
    pub(super) fn rows(&self) -> f32 {
        Self::rows_width(self.width, self.padding, self.beside())
    }

    /// The height of the rows and a small cover above them.
    pub(super) fn group_height(&self) -> f32 {
        self.rows_height() + self.above_the_rows()
    }

    /// The height a small cover above the rows takes, its gap included.
    pub(super) fn above_the_rows(&self) -> f32 {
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
    /// The playing cover, whole, in Theater Mode's split: the card there draws
    /// no small one, and is narrower by it. Two copies of one picture touching
    /// look like a mistake.
    PlainCover(Size),
    /// A pane of its own, which it fills.
    Pane { size: Size, form: PaneForm },
}

/// How the card is laid out in a pane; [`in_pane`] picks it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PaneForm {
    /// The small cover beside the rows, or none, by the width.
    Beside,
    /// The small cover above the rows: a pane at least as tall as wide, or
    /// too narrow for it beside every control.
    Stacked,
    /// Three columns ([`Columns`]): a wide, low pane, the dock's too.
    Wide,
    /// One line over the seek row, on a card lower than the least tall one: a
    /// low window's ([`SHORT_CARD`]).
    Short(ShortLine),
    /// The same as wide as [`Self::Wide`], in its columns.
    ShortWide,
}

/// What a short card's line has the room for beside the song, previous, play
/// and next, and the three dots: each adds one thing to the last. By the
/// card's width and the app menu alone ([`Self::on`]), never by the song.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum ShortLine {
    Least,
    Heart,
    Cover,
    /// The volume, with its slider: the wheel sets it on every card, so an
    /// icon alone would only cost the title its width.
    Volume,
    /// The transport in the middle, as on a wider card.
    Centred,
    /// Shuffle and repeat, one at either side of it as in the wide card's
    /// columns: nothing that stood there moves for them.
    Modes,
}

impl ShortLine {
    const GROWING: [Self; 5] = [
        Self::Heart,
        Self::Cover,
        Self::Volume,
        Self::Centred,
        Self::Modes,
    ];

    /// The least title each step leaves: a longer one the wider the card, but
    /// for the small cover's.
    const fn least_title(self) -> f32 {
        match self {
            Self::Least => 0.0,
            Self::Heart => 175.0,
            Self::Cover => 124.0,
            Self::Volume => 199.0,
            Self::Centred | Self::Modes => 225.0,
        }
    }

    /// What a card `width` wide has the room for.
    fn on(width: f32, app_menu: bool) -> Self {
        Self::GROWING
            .into_iter()
            .take_while(|line| line.title(width, app_menu) >= line.least_title())
            .last()
            .unwrap_or(Self::Least)
    }

    /// What stands left of the three dots, from them on: the app menu, the
    /// heart and the volume. 0 for one the line has not.
    fn parts(self, app_menu: bool) -> [f32; 3] {
        let held = |held: bool, width: f32| if held { width } else { 0.0 };
        [
            held(app_menu, SMALL_BUTTON),
            held(self >= Self::Heart, SMALL_BUTTON),
            held(self >= Self::Volume, volume_side(VOLUME_LENGTH)),
        ]
    }

    /// What shuffle, or repeat, takes of its side of the transport.
    fn beside_the_transport(self) -> f32 {
        if self >= Self::Modes {
            SIDE_CLEAR + SMALL_BUTTON
        } else {
            0.0
        }
    }

    /// The boxes of the three dots and of [`Self::parts`] on a line that ends
    /// at `end`, its middle `upper`: the dots' own air is the gap before
    /// them, [`SONG_ROW_GAP`] stands between the others. A part the line has
    /// not has no width.
    fn seats(self, app_menu: bool, end: f32, upper: f32) -> (Rectangle, [Rectangle; 3]) {
        let dots = centred(end - SHORT_DOTS, upper, SMALL_BUTTON, SMALL_BUTTON);
        let (mut end, mut gap) = (dots.x, 0.0);
        let parts = self.parts(app_menu).map(|width| {
            if width <= 0.0 {
                return Rectangle {
                    x: end,
                    ..Rectangle::default()
                };
            }
            end -= gap + width;
            gap = SONG_ROW_GAP;
            centred(end, upper, width, SMALL_BUTTON)
        });
        (dots, parts)
    }

    /// The width of the title on a card `width` wide.
    fn title(self, width: f32, app_menu: bool) -> f32 {
        let cover = if self >= Self::Cover {
            TILE_GAP - (TIGHT_PADDING - SHORT_INSET) + SHORT_CARD - 2.0 * SHORT_INSET
        } else {
            0.0
        };
        let rows = Body::rows_width(width, TIGHT_PADDING, cover);
        let (_, [.., leftmost]) = self.seats(app_menu, 0.0, 0.0);
        let right = -leftmost.x;
        let transport = Metrics::COMPACT.transport_width();
        let before = if self >= Self::Centred {
            // Only where its right side holds what stands there.
            let side = (rows - transport) / 2.0 - self.beside_the_transport();
            if side < SIDE_CLEAR + right {
                return 0.0;
            }
            side
        } else {
            rows - right - TRANSPORT_GAP - transport
        };
        before - SIDE_CLEAR - BUTTON_INSET
    }
}

impl CardRoom {
    /// The cover whose width steps the card takes ([`COMPACT_COVER_WIDTH`]
    /// and the rest): the one under it, or in a pane the one a card this
    /// wide would be inset in.
    pub(super) fn cover_width(self) -> f32 {
        match self {
            Self::Cover(cover) | Self::PlainCover(cover) => cover.width,
            // [`card_margin`] undone: the share, held to its bounds.
            Self::Pane { size, .. } => (size.width / (1.0 - 2.0 * SIDE_MARGIN))
                .max(size.width + 2.0 * SIDE_MARGIN_MIN)
                .min(size.width + 2.0 * SIDE_MARGIN_MAX),
        }
    }

    /// Under [`COMPACT_COVER_WIDTH`]: the compact rows, no album in the
    /// subtitle, and the volume as its icon alone. The width alone decides
    /// it: a short cover takes the compact rows and keeps both ([`rows_for`]).
    pub(super) fn compact(self) -> bool {
        self.cover_width() < COMPACT_COVER_WIDTH
    }

    /// Under [`NARROW_COVER_WIDTH`]: shuffle and repeat leave the transport
    /// row for the ellipsis menu.
    ///
    /// A short card's line drops them sooner ([`ShortLine::Modes`]).
    pub(super) fn narrow(self) -> bool {
        match self.short() {
            Some(line) => line < ShortLine::Modes,
            None => self.cover_width() < NARROW_COVER_WIDTH,
        }
    }

    /// The wide form's three columns, on a tall card or a short one.
    pub(super) fn wide(self) -> bool {
        match self {
            Self::Pane { form, .. } => match form {
                PaneForm::Wide | PaneForm::ShortWide => true,
                PaneForm::Beside | PaneForm::Stacked | PaneForm::Short(_) => false,
            },
            Self::Cover(_) | Self::PlainCover(_) => false,
        }
    }

    /// The low card of a low window, in rows or in columns.
    pub(crate) fn is_low(self) -> bool {
        matches!(
            self,
            Self::Pane {
                form: PaneForm::Short(_) | PaneForm::ShortWide,
                ..
            }
        )
    }

    /// What the one line of a short card holds; `None` on every other card,
    /// the one in columns too.
    pub(super) fn short(self) -> Option<ShortLine> {
        match self {
            Self::Pane {
                form: PaneForm::Short(line),
                ..
            } => Some(line),
            Self::Pane { .. } | Self::Cover(_) | Self::PlainCover(_) => None,
        }
    }

    /// The Card Mode Keys setting as it goes for the card here: a short
    /// card's one line has no room for a key, and its three dots list every
    /// mode.
    pub(super) fn mode_keys(self, set: CoverCardKeys) -> CoverCardKeys {
        if self.short().is_some() {
            CoverCardKeys::None
        } else {
            set
        }
    }

    /// The card in it, `body` its own.
    pub(super) fn card(self, body: &Body) -> Size {
        match self {
            Self::Cover(_) | Self::PlainCover(_) => {
                Size::new(body.width, body.m.height(body.padding))
            }
            Self::Pane { size, .. } => size,
        }
    }

    /// The width the card takes, up to [`CARD_MAX_WIDTH`] on a cover.
    fn card_width(self) -> f32 {
        match self {
            Self::Cover(cover) => {
                (cover.width - 2.0 * card_margin(cover.width)).clamp(0.0, CARD_MAX_WIDTH)
            }
            Self::PlainCover(cover) => (cover.width - 2.0 * card_margin(cover.width)).clamp(
                0.0,
                CARD_MAX_WIDTH - TILE_GAP - Metrics::FULL.with_cover().rows_height(),
            ),
            Self::Pane { size, .. } => size.width,
        }
    }

    /// Whether a card `height` tall fits, with its usual gutters on a cover.
    fn fits(self, height: f32) -> bool {
        match self {
            Self::Cover(cover) | Self::PlainCover(cover) => {
                cover.height >= height + 2.0 * usual_gutter(cover.width)
            }
            Self::Pane { size, .. } => size.height >= height,
        }
    }

    /// Where `body`'s rows (with a small cover above them) start, from the
    /// card's top: at its padding on a cover; centred in a pane, which the
    /// card fills. The drawing and [`rows_in_pane`] both read it.
    pub(super) fn group_top(self, body: &Body) -> f32 {
        match self {
            Self::Cover(_) | Self::PlainCover(_) => body.padding,
            Self::Pane { size, .. } => ((size.height - body.group_height()) / 2.0).max(0.0),
        }
    }

    /// The card's padding in it, before a short one tightens it.
    pub(super) fn padding(self) -> f32 {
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
        (Metrics::COMPACT, TIGHT_PADDING)
    }
}

/// The card in a stacked pane of its own, its small cover above the rows: as
/// wide as they are, or as tall as they leave it, and never smaller than it is
/// drawn beside them. `None` where the pane is too short for that.
fn stacked_body(room: CardRoom) -> Option<Body> {
    let CardRoom::Pane { size, .. } = room else {
        return None;
    };
    let usual = Metrics::for_room(room).with_cover();
    let slider = {
        let rows = Body::rows_width(size.width, room.padding(), 0.0);
        let fits = rows >= usual.transport_needs(volume_side(VOLUME_LENGTH));
        (fits && !room.compact()).then_some(VOLUME_LENGTH)
    };
    [(usual, room.padding()), (Metrics::COMPACT, TIGHT_PADDING)]
        .into_iter()
        .find_map(|(m, padding)| {
            let rows = m.rows_height();
            let side =
                (size.width - 2.0 * padding).min(size.height - 2.0 * padding - TILE_GAP - rows);
            (side >= rows).then_some(Body {
                m,
                padding,
                inset: padding,
                width: size.width,
                tile: Some(Tile::above(side)),
                slider,
                columns: None,
                short: None,
            })
        })
}

/// The card in `room`. The cover's width picks the full rows or the compact
/// ones, and keeps the album and the volume slider ([`COMPACT_COVER_WIDTH`]).
/// The rows share the card with the small cover while that leaves them room,
/// and the small cover gives way before the controls do: first the volume
/// slider goes to its icon (under a 598 px cover), then the small cover
/// (under 498 px), and the rows have the card to themselves. In a stacked
/// pane it goes above the rows instead ([`stacked_body`]), and on a wide card
/// it ends the third of three columns ([`Columns`]).
pub(super) fn card_body(room: CardRoom) -> Body {
    if let CardRoom::Pane { size, form } = room {
        match form {
            PaneForm::Stacked => {
                if let Some(body) = stacked_body(room) {
                    return body;
                }
            }
            PaneForm::Wide => return wide_body(size.width, Metrics::full(), WIDE_LINES),
            PaneForm::ShortWide => {
                return wide_body(size.width, Metrics::COMPACT, SHORT_WIDE_LINES);
            }
            PaneForm::Short(line) => return short_body(size.width, line),
            PaneForm::Beside => {}
        }
    }
    let width = room.card_width();
    let (m, padding) = rows_for(room, Metrics::for_room(room).with_cover());
    let tile = m.rows_height();
    let rows = Body::rows_width(width, padding, TILE_GAP + tile);
    let plain = matches!(room, CardRoom::PlainCover(_));
    if room.compact() || plain || rows < m.transport_needs(MODES_SIDE) {
        let (m, padding) = rows_for(room, Metrics::for_room(room));
        let has_slider = !room.compact()
            && (!plain
                || Body::rows_width(width, padding, 0.0)
                    >= m.transport_needs(volume_side(VOLUME_LENGTH)));
        return Body {
            m,
            padding,
            inset: padding,
            width,
            tile: None,
            slider: has_slider.then_some(VOLUME_LENGTH),
            columns: None,
            short: None,
        };
    }
    let fits_slider = rows >= m.transport_needs(volume_side(VOLUME_LENGTH));
    Body {
        m,
        padding,
        inset: padding,
        width,
        tile: Some(Tile::beside(tile)),
        slider: fits_slider.then_some(VOLUME_LENGTH),
        columns: None,
        short: None,
    }
}

/// The wide card `width` px wide on `lines`, its buttons and texts `m`'s.
fn wide_body(width: f32, m: Metrics, lines: Lines) -> Body {
    let columns = Columns::on(width, lines);
    Body {
        m,
        padding: TIGHT_PADDING,
        inset: lines.inset,
        width,
        tile: Some(Tile::beside(columns.cover())),
        slider: Some(WIDE_VOLUME_LENGTH),
        columns: Some(columns),
        short: None,
    }
}

/// The short card `width` px wide: the song, the transport and `line` on one
/// line over the seek row, and the small cover at its right end as tall as
/// both. Its corners follow the card's, [`SHORT_INSET`] inside them.
fn short_body(width: f32, line: ShortLine) -> Body {
    let cover = SHORT_CARD - 2.0 * SHORT_INSET;
    Body {
        m: Metrics::COMPACT,
        padding: TIGHT_PADDING,
        inset: SHORT_INSET,
        width,
        tile: (line >= ShortLine::Cover).then_some(Tile::beside(cover)),
        // Where the line has no room for it too: whether it is drawn is its
        // seat's to say (`Placed`).
        slider: Some(VOLUME_LENGTH),
        columns: None,
        short: Some(line),
    }
}

/// Whether the card in `room` draws its small cover: what asks for the
/// playing cover's pictures, and for that cover at full size.
pub(crate) fn draws_small_cover(room: CardRoom) -> bool {
    card_body(room).tile.is_some()
}

/// Whether the card in `room` has its small cover above the controls, where
/// Draw Over the Card's Cover has something to choose
/// ([`CardVisualizer::spot`]).
pub(crate) fn stacks_small_cover(room: CardRoom) -> bool {
    card_body(room).tile.is_some_and(|tile| tile.above)
}

/// The card's size over `cover`.
pub(super) fn card_size(cover: Size) -> Size {
    card_size_in(CardRoom::Cover(cover))
}

/// The card's size in `room`.
pub(crate) fn card_size_in(room: CardRoom) -> Size {
    room.card(&card_body(room))
}

/// The space a card pane leaves between its edges and the card on the sides
/// with no other pane beyond them (`Nokkvi::card_pane_margin`; the gap
/// between two panes is the space on the others): the slot list's row cards'
/// inset, so the card reads as one more card beside or under the rows, never
/// as a slab against the window's edges.
pub(crate) const PANE_MARGIN: f32 = widgets::slot_list::SLOT_CARD_INSET;

/// The least card in a pane of its own, its pane's margin not counted: the
/// compact rows in the tight padding, as wide as the card on the narrowest
/// cover it sits on (`CARD_MIN_COVER_WIDTH`).
pub(crate) const PANE_MIN_CARD: Size = Size::new(228.0, 132.0);

/// The height of the short card, a low window's
/// (`Nokkvi::card_least_height`), as wide at the least as the tall one: the
/// compact card's line and the seek row, [`SHORT_INSET`] inside it.
pub(crate) const SHORT_CARD: f32 = 2.0 * SHORT_INSET + Metrics::COMPACT.song_row + SEEK_ROW;

/// Between a docked card and the page: the gap between two panes, with the
/// hairline in it ([`dock_frame`]), so a card docked along an edge sits where
/// a Now Playing Card pane as tall as the card has it.
pub(crate) const DOCK_GAP: f32 = crate::state::PANE_SPACING;

/// The band a docked card `card` tall takes from the page: the gap, the card,
/// and the margin a card's pane keeps to the edge.
pub(crate) const fn dock_band(card: f32) -> f32 {
    DOCK_GAP + card + PANE_MARGIN
}

/// The band the tall card is docked in, and the short one's.
pub(crate) const DOCK_BAND: f32 = dock_band(PANE_MIN_CARD.height);
pub(crate) const SHORT_DOCK_BAND: f32 = dock_band(SHORT_CARD);

/// What a card docked on `edge` leaves free of its band on each side: the gap
/// on the page's side, whichever that is, and [`PANE_MARGIN`] on the others.
fn dock_margin(edge: ChromeEdge) -> iced::Padding {
    let margin = iced::Padding::new(PANE_MARGIN);
    match edge {
        ChromeEdge::Bottom => margin.top(DOCK_GAP),
        ChromeEdge::Top => margin.bottom(DOCK_GAP),
    }
}

/// Where the card sits in `band`, the room the dock on `edge` takes.
pub(crate) fn docked_in(band: Rectangle, edge: ChromeEdge) -> Rectangle {
    let margin = dock_margin(edge);
    Rectangle {
        x: band.x + margin.left,
        y: band.y + margin.top,
        width: (band.width - margin.x()).max(0.0),
        height: (band.height - margin.y()).max(0.0),
    }
}

/// The card docked on `edge`, in the band it takes there ([`docked_in`]): on
/// the ground the panes stand on, with a split's hairline in the gap to the
/// page.
pub(crate) fn dock_frame<'a, M: 'a>(
    card: impl iced::Widget<M> + 'a,
    edge: ChromeEdge,
) -> Element<'a, M> {
    let hairline = container(Space::new().width(Length::Fill).height(PANE_LINE)).style(|_theme| {
        container::Style {
            background: Some(theme::border().into()),
            ..container::Style::default()
        }
    });
    let gap = container(hairline)
        .padding(iced::Padding::default().top(PANE_LINE_INSET))
        .width(Length::Fill)
        .height(DOCK_GAP);
    let margin = dock_margin(edge);
    let framed = match edge {
        ChromeEdge::Bottom => column![gap, container(card).padding(margin.top(0.0))],
        ChromeEdge::Top => column![container(card).padding(margin.bottom(0.0)), gap],
    };
    container(framed)
        .width(Length::Fill)
        .style(|_theme| container::Style {
            background: Some(theme::bg0_hard().into()),
            ..container::Style::default()
        })
        .boxed()
}

/// The card drawn in its pane, at the scale [`in_pane`] gives: inside the
/// pane's `margin` (`Nokkvi::card_pane_margin`).
pub(crate) fn pane_frame<'a, M: 'a>(
    card: impl iced::Widget<M> + 'a,
    margin: iced::Padding,
) -> Element<'a, M> {
    container(card).padding(margin).boxed()
}

/// The card as a pane's own panel, `card` what the pane leaves it inside its
/// margin (`Nokkvi::card_pane_rect`): the room it is fitted to there, at its
/// own size, and how many times that size it is drawn. It is drawn as large
/// as the pane has room for with every control and the small cover: every
/// size on the card is a constant, so in a big pane it would be small print
/// in the middle (as the player bar in its pane, `player_bar::pane_scale`).
/// The caller draws it inside the margin ([`pane_frame`]).
pub(crate) fn in_pane(pane: Size) -> (CardRoom, f32) {
    in_pane_with(pane, carries_app_menu())
}

/// Whether the card carries the app menu: no navigation is drawn that would
/// (`Nokkvi::bar_has_app_menu`, which says what the card draws; by the time
/// anything is measured the two agree).
fn carries_app_menu() -> bool {
    use nokkvi_data::types::player_settings::NavLayout;
    theme::nav_layout() == NavLayout::None && !theme::nav_in_pane()
}

/// [`in_pane`] of a card with the app menu on it, or without.
pub(super) fn in_pane_with(pane: Size, app_menu: bool) -> (CardRoom, f32) {
    let scale = |whole: Size| {
        let scale = (pane.width / whole.width).min(pane.height / whole.height);
        if scale.is_finite() {
            scale.clamp(1.0, widgets::player_bar::PANE_SCALE_MAX)
        } else {
            1.0
        }
    };
    let drawn = |whole: Size, form: PaneForm| {
        let scale = scale(whole);
        // Drawn larger, it has the whole of what it was fitted to: divided
        // back, a hair of it is lost to rounding at some sizes, and the card
        // took the compact rows there.
        let own = |pane: f32, whole: f32| {
            let own = pane / scale;
            if scale > 1.0 { own.max(whole) } else { own }
        };
        let size = Size::new(own(pane.width, whole.width), own(pane.height, whole.height));
        (CardRoom::Pane { size, form }, scale)
    };
    // Lower than the least tall card, a low window's or a cramped pane's: the
    // short one. By the height alone, so a docked card and a pane's as low are
    // one card. Half a pixel of slack: a pane drawn larger loses a hair of its
    // height to rounding.
    if pane.height < PANE_MIN_CARD.height - 0.5 {
        let wide = wide_step(app_menu);
        if pane.width >= wide {
            return drawn(Size::new(wide, SHORT_CARD), PaneForm::ShortWide);
        }
        let whole = Size::new(SHORT_FULL_WIDTH, SHORT_CARD);
        let (room, scale) = drawn(whole, PaneForm::Short(ShortLine::Least));
        let line = ShortLine::on(room.card_width(), app_menu);
        let CardRoom::Pane { size, .. } = room else {
            return (room, scale);
        };
        return (
            CardRoom::Pane {
                size,
                form: PaneForm::Short(line),
            },
            scale,
        );
    }
    // The cover goes above the rows where it would cost them a control beside
    // them, and in a pane at least as tall as it is wide, where the card
    // would be a strip across its middle.
    if pane.width < PANE_FULL_WIDTH || pane.height >= pane.width {
        let stacked = drawn(PANE_STACKED_FULL, PaneForm::Stacked);
        if stacked_body(stacked.0).is_some() {
            return stacked;
        }
    }
    let beside = Size::new(PANE_FULL_WIDTH, Metrics::FULL.with_cover().height(PADDING));
    // Three columns by the pane's own width, before any scale: by the scaled
    // one, a pane pulled taller went back to rows somewhere on the way. They
    // give way to the rows where the pane is tall enough to draw those larger:
    // three columns would be a strip across its middle there.
    let wide = Size::new(wide_step(app_menu), WIDE_LINES.height);
    if pane.width >= wide.width && scale(wide) >= scale(beside) {
        return drawn(wide, PaneForm::Wide);
    }
    drawn(beside, PaneForm::Beside)
}

/// The rows of a card in a pane, in the pane's own pixels
/// ([`rows_in_pane`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct RowsInPane {
    /// The empty space above the rows: what the card has over its padding
    /// there, the small cover of a stacked card included. 0 where the rows
    /// fill the card, and it grows with the pane from there, up to where the
    /// full rows fit and fill it again.
    pub spare: f32,
    /// The card's padding over and under them.
    pub padding: f32,
    /// The rows' own height.
    pub height: f32,
}

/// Where the rows of a card `pane` big in a pane sit (the card drawn at its
/// scale, [`in_pane`]). What rides on the player bar (the toasts, the bottom
/// band) rides on them: the card's ground fills the pane, whose top edge can
/// be the window's.
pub(crate) fn rows_in_pane(pane: Size) -> RowsInPane {
    let (room, scale) = in_pane(pane);
    let body = card_body(room);
    let rows_top = room.group_top(&body) + body.above_the_rows();
    RowsInPane {
        spare: (rows_top - body.inset) * scale,
        padding: body.inset * scale,
        height: body.rows_height() * scale,
    }
}

/// The narrowest short card whose line holds all it can
/// ([`ShortLine::Modes`]), with the app menu on it or without: the title at
/// the other side of the transport decides it.
pub(super) const SHORT_FULL_WIDTH: f32 = 770.0;
/// The narrowest card in a pane whose rows draw every control beside the small
/// cover.
pub(super) const PANE_FULL_WIDTH: f32 = 550.0;
/// ... and with that cover above them: just over the card on a
/// [`COMPACT_COVER_WIDTH`] cover.
pub(super) const PANE_STACKED_WIDTH: f32 = 406.0;
/// The least stacked card with every control whose cover is as wide as its
/// rows: the full rows and the padding under a cover [`PANE_STACKED_WIDTH`]
/// less the padding. The card is drawn larger than its own size only where
/// the pane has room for that, so a bigger pane makes the cover bigger first.
const PANE_STACKED_FULL: Size = Size::new(
    PANE_STACKED_WIDTH,
    PANE_STACKED_WIDTH + TILE_GAP + Metrics::FULL.with_cover().rows_height(),
);

/// The card's inset from the cover edge it sits on: its usual gutter, or on
/// a cover too short for that, what the card leaves of the cover's height
/// split in two, down to [`CARD_MIN_GUTTER`].
pub(crate) fn card_gutter(cover: Size) -> f32 {
    gutter_within(cover, usual_gutter(cover.width))
}

/// `usual` as far as `cover` has the height for it ([`card_gutter`]). Theater
/// Mode has a usual gutter of its own (`TheaterCard`).
pub(crate) fn gutter_within(cover: Size, usual: f32) -> f32 {
    gutter_beside(cover, card_size(cover), usual)
}

/// [`gutter_within`] for a card `size` big.
pub(crate) fn gutter_beside(cover: Size, size: Size, usual: f32) -> f32 {
    let spare = (cover.height - size.height) / 2.0;
    usual.min(spare.max(CARD_MIN_GUTTER))
}

/// Whether the card has room on `cover` with its gutters (its width floor
/// is the host rule's, `CARD_MIN_COVER_WIDTH`): the compact rows, which a
/// short cover takes ([`rows_for`]).
pub(crate) fn card_fits(cover: Size) -> bool {
    cover.height >= Metrics::COMPACT.height(TIGHT_PADDING) + 2.0 * CARD_MIN_GUTTER
}

/// Where the card sits on `cover` at `position` (the one in force:
/// `Nokkvi::cover_card_place`), shown: centred side to side, and
/// [`card_gutter`] below the cover's top edge (Top), centred on its height
/// (Middle) or [`card_gutter`] above its bottom edge (Bottom).
pub(crate) fn card_rect(cover: Rectangle, position: CoverCardPosition) -> Rectangle {
    card_slid_rect(cover, position, card_gutter(cover.size()), 0.0)
}

/// [`card_rect`], `gutter` off its edge ([`card_gutter`] on a cover), moved
/// `offset` of the way out of sight (0 at rest, 1 gone),
/// not cut to anything: Bottom down past the cover's bottom edge and Top up
/// past its top edge, by its height, its gutter and its shadow's reach
/// (stopped on the edge, a gone card left its shadow drawn there at some
/// sizes); Middle down out of its slot
/// ([`card_clip`]), by its height and its shadow's reach twice, so the
/// shadow leaves the slot with it. The one place the slide moves the card:
/// the drawing and the pointer's tests both read it.
pub(crate) fn card_slid_rect(
    cover: Rectangle,
    position: CoverCardPosition,
    gutter: f32,
    offset: f32,
) -> Rectangle {
    slid_rect(cover, card_size(cover.size()), position, gutter, offset)
}

/// [`card_slid_rect`] of a card `size` big: Theater Mode's is of another
/// [room](CardRoom::PlainCover) while its window is split.
pub(crate) fn slid_rect(
    cover: Rectangle,
    size: Size,
    position: CoverCardPosition,
    gutter: f32,
    offset: f32,
) -> Rectangle {
    let y = match position {
        CoverCardPosition::Top => cover.y + gutter - offset * (size.height + gutter + card_halo()),
        CoverCardPosition::Middle => {
            cover.y
                + (cover.height - size.height) / 2.0
                + offset * (size.height + 2.0 * card_halo())
        }
        CoverCardPosition::Bottom => {
            cover.y + cover.height - gutter - size.height
                + offset * (size.height + gutter + card_halo())
        }
    };
    Rectangle {
        x: cover.x + (cover.width - size.width) / 2.0,
        y,
        width: size.width,
        height: size.height,
    }
}

/// What the card at `position` on `cover` is clipped to, in
/// window coordinates: the cover on an edge (it slides out through that edge); in
/// the middle its own slot, its resting rect grown by its shadow's reach
/// ([`card_halo`]) and cut to the cover, so it rises into its place from
/// under it and passes over nothing else on the cover. The layer's scissor,
/// its pointer gate and the pointer's tests all read it.
pub(crate) fn card_clip(cover: Rectangle, position: CoverCardPosition) -> Rectangle {
    match position {
        CoverCardPosition::Top | CoverCardPosition::Bottom => cover,
        CoverCardPosition::Middle => {
            let rest = card_rect(cover, position);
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
pub(super) fn card_halo() -> f32 {
    let shadow = card_shadow();
    shadow.blur_radius + shadow.offset.x.abs().max(shadow.offset.y.abs())
}

/// What the settings and the card's width put on the card besides its song
/// and its controls. Nothing here follows the modes that are on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Extras {
    /// A mode key can stand on the card ([`CoverCardKeys::can_stand`]).
    pub(super) keys: bool,
    /// The three dots have a mode to list.
    pub(super) dots: bool,
    /// The card carries the app menu.
    pub(super) app_menu: bool,
}

/// The width of the song's stars, the clear space at both their ends
/// included.
fn stars_width() -> f32 {
    crate::widgets::rating_stars::span(SMALL_ICON, STARS_GAP) + STARS_LEAD + STARS_CLEAR
}

/// The width of what stands right of the song's text, each with the gap
/// before it: the stars, the heart, the app menu and the three dots.
pub(super) fn corner_width(stars: bool, heart: bool, extras: Extras) -> f32 {
    [
        stars.then(stars_width),
        heart.then_some(SMALL_BUTTON),
        extras.app_menu.then_some(SMALL_BUTTON),
        extras.dots.then_some(KEBAB_WIDTH),
    ]
    .into_iter()
    .flatten()
    .map(|width| width + SONG_ROW_GAP)
    .sum()
}

/// The width the title gets beside the heart, the app menu and the three
/// dots, from the text's own inset, with `keys` px of the rows given to the
/// mode keys beside them: what it shows of itself with no stars.
pub(super) fn song_text_width(body: &Body, extras: Extras, keys: f32) -> f32 {
    body.rows() - keys - BUTTON_INSET - corner_width(false, true, extras)
}

/// Whether the line under the title names the album after the artist, given the
/// song's box. A short card starts to with its small cover there, once a usual
/// pair fits: cut after the artist's name it read as a fault. By the box alone,
/// which no song changes there.
pub(super) fn names_album(room: CardRoom, song: Rectangle) -> bool {
    match room.short() {
        Some(line) => line >= ShortLine::Cover && song.width - BUTTON_INSET >= ALBUM_FLOOR,
        None => !room.compact(),
    }
}

/// Whether the card in `body` has the width for the song's stars. In a tall
/// card's song row, left of the heart, with `keys` px given to the mode keys:
/// the title keeps at least [`STARS_TITLE_FLOOR`]. In the short card's columns,
/// after the heart: the title keeps the room it has at the step. The card never grows for them, and
/// the small cover, the transport and the volume never give way to them:
/// they give way first. One answer for the drawing and its tests.
pub(super) fn stars_fit(body: &Body, extras: Extras, keys: f32) -> bool {
    if body.short.is_some() {
        return false;
    }
    match body.columns {
        Some(columns) => match columns.lines.song {
            // A line of their own.
            SongLines::Under => true,
            SongLines::Beside => {
                let beside = SMALL_BUTTON + stars_width() + 2.0 * SONG_ROW_GAP;
                columns.side >= columns.song_end() + beside
            }
        },
        None => {
            song_text_width(body, extras, keys) - stars_width() - SONG_ROW_GAP >= STARS_TITLE_FLOOR
        }
    }
}

/// Where the mode keys stand.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum KeySpot {
    /// No key can stand on the card.
    Nowhere,
    /// In columns of [`COLUMN_KEYS`] between the rows and the small cover,
    /// the first one next to it.
    Beside,
    /// Small, on the artist's line, under the stars.
    UnderStars,
    /// In a row over the volume, the wide card's.
    Row,
}

/// Where the mode keys stand on the card in `body`: beside the small cover
/// where it stands beside rows wide enough to give two columns and still
/// hold the song's stars. By two columns also while one is drawn, and
/// whether or not stars are, so no mode and no song moves the keys. Every
/// other card has them small on the artist's line, which costs no control.
pub(super) fn key_spot(body: &Body, extras: Extras) -> KeySpot {
    if !extras.keys {
        KeySpot::Nowhere
    } else if body.columns.is_some() {
        KeySpot::Row
    } else if body.beside() > 0.0 && stars_fit(body, extras, keys_width(2)) {
        KeySpot::Beside
    } else {
        KeySpot::UnderStars
    }
}

/// The columns `keys` keys stand in beside the small cover: the first is
/// kept with none in it, so the first mode turned on moves nothing.
pub(super) fn key_columns(keys: usize) -> usize {
    keys.div_ceil(COLUMN_KEYS).max(1)
}

/// What `columns` of keys take of the rows' width.
pub(super) fn keys_width(columns: usize) -> f32 {
    if columns == 0 {
        return 0.0;
    }
    let columns = columns as f32;
    KEYS_LEAD + columns * KEY_WIDTH + (columns - 1.0) * KEY_GAP + KEYS_TO_COVER - TILE_GAP
}

/// A key beside the small cover: a column of them is as tall as it.
pub(super) fn key_size(m: Metrics) -> Size {
    let gaps = (COLUMN_KEYS - 1) as f32 * KEY_GAP;
    Size::new(KEY_WIDTH, (m.rows_height() - gaps) / COLUMN_KEYS as f32)
}

/// The song row's height split between the title's line, where the stars, the
/// heart and the menus stand over small keys, and the artist's, where those
/// keys do.
pub(super) fn song_lines_split(m: Metrics) -> (f32, f32) {
    let title = m.song_row / 2.0 + 1.0;
    (title, m.song_row - title)
}

/// The width of a small key on the artist's line of the card in `body`:
/// narrow enough for `most` of them to leave the artist's name
/// [`ARTIST_FLOOR`]. By the most the settings can put there, never the ones
/// standing, so none is resized or moved by another.
pub(super) fn small_key_width(body: &Body, most: usize) -> f32 {
    let most = most.max(1) as f32;
    // The name starts at the text's inset; the last key ends on it.
    let line = body.rows() - 2.0 * BUTTON_INSET;
    ((line - ARTIST_FLOOR - ARTIST_CLEAR - (most - 1.0) * SMALL_KEY_GAP) / most)
        .floor()
        .clamp(SMALL_KEY_MIN, SMALL_KEY.width)
}

/// How far the artist's name stops short of the title's end for `keys` small
/// keys `width` px wide, `corner` px standing right of the title
/// ([`corner_width`]).
pub(super) fn artist_inset(keys: usize, width: f32, corner: f32) -> f32 {
    if keys == 0 {
        return 0.0;
    }
    let keys = keys as f32;
    let taken = keys * width + (keys - 1.0) * SMALL_KEY_GAP + ARTIST_CLEAR + BUTTON_INSET;
    (taken - corner).max(0.0)
}

/// The volume beside previous, play and next, which stand where a card with no
/// mode key has them: `keys` px come off its end of their row.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Volume {
    /// The width of the icon's box.
    pub(super) icon: f32,
    /// The slider's length, or `None` for the icon alone.
    pub(super) slider: Option<f32>,
}

impl Volume {
    pub(super) fn new(body: &Body, keys: f32) -> Self {
        if keys <= 0.0 {
            return Self {
                icon: SMALL_BUTTON,
                slider: body.slider,
            };
        }
        let side = (body.rows() - body.m.transport_width()) / 2.0;
        let right = side - keys;
        // The slider gives way first, down to its least; then the clear space
        // before the volume's icon, then the air in its box: the icon is only
        // drawn, not pressed.
        let (icon, slider) = match body.slider {
            None => (right.min(SMALL_BUTTON), None),
            Some(longest) => {
                let room = right - VOLUME_GAP - BUTTON_INSET;
                let length = (room - SMALL_BUTTON - SIDE_CLEAR)
                    .floor()
                    .clamp(VOLUME_MIN, longest);
                ((room - length).min(SMALL_BUTTON), Some(length))
            }
        };
        Self { icon, slider }
    }

    /// The boxes of the icon and of the slider in `seat`, which they end: the
    /// slider at the text's edge, the icon before it, or alone at the end. The
    /// slider has no width where the card has the icon alone, and neither has
    /// any in a seat the card has not.
    pub(super) fn seats(self, seat: Rectangle) -> [Rectangle; 2] {
        if seat.width <= 0.0 {
            return [Rectangle::default(); 2];
        }
        let end = seat.x + seat.width;
        let (icon_end, slider) = match self.slider {
            None => (end, Rectangle::default()),
            Some(length) => {
                let x = end - BUTTON_INSET - length;
                let height = widgets::volume_slider::HORIZONTAL_THICKNESS;
                (x - VOLUME_GAP, centred(x, seat.center_y(), length, height))
            }
        };
        let icon = centred(
            icon_end - self.icon,
            seat.center_y(),
            self.icon,
            SMALL_BUTTON,
        );
        [icon, slider]
    }
}

/// What the card holds right now that not every card does.
#[derive(Debug, Clone, Copy)]
pub(super) struct Holds {
    /// The song's stars: the setting on and the width for them
    /// ([`stars_fit`]).
    pub(super) stars: bool,
    /// The heart, and with it everything else that is about a song.
    pub(super) song: bool,
    pub(super) extras: Extras,
    /// The small mode keys' place on the artist's line
    /// ([`KeySpot::UnderStars`]), none lit there included: everything else on
    /// the song's row then keeps to the title's line.
    pub(super) small_keys: bool,
}

/// The box of each part of the card, from the card's top left corner; no size
/// where the card has none of it. The one place that knows where a control
/// stands, for the tall card's rows and the wide card's columns alike.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub(super) struct Seats {
    /// The title over the artist and album, their left inset included.
    pub(super) song: Rectangle,
    pub(super) stars: Rectangle,
    pub(super) heart: Rectangle,
    pub(super) app_menu: Rectangle,
    pub(super) dots: Rectangle,
    /// The small keys' line; the keys end at its right.
    pub(super) small_keys: Rectangle,
    pub(super) seek: Rectangle,
    /// Shuffle and repeat: from the box's left, or at its two ends round the
    /// transport ([`Self::modes_gap`]).
    pub(super) modes: Rectangle,
    pub(super) modes_gap: f32,
    /// Previous, play and next.
    pub(super) transport: Rectangle,
    /// The volume, ending at the box's right.
    pub(super) volume: Rectangle,
    /// The wide card's row of mode keys, as wide as a full one; the keys end
    /// at its right.
    pub(super) key_row: Rectangle,
    /// The room for the quality line ([`quality::line`]), which starts at its
    /// left; none on a card without shuffle and repeat to stand beside.
    pub(super) quality: Rectangle,
}

/// A box `width` by `height` whose left edge is `x`, centred on `middle`.
fn centred(x: f32, middle: f32, width: f32, height: f32) -> Rectangle {
    Rectangle {
        x,
        y: middle - height / 2.0,
        width,
        height,
    }
}

impl Seats {
    /// The boxes on the card in `body`, what it holds starting at `top` and
    /// `keys` px of its rows given to the mode keys beside them.
    pub(super) fn new(body: &Body, top: f32, holds: Holds, keys: f32) -> Self {
        match (body.columns, body.short) {
            (Some(columns), _) => Self::in_columns(body, columns, top, holds),
            (None, Some(line)) => Self::in_short_rows(body, line, top, holds),
            (None, None) => Self::in_rows(body, top, holds, keys),
        }
    }

    /// The short card's line and the seek row under it. The heart keeps its
    /// place with no song to love, and so does everything beside it: nothing
    /// under a pointer moves as a station takes over.
    fn in_short_rows(body: &Body, line: ShortLine, top: f32, holds: Holds) -> Self {
        let m = body.m;
        let left = Body::rows_inset(body.padding);
        let width = body.rows();
        let upper = top + m.song_row / 2.0;
        let (dots, [app_menu, heart, volume]) =
            line.seats(holds.extras.app_menu, left + width, upper);
        let transport_width = m.transport_width();
        let transport = centred(
            if line >= ShortLine::Centred {
                left + (width - transport_width) / 2.0
            } else {
                volume.x - TRANSPORT_GAP - transport_width
            },
            upper,
            transport_width,
            m.transport_row,
        );
        let beside = line.beside_the_transport();
        let modes = Rectangle {
            x: transport.x - beside,
            width: if beside > 0.0 {
                transport_width + 2.0 * beside
            } else {
                0.0
            },
            ..centred(0.0, upper, 0.0, SMALL_BUTTON)
        };
        Self {
            song: Rectangle {
                x: left,
                y: top,
                width: (modes.x - SIDE_CLEAR - left).max(0.0),
                height: m.song_row,
            },
            stars: Rectangle::default(),
            heart: if holds.song {
                heart
            } else {
                Rectangle::default()
            },
            app_menu,
            dots,
            small_keys: Rectangle::default(),
            seek: Rectangle {
                x: left + BUTTON_INSET,
                y: top + m.song_row,
                width: width - 2.0 * BUTTON_INSET,
                height: SEEK_ROW,
            },
            modes,
            modes_gap: transport_width + 2.0 * SIDE_CLEAR,
            transport,
            volume,
            key_row: Rectangle::default(),
            quality: Rectangle::default(),
        }
    }

    /// The tall card's three rows.
    fn in_rows(body: &Body, top: f32, holds: Holds, keys: f32) -> Self {
        let m = body.m;
        let left = Body::rows_inset(body.padding);
        let width = body.rows() - keys;
        let song_top = top + body.above_the_rows();
        // Right of the title, from the row's end. Over small keys they keep
        // to the title's line.
        let (title_line, artist_line) = song_lines_split(m);
        let (line, button) = if holds.small_keys {
            (title_line, title_line)
        } else {
            (m.song_row, SMALL_BUTTON)
        };
        let mut end = left + width;
        let mut corner = |held: bool, width: f32, height: f32| {
            if !held {
                return Rectangle::default();
            }
            let seat = centred(end - width, song_top + line / 2.0, width, height);
            end = seat.x - SONG_ROW_GAP;
            seat
        };
        let dots = corner(holds.extras.dots, KEBAB_WIDTH, button);
        let app_menu = corner(holds.extras.app_menu, SMALL_BUTTON, button);
        let heart = corner(holds.song, SMALL_BUTTON, button);
        let stars = corner(holds.stars && holds.song, stars_width(), line);
        let seek_top = song_top + m.song_row + m.row_gap;
        let transport_top = seek_top + SEEK_ROW + m.row_gap;
        let transport_width = m.transport_width();
        let row = |x: f32, width: f32| Rectangle {
            x,
            y: transport_top,
            width: width.max(0.0),
            height: m.transport_row,
        };
        // Equal sides keep the transport centred on the card whatever the two
        // hold; beside mode keys the left one is as wide as it is without
        // them, so the transport stays where it was.
        let side = ((body.rows() - transport_width) / 2.0).max(0.0);
        let transport = row(left + side, transport_width);
        Self {
            song: Rectangle {
                x: left,
                y: song_top,
                width: (end - left).max(0.0),
                height: m.song_row,
            },
            stars,
            heart,
            app_menu,
            dots,
            small_keys: if holds.small_keys {
                Rectangle {
                    x: left,
                    y: song_top + title_line,
                    width,
                    height: artist_line,
                }
            } else {
                Rectangle::default()
            },
            seek: Rectangle {
                x: left + BUTTON_INSET,
                y: seek_top,
                width: width - 2.0 * BUTTON_INSET,
                height: SEEK_ROW,
            },
            modes: row(left, side),
            modes_gap: MODES_GAP,
            transport,
            volume: {
                let x = transport.x + transport_width;
                row(x, left + width - x)
            },
            key_row: Rectangle::default(),
            // Between repeat and previous, as far from each as they would be
            // from one another.
            quality: row(
                left + MODES_SIDE + SIDE_CLEAR,
                side - MODES_SIDE - 2.0 * SIDE_CLEAR,
            ),
        }
    }

    /// The wide card's three columns.
    fn in_columns(body: &Body, columns: Columns, top: f32, holds: Holds) -> Self {
        let m = body.m;
        let Columns {
            lines,
            middle,
            side,
        } = columns;
        let origin = top - body.inset;
        let (upper, lower) = (origin + lines.upper, origin + lines.lower);
        // Every control reaches its glyph's inset past the column's text.
        let text = body.padding;
        let left = text - BUTTON_INSET;
        // The song alone on the card (a station, nothing queued) stands on
        // the card's middle: nothing is under it.
        let song_middle = match lines.song {
            SongLines::Under if holds.song => upper,
            SongLines::Under | SongLines::Beside => origin + lines.height / 2.0,
        };
        let (rated, loved) = (holds.stars && holds.song, holds.song);
        let (stars_x, heart_x, song_width) = match lines.song {
            SongLines::Under => {
                let stars = text - STARS_LEAD;
                let heart = if rated {
                    stars + stars_width() + SONG_ROW_GAP
                } else {
                    left
                };
                (stars, heart, side + BUTTON_INSET)
            }
            SongLines::Beside => {
                // The heart first: it stands where it does without stars.
                let heart = text + columns.song_end() + SONG_ROW_GAP;
                let stars = heart + SMALL_BUTTON + SONG_ROW_GAP;
                // A station has the whole column.
                let song = if loved { columns.song_end() } else { side };
                (stars, heart, song + BUTTON_INSET)
            }
        };
        let song_line = match lines.song {
            SongLines::Under => lower,
            SongLines::Beside => upper,
        };
        let stars = if rated {
            centred(stars_x, song_line, stars_width(), SMALL_BUTTON)
        } else {
            Rectangle::default()
        };
        let heart = if loved {
            centred(heart_x, song_line, SMALL_BUTTON, SMALL_BUTTON)
        } else {
            Rectangle::default()
        };
        // The right column ends here, clear of the small cover.
        let end = body.width - lines.inset - columns.cover() - lines.to_cover;
        // The glyph of the three dots ends the line where a tall card's does,
        // in the middle of a whole button.
        let dots = if holds.extras.dots {
            centred(
                end - DOTS_INSET - SMALL_BUTTON / 2.0,
                upper,
                SMALL_BUTTON,
                SMALL_BUTTON,
            )
        } else {
            Rectangle::default()
        };
        let before_dots = if holds.extras.dots {
            dots.x - KEY_GAP
        } else {
            end
        };
        let app_menu = if holds.extras.app_menu {
            centred(
                before_dots - SMALL_BUTTON,
                upper,
                SMALL_BUTTON,
                SMALL_BUTTON,
            )
        } else {
            Rectangle::default()
        };
        let keys_end = if holds.extras.app_menu {
            app_menu.x - KEY_GAP
        } else {
            before_dots
        };
        let key = columns.key(holds.extras.app_menu);
        let centre = body.width / 2.0;
        let transport_width = m.transport_width();
        let modes_gap = transport_width + 2.0 * SIDE_CLEAR;
        let modes_width = modes_gap + 2.0 * SMALL_BUTTON;
        let volume_width = volume_side(WIDE_VOLUME_LENGTH);
        Self {
            song: centred(left, song_middle, song_width, m.song_row),
            stars,
            heart,
            app_menu,
            dots,
            small_keys: Rectangle::default(),
            seek: centred(centre - middle / 2.0, lower, middle, SEEK_ROW),
            modes: centred(centre - modes_width / 2.0, upper, modes_width, SMALL_BUTTON),
            modes_gap,
            transport: centred(
                centre - transport_width / 2.0,
                upper,
                transport_width,
                m.transport_row,
            ),
            volume: centred(
                end + BUTTON_INSET - volume_width,
                lower,
                volume_width,
                SMALL_BUTTON,
            ),
            key_row: centred(keys_end - key_row(key), upper, key_row(key), key),
            quality: if holds.song && lines.song == SongLines::Under {
                let x = heart.x + SMALL_BUTTON + QUALITY_GAP;
                centred(x, lower, text + side - x, SMALL_BUTTON)
            } else {
                Rectangle::default()
            },
        }
    }
}
