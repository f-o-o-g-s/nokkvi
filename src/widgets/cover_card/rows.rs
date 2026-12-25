//! The card's rows: the song, the seek row (or a station's live row) and
//! the transport with its modes and volume.

// `column!` is iced's macro as well as the parent's import: named here, or
// the glob below makes it ambiguous.
use iced::widget::column;

use super::*;

/// A flat icon button: no fill unless `on`, the hover wash from
/// `HoverOverlay`.
fn icon_button<'a>(
    icon: &'static str,
    size: Size,
    icon_size: f32,
    color: Color,
    on: bool,
    message: PlayerBarMessage,
) -> Element<'a, PlayerBarMessage> {
    let face = fixed_centered(
        svg_icon(icon, icon_size, color).boxed(),
        size.width,
        size.height,
    );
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
/// colour-only toggles read as on). `tip` says the mode in words, as the bar's
/// button does.
fn mode_toggle<'a>(
    icon: &'static str,
    on: bool,
    tip: &'static str,
    ink: Ink,
    message: PlayerBarMessage,
) -> Element<'a, PlayerBarMessage> {
    let color = if on {
        theme::on_accent_fill()
    } else {
        ink.small
    };
    widgets::menu_chrome::tooltip_on(
        icon_button(
            icon,
            Size::new(SMALL_BUTTON, SMALL_BUTTON),
            SMALL_ICON,
            color,
            on,
            message,
        ),
        tip,
        iced::widget::tooltip::Position::Top,
    )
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

/// A menu trigger's icon in `color`, or in the accent pill's ink while its
/// menu is open.
fn menu_glyph(icon: &'static str, color: Color, open: bool) -> Element<'static, PlayerBarMessage> {
    let color = if open { theme::on_accent_fill() } else { color };
    svg_icon(icon, SMALL_ICON, color).boxed()
}

/// A menu trigger's face: the glyph, on an accent pill while its menu is
/// open (the card's on state), `size` big.
fn menu_face(
    glyph: Element<'static, PlayerBarMessage>,
    size: Size,
    open: bool,
) -> Element<'static, PlayerBarMessage> {
    container(glyph)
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
/// listing the modes that live in it (`player_bar::card_mode_rows`), shuffle
/// and repeat too on a narrow card, with the bar's dot while it hides one
/// that is on. Hung from the button itself: above it, or below it on a card
/// along the top of its cover. A narrow button: its dots sit in the middle
/// of the glyph's box, so a full-width one left them short of the right
/// edge the times and the volume slider end on.
fn modes_menu(
    data: &CoverCardData<'_>,
    narrow: bool,
    height: f32,
    ink: Ink,
) -> Element<'static, PlayerBarMessage> {
    use crate::widgets::{
        player_bar::{card_menu_hides_a_lit_mode, card_mode_rows},
        player_modes_menu::PlayerModesMenu,
    };
    let bar = data.bar;
    let size = Size::new(KEBAB_WIDTH, height);
    let open = bar.player_modes_open;
    let trigger = PlayerModesMenu::new(
        card_mode_rows(bar, data.mode_keys, narrow),
        |open| PlayerBarMessage::SetOpenMenu(open.then_some(OpenMenu::PlayerModes)),
        open,
    )
    .bare(size)
    .bare_badge(card_menu_hides_a_lit_mode(bar, data.mode_keys, narrow))
    .prefer_below(data.at_top);
    let button = menu_button(
        menu_face(
            menu_glyph("assets/icons/ellipsis-vertical.svg", ink.small, open),
            size,
            open,
        ),
        trigger.boxed(),
        size,
    );
    widgets::menu_chrome::tooltip_unless_open(
        button,
        "Playback Modes",
        iced::widget::tooltip::Position::Top,
        open,
    )
}

/// The app menu's button (`OpenMenu::Hamburger`), as the player bar draws
/// it where no navigation does: the longship, or private mode's hat in the
/// accent.
pub(super) fn app_menu_button(
    bar: &PlayerBarViewData,
    height: f32,
) -> Element<'static, PlayerBarMessage> {
    use crate::widgets::{
        app_logo,
        hamburger_menu::{HamburgerMenu, PRIVATE_MODE_ICON},
    };
    let size = Size::new(SMALL_BUTTON, height);
    let open = bar.hamburger_open;
    let glyph = if bar.private_mode {
        menu_glyph(PRIVATE_MODE_ICON, theme::accent(), open)
    } else {
        app_logo::app_logo(app_logo::size_in(SMALL_BUTTON)).boxed()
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
    let button = menu_button(menu_face(glyph, size, open), trigger.boxed(), size);
    widgets::menu_chrome::tooltip_unless_open(
        button,
        "Menu",
        iced::widget::tooltip::Position::Top,
        open,
    )
}

