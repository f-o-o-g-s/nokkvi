//! The Now Playing card: Over the Cover's Card style, and the Now Playing
//! Card panel (ui-cover-card-rows.md, ui-cover-card-geometry.md,
//! ui-cover-card-ground.md).
//!
//! A panel inset over the playing cover (or floating where no cover has
//! room), or filling a Now Playing Card pane, holding the song, the seek bar
//! with its times, the transport and the volume, and where it has room for
//! one, the playing cover small and sharp beside or above those rows
//! ([`CardCover`]). It is built from the player
//! bar's own view data and sends the bar's messages, so every press goes
//! through the bar's handlers. Where it goes is `Nokkvi::card_site`'s and
//! when it shows the lifted bar's (`update/bar_over_cover.rs`); this module
//! only draws it.
//!
//! Three grounds ([`CardGround`]): a shade of the cover's main colour
//! (Tinted: dark in dark mode, light in light mode), the whole cover blurred
//! (Frosted) and the theme's raised surface (Theme). The ground is what keeps
//! the text legible: it keeps the theme's colours on Tinted and Theme, and
//! takes the theme's main text colour alone on a picture ([`Ink`]). The
//! surface picks the ground and these colours and nothing else: the card's
//! size, its steps and its small cover are the same on all three.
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
pub(crate) use nokkvi_data::types::player_settings::{
    CoverCardCorners, CoverCardKeys, CoverCardPosition, CoverCardSurface,
};

use super::player_bar::{HeldKeys, PlayerBarMessage, PlayerBarViewData, fixed_centered, svg_icon};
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

mod geometry;
mod ground;
mod keys;
mod rows;
#[cfg(test)]
mod tests;
mod visualizer;

/// The handler tests measure the card on a cover against it.
#[cfg(test)]
pub(crate) use self::geometry::card_rect;
use self::{geometry::*, ground::*, rows::*, visualizer::Spot};
pub(crate) use self::{
    geometry::{
        CardRoom, PANE_MARGIN, PANE_MIN_CARD, card_clip, card_fits, card_slid_rect,
        draws_small_cover, in_pane, pane_frame, rows_in_pane, stacks_small_cover,
    },
    ground::{CardCover, CardGround},
    visualizer::CardVisualizer,
};

/// The widest the card is drawn, whatever the cover's width.
const CARD_MAX_WIDTH: f32 = 616.0;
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
/// Between the title and the subtitle.
const SONG_LINES_GAP: f32 = 2.0;
/// Heart, kebab, shuffle and repeat.
const SMALL_BUTTON: f32 = 28.0;
const SMALL_ICON: f32 = 16.0;
const SKIP_ICON: f32 = 20.0;
const PLAY_ICON: f32 = 22.0;
/// The volume slider: short, since the rows share the card with the small
/// cover.
const VOLUME_LENGTH: f32 = 70.0;
/// Between the volume's icon and its slider.
const VOLUME_GAP: f32 = 2.0;
/// Between the transport's buttons, and between shuffle and repeat.
const TRANSPORT_GAP: f32 = 8.0;
const MODES_GAP: f32 = 4.0;
/// The least clear space between the transport and the buttons at either side
/// of it: with less, repeat read as one more transport button.
const SIDE_CLEAR: f32 = 12.0;
/// Between the full card's rows where it has its small cover: they spread
/// over the height of that cover beside them.
const COVER_ROW_GAP: f32 = 15.0;
/// Between the rows' text and the small cover.
const TILE_GAP: f32 = 18.0;
/// The kebab's button width (see `song_row`).
const KEBAB_WIDTH: f32 = 18.0;
/// Between the song row's text, its stars and its buttons.
const SONG_ROW_GAP: f32 = 4.0;
/// Between two stars: the lists' rating row's.
const STARS_GAP: f32 = crate::widgets::slot_list::STAR_ROW_SPACING;
/// After the last star, taking no press: with the row's gap, 8 px between
/// star 5 and the heart, so a slip never loves the song (which rates it 5).
const STARS_CLEAR: f32 = 4.0;
/// Before the first star, taking no press: with the row's gap, 8 px between
/// a scrolling title's cut edge and star 1.
const STARS_LEAD: f32 = 4.0;
/// The least title the stars leave: about the shortest today's card draws
/// (124 px, a 260 px cover's with the app menu), set where a card with no
/// app menu keeps its stars across the small cover's step (a 494 px cover
/// in flat mode, 498 round), so they never blink off and on as a cover
/// widens (`the_stars_never_blink_as_a_cover_widens`).
const STARS_TITLE_FLOOR: f32 = 116.0;
/// The keys in one column beside the small cover.
const COLUMN_KEYS: usize = 4;
const KEY_WIDTH: f32 = 24.0;
/// Between two keys of a column, and between two columns.
const KEY_GAP: f32 = 4.0;
/// Between the rows' text and the first column of keys, and between the last
/// one and the small cover.
const KEYS_LEAD: f32 = 12.0;
const KEYS_TO_COVER: f32 = 4.0;
/// The least volume slider beside mode keys: enough under its 14 px handle to
/// drag.
const VOLUME_MIN: f32 = 36.0;
/// A key on the artist's line, its least width on the narrowest cards, and
/// the gap between two.
const SMALL_KEY: Size = Size::new(18.0, 16.0);
const SMALL_KEY_MIN: f32 = 13.0;
const SMALL_KEY_GAP: f32 = 2.0;
const SMALL_KEY_ICON: f32 = 11.5;
/// Between the artist's name and the first small key.
const ARTIST_CLEAR: f32 = 8.0;
/// The least of the artist's name the small keys leave: about ten letters,
/// and the rest scrolls by.
const ARTIST_FLOOR: f32 = 64.0;
/// How much closer to the card's edge a button sits than the text: a 16 px
/// glyph centred in a 28 px button starts 6 px inside it.
const BUTTON_INSET: f32 = (SMALL_BUTTON - SMALL_ICON) / 2.0;

