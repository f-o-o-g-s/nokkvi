//! Your Year: a year's listening, a plate at a time over the whole window.
//!
//! Every plate is laid out on a canvas of at least [`WIDE`] or [`TALL`] and
//! drawn at the scale that brings it to the window ([`Scaled`]), so what fits
//! once fits every window.

mod parts;
pub(crate) mod picture;

use iced::{
    Alignment, ContentFit, Element, Length, Size, Widget as _,
    font::Weight,
    widget::{Row, column, container, image, mouse_area, opaque, row, space, stack, text},
};
use nokkvi_data::{
    types::{
        history::Day,
        stats::{MONTH_NAMES, Ranked, Totals, long_date},
    },
    utils::noun::Noun,
};
use parts::{MonthsGrid, MonthsText, heading, line, wide_line};

use crate::{
    state::{OpenRecap, Plate, RecapCover, RecapWork, Saving},
    theme,
    widgets::{
        chart::{self, BarLabel, Bars, ChartLook, Hands, HourGrid},
        day_squares::day_squares,
        format_count_with_commas,
        hover_overlay::HoverOverlay,
        modal_button::modal_icon_button,
        scaled::Scaled,
    },
};

/// Where a click turns to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlateTurn {
    Back,
    On,
    To(usize),
}

/// What Your Year sends.
#[derive(Debug, Clone)]
pub enum RecapMessage {
    /// Open the recap of a year.
    Open(i32),
    /// The numbers are worked out; `None`: they can't be.
    Worked(RecapWork),
    /// A cover is here, or can't be had.
    Cover {
        /// Which opening asked for it.
        opened: u64,
        large: bool,
        id: String,
        cover: Option<RecapCover>,
    },
    Close,
    /// A plate back or on, by a key.
    Step {
        forward: bool,
    },
    GoTo(usize),
    /// The same by the pointer, which now and then has to wait
    /// (`RecapState::clicks_turn`).
    Click(PlateTurn),
    /// The bar and the hour under the pointer.
    PointAtMonth(Option<usize>),
    PointAtHour(Option<usize>),
    SaveImage,
    /// Where the picture goes; `None`: the dialog was dismissed.
    Chosen(Option<std::path::PathBuf>),
    /// Saved under a name, or why not.
    Saved(Result<String, String>),
}

/// The least canvas of a window that is wider than high.
const WIDE: Size = Size::new(1280.0, 712.0);
/// The least canvas of any other.
const TALL: Size = Size::new(564.0, 1000.0);

/// The bar with the dots and the arrows.
const FOOT: f32 = 32.0;
const HEAD: f32 = 34.0;
/// The most of a wide canvas a cover beside the words takes.
const SIDE_SHARE: f32 = 0.45;

const MONTHS_TEXT: MonthsText = MonthsText {
    size: 13.0,
    gap: 12.0,
};

/// A window's canvas, and the scale it is drawn at.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Canvas {
    size: Size,
    scale: f32,
    /// How many of the screen's pixels one of its own is.
    pixels: f32,
    is_wide: bool,
}

impl Canvas {
    /// `density` is how many of the screen's pixels one of the window's is.
    fn of(window: Size, density: f32) -> Self {
        let window = Size::new(window.width.max(1.0), window.height.max(1.0));
        let is_wide = window.width >= window.height * 1.15;
        let least = if is_wide { WIDE } else { TALL };
        let scale = (window.width / least.width).min(window.height / least.height);
        Self {
            size: Size::new(window.width / scale, window.height / scale),
            scale,
            pixels: scale * density,
            is_wide,
        }
    }

    /// What a plate has beside a cover of width `side`.
    fn room(self, side: f32) -> Room {
        let margins = self.margins();
        Room {
            size: Size::new(
                self.size.width - side - 2.0 * margins.width,
                self.size.height - 2.0 * margins.height - FOOT,
            ),
            pixels: self.pixels,
            is_wide: self.is_wide,
        }
    }

    fn margins(self) -> Size {
        if self.is_wide {
            Size::new(55.0, 40.0)
        } else {
            Size::new(32.0, 32.0)
        }
    }
}

