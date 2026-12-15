//! The Now Playing card: Over the Cover's Card style (ui-bar-over-cover.md).
//!
//! A floating panel inset over the playing cover, holding the song, the seek
//! bar with its times, the transport and the volume. It is built from the
//! player bar's own view data and sends the bar's messages, so every press
//! goes through the bar's handlers. Where it goes and when it shows is the
//! lifted bar's (`update/bar_over_cover.rs`); this file only draws it.
//!
//! Two grounds ([`CardGround`]): the cover's main colour, darkened (Tinted),
//! and the theme's raised surface (Theme). Text and icons keep the theme's
//! colours on both: the ground is what keeps them legible.
//!
//! Edges: the buttons sit [`BUTTON_INSET`] px inside the text's inset, so
//! their glyphs (centred in a wider button) line up with the title, the
//! times and the volume slider on one left and one right edge.

use iced::{
    Alignment, Border, Color, Element, Length, Rectangle, Shadow, Size, Theme, Vector, Widget as _,
    font::Weight,
    widget::{Space, Stack, button, column, container, mouse_area, row, text},
};

use super::player_bar::{PlayerBarMessage, PlayerBarViewData, fixed_centered, svg_icon};
use crate::{
    app_message::OpenMenu,
    theme,
    widgets::{
        self,
        context_menu::StripContextEntry,
        hover_overlay::HoverOverlay,
        text_measure::{TextFace, text_width},
    },
};

/// The widest the card is drawn, whatever the cover's width.
pub(crate) const CARD_MAX_WIDTH: f32 = 520.0;
/// Under this cover width the card drops the album and keeps the volume's
/// icon alone (its wheel still sets the volume).
pub(crate) const COMPACT_COVER_WIDTH: f32 = 440.0;
/// Under this cover width the card's padding tightens.
const TIGHT_COVER_WIDTH: f32 = 400.0;
/// Under this cover width shuffle and repeat leave the transport row for the
/// ellipsis menu: the row keeps the transport centred with the volume icon
/// beside it, and the title its room.
pub(crate) const NARROW_COVER_WIDTH: f32 = 360.0;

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
    /// The full card, or under [`COMPACT_COVER_WIDTH`] a shorter one: it
    /// covers a third of a small cover instead of two fifths. A flat play
    /// button is a step smaller than a round one, whose corners it fills.
    fn for_cover(cover_width: f32) -> Self {
        if cover_width < COMPACT_COVER_WIDTH {
            Self {
                song_row: 36.0,
                transport_row: 40.0,
                row_gap: 6.0,
                title: 15.5,
                play: 40.0,
                skip: 32.0,
            }
        } else {
            Self {
                song_row: 42.0,
                transport_row: 48.0,
                row_gap: 8.0,
                title: 17.0,
                play: if theme::is_rounded_for_player() {
                    48.0
                } else {
                    44.0
                },
                skip: 36.0,
            }
        }
    }
}

/// The card's inset from the cover's sides: 4 % of the cover's width, held
/// between 16 and 32 px.
pub(crate) fn card_margin(cover_width: f32) -> f32 {
    (0.04 * cover_width).clamp(16.0, 32.0)
}

/// The card's inset from the cover edge it sits on: 5 % of the cover's
/// width, held between 16 and 40 px, a step over the sides' so the card
/// reads as placed on the cover, not docked to its edge.
pub(crate) fn card_gutter(cover_width: f32) -> f32 {
    (0.05 * cover_width).clamp(16.0, 40.0)
}

/// The inset of the card's text and glyphs from its edges (the buttons sit
/// [`BUTTON_INSET`] closer).
fn card_padding(cover_width: f32) -> f32 {
    if cover_width < TIGHT_COVER_WIDTH {
        12.0
    } else {
        16.0
    }
}

/// The card's size over a cover `cover_width` wide.
pub(crate) fn card_size(cover_width: f32) -> Size {
    let width = (cover_width - 2.0 * card_margin(cover_width)).clamp(0.0, CARD_MAX_WIDTH);
    let m = Metrics::for_cover(cover_width);
    let height =
        2.0 * card_padding(cover_width) + m.song_row + SEEK_ROW + m.transport_row + 2.0 * m.row_gap;
    Size::new(width, height)
}

/// Where the card sits on `cover`, shown: centred, [`card_gutter`] above the
/// cover's bottom edge, or below its top edge when it hangs from the top.
pub(crate) fn card_rect(cover: Rectangle, from_top: bool) -> Rectangle {
    let size = card_size(cover.width);
    let gutter = card_gutter(cover.width);
    let y = if from_top {
        cover.y + gutter
    } else {
        cover.y + cover.height - gutter - size.height
    };
    Rectangle {
        x: cover.x + (cover.width - size.width) / 2.0,
        y,
        width: size.width,
        height: size.height,
    }
}

