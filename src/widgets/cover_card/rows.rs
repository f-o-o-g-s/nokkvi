//! The card's parts: the song with its stars, heart and menus, the seek row
//! (or a station's live row), and the transport with shuffle, repeat and the
//! volume. Where each stands is [`Seats`]'.

// `column!` is iced's macro as well as the parent's import: named here, or
// the glob below makes it ambiguous.
use iced::widget::{column, tooltip::Position};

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

/// `button` with `tip` over it on one line, off the window's edge.
fn button_tip<'a>(
    button: Element<'a, PlayerBarMessage>,
    tip: &'static str,
) -> Element<'a, PlayerBarMessage> {
    widgets::menu_chrome::tooltip_wrapped(button, tip, Position::Top, 4.0, f32::INFINITY)
}

/// The button of one of the card's menus with its tooltip, left out while
/// that menu is `open`.
fn menu_tip(
    button: Element<'static, PlayerBarMessage>,
    tip: &'static str,
    open: bool,
) -> Element<'static, PlayerBarMessage> {
    if open {
        button
    } else {
        button_tip(button, tip)
    }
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
    button_tip(
        icon_button(
            icon,
            Size::new(SMALL_BUTTON, SMALL_BUTTON),
            SMALL_ICON,
            color,
            on,
            message,
        ),
        tip,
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
fn song_lines(bar: &PlayerBarViewData, names_album: bool) -> (String, String) {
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
            let album = if names_album {
                bar.track_album.as_str()
            } else {
                ""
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
fn menu_glyph(
    icon: &'static str,
    side: f32,
    color: Color,
    open: bool,
) -> Element<'static, PlayerBarMessage> {
    let color = if open { theme::on_accent_fill() } else { color };
    svg_icon(icon, side, color).boxed()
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
/// along the top of its cover. `size` is narrow on the tall card: the dots sit
/// in the middle of the glyph's box, so a full-width one left them short of
/// the right edge the times and the volume slider end on.
pub(super) fn modes_menu(
    data: &CoverCardData<'_>,
    size: Size,
    ink: Ink,
) -> Element<'static, PlayerBarMessage> {
    use crate::widgets::{
        player_bar::{card_menu_hides_a_lit_mode, card_mode_rows},
        player_modes_menu::PlayerModesMenu,
    };
    let bar = data.bar;
    let narrow = data.room.narrow();
    let open = bar.player_modes_open;
    // At a small icon's size the dots are 1.5 px, faint among the keys and the
    // skips of the wide card, which has the room for larger ones, as has the
    // short one, whose only way to the modes this is.
    let larger = data.room.wide() || data.room.short().is_some();
    let dots = if larger { DOTS_ICON } else { SMALL_ICON };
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
            menu_glyph("assets/icons/ellipsis-vertical.svg", dots, ink.small, open),
            size,
            open,
        ),
        trigger.boxed(),
        size,
    );
    menu_tip(button, "Playback Modes", open)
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
        menu_glyph(PRIVATE_MODE_ICON, SMALL_ICON, theme::accent(), open)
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
    menu_tip(button, "Menu", open)
}

/// The playing song's stars, the heart's size and on its line: as tall as
/// that line, `height`, so a press anywhere up or down it hits the star there.
/// Filled in the rating colour with an outline in the small ink, empty the
/// outline alone (a filled colour alone read quieter than an empty outline
/// on a light ground).
pub(super) fn song_stars(
    song: &CardSong,
    height: f32,
    ink: Ink,
) -> Element<'static, PlayerBarMessage> {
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