/// The room a plate's own part has, beside its cover and over the dots.
#[derive(Debug, Clone, Copy)]
struct Room {
    size: Size,
    pixels: f32,
    is_wide: bool,
}

/// Your Year over a window of this size, on a screen with `density` pixels to
/// one of the window's.
pub(crate) fn recap_overlay<'a>(
    open: &'a OpenRecap,
    saving: Option<&Saving>,
    window: Size,
    density: f32,
) -> Element<'a, RecapMessage> {
    let canvas = Canvas::of(window, density);
    let plate = open.plate();
    let side = (open.data.side_cover(plate))
        .filter(|_| canvas.is_wide)
        .map(|id| (open.covers.large.get(id), side_width(canvas.size)));
    let margins = canvas.margins();
    let part = part(
        open,
        saving,
        canvas.room(side.as_ref().map_or(0.0, |(_, width)| *width)),
    );
    let words = column![
        container(part).width(Length::Fill).height(Length::Fill),
        foot(open),
    ]
    .padding(iced::Padding::from([margins.height, margins.width]).bottom(margins.height - 8.0))
    .width(Length::Fill)
    .height(Length::Fill);

    // A click beside everything goes a plate back on the left, on elsewhere.
    let turn = |turn, share| {
        mouse_area(
            space()
                .width(Length::FillPortion(share))
                .height(Length::Fill),
        )
        .on_press(RecapMessage::Click(turn))
    };
    let page = stack![
        row![turn(PlateTurn::Back, 1), turn(PlateTurn::On, 3)],
        row![words, side.map(|(cover, width)| side_cover(cover, width))],
    ]
    .width(Length::Fill)
    .height(Length::Fill);

    opaque(
        container(Scaled::new(page.boxed(), canvas.scale))
            .width(Length::Fill)
            .height(Length::Fill)
            .style(theme::container_bg0_hard),
    )
    .boxed()
}

/// The plate on show without its cover and the dots.
fn part<'a>(open: &'a OpenRecap, saving: Option<&Saving>, room: Room) -> Element<'a, RecapMessage> {
    match open.plate() {
        Plate::Opening => opening(open, room),
        Plate::Months => months(open, room),
        Plate::Artists => ranking(open, "The artists of your year", open.data.artists(), room),
        Plate::Songs => ranking(open, "The songs of your year", open.data.songs(), room),
        Plate::When => when(open, room),
        Plate::Picture => save(open, saving, room),
    }
}

/// The width of the cover beside the words: a square of the whole height where
/// that leaves them their room.
fn side_width(canvas: Size) -> f32 {
    canvas.height.min(canvas.width * SIDE_SHARE).floor()
}

fn side_cover<'a>(
    cover: Option<&RecapCover>,
    width: impl Into<Length>,
) -> Element<'a, RecapMessage> {
    let picture = cover.map(|cover| {
        image(cover.whole.clone())
            .content_fit(ContentFit::Cover)
            .width(Length::Fill)
            .height(Length::Fill)
    });
    container(picture)
        .width(width)
        .height(Length::Fill)
        .style(|_| theme::bg1().into())
        .boxed()
}

/// The dots, the arrows and the way out.
fn foot(open: &OpenRecap) -> Element<'_, RecapMessage> {
    let dots = (0..open.plates.len()).map(|at| {
        let is_here = at == open.at;
        let dot = container(space())
            .width(if is_here { 21.0 } else { 7.0 })
            .height(7)
            .style(move |_| container::Style {
                background: Some(if is_here {
                    theme::accent_fill().into()
                } else {
                    theme::bg3().into()
                }),
                border: iced::border::rounded(theme::ui_radius_pill()),
                ..container::Style::default()
            });
        // Larger than it looks, or it is hard to hit.
        mouse_area(container(dot).padding([12, 8]))
            .on_press(RecapMessage::Click(PlateTurn::To(at)))
            .interaction(iced::mouse::Interaction::Pointer)
            .boxed()
    });
    let arrow = |icon, turn| modal_icon_button(icon, 16.0, RecapMessage::Click(turn));
    let close = mouse_area(
        HoverOverlay::new(
            container(line("Esc closes", 13.0, Weight::Normal, theme::fg3())).padding([5, 8]),
        )
        .border_radius(theme::ui_border_radius()),
    )
    .on_press(RecapMessage::Close)
    .interaction(iced::mouse::Interaction::Pointer);
    // Beside the dots, which are as wide on every plate: an arrow stays under the
    // pointer. A click that misses one of them turns nothing.
    let turns = row![
        Row::with_children(dots),
        arrow("assets/icons/chevron-left.svg", PlateTurn::Back),
        arrow("assets/icons/chevron-right.svg", PlateTurn::On),
    ]
    .align_y(Alignment::Center)
    .height(FOOT);
    row![opaque(turns), space().width(Length::Fill), close]
        .align_y(Alignment::Center)
        .height(FOOT)
        .boxed()
}