/// The playing song's stars, the heart's size and on its line: as tall as
/// that line, `height`, so a press anywhere up or down it hits the star there.
/// Filled in the rating colour with an outline in the small ink, empty the
/// outline alone (a filled colour alone read quieter than an empty outline
/// on a light ground).
fn song_stars(song: &CardSong, height: f32, ink: Ink) -> Element<'static, PlayerBarMessage> {
    widgets::rating_stars::RatingStars::new(
        song.id.clone(),
        song.rating,
        PlayerBarMessage::RateSong,
    )
    .glyph(SMALL_ICON, STARS_GAP)
    .height(height)
    .lead(STARS_LEAD)
    .clear(STARS_CLEAR)
    .colors(theme::rating_color(), ink.small)
    .boxed()
}

/// What the song row holds besides the song.
pub(super) struct SongRow {
    /// Its stars: the setting on and the width for them ([`stars_fit`]).
    pub(super) stars: bool,
    pub(super) extras: Extras,
    /// The mode keys standing on the artist's line, where that is their
    /// place ([`KeySpot::UnderStars`]), none lit there included: everything
    /// else in the row then keeps to the title's line.
    pub(super) small_keys: Option<widgets::player_bar::CardKeys>,
}

/// The song (title, artist · album), its stars and the heart where a song
/// plays, the app menu where the card carries it, and the ⋯ where it lists a
/// mode. The text stays the row's first child, and the row the first layer
/// under the small keys', so none of them coming or going rebuilds its
/// marquees.
pub(super) fn song_row(
    data: &CoverCardData<'_>,
    body: &Body,
    holds: SongRow,
    ink: Ink,
) -> Element<'static, PlayerBarMessage> {
    let bar = data.bar;
    let m = body.m;
    let SongRow {
        stars: with_stars,
        extras,
        small_keys: keys,
    } = holds;
    let (title, subtitle) = song_lines(bar, data.room.compact());
    let (title_line, artist_line) = song_lines_split(m);
    // Over small keys the stars and the buttons keep to the title's line.
    let (button_height, stars_height) = match keys {
        Some(_) => (title_line, title_line),
        None => (SMALL_BUTTON, m.song_row),
    };
    let corner = corner_width(
        with_stars && data.song.is_some(),
        data.song.is_some(),
        extras,
    );
    let (key_width, name_inset) = keys.as_ref().map_or((0.0, 0.0), |keys| {
        let width = small_key_width(body, keys.most);
        (width, artist_inset(keys.len(), width, corner))
    });
    let lines = column![
        widgets::marquee_text::marquee_text(title)
            .size(m.title)
            .font(theme::weighted_ui_font(Weight::Semibold))
            .color(ink.main),
        container(
            widgets::marquee_text::marquee_text(subtitle)
                .size(SUBTITLE_SIZE)
                .color(ink.small),
        )
        .padding(iced::Padding::default().right(name_inset)),
    ]
    .spacing(SONG_LINES_GAP)
    .padding(iced::Padding::default().left(BUTTON_INSET))
    .width(Length::Fill);
    // A right press on the song opens the song's menu, as on the bar's
    // strip; elsewhere on the card it opens the card's own, or in a pane the
    // pane's (`app_view`).
    // A station has no song menu: the press goes to the card's (or the
    // pane's).
    let lines = widgets::context_menu::wrap_strip_context_menu_as(
        ContextMenuId::CoverCardSong,
        lines.boxed(),
        bar.radio_name.is_some(),
        data.has_local_path,
        data.song.as_ref().is_some_and(|song| song.starred),
        data.song_menu,
        PlayerBarMessage::StripContextAction,
        PlayerBarMessage::SetOpenMenu,
        Vec::new(),
    );
    // A heart only where a song plays: a station or nothing queued has
    // nothing to star (`song` is `None`).
    let heart: Option<Element<'static, PlayerBarMessage>> = data.song.as_ref().map(|song| {
        let (icon, color) = if song.starred {
            ("assets/icons/heart-filled.svg", theme::love_color())
        } else {
            ("assets/icons/heart.svg", ink.small)
        };
        icon_button(
            icon,
            Size::new(SMALL_BUTTON, button_height),
            SMALL_ICON,
            color,
            false,
            PlayerBarMessage::StripContextAction(StripContextEntry::ToggleStar),
        )
    });
    // The stars sit outside the song's menu, beside the heart: a right press
    // on them opens what one on the heart does.
    let stars = data
        .song
        .as_ref()
        .filter(|_| with_stars)
        .map(|song| song_stars(song, stars_height, ink));
    // Where the bar would carry the app menu (no navigation draws it), the
    // card carries it in the bar's place, or it is out of reach.
    let app_menu = extras.app_menu.then(|| app_menu_button(bar, button_height));
    let dots = extras
        .dots
        .then(|| modes_menu(data, data.room.narrow(), button_height, ink));
    // Wrapped whether or not the keys stand under them: a container passes
    // for its content in the tree, so one coming and going would hand the
    // stars the state they had before it (another song's).
    let on_line = if keys.is_some() {
        Alignment::Start
    } else {
        Alignment::Center
    };
    let seat = |control: Element<'static, PlayerBarMessage>| {
        container(control)
            .height(Length::Fixed(m.song_row))
            .align_y(on_line)
            .boxed()
    };
    let song = iced::widget::Row::<Element<'static, PlayerBarMessage>>::new()
        .push(lines)
        .extend(
            [stars, heart, app_menu, dots]
                .into_iter()
                .flatten()
                .map(seat),
        )
        .spacing(SONG_ROW_GAP)
        .align_y(Alignment::Center)
        .height(Length::Fixed(m.song_row));
    let keys = match keys {
        Some(keys) => container(
            container(super::keys::small_keys_line(keys, key_width, ink))
                .center_y(Length::Fixed(artist_line)),
        )
        .width(Length::Fill)
        .height(Length::Fixed(m.song_row))
        .align_x(Alignment::End)
        .align_y(Alignment::End)
        .boxed(),
        None => Space::new().boxed(),
    };
    Stack::with_children([song.boxed(), keys])
        .width(Length::Fill)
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
pub(super) fn remaining_time(position: u32, duration: u32) -> String {
    let left = widgets::player_bar::clock(duration.saturating_sub(position));
    if duration == 0 {
        left
    } else {
        format!("-{left}")
    }
}