/// The song: its title, and the artist and album under it, on the middle of
/// the row. Its texts keep their places in the tree on every card, so none
/// starts its scroll over.
pub(super) fn song(
    data: &CoverCardData<'_>,
    m: Metrics,
    at: Rectangle,
    small_keys: Option<SmallKeys>,
    ink: Ink,
) -> Element<'static, PlayerBarMessage> {
    let bar = data.bar;
    let (title, subtitle) = song_lines(bar, names_album(data.room, at));
    let no_second_line = stands_alone(data.room, &subtitle);
    let name_inset = small_keys.map_or(0.0, |keys| keys.artist_inset);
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
        .height(if no_second_line {
            Length::Fixed(0.0)
        } else {
            Length::Shrink
        })
        .padding(iced::Padding::default().right(name_inset)),
    ]
    .spacing(if no_second_line { 0.0 } else { SONG_LINES_GAP })
    .padding(iced::Padding::default().left(BUTTON_INSET))
    .width(Length::Fill);
    // A right press on the song opens the song's menu, as on the bar's
    // strip; elsewhere on the card it opens the card's own, or in a pane the
    // pane's (`app_view`).
    // A station has no song menu: the press goes to the card's (or the
    // pane's).
    let style = match bar.radio_name {
        Some(_) => Vec::new(),
        None => vec![vec![widgets::context_menu::PanelMenuEntry::player_style(
            PlayerBarMessage::OpenPlayerStyle,
        )]],
    };
    let lines = widgets::context_menu::wrap_strip_context_menu_as(
        ContextMenuId::CoverCardSong,
        lines.boxed(),
        bar.radio_name.is_some(),
        data.has_local_path,
        data.song.as_ref().is_some_and(|song| song.starred),
        data.song_menu,
        PlayerBarMessage::StripContextAction,
        PlayerBarMessage::SetOpenMenu,
        style,
    );
    container(lines).center_y(Length::Fill).boxed()
}

/// The boxes of the song's two lines on the card, each no wider than its own
/// text: what a click on the song presses. The blank after a short line is no
/// button, and the artist's stops where the name does, short of the small keys
/// beside it.
pub(super) fn song_text_boxes(
    data: &CoverCardData<'_>,
    body: &Body,
    song: Rectangle,
    small_keys: Option<SmallKeys>,
) -> [Rectangle; 2] {
    let (title, subtitle) = song_lines(data.bar, names_album(data.room, song));
    let title_width = text_width(
        &title,
        TextFace::new(body.m.title, theme::weighted_ui_font(Weight::Semibold)),
    );
    let room = song.width - BUTTON_INSET;
    let line = |width: f32, room: f32, top: f32, height: f32| Rectangle {
        x: song.x + BUTTON_INSET,
        y: song.y + top,
        width: width.min(room).max(0.0),
        height,
    };
    if stands_alone(data.room, &subtitle) {
        let title = line(title_width, room, 0.0, song.height);
        return [title, Rectangle::default()];
    }
    let subtitle_width = text_width(&subtitle, TextFace::new(SUBTITLE_SIZE, theme::ui_font()));
    let (title_line, artist_line) = song_lines_split(body.m);
    let artist_room = room - small_keys.map_or(0.0, |keys| keys.artist_inset);
    [
        line(title_width, room, 0.0, title_line),
        line(subtitle_width, artist_room, title_line, artist_line),
    ]
}

/// Whether the title stands alone, on the middle of its row: where nothing
/// plays, on the wide card and on the short one's line beside the transport.
fn stands_alone(room: CardRoom, subtitle: &str) -> bool {
    subtitle.is_empty() && (room.wide() || room.short().is_some())
}

/// A left click on the song: the metadata strip's Click Action. It lies under
/// the song's texts, whose menu takes the right press before it. While a menu
/// is open it closes that instead: the press that does so gets here as well,
/// and a menu whose row has left its list is closed by no other.
pub(super) fn song_press(menu_open: bool) -> Element<'static, PlayerBarMessage> {
    use nokkvi_data::types::player_settings::StripClickAction;
    if theme::strip_click_action() == StripClickAction::DoNothing {
        return Space::new().boxed();
    }
    let press = if menu_open {
        PlayerBarMessage::SetOpenMenu(None)
    } else {
        PlayerBarMessage::StripClicked
    };
    mouse_area(Space::new().width(Length::Fill).height(Length::Fill))
        .on_press(press)
        .interaction(iced::mouse::Interaction::Pointer)
        .boxed()
}

/// The small mode keys on the artist's line: how wide each is, and how far
/// the artist's name stops short for them.
#[derive(Debug, Clone, Copy)]
pub(super) struct SmallKeys {
    pub(super) key: f32,
    pub(super) artist_inset: f32,
}

/// The heart, `size` big: filled in the love colour while the song is starred.
pub(super) fn heart(song: &CardSong, size: Size, ink: Ink) -> Element<'static, PlayerBarMessage> {
    let (icon, color) = if song.starred {
        ("assets/icons/heart-filled.svg", theme::love_color())
    } else {
        ("assets/icons/heart.svg", ink.small)
    };
    icon_button(
        icon,
        size,
        SMALL_ICON,
        color,
        false,
        PlayerBarMessage::StripContextAction(StripContextEntry::ToggleStar),
    )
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