fn gap<'a>() -> Element<'a, RecapMessage> {
    space().height(Length::Fill).boxed()
}

fn opening(open: &OpenRecap, room: Room) -> Element<'_, RecapMessage> {
    let recap = &open.data.recap;
    let columns = if room.is_wide { 4 } else { 2 };
    let numbers = numbers(&recap.stats.totals);
    let rows = numbers.chunks(columns).map(|numbers| {
        let cells = numbers.iter().map(|(number, label)| {
            column![
                line(number.clone(), 30.0, Weight::Bold, theme::fg0()),
                wide_line(*label, 13.0, Weight::Normal, theme::fg2()),
            ]
            .width(Length::Fill)
            .boxed()
        });
        // An unfinished row keeps the columns of the one above.
        let rest = (numbers.len()..columns).map(|_| space().width(Length::Fill).boxed());
        Row::with_children(cells.chain(rest)).boxed()
    });
    let note =
        (open.data.note.as_deref()).map(|note| line(note, 15.0, Weight::Normal, theme::fg2()));
    // Under the words, where the window has no room beside them.
    let cover = (!room.is_wide)
        .then(|| open.data.side_cover(Plate::Opening))
        .flatten()
        .map(|id| {
            container(side_cover(open.covers.large.get(id), Length::Fill))
                .height(Length::FillPortion(12))
        });
    let has_cover = cover.is_some();
    column![
        heading("Your year in music", 15.0),
        space().height(14),
        parts::year(recap.year, 140.0),
        note,
        gap(),
        iced::widget::Column::with_children(rows).spacing(14),
        gap(),
        day_squares(&open.data.squares, if room.is_wide { 11.0 } else { 10.0 }),
        gap(),
        cover,
        has_cover.then(gap),
    ]
    .boxed()
}

/// The numbers of the opening. One that is nothing is left out: ListenBrainz
/// has no answer for some.
fn numbers(totals: &Totals) -> Vec<(String, &'static str)> {
    let count = |n: u32, noun: Noun| (format_count_with_commas(n), noun.word(n));
    let mut numbers = vec![count(totals.plays, Noun::PLAY)];
    numbers.extend(parts::estimate(totals.seconds));
    for (n, noun) in [
        (totals.songs, Noun::SONG),
        (totals.artists, Noun::ARTIST),
        (totals.albums, Noun::ALBUM),
        (totals.new_artists, Noun::new("new artist", "new artists")),
        (
            totals.longest_run,
            Noun::new("day in a row", "days in a row"),
        ),
    ] {
        if n > 0 {
            numbers.push(count(n, noun));
        }
    }
    if let Some((_, plays)) = totals.busiest {
        numbers.push((format_count_with_commas(plays), "on the busiest day"));
    }
    numbers
}

fn months(open: &OpenRecap, room: Room) -> Element<'_, RecapMessage> {
    let grid = MonthsGrid::fit(
        open.data.months.len(),
        room.size.width,
        room.size.height - HEAD - 8.0,
        MONTHS_TEXT,
    );
    column![
        container(heading("The album of each month", 15.0)).height(HEAD),
        gap(),
        parts::months(
            &open.data.months,
            &open.covers,
            grid,
            MONTHS_TEXT,
            room.pixels
        ),
        gap(),
    ]
    .boxed()
}