/// Previous and next's colour: dimmed with nothing to skip through, by the
/// docked bar's rule ([`widgets::player_bar::skip_buttons_lit`]).
pub(super) fn skip_color(bar: &PlayerBarViewData, ink: Ink) -> Color {
    if widgets::player_bar::skip_buttons_lit(bar) {
        ink.main
    } else {
        ink.dimmed
    }
}

pub(super) fn seek_row(bar: &PlayerBarViewData, ink: Ink) -> Element<'static, PlayerBarMessage> {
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

pub(super) fn transport_row(
    bar: &PlayerBarViewData,
    sides: Sides,
    narrow: bool,
    m: Metrics,
    ink: Ink,
) -> Element<'static, PlayerBarMessage> {
    let repeat_icon = if bar.is_repeat_queue_mode {
        "assets/icons/repeat-2.svg"
    } else {
        "assets/icons/repeat-1.svg"
    };
    let [shuffle_tip, repeat_tip] = widgets::player_bar::card_toggle_tips(bar);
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
                shuffle_tip,
                ink,
                PlayerBarMessage::ToggleRandom,
            ),
            mode_toggle(
                repeat_icon,
                bar.is_repeat_mode || bar.is_repeat_queue_mode,
                repeat_tip,
                ink,
                PlayerBarMessage::ToggleRepeat,
            ),
        ]
        .spacing(MODES_GAP)
        .align_y(Alignment::Center)
        .boxed()
    };
    let skip_color = skip_color(bar, ink);
    let skip = Size::new(m.skip, m.skip);
    let transport = row![
        icon_button(
            "assets/icons/skip-back.svg",
            skip,
            SKIP_ICON,
            skip_color,
            false,
            PlayerBarMessage::PrevTrack,
        ),
        play_button(bar, m.play),
        icon_button(
            "assets/icons/skip-forward.svg",
            skip,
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
        sides.volume_icon,
        SMALL_BUTTON,
    );
    let volume: Element<'static, PlayerBarMessage> = match sides.slider {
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
    // two sides hold; beside mode keys the left one is as wide as it is
    // without them, so the transport stays where it was.
    row![
        container(modes)
            .width(sides.left.map_or(Length::Fill, Length::Fixed))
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