/// What the two times say on hover, beyond themselves.
pub(super) struct TimeTips {
    pub(super) elapsed: Option<String>,
    pub(super) remaining: Option<String>,
    /// They open into the gaps at both sides of the seek row (the wide card's,
    /// whose buttons stand over the times) and not over the song.
    pub(super) sideways: bool,
}

/// How wide a sentence in a tooltip gets before it wraps.
pub(super) const TIP_WIDTH: f32 = 232.0;

/// `label`, with `tip` on hover, opening `side` on the wide card.
fn time_tip(
    label: Element<'static, PlayerBarMessage>,
    tip: Option<String>,
    sideways: bool,
    side: Position,
) -> Element<'static, PlayerBarMessage> {
    let Some(tip) = tip else {
        return label;
    };
    let position = if sideways { side } else { Position::Top };
    widgets::menu_chrome::tooltip_wrapped(label, tip, position, 4.0, TIP_WIDTH)
}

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
fn live_row(
    bar: &PlayerBarViewData,
    tips: TimeTips,
    ink: Ink,
) -> Element<'static, PlayerBarMessage> {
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
        time_tip(
            time_label(elapsed, width, Alignment::Start, ink),
            tips.elapsed,
            tips.sideways,
            Position::Left,
        ),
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

pub(super) fn seek_row(
    bar: &PlayerBarViewData,
    tips: TimeTips,
    ink: Ink,
) -> Element<'static, PlayerBarMessage> {
    if bar.is_radio {
        return live_row(bar, tips, ink);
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
        time_tip(
            time_label(elapsed, width, Alignment::Start, ink),
            tips.elapsed,
            tips.sideways,
            Position::Left,
        ),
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
        .played(ink.played)
        .unplayed(Some(ink.unplayed))
        .width(Length::Fill)
        .height(SEEK_ROW),
        time_tip(
            time_label(remaining, width, Alignment::End, ink),
            tips.remaining,
            tips.sideways,
            Position::Right,
        ),
    ]
    .spacing(10)
    .align_y(Alignment::Center)
    .height(Length::Fixed(SEEK_ROW))
    .boxed()
}

/// Shuffle and repeat, `gap` px apart. A station has no queue to shuffle or
/// repeat, and a narrow card has them in its ellipsis menu.
pub(super) fn modes(
    bar: &PlayerBarViewData,
    narrow: bool,
    gap: f32,
    ink: Ink,
) -> Element<'static, PlayerBarMessage> {
    if bar.is_radio || narrow {
        return Space::new().boxed();
    }
    let repeat_icon = if bar.is_repeat_queue_mode {
        "assets/icons/repeat-2.svg"
    } else {
        "assets/icons/repeat-1.svg"
    };
    let [shuffle_tip, repeat_tip] = widgets::player_bar::card_toggle_tips(bar);
    let toggles = row![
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
    .spacing(gap)
    .align_y(Alignment::Center);
    container(toggles).center_y(Length::Fill).boxed()
}

/// Previous, play and next.
pub(super) fn transport(
    bar: &PlayerBarViewData,
    m: Metrics,
    ink: Ink,
) -> Element<'static, PlayerBarMessage> {
    let skip_color = skip_color(bar, ink);
    let skip = Size::new(m.skip, m.skip);
    let buttons = row![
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
    container(buttons).center_y(Length::Fill).boxed()
}

/// The volume's icon, in its box ([`Volume::seats`]).
pub(super) fn volume_icon(ink: Ink) -> Element<'static, PlayerBarMessage> {
    container(svg_icon("assets/icons/volume-2.svg", SMALL_ICON, ink.small))
        .center(Length::Fill)
        .boxed()
}

/// The volume's slider, `length` px long.
pub(super) fn volume_slider(
    bar: &PlayerBarViewData,
    length: f32,
    ink: Ink,
) -> Element<'static, PlayerBarMessage> {
    widgets::volume_slider(bar.volume, PlayerBarMessage::VolumeChanged)
        .on_release(PlayerBarMessage::VolumeCommitted)
        .on_scroll(PlayerBarMessage::ScrollVolume)
        .horizontal(true)
        .length(length)
        .track_color(ink.rail)
        .fill_color(ink.played)
        .boxed()
}