/// The most played artists or songs with their covers.
fn ranking<'a>(
    open: &'a OpenRecap,
    title: &str,
    list: &'a [Ranked],
    room: Room,
) -> Element<'a, RecapMessage> {
    let columns = if room.is_wide && list.len() > 5 { 2 } else { 1 };
    // Whole columns, so that a short list doesn't grow giants.
    let rows = list.len().div_ceil(columns).max(5);
    let height = ((room.size.height - HEAD - 4.0) / rows as f32)
        .min(112.0)
        .floor();
    let cover = (height - 14.0).min(76.0);
    let columns = list.chunks(rows).enumerate().map(|(at, part)| {
        let cells = (part.iter().zip(at * rows + 1..)).map(|(ranked, place)| {
            let picture = parts::cover(
                (open.data.cover_id(ranked))
                    .and_then(|id| open.covers.small.get(id))
                    .map(|copies| copies.at(cover * room.pixels)),
                cover,
                theme::ui_radius_sm(),
            );
            let by = (!ranked.by.is_empty())
                .then(|| wide_line(ranked.by.as_str(), 13.0, Weight::Normal, theme::fg2()));
            row![
                container(line(place.to_string(), 16.0, Weight::Normal, theme::fg4())).width(34),
                picture,
                space().width(14),
                column![
                    wide_line(ranked.name.as_str(), 18.0, Weight::Bold, theme::fg0()),
                    by,
                    line(
                        parts::plays(ranked.plays),
                        13.0,
                        Weight::Normal,
                        theme::fg2()
                    ),
                ],
            ]
            .align_y(Alignment::Center)
            .height(height)
            .boxed()
        });
        iced::widget::Column::with_children(cells)
            .width(Length::Fill)
            .boxed()
    });
    column![
        container(heading(title, 15.0)).height(HEAD),
        gap(),
        Row::with_children(columns).spacing(24),
        gap(),
    ]
    .boxed()
}

fn when(open: &OpenRecap, room: Room) -> Element<'_, RecapMessage> {
    const SAID: f32 = 30.0;
    let data = &open.data;
    let charts = room.size.height - HEAD - 2.0 * SAID - 38.0;
    // ListenBrainz's year has no hours: the months take their room.
    let has_hours = data.recap.stats.hours.is_some();
    let look = ChartLook::themed(12.0);
    let bars = chart::bars(
        Bars {
            values: data.month_plays.clone(),
            labels: MONTH_NAMES
                .map(|name| BarLabel {
                    full: name.to_owned(),
                    short: name[..1].to_owned(),
                })
                .into(),
        },
        (charts * if has_hours { 0.45 } else { 0.8 }).floor(),
        look,
        open.month,
        Hands {
            point: Some(RecapMessage::PointAtMonth),
            pointed: open.month,
            ..Hands::default()
        },
    );
    let grid = (data.recap.stats.hours).map(|plays| {
        chart::hour_grid(
            HourGrid { plays },
            (charts * 0.55).floor(),
            look,
            open.hour,
            Hands {
                point: Some(RecapMessage::PointAtHour),
                pointed: open.hour,
                ..Hands::default()
            },
        )
    });
    let said = |words: String| {
        container(wide_line(words, 14.0, Weight::Normal, theme::fg2()))
            .height(SAID)
            .align_y(Alignment::Center)
    };
    column![
        container(heading("When you listened", 15.0)).height(HEAD),
        said(month_said(open)),
        bars,
        gap(),
        has_hours.then(|| said(hour_said(open))),
        grid,
        // Its hours keep off the dots.
        space().height(14),
    ]
    .boxed()
}

/// The largest of `plays` and where it is; the first of several.
fn most(plays: impl Iterator<Item = u32>) -> Option<(usize, u32)> {
    plays
        .enumerate()
        .reduce(|most, next| if next.1 > most.1 { next } else { most })
}