/// The song the card's heart and stars are for: the playing queue song. One
/// value for both, so the two can't disagree on whether a song plays.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CardSong {
    pub id: String,
    pub starred: bool,
    /// Its stars, 0 for none; `None` while its queue row is not loaded (a
    /// queue just replaced): the stars draw empty and take no press.
    pub rating: Option<u8>,
}

/// What the card draws from.
pub(crate) struct CoverCardData<'a> {
    pub bar: &'a PlayerBarViewData,
    /// The playing song (the heart and the stars); `None` where no song
    /// plays (a station, nothing queued), which has nothing to star or rate.
    pub song: Option<CardSong>,
    /// The Rating Stars setting (`player_bar_card_rating`): off, the card
    /// draws no stars anywhere: the song row holds the text, the heart,
    /// the app menu and the ⋯ alone.
    pub rating_stars: bool,
    /// Which modes have a key on the card, and which its three dots list.
    pub mode_keys: CoverCardKeys,
    /// The keys held under the pointer (Only Active).
    pub held_keys: Option<&'a HeldKeys>,
    /// The song row's own menu (the strip's song actions, under
    /// `ContextMenuId::CoverCardSong`): whether it is open, and where.
    pub song_menu: (bool, Option<Point>),
    /// A local music path is set (the song menu's Show in File Manager).
    pub has_local_path: bool,
    pub ground: CardGround,
    /// The playing cover: the small one on every surface, and Frosted's
    /// ground.
    pub cover: CardCover,
    /// The cover under it, or its pane: it picks the card's size, its rows
    /// and its steps ([`card_body`]).
    pub room: CardRoom,
    /// The Card Surface in force, for the card's colours
    /// ([`CoverCardData::ground`] can still be Theme on Tinted).
    pub surface: CoverCardSurface,
    /// The Card Corners setting, for the card and its small cover.
    pub corners: CoverCardCorners,
    /// The visualizer, while its placement is the card.
    pub visualizer: Option<CardVisualizer>,
    /// It sits along the top of its cover, or its pane in the top half of
    /// the window: its ⋯ opens below itself (`PlayerModesMenu::prefer_below`),
    /// not up out of the cover or the window.
    pub at_top: bool,
}

/// Whether the card in `room` has its three dots: its menu lists the modes
/// ([`CoverCardKeys::in_the_menu`]), or the card is too narrow for shuffle and
/// repeat, which do nothing on a station. `Nokkvi` closes the menu with them.
pub(crate) fn has_modes_menu(room: CardRoom, keys: CoverCardKeys, station: bool) -> bool {
    keys.in_the_menu() || (room.narrow() && !station)
}

