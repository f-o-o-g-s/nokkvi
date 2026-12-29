//! The Now Playing card: Over the Cover's Card style, and the Now Playing
//! Card panel (ui-cover-card-rows.md, ui-cover-card-geometry.md,
//! ui-cover-card-ground.md).
//!
//! A panel inset over the playing cover, docked in the player bar's place or
//! filling a Now Playing Card pane, holding the song, the seek bar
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
    widget::{Space, Stack, button, container, image, mouse_area, row, text},
};
pub(crate) use nokkvi_data::types::player_settings::{
    CoverCardCorners, CoverCardKeys, CoverCardPosition, CoverCardSurface,
};

use super::{
    player_bar::{CardKeys, PlayerBarMessage, PlayerBarViewData, fixed_centered, svg_icon},
    track_info_strip::FormatPlace,
};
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
mod placed;
mod quality;
mod rows;
#[cfg(test)]
mod tests;
mod visualizer;

/// The handler tests measure the card on a cover against it.
#[cfg(test)]
pub(crate) use self::geometry::card_rect;
use self::{geometry::*, ground::*, placed::Placed, rows::*, visualizer::Spot};
pub(crate) use self::{
    geometry::{
        CardRoom, DOCK_BAND, DOCK_GAP, PANE_MARGIN, PANE_MIN_CARD, PaneForm, SHORT_CARD,
        SHORT_DOCK_BAND, card_clip, card_fits, card_gutter, card_size_in, card_slid_rect,
        dock_frame, docked_in, draws_small_cover, gutter_beside, in_pane, pane_frame, rows_in_pane,
        slid_rect, stacks_small_cover,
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
/// ... and in the wide card's right column, which has more room.
const WIDE_VOLUME_LENGTH: f32 = 110.0;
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
/// The three dots where the card has the room for more than [`SMALL_ICON`]:
/// each dot is two pixels square there, on whole ones and six apart.
const DOTS_ICON: f32 = 22.6;
/// The kebab's button width on the tall card (see `modes_menu`).
const KEBAB_WIDTH: f32 = 18.0;
/// The short card's inset over, under and right of what it holds: its small
/// cover's round corners run along the card's own.
const SHORT_INSET: f32 = 6.0;
/// What the three dots' whole button takes of a short card's line, from the
/// row's end: its glyph stands where a tall card's does, so part of the button
/// is past that end.
const SHORT_DOTS: f32 = BUTTON_INSET + DOTS_INSET + SMALL_BUTTON / 2.0;
/// How far the middle of its three dots stands inside the text's edge, there
/// and in the wide card's whole button.
const DOTS_INSET: f32 = KEBAB_WIDTH / 2.0 - BUTTON_INSET;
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
/// The room the short card's second line has before it names the album.
const ALBUM_FLOOR: f32 = 165.0;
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
    /// Those keys, as they stand now.
    pub keys: CardKeys,
    /// Whether it draws the song's codec, bitrate and bit-perfect badge where
    /// it has the room, or a strip on screen, which keeps it off the card.
    pub format_info: FormatPlace,
    /// The song row's own menu (the strip's song actions, under
    /// `ContextMenuId::CoverCardSong`): whether it is open, and where.
    pub song_menu: (bool, Option<Point>),
    /// A menu is open anywhere: the press that closes it reaches the card too
    /// (`menu_dismiss`), and must not run the title's click.
    pub menu_open: bool,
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
    room.mode_keys(keys).in_the_menu() || (room.narrow() && !station)
}

/// The card.
pub(crate) fn cover_card(mut data: CoverCardData<'_>) -> Element<'static, PlayerBarMessage> {
    let bar = data.bar;
    let body = card_body(data.room);
    let Body {
        m, padding, tile, ..
    } = body;
    data.mode_keys = data.room.mode_keys(data.mode_keys);
    // In a pane the card is the pane, its rows (with a small cover above
    // them) centred in what is left over.
    let size = data.room.card(&body);
    let top = data.room.group_top(&body);
    let extras = Extras {
        keys: data.mode_keys.can_stand(),
        dots: has_modes_menu(data.room, data.mode_keys, bar.is_radio),
        app_menu: bar.layout.app_menu,
    };
    let keys = std::mem::take(&mut data.keys);
    let spot = key_spot(&body, extras);
    let columns = match spot {
        KeySpot::Beside => key_columns(keys.len()),
        KeySpot::Nowhere | KeySpot::UnderStars | KeySpot::Row => 0,
    };
    let keys_width = keys_width(columns);
    let holds = Holds {
        // The one switch for the stars, the setting and the width.
        stars: data.rating_stars && stars_fit(&body, extras, keys_width),
        song: data.song.is_some(),
        extras,
        small_keys: spot == KeySpot::UnderStars,
    };
    let seats = Seats::new(&body, top, holds, keys_width);
    let visualizer = data
        .visualizer
        .as_ref()
        .and_then(|viz| Some((viz, viz.spot(tile)?)));
    let ink = match visualizer {
        Some((_, Spot::Behind)) => Ink::on(data.surface, data.ground).over_bars(data.ground),
        Some((_, Spot::OverCover)) | None => Ink::on(data.surface, data.ground),
    };
    let rim = Rim::on(data.surface);
    // The controls, the small cover and the mode keys beside it, each a layer
    // of its own whatever the card holds and wherever the cover sits.
    let layer = |content: Element<'static, PlayerBarMessage>, padding: iced::Padding| {
        container(content)
            .padding(padding)
            .width(Length::Fixed(size.width))
            .height(Length::Fixed(size.height))
    };
    let nothing = || Space::new().boxed();
    // The Bit-Perfect key's tooltip explains the badge where it can be as wide
    // as a sentence needs; elsewhere the elapsed time's does.
    let key_says_status = match spot {
        KeySpot::UnderStars | KeySpot::Row => keys.says_output_status(),
        KeySpot::Nowhere | KeySpot::Beside => false,
    };
    let (small_keys, mode_keys) = match spot {
        KeySpot::Nowhere => (None, nothing()),
        KeySpot::UnderStars => (Some(keys), nothing()),
        KeySpot::Beside => {
            let from_the_right = padding + body.beside() - TILE_GAP + KEYS_TO_COVER;
            let keys = layer(
                keys::side_keys(keys, m, ink),
                iced::Padding::default().top(top).right(from_the_right),
            );
            (None, keys.align_x(Alignment::End).boxed())
        }
        KeySpot::Row => {
            let row = seats.key_row;
            let keys = layer(
                keys::key_row(keys, row.height, ink),
                iced::Padding::default()
                    .top(row.y)
                    .right(size.width - row.x - row.width),
            );
            (None, keys.align_x(Alignment::End).boxed())
        }
    };
    let controls = controls(
        &data,
        &body,
        &seats,
        small_keys,
        keys_width,
        key_says_status,
        ink,
    );
    // The visualizer has a layer in both its places, drawn or not.
    let over_cover = |side: f32| match visualizer {
        Some((viz, Spot::OverCover)) => viz.over(side, tile_radius(data.corners).bottom_left),
        Some((_, Spot::Behind)) | None => nothing(),
    };
    let behind = match visualizer {
        Some((viz, Spot::Behind)) => viz.behind(
            size,
            card_radius(data.corners).bottom_left,
            data.ground,
            ink.small,
        ),
        Some((_, Spot::OverCover)) | None => nothing(),
    };
    let small = match tile {
        Some(Tile { side, above }) => layer(
            small_cover(side, &data.cover, data.corners, over_cover(side)),
            iced::Padding::default()
                .top(top)
                .horizontal(if above { 0.0 } else { body.inset }),
        )
        .align_x(if above {
            Alignment::Center
        } else {
            Alignment::End
        })
        .boxed(),
        None => nothing(),
    };
    let layers = ground_layers(data.ground, &data.cover, size, rim, data.corners)
        .into_iter()
        .chain([behind, controls.boxed(), small, mode_keys]);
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

/// Everything on the card but its cover and the mode keys beside it, each in
/// its seat. The same parts in the same order on every card, a part it has not
/// an empty place: iced finds a widget's state by its place, so no step of the
/// card, no song and no key takes a title's scroll or a held slider from it,
/// or hands the stars another song's hover.
fn controls(
    data: &CoverCardData<'_>,
    body: &Body,
    seats: &Seats,
    small_keys: Option<CardKeys>,
    keys_width: f32,
    key_says_status: bool,
    ink: Ink,
) -> Placed<'static, PlayerBarMessage> {
    let bar = data.bar;
    let m = body.m;
    let nothing = || Space::new().boxed();
    let small_fit = small_keys.as_ref().map(|keys| {
        let key = small_key_width(body, keys.most);
        // What stands right of the title already keeps the name clear.
        let corner = seats.small_keys.x + seats.small_keys.width - seats.song.x - seats.song.width;
        SmallKeys {
            key,
            artist_inset: artist_inset(keys.len(), key, corner),
        }
    });
    // A heart and stars only where a song plays: a station or nothing queued
    // has nothing to star. They sit outside the song's menu: a right press on
    // them opens the card's.
    let heart = match &data.song {
        Some(song) if seats.heart.width > 0.0 => heart(song, seats.heart.size(), ink),
        Some(_) | None => nothing(),
    };
    let stars = match &data.song {
        Some(song) if seats.stars.width > 0.0 => song_stars(song, seats.stars.height, ink),
        Some(_) | None => nothing(),
    };
    // Where the bar would carry the app menu (no navigation draws it), the
    // card carries it in the bar's place, or it is out of reach.
    let app_menu = if seats.app_menu.width > 0.0 {
        app_menu_button(bar, seats.app_menu.height)
    } else {
        nothing()
    };
    let dots = if seats.dots.width > 0.0 {
        modes_menu(data, seats.dots.size(), ink)
    } else {
        nothing()
    };
    let small_line = match (small_keys, small_fit) {
        (Some(keys), Some(fit)) => container(keys::small_keys_line(keys, fit.key, ink))
            .width(Length::Fill)
            .align_x(Alignment::End)
            .center_y(Length::Fill)
            .boxed(),
        _ => nothing(),
    };
    // A card on a cover never has it: 616 px at the most, for larger buttons.
    let in_a_pane = matches!(data.room, CardRoom::Pane { .. });
    let has_line = data.format_info == FormatPlace::Card
        && in_a_pane
        && data.song.is_some()
        && !data.room.narrow();
    let shows = has_line
        .then_some(seats.quality.width)
        .and_then(quality::Shows::in_room);
    let quality = shows
        .and_then(|shows| quality::line(bar, shows, ink))
        .unwrap_or_else(nothing);
    let times = TimeTips {
        elapsed: quality::elapsed_tip(
            bar,
            data.format_info,
            quality::is_whole(bar, shows, seats.quality.width),
            !key_says_status,
        ),
        remaining: quality::remaining_tip(bar),
        sideways: data.room.wide(),
    };
    let [title_box, artist_box] = song_text_boxes(data, body, seats.song, small_fit);
    let volume = Volume::new(body, keys_width);
    let [volume_icon_box, slider_box] = volume.seats(seats.volume);
    Placed::new(
        data.room.card(body),
        [
            (title_box, song_press(data.menu_open)),
            (artist_box, song_press(data.menu_open)),
            (seats.song, song(data, m, seats.song, small_fit, ink)),
            (seats.stars, stars),
            (seats.heart, heart),
            (seats.app_menu, app_menu),
            (seats.dots, dots),
            (seats.small_keys, small_line),
            (seats.seek, seek_row(bar, times, ink)),
            (
                seats.modes,
                modes(bar, data.room.narrow(), seats.modes_gap, ink),
            ),
            (seats.transport, transport(bar, m, ink)),
            (volume_icon_box, volume_icon(ink)),
            // There on a card with no room for it too, undrawn: it may be
            // held.
            (
                slider_box,
                volume_slider(bar, volume.slider.unwrap_or(VOLUME_LENGTH), ink),
            ),
            (seats.quality, quality),
        ],
    )
}