/// The plays of the month under the pointer, or of the one with the most.
fn month_said(open: &OpenRecap) -> String {
    let plays = &open.data.month_plays;
    let pointed = (open.month).and_then(|at| Some((at, *plays.get(at)?)));
    let Some((at, count)) = pointed.or_else(|| most(plays.iter().copied())) else {
        return String::new();
    };
    let month = Day::new(open.data.recap.year, at as u32 + 1, 1);
    let said = long_date(month);
    // "July 1, 2026" without its day.
    let name = said.split(' ').next().unwrap_or(MONTH_NAMES[at % 12]);
    said_of(name, count, pointed.is_some())
}

/// The plays of the hour under the pointer, or of the one with the most.
fn hour_said(open: &OpenRecap) -> String {
    let Some(hours) = &open.data.recap.stats.hours else {
        return String::new();
    };
    let plays: Vec<u32> = hours.iter().flatten().copied().collect();
    let pointed = (open.hour).and_then(|at| Some((at, *plays.get(at)?)));
    let Some((at, count)) = pointed.or_else(|| most(plays.iter().copied())) else {
        return String::new();
    };
    said_of(&crate::state::hour_name(at), count, pointed.is_some())
}

fn said_of(name: &str, count: u32, is_pointed: bool) -> String {
    let plays = parts::plays(count);
    if is_pointed {
        format!("{name}: {plays}")
    } else {
        format!("Most plays: {name}, {plays}")
    }
}