/// How far the card moves to be out of sight past the cover's edge: its
/// height and its gutter.
pub(crate) fn card_travel(cover_width: f32) -> f32 {
    card_size(cover_width).height + card_gutter(cover_width)
}

/// What the card is drawn on. A cover's ground fades in over the Theme
/// ground when it arrives (`shown`, 0..=1).
#[derive(Debug, Clone)]
pub(crate) enum CardGround {
    /// One colour from the cover.
    Tinted { color: Color, shown: f32 },
    /// The theme's raised surface.
    Theme,
}

/// What the card draws from.
pub(crate) struct CoverCardData<'a> {
    pub bar: &'a PlayerBarViewData,
    /// The playing song is starred (the heart).
    pub starred: bool,
    pub ground: CardGround,
    /// The card's own size ([`card_size`]).
    pub size: Size,
    /// The width of the cover under it (the compact and narrow steps).
    pub cover_width: f32,
}

fn radius() -> iced::border::Radius {
    theme::ui_radius_lg()
}

/// The 1 px rim around the card, lighter at the top for nokkvi's bevel
/// (iced has no per-side border colour, so the top highlight is a line of
/// its own, inset by the corner radius).
fn rim() -> Color {
    let base = if theme::is_light_mode() {
        Color::BLACK
    } else {
        Color::WHITE
    };
    Color { a: 0.10, ..base }
}