/// The card.
pub(crate) fn cover_card(data: CoverCardData<'_>) -> Element<'static, PlayerBarMessage> {
    let narrow = data.room.narrow();
    let body = card_body(data.room);
    let Body {
        m, padding, tile, ..
    } = body;
    // In a pane the card is the pane, its rows (with a small cover above
    // them) centred in what is left over.
    let size = match data.room {
        CardRoom::Cover(cover) => card_size(cover),
        CardRoom::Pane { size, .. } => size,
    };
    let top = data.room.group_top(&body);
    let extras = Extras {
        keys: data.mode_keys.can_stand(),
        dots: has_modes_menu(data.room, data.mode_keys, data.bar.is_radio),
        app_menu: data.bar.layout.app_menu,
    };
    let keys = widgets::player_bar::card_mode_keys(data.bar, data.mode_keys, data.held_keys);
    let (side_keys, small_keys, columns) = match key_spot(&body, extras) {
        KeySpot::Nowhere => (None, None, 0),
        KeySpot::Beside => {
            let columns = key_columns(keys.len());
            (Some(keys), None, columns)
        }
        KeySpot::UnderStars => (None, Some(keys), 0),
    };
    let keys_width = keys_width(columns);
    // The one switch for the stars, the setting and the width: off, the song
    // row has no stars child.
    let stars = data.rating_stars && stars_fit(&body, extras, keys_width);
    let visualizer = data
        .visualizer
        .as_ref()
        .and_then(|viz| Some((viz, viz.spot(tile)?)));
    let ink = match visualizer {
        Some((_, Spot::Behind)) => Ink::on(data.surface).over_bars(data.ground),
        Some((_, Spot::OverCover)) | None => Ink::on(data.surface),
    };
    let rim = Rim::on(data.surface);
    let rows = column![
        song_row(
            &data,
            &body,
            SongRow {
                stars,
                extras,
                small_keys,
            },
            ink,
        ),
        container(seek_row(data.bar, ink)).padding([0.0, BUTTON_INSET]),
        transport_row(data.bar, Sides::new(&body, keys_width), narrow, m, ink),
    ]
    .spacing(m.row_gap)
    .width(Length::Fill);
    // The rows, then the small cover, then the mode keys beside it, each a
    // layer of its own whatever the card holds and wherever the cover sits:
    // the rows keep their place in the tree through every step, so none
    // rebuilds them (a marquee, a drag of a slider).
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
            .right(side + beside + keys_width),
    );
    // The visualizer has a layer in both its places, drawn or not.
    let over_cover = |side: f32| match visualizer {
        Some((viz, Spot::OverCover)) => viz.over(side, tile_radius(data.corners).bottom_left),
        Some((_, Spot::Behind)) | None => Space::new().boxed(),
    };
    let behind = match visualizer {
        Some((viz, Spot::Behind)) => viz.behind(
            size,
            card_radius(data.corners).bottom_left,
            data.ground,
            ink.small,
        ),
        Some((_, Spot::OverCover)) | None => Space::new().boxed(),
    };
    let small = match tile {
        Some(Tile { side, above }) => layer(
            small_cover(side, &data.cover, data.corners, over_cover(side)),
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
    let mode_keys = match side_keys {
        Some(side_keys) => layer(
            keys::side_keys(side_keys, m, ink),
            iced::Padding::default()
                .top(top)
                .right(padding + beside - TILE_GAP + KEYS_TO_COVER),
        )
        .align_x(Alignment::End)
        .boxed(),
        None => Space::new().boxed(),
    };
    let layers = ground_layers(data.ground, &data.cover, size, rim, data.corners)
        .into_iter()
        .chain([behind, rows.boxed(), small, mode_keys]);
    // The wheel anywhere on the card sets the volume, as anywhere on the
    // docked bar (the same message; the slider and the mode keys take their
    // own wheel first).
    // A hidden card gets no cursor from its layer's gate, so the wheel there
    // reaches the cover.
    mouse_area(
        Stack::with_children(layers)
            .width(Length::Fixed(size.width))
            .height(Length::Fixed(size.height)),
    )
    .on_scroll(widgets::player_bar::wheel_volume)
    .on_enter(PlayerBarMessage::CardHovered(true))
    .on_exit(PlayerBarMessage::CardHovered(false))
    .boxed()
}