/// The picture as it will be saved, and the button that does.
fn save<'a>(open: &'a OpenRecap, saving: Option<&Saving>, room: Room) -> Element<'a, RecapMessage> {
    let has_covers = open.waits_for.is_empty();
    let label = match saving {
        Some(Saving::Choosing(..)) => "Choosing a place...",
        Some(Saving::Writing) => "Saving...",
        None if has_covers => "Save Image...",
        None => "Loading covers...",
    };
    let is_ready = has_covers && saving.is_none();
    let button = iced::widget::button(
        text(label)
            .size(15)
            .font(theme::weighted_ui_font(Weight::Medium)),
    )
    .padding([9, 20])
    .on_press_maybe(is_ready.then_some(RecapMessage::SaveImage))
    .style(move |_, _| iced::widget::button::Style {
        background: Some(if is_ready {
            theme::accent_fill().into()
        } else {
            theme::bg2().into()
        }),
        text_color: if is_ready {
            theme::on_accent_fill()
        } else {
            theme::fg3()
        },
        border: iced::border::rounded(theme::ui_radius_sm()),
        ..iced::widget::button::Style::default()
    });
    let about = |words| {
        text(words)
            .size(14)
            .font(theme::ui_font())
            .color(theme::fg2())
    };
    let pixels = format!(
        "A PNG, {} by {} pixels.",
        picture::PIXELS.width,
        picture::PIXELS.height
    );
    let words = column![
        heading("Your year as a picture", 15.0),
        space().height(16),
        about(pixels),
        about("It is saved where you choose and sent nowhere.".to_owned()),
        space().height(22),
        button,
    ];
    let preview = |height: f32, width: f32| {
        let scale = (height / picture::PAGE.height).min(width / picture::PAGE.width);
        let page = picture::page(&open.data, &open.covers, scale * room.pixels);
        container(Scaled::new(page, scale))
            .width(picture::PAGE.width * scale)
            .height(picture::PAGE.height * scale)
    };
    // The page has the plate's ground: a line shows where it ends.
    let framed = |preview| {
        container(preview).padding(1).style(|_| container::Style {
            border: iced::Border {
                color: theme::bg3(),
                width: 1.0,
                radius: 0.0.into(),
            },
            ..container::Style::default()
        })
    };
    if room.is_wide {
        row![
            container(words).width(Length::Fill).center_y(Length::Fill),
            framed(preview(room.size.height + 8.0, room.size.width * 0.6)),
        ]
        .spacing(40)
        .boxed()
    } else {
        column![
            words,
            gap(),
            container(framed(preview(room.size.height - 210.0, room.size.width)))
                .center_x(Length::Fill),
            gap(),
        ]
        .boxed()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use nokkvi_data::types::stats::sample;

    use super::*;
    use crate::{
        state::RecapData,
        test_helpers::{Hand, software_renderer},
    };

    fn sample_year() -> OpenRecap {
        OpenRecap::new(RecapData::new(sample::recap(), sample::TODAY, |song| {
            Some(format!("cover {song}"))
        }))
    }

    /// What a click sends, in short.
    fn short(sent: &[RecapMessage]) -> Vec<String> {
        (sent.iter())
            .map(|message| match message {
                RecapMessage::Click(PlateTurn::On) => "on".to_owned(),
                RecapMessage::Click(PlateTurn::Back) => "back".to_owned(),
                RecapMessage::Click(PlateTurn::To(at)) => format!("to {at}"),
                other => format!("{other:?}"),
            })
            .collect()
    }

    /// Each plate has a gap that takes the room its parts leave: one without
    /// any has something cut off.
    #[tokio::test]
    async fn every_plate_fits_every_window() {
        use iced::advanced::{Widget as _, layout::Limits, widget::Tree};

        let renderer = software_renderer().await;
        let mut open = sample_year();
        // Ten in each list, the most there are.
        let data = Arc::make_mut(&mut open.data);
        let stats = &mut data.recap.stats;
        for list in [&mut stats.artists, &mut stats.songs] {
            *list = list.iter().cycle().take(10).cloned().collect();
        }
        let shapes = [
            (1588.0, 712.0),
            (1280.0, 960.0),
            (2600.0, 712.0),
            (800.0, 600.0),
            (1000.0, 1000.0),
            (564.0, 1000.0),
            (564.0, 1500.0),
        ];
        for window in shapes {
            let canvas = Canvas::of(window.into(), 1.0);
            for at in 0..open.plates.len() {
                open.at = at;
                let plate = open.plate();
                if canvas.is_wide && plate == Plate::Picture {
                    // Side by side: nothing stands above another.
                    continue;
                }
                let beside = canvas.is_wide && open.data.side_cover(plate).is_some();
                let room = canvas.room(if beside { side_width(canvas.size) } else { 0.0 });
                let mut part = part(&open, None, room);
                let mut tree = Tree::empty();
                tree.diff(&mut part);
                part.layout(&mut tree, &renderer, &Limits::new(Size::ZERO, room.size));
                let gaps: Vec<f32> = (tree.children.iter())
                    .filter(|child| child.size.width == 0.0)
                    .map(|gap| gap.size.height)
                    .collect();
                assert!(
                    !gaps.is_empty() && gaps.iter().all(|gap| *gap > 0.0),
                    "{plate:?} in {window:?}: {gaps:?}"
                );
            }
        }
    }

    #[tokio::test]
    async fn a_click_on_the_left_goes_back_and_elsewhere_on() {
        let renderer = software_renderer().await;
        let mut open = sample_year();
        open.at = 1;
        let window = (1588.0, 712.0);
        let overlay = recap_overlay(&open, None, window.into(), 1.0);
        let sent = Hand::new(&renderer, overlay, window).across(None);
        assert_eq!(short(&sent), ["back", "on"]);
    }

    /// The row of the bar: a dot for each plate, then the two arrows.
    #[tokio::test]
    async fn the_dots_and_arrows_go_where_they_say() {
        let renderer = software_renderer().await;
        let open = sample_year();
        let window = (1588.0, 712.0);
        let overlay = recap_overlay(&open, None, window.into(), 1.0);
        let sent = short(&Hand::new(&renderer, overlay, window).across(Some("Esc closes")));
        let sent: Vec<&str> = sent.iter().map(String::as_str).collect();
        assert_eq!(
            sent,
            [
                "back", "to 0", "to 1", "to 2", "to 3", "to 4", "to 5", "back", "on", "back", "on",
                "Close", "on"
            ]
        );
    }

    /// With the pointer at rest an arrow goes all the way, whatever cover the
    /// plates have beside them, in a wide window and in a tall one.
    #[tokio::test]
    async fn an_arrow_stays_under_the_pointer_from_plate_to_plate() {
        use iced::{Point, mouse};

        let renderer = software_renderer().await;
        let mut open = sample_year();
        for window in [(1588.0, 712.0), (564.0, 1000.0)] {
            let mut places: Vec<Vec<&str>> = Vec::new();
            let canvas = Canvas::of(window.into(), 1.0);
            let foot = window.1 - (canvas.margins().height - 8.0 + FOOT / 2.0) * canvas.scale;
            for at in 0..open.plates.len() {
                open.at = at;
                let overlay = recap_overlay(&open, None, window.into(), 1.0);
                let mut hand = Hand::new(&renderer, overlay, window);
                let press = mouse::Event::ButtonPressed(mouse::Button::Left);
                // What is past them is the plate's own.
                let kinds = (0..40).map(|step| {
                    let at = Point::new(step as f32 * 8.0, foot);
                    match hand.gesture(&[(press, at)]).first() {
                        Some(RecapMessage::Click(PlateTurn::To(_))) => "dot",
                        Some(RecapMessage::Click(PlateTurn::Back)) => "back",
                        Some(RecapMessage::Click(PlateTurn::On)) => "on",
                        _ => "",
                    }
                });
                places.push(kinds.collect());
            }
            assert!(places[0].contains(&"dot"), "the line of the dots");
            for place in &places {
                assert_eq!(place, &places[0]);
            }
        }
    }

    #[tokio::test]
    async fn the_button_saves_once_the_covers_are_there() {
        let renderer = software_renderer().await;
        let mut open = sample_year();
        open.at = open.plates.len() - 1;
        let window = (1588.0, 712.0);
        let click = |open: &OpenRecap, saving: Option<&Saving>, label: &str| {
            let overlay = recap_overlay(open, saving, window.into(), 1.0);
            short(&Hand::new(&renderer, overlay, window).click_on(label))
        };
        assert_eq!(click(&open, None, "Save Image..."), ["SaveImage"]);
        open.waits_for.insert("a cover".to_owned());
        assert!(!click(&open, None, "Loading covers...").contains(&"SaveImage".to_owned()));
        open.waits_for.clear();
        let choosing = Saving::Choosing(Arc::clone(&open.data), open.covers.clone());
        for (saving, says) in [
            (choosing, "Choosing a place..."),
            (Saving::Writing, "Saving..."),
        ] {
            assert!(!click(&open, Some(&saving), says).contains(&"SaveImage".to_owned()));
        }
    }

    #[test]
    fn a_number_that_is_nothing_is_left_out() {
        let full = Totals {
            plays: 1,
            seconds: 7200,
            songs: 3,
            artists: 4,
            albums: 5,
            new_artists: 6,
            longest_run: 7,
            busiest: Some((Day::new(2026, 3, 4), 8)),
            before: None,
        };
        let said = |totals: &Totals| -> Vec<String> {
            (numbers(totals).into_iter())
                .map(|(number, label)| format!("{number} {label}"))
                .collect()
        };
        assert_eq!(
            said(&full),
            [
                "1 play",
                "~2 estimated hours",
                "3 songs",
                "4 artists",
                "5 albums",
                "6 new artists",
                "7 days in a row",
                "8 on the busiest day"
            ]
        );
        let bare = Totals {
            plays: 31,
            songs: 2,
            ..Totals::default()
        };
        assert_eq!(said(&bare), ["31 plays", "2 songs"]);
    }

    #[test]
    fn the_charts_say_the_most_or_what_the_pointer_is_over() {
        let mut open = sample_year();
        open.data = {
            let mut data = sample_year().data.as_ref().clone();
            data.month_plays = vec![1, 0, 1_204, 9, 0, 0, 0, 0, 0, 0, 0, 0];
            let mut hours = [[0; 24]; 7];
            hours[5][20] = 24;
            hours[0][23] = 1;
            data.recap.stats.hours = Some(hours);
            data.into()
        };
        assert_eq!(month_said(&open), "Most plays: March, 1,204 plays");
        assert_eq!(
            hour_said(&open),
            "Most plays: Fridays from 20:00 to 21:00, 24 plays"
        );
        (open.month, open.hour) = (Some(0), Some(23));
        assert_eq!(month_said(&open), "January: 1 play");
        assert_eq!(hour_said(&open), "Sundays from 23:00 to 24:00: 1 play");
    }
}
