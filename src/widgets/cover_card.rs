//! The Now Playing card: Over the Cover's Card style (ui-bar-over-cover.md).
//!
//! A floating panel inset over the playing cover, holding the song, the seek
//! bar with its times, the transport and the volume. It is built from the
//! player bar's own view data and sends the bar's messages, so every press
//! goes through the bar's handlers. Where it goes and when it shows is the
//! lifted bar's (`update/bar_over_cover.rs`); this file only draws it.
//!
//! Three grounds ([`CardGround`]): the cover under the card, blurred and
//! veiled with the theme's background (Frosted); the cover's main colour,
//! darkened (Tinted); the theme's raised surface (Theme). Text and icons keep
//! the theme's colours on all three: the ground is what keeps them legible.

use iced::{
    Alignment, Border, Color, Element, Length, Point, Rectangle, Shadow, Size, Theme, Vector,
    Widget as _,
    font::Weight,
    widget::{Space, Stack, button, column, container, image, mouse_area, row, text},
};

use super::player_bar::{PlayerBarMessage, PlayerBarViewData, fixed_centered, svg_icon};
use crate::{
    app_message::{ContextMenuId, OpenMenu},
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

const SONG_ROW: f32 = 40.0;
const SEEK_ROW: f32 = 20.0;
const TRANSPORT_ROW: f32 = 48.0;
const ROW_GAP: f32 = 8.0;

const TITLE_SIZE: f32 = 15.5;
/// The seek row's elapsed and remaining times.
const TIME_SIZE: f32 = 11.5;
const SUBTITLE_SIZE: f32 = 13.0;
/// Heart, kebab, shuffle and repeat.
const SMALL_BUTTON: f32 = 28.0;
const SMALL_ICON: f32 = 16.0;
const SKIP_BUTTON: f32 = 36.0;
const SKIP_ICON: f32 = 20.0;
const PLAY_BUTTON: f32 = 48.0;
const PLAY_ICON: f32 = 22.0;
const VOLUME_LENGTH: f32 = 88.0;

/// The card's inset from the cover's edges: 4 % of the cover's width, held
/// between 16 and 32 px.
pub(crate) fn card_margin(cover_width: f32) -> f32 {
    (0.04 * cover_width).clamp(16.0, 32.0)
}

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
    let height =
        2.0 * card_padding(cover_width) + SONG_ROW + SEEK_ROW + TRANSPORT_ROW + 2.0 * ROW_GAP;
    Size::new(width, height)
}

/// Where the card sits on `cover`, shown: centred, [`card_margin`] above the
/// cover's bottom edge, or below its top edge when it hangs from the top.
pub(crate) fn card_rect(cover: Rectangle, from_top: bool) -> Rectangle {
    let size = card_size(cover.width);
    let margin = card_margin(cover.width);
    let y = if from_top {
        cover.y + margin
    } else {
        cover.y + cover.height - margin - size.height
    };
    Rectangle {
        x: cover.x + (cover.width - size.width) / 2.0,
        y,
        width: size.width,
        height: size.height,
    }
}

/// How far the card moves to be out of sight past the cover's edge: its
/// height and its margin.
pub(crate) fn card_travel(cover_width: f32) -> f32 {
    card_size(cover_width).height + card_margin(cover_width)
}

/// The part of a picture `image` pixels big, drawn over `drawn` (window
/// coordinates), that lies under `card`: the Frosted ground's crop.
pub(crate) fn crop_under(card: Rectangle, drawn: Rectangle, image: Size<u32>) -> Rectangle<u32> {
    if drawn.width <= 0.0 || drawn.height <= 0.0 {
        return Rectangle {
            x: 0,
            y: 0,
            width: image.width,
            height: image.height,
        };
    }
    let sx = image.width as f32 / drawn.width;
    let sy = image.height as f32 / drawn.height;
    let clamp_x = |v: f32| v.clamp(0.0, image.width as f32);
    let clamp_y = |v: f32| v.clamp(0.0, image.height as f32);
    let x0 = clamp_x((card.x - drawn.x) * sx);
    let y0 = clamp_y((card.y - drawn.y) * sy);
    let x1 = clamp_x((card.x + card.width - drawn.x) * sx);
    let y1 = clamp_y((card.y + card.height - drawn.y) * sy);
    Rectangle {
        x: x0.round() as u32,
        y: y0.round() as u32,
        width: ((x1 - x0).round() as u32).max(1),
        height: ((y1 - y0).round() as u32).max(1),
    }
}