fn top_highlight() -> Color {
    Color {
        a: if theme::is_light_mode() { 0.55 } else { 0.16 },
        ..Color::WHITE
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

/// The rim, and the highlight along the top edge.
fn rim_layer<'a>(size: Size) -> Element<'a, PlayerBarMessage> {
    let inset = radius().top_left.max(4.0);
    let highlight = container(Space::new())
        .width(Length::Fixed((size.width - 2.0 * inset).max(0.0)))
        .height(Length::Fixed(1.0))
        .style(|_: &Theme| container::Style {
            background: Some(top_highlight().into()),
            ..Default::default()
        });
    container(container(highlight).padding([0.0, inset]))
        .width(Length::Fixed(size.width))
        .height(Length::Fixed(size.height))
        .style(|_: &Theme| container::Style {
            border: Border {
                color: rim(),
                width: 1.0,
                radius: radius(),
            },
            ..Default::default()
        })
        .boxed()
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
/// the Theme ground with the shadow, the cover's colour faded in by `shown`
/// (or a placeholder), then the rim.
fn ground_layers<'a>(ground: CardGround, size: Size) -> Vec<Element<'a, PlayerBarMessage>> {
    let tint = match ground {
        CardGround::Tinted { color, shown } => solid_layer(size, faded(color, shown), false),
        CardGround::Theme => Space::new().boxed(),
    };
    vec![solid_layer(size, theme::bg1(), true), tint, rim_layer(size)]
}

/// How many layers [`ground_layers`] returns.
const GROUND_LAYERS: usize = 3;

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
    icon_button_sized(icon, Size::new(side, side), icon_size, color, on, message)
}

/// [`icon_button`] in a button `size` big.
fn icon_button_sized<'a>(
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
/// colour-only toggles read as on).
fn mode_toggle<'a>(
    icon: &'static str,
    on: bool,
    message: PlayerBarMessage,
) -> Element<'a, PlayerBarMessage> {
    let color = if on {
        theme::on_accent_fill()
    } else {
        theme::fg2()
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
/// hung from the button itself. A narrow button: its dots sit in the middle
/// of the glyph's box, so a full-width one left them short of the right
/// edge the times and the volume slider end on.
fn modes_menu(bar: &PlayerBarViewData, narrow: bool) -> Element<'static, PlayerBarMessage> {
    use crate::widgets::player_modes_menu::PlayerModesMenu;
    let size = Size::new(KEBAB_WIDTH, SMALL_BUTTON);
    let open = bar.player_modes_open;
    let trigger = PlayerModesMenu::new(
        widgets::player_bar::card_mode_rows(bar, narrow),
        |open| PlayerBarMessage::SetOpenMenu(open.then_some(OpenMenu::PlayerModes)),
        open,
    )
    .bare(size);
    menu_button(
        menu_face(
            "assets/icons/ellipsis-vertical.svg",
            size,
            theme::fg2(),
            open,
        ),
        trigger.boxed(),
        size,
    )
}

/// The app menu's button (`OpenMenu::Hamburger`), as the player bar draws
/// it where no navigation does: its glyph, or private mode's in the accent.
fn app_menu_button(bar: &PlayerBarViewData) -> Element<'static, PlayerBarMessage> {
    use crate::widgets::hamburger_menu::HamburgerMenu;
    let size = Size::new(SMALL_BUTTON, SMALL_BUTTON);
    let open = bar.hamburger_open;
    let (icon, color) = if bar.private_mode {
        ("assets/icons/hat-glasses.svg", theme::accent())
    } else {
        ("assets/icons/menu.svg", theme::fg2())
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
) -> Element<'static, PlayerBarMessage> {
    let bar = data.bar;
    let (title, subtitle) = song_lines(bar, compact);
    let lines = column![
        widgets::marquee_text::marquee_text(title)
            .size(m.title)
            .font(theme::weighted_ui_font(Weight::Semibold))
            .color(theme::fg0()),
        widgets::marquee_text::marquee_text(subtitle)
            .size(SUBTITLE_SIZE)
            .color(theme::fg2()),
    ]
    .spacing(2)
    .padding(iced::Padding::default().left(BUTTON_INSET))
    .width(Length::Fill);
    let heart: Option<Element<'static, PlayerBarMessage>> = bar.radio_name.is_none().then(|| {
        let (icon, color) = if data.starred {
            ("assets/icons/heart-filled.svg", theme::love_color())
        } else {
            ("assets/icons/heart.svg", theme::fg2())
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
    let app_menu = bar.layout.app_menu.then(|| app_menu_button(bar));
    iced::widget::Row::<Element<'static, PlayerBarMessage>>::new()
        .push(lines.boxed())
        .extend(heart)
        .extend(app_menu)
        .push(modes_menu(bar, narrow))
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
    let zeros = |s: &str| -> String {
        s.chars()
            .map(|c| if c.is_ascii_digit() { '0' } else { c })
            .collect()
    };
    let times =
        text_width(&zeros(&format!("-{length}")), face).max(text_width(&zeros(elapsed), face));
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

fn time_label(label: String, width: f32, align: Alignment) -> Element<'static, PlayerBarMessage> {
    container(
        text(label)
            .size(TIME_SIZE)
            .font(theme::ui_font())
            .color(theme::fg2()),
    )
    .width(Length::Fixed(width))
    .align_x(align)
    .boxed()
}

/// A station's seek row: how long it has been listened to, an inert line
/// where a song's track would be, and LIVE where its time left would be.
fn live_row(bar: &PlayerBarViewData) -> Element<'static, PlayerBarMessage> {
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
        .style(|_: &Theme| container::Style {
            background: Some(on_ground(0.20, 0.20).into()),
            border: Border {
                radius: theme::ui_radius_pill_player(),
                ..Default::default()
            },
            ..Default::default()
        });
    row![
        time_label(elapsed, width, Alignment::Start),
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

/// The theme's main text colour at `dark` alpha in dark mode, `light` in
/// light mode: a mark that reads on any of the card's grounds (the theme's
/// own tiers are tuned for its own chrome, not a cover's colour).
fn on_ground(dark: f32, light: f32) -> Color {
    Color {
        a: if theme::is_light_mode() { light } else { dark },
        ..theme::fg0()
    }
}

fn seek_row(bar: &PlayerBarViewData) -> Element<'static, PlayerBarMessage> {
    if bar.is_radio {
        return live_row(bar);
    }
    let position = bar.playback_position;
    let duration = bar.playback_duration;
    let (elapsed, length) = widgets::player_bar::seek_times(position, duration, false);
    let left = duration.saturating_sub(position);
    let remaining = format!("-{}:{:02}", left / 60, left % 60);
    // The times are the card's own labels outside the track, so they line
    // up with the title and the buttons (the seek bar's own caps sit inset
    // in the track).
    let width = time_box_width(&elapsed, &length, false);
    row![
        time_label(elapsed, width, Alignment::Start),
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
        // The unplayed part in the theme's text colour at a fixed share, so it
        // takes the ground's hue (a fixed grey read dirty on a coloured card).
        .unplayed(Some(on_ground(0.38, 0.32)))
        .width(Length::Fill)
        .height(SEEK_ROW),
        time_label(remaining, width, Alignment::End),
    ]
    .spacing(10)
    .align_y(Alignment::Center)
    .height(Length::Fixed(SEEK_ROW))
    .boxed()
}

fn transport_row(
    bar: &PlayerBarViewData,
    compact: bool,
    narrow: bool,
    m: Metrics,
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
                PlayerBarMessage::ToggleRandom,
            ),
            mode_toggle(
                repeat_icon,
                bar.is_repeat_mode || bar.is_repeat_queue_mode,
                PlayerBarMessage::ToggleRepeat,
            ),
        ]
        .spacing(4)
        .align_y(Alignment::Center)
        .boxed()
    };
    let skip_color = theme::fg0();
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
    .spacing(8)
    .align_y(Alignment::Center);
    let volume_icon = fixed_centered(
        svg_icon("assets/icons/volume-2.svg", SMALL_ICON, theme::fg2()).boxed(),
        SMALL_BUTTON,
        SMALL_BUTTON,
    );
    // The wheel over the icon sets the volume as over the slider (1 % a
    // line, finer by pixels), so the compact card keeps it.
    let volume_icon = mouse_area(volume_icon).on_scroll(|delta| {
        PlayerBarMessage::ScrollVolume(match delta {
            iced::mouse::ScrollDelta::Lines { y, .. } => y * 0.01,
            iced::mouse::ScrollDelta::Pixels { y, .. } => y * 0.001,
        })
    });
    let volume: Element<'static, PlayerBarMessage> = if compact {
        volume_icon.boxed()
    } else {
        row![
            volume_icon,
            widgets::volume_slider(bar.volume, PlayerBarMessage::VolumeChanged)
                .on_release(PlayerBarMessage::VolumeCommitted)
                .on_scroll(PlayerBarMessage::ScrollVolume)
                .horizontal(true)
                .length(VOLUME_LENGTH)
                .track_color(on_ground(0.18, 0.14)),
        ]
        .spacing(2)
        .padding(iced::Padding::default().right(BUTTON_INSET))
        .align_y(Alignment::Center)
        .boxed()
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

/// The card, `data.size` big.
pub(crate) fn cover_card(data: CoverCardData<'_>) -> Element<'static, PlayerBarMessage> {
    let compact = data.cover_width < COMPACT_COVER_WIDTH;
    let narrow = data.cover_width < NARROW_COVER_WIDTH;
    let m = Metrics::for_cover(data.cover_width);
    let padding = card_padding(data.cover_width);
    let content = container(
        column![
            song_row(&data, compact, narrow, m),
            container(seek_row(data.bar)).padding([0.0, BUTTON_INSET]),
            transport_row(data.bar, compact, narrow, m),
        ]
        .spacing(m.row_gap),
    )
    .padding([padding, padding - BUTTON_INSET])
    .width(Length::Fixed(data.size.width))
    .height(Length::Fixed(data.size.height));
    let mut layers = ground_layers(data.ground, data.size);
    debug_assert_eq!(layers.len(), GROUND_LAYERS);
    layers.push(content.boxed());
    Stack::with_children(layers)
        .width(Length::Fixed(data.size.width))
        .height(Length::Fixed(data.size.height))
        .boxed()
}

#[cfg(test)]
mod tests {
    use iced::Point;

    use super::*;

    #[test]
    fn the_side_margin_and_the_gutter_follow_the_cover() {
        assert_eq!(card_margin(300.0), 16.0);
        assert_eq!(card_margin(600.0), 24.0);
        assert_eq!(card_margin(1200.0), 32.0);
        assert_eq!(card_gutter(300.0), 16.0);
        assert!((card_gutter(712.0) - 35.6).abs() < 0.01);
        assert_eq!(card_gutter(1200.0), 40.0);
    }

    #[test]
    fn the_card_is_centred_and_never_wider_than_its_cap() {
        let cover = Rectangle::new(Point::new(100.0, 50.0), Size::new(900.0, 900.0));
        let card = card_rect(cover, false);
        assert_eq!(card.width, CARD_MAX_WIDTH);
        assert!((card.center_x() - cover.center_x()).abs() < 0.01);
        assert!((cover.y + cover.height - (card.y + card.height) - 40.0).abs() < 0.01);
        let top = card_rect(cover, true);
        assert!((top.y - (cover.y + 40.0)).abs() < 0.01);
    }

    #[test]
    fn a_narrow_cover_keeps_a_margin_each_side() {
        let cover = Rectangle::new(Point::ORIGIN, Size::new(420.0, 420.0));
        let card = card_rect(cover, false);
        assert!((card.width - (420.0 - 2.0 * card_margin(420.0))).abs() < 0.01);
    }

    #[test]
    fn a_small_cover_takes_the_shorter_card() {
        // 2 x 12 padding + 36 + 20 + 40 + 2 x 6 against 2 x 16 + 42 + 20 + 48
        // + 2 x 8: a third of a 372 px cover, not two fifths.
        assert_eq!(card_size(372.0).height, 132.0);
        assert_eq!(card_size(712.0).height, 158.0);
    }
}