/// What the card is drawn on.
#[derive(Debug, Clone)]
pub(crate) enum CardGround {
    /// The blurred cover cropped to the card, under `veil`.
    Frosted {
        frost: image::Handle,
        crop: Rectangle<u32>,
        veil: Color,
    },
    /// One colour from the cover.
    Tinted(Color),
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
    /// The width of the cover under it (the compact step).
    pub cover_width: f32,
    /// Where the kebab's menu opens, in window coordinates.
    pub menu_at: Point,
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

/// The card's layers under its content.
fn ground_layers<'a>(ground: CardGround, size: Size) -> Vec<Element<'a, PlayerBarMessage>> {
    match ground {
        CardGround::Frosted { frost, crop, veil } => vec![
            solid_layer(size, theme::bg0_hard(), true),
            image(frost)
                .crop(crop)
                .content_fit(iced::ContentFit::Fill)
                .width(Length::Fixed(size.width))
                .height(Length::Fixed(size.height))
                .border_radius(radius())
                .boxed(),
            solid_layer(size, veil, false),
            rim_layer(size),
        ],
        CardGround::Tinted(color) => vec![solid_layer(size, color, true), rim_layer(size)],
        CardGround::Theme => vec![solid_layer(size, theme::bg1(), true), rim_layer(size)],
    }
}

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
    enabled: bool,
    message: PlayerBarMessage,
) -> Element<'a, PlayerBarMessage> {
    if !enabled {
        let dim = Color {
            a: 0.35,
            ..theme::fg2()
        };
        return fixed_centered(
            svg_icon(icon, SMALL_ICON, dim).boxed(),
            SMALL_BUTTON,
            SMALL_BUTTON,
        );
    }
    let color = if on {
        theme::on_accent_fill()
    } else {
        theme::fg2()
    };
    icon_button(icon, SMALL_BUTTON, SMALL_ICON, color, on, message)
}

/// The play / pause button: the card's one filled button.
fn play_button(bar: &PlayerBarViewData) -> Element<'static, PlayerBarMessage> {
    let (icon, message) = if bar.playback_playing {
        ("assets/icons/pause.svg", PlayerBarMessage::Pause)
    } else {
        ("assets/icons/play.svg", PlayerBarMessage::Play)
    };
    let face = fixed_centered(
        svg_icon(icon, PLAY_ICON, theme::on_accent_fill()).boxed(),
        PLAY_BUTTON,
        PLAY_BUTTON,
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

fn song_row(data: &CoverCardData<'_>, compact: bool) -> Element<'static, PlayerBarMessage> {
    let bar = data.bar;
    let (title, subtitle) = song_lines(bar, compact);
    let lines = column![
        widgets::marquee_text::marquee_text(title)
            .size(TITLE_SIZE)
            .font(theme::weighted_ui_font(Weight::Semibold))
            .color(theme::fg0()),
        widgets::marquee_text::marquee_text(subtitle)
            .size(SUBTITLE_SIZE)
            .color(theme::fg2()),
    ]
    .spacing(2)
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
    let menu = icon_button(
        "assets/icons/ellipsis-vertical.svg",
        SMALL_BUTTON,
        SMALL_ICON,
        theme::fg2(),
        false,
        PlayerBarMessage::SetOpenMenu(Some(OpenMenu::Context {
            id: ContextMenuId::PlayerBar,
            position: data.menu_at,
        })),
    );
    iced::widget::Row::<Element<'static, PlayerBarMessage>>::new()
        .push(lines.boxed())
        .extend(heart)
        .push(menu)
        .spacing(4)
        .align_y(Alignment::Center)
        .height(Length::Fixed(SONG_ROW))
        .boxed()
}

fn seek_row(bar: &PlayerBarViewData) -> Element<'static, PlayerBarMessage> {
    if bar.is_radio {
        let live = container(
            text("LIVE")
                .size(11)
                .font(theme::weighted_ui_font(Weight::Bold))
                .color(theme::on_accent_fill()),
        )
        .padding([1.0, 8.0])
        .style(|_: &Theme| container::Style {
            background: Some(theme::accent_fill().into()),
            border: Border {
                radius: theme::ui_radius_pill_player(),
                ..Default::default()
            },
            ..Default::default()
        });
        return container(live)
            .height(Length::Fixed(SEEK_ROW))
            .center_y(Length::Fixed(SEEK_ROW))
            .boxed();
    }
    let position = bar.playback_position;
    let duration = bar.playback_duration;
    let (elapsed, length) = widgets::player_bar::seek_times(position, duration, false);
    let left = duration.saturating_sub(position);
    let remaining = format!("-{}:{:02}", left / 60, left % 60);
    // Both times sit in boxes as wide as the widest the song can need
    // (every digit a 0), so the bar holds still as the numbers move and
    // stays centred, and the times line up with the title and the
    // buttons (the seek bar's own caps sit inset in the track).
    let face = TextFace::new(TIME_SIZE, theme::ui_font());
    let zeros = |s: &str| -> String {
        s.chars()
            .map(|c| if c.is_ascii_digit() { '0' } else { c })
            .collect()
    };
    let width = text_width(&zeros(&format!("-{length}")), face)
        .max(text_width(&zeros(&elapsed), face))
        .ceil();
    let time = |label: String, align: Alignment| {
        container(
            text(label)
                .size(TIME_SIZE)
                .font(theme::ui_font())
                .color(theme::fg2()),
        )
        .width(Length::Fixed(width))
        .align_x(align)
    };
    row![
        time(elapsed, Alignment::Start),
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
        .width(Length::Fill)
        .height(SEEK_ROW),
        time(remaining, Alignment::End),
    ]
    .spacing(10)
    .align_y(Alignment::Center)
    .height(Length::Fixed(SEEK_ROW))
    .boxed()
}

fn transport_row(bar: &PlayerBarViewData, compact: bool) -> Element<'static, PlayerBarMessage> {
    let queue_modes = !bar.is_radio;
    let repeat_icon = if bar.is_repeat_queue_mode {
        "assets/icons/repeat-2.svg"
    } else {
        "assets/icons/repeat-1.svg"
    };
    let modes = row![
        mode_toggle(
            "assets/icons/shuffle.svg",
            bar.is_random_mode,
            queue_modes,
            PlayerBarMessage::ToggleRandom,
        ),
        mode_toggle(
            repeat_icon,
            bar.is_repeat_mode || bar.is_repeat_queue_mode,
            queue_modes,
            PlayerBarMessage::ToggleRepeat,
        ),
    ]
    .spacing(4)
    .align_y(Alignment::Center);
    let skip_color = theme::fg0();
    let transport = row![
        icon_button(
            "assets/icons/skip-back.svg",
            SKIP_BUTTON,
            SKIP_ICON,
            skip_color,
            false,
            PlayerBarMessage::PrevTrack,
        ),
        play_button(bar),
        icon_button(
            "assets/icons/skip-forward.svg",
            SKIP_BUTTON,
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
                .length(VOLUME_LENGTH),
        ]
        .spacing(2)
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
    .height(Length::Fixed(TRANSPORT_ROW))
    .boxed()
}

/// The card, `data.size` big.
pub(crate) fn cover_card(data: CoverCardData<'_>) -> Element<'static, PlayerBarMessage> {
    let compact = data.cover_width < COMPACT_COVER_WIDTH;
    let padding = card_padding(data.cover_width);
    let content = container(
        column![
            song_row(&data, compact),
            seek_row(data.bar),
            transport_row(data.bar, compact),
        ]
        .spacing(ROW_GAP),
    )
    .padding(padding)
    .width(Length::Fixed(data.size.width))
    .height(Length::Fixed(data.size.height));
    let mut layers = ground_layers(data.ground, data.size);
    layers.push(content.boxed());
    Stack::with_children(layers)
        .width(Length::Fixed(data.size.width))
        .height(Length::Fixed(data.size.height))
        .boxed()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_margin_follows_the_cover_between_16_and_32() {
        assert_eq!(card_margin(300.0), 16.0);
        assert_eq!(card_margin(600.0), 24.0);
        assert_eq!(card_margin(1200.0), 32.0);
    }

    #[test]
    fn the_card_is_centred_and_never_wider_than_its_cap() {
        let cover = Rectangle::new(Point::new(100.0, 50.0), Size::new(900.0, 900.0));
        let card = card_rect(cover, false);
        assert_eq!(card.width, CARD_MAX_WIDTH);
        assert!((card.center_x() - cover.center_x()).abs() < 0.01);
        assert!((cover.y + cover.height - (card.y + card.height) - 32.0).abs() < 0.01);
        let top = card_rect(cover, true);
        assert!((top.y - (cover.y + 32.0)).abs() < 0.01);
    }

    #[test]
    fn a_narrow_cover_keeps_a_margin_each_side() {
        let cover = Rectangle::new(Point::ORIGIN, Size::new(420.0, 420.0));
        let card = card_rect(cover, false);
        assert!((card.width - (420.0 - 2.0 * card_margin(420.0))).abs() < 0.01);
    }

    #[test]
    fn the_crop_maps_the_card_into_the_picture() {
        // A 400 px picture drawn over an 800 px cover at (0, 0).
        let drawn = Rectangle::new(Point::ORIGIN, Size::new(800.0, 800.0));
        let card = Rectangle::new(Point::new(100.0, 600.0), Size::new(600.0, 160.0));
        let crop = crop_under(card, drawn, Size::new(400, 400));
        assert_eq!(
            crop,
            Rectangle {
                x: 50,
                y: 300,
                width: 300,
                height: 80
            }
        );
    }

    #[test]
    fn the_crop_stays_inside_the_picture() {
        // The card reaches past a picture fitted inside its square.
        let drawn = Rectangle::new(Point::new(0.0, 100.0), Size::new(800.0, 600.0));
        let card = Rectangle::new(Point::new(0.0, 650.0), Size::new(800.0, 120.0));
        let crop = crop_under(card, drawn, Size::new(400, 300));
        assert!(crop.y + crop.height <= 300);
        assert!(crop.height >= 1);
    }
}
