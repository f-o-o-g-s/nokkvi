//! The drawn month: a Sunday-first line of weekdays over seven columns of days.
//!
//! What a day looks like and sends is the caller's ([`DayCell`]): the
//! smart-playlist rules editor's date picker fills the chosen day, the
//! listening history's calendar shades each by its plays
//! ([`super::month_menu`]).

use iced::{
    Alignment, Color, Element, Length, Size, Widget as _, mouse,
    widget::{Row, column, container, mouse_area, text},
};
use nokkvi_data::utils::calendar::MonthGrid;

use super::hover_overlay::HoverOverlay;
use crate::theme;

/// The measures of a drawn month.
#[derive(Debug, Clone, Copy)]
pub(crate) struct GridSize {
    pub cell: Size,
    /// Between two days, across and down.
    pub gap: f32,
    /// Between the weekdays and the first week.
    pub weekday_gap: f32,
    pub weekday_height: f32,
    pub weekday_text: f32,
    pub day_text: f32,
}

impl GridSize {
    /// The width of the seven columns.
    pub(crate) const fn width(&self) -> f32 {
        7.0 * self.cell.width + 6.0 * self.gap
    }
}

/// One day: how it looks, and what the pointer sends from it.
pub(crate) struct DayCell<Message> {
    pub fill: Option<Color>,
    pub ink: Color,
    pub bold: bool,
    /// The line around it, and how thick it is.
    pub ring: Option<(Color, f32)>,
    pub radius: iced::border::Radius,
    /// The fill is the accent's, which takes the neutral hover wash.
    pub on_accent: bool,
    /// `None` for a day that can't be taken: it doesn't light up either.
    pub press: Option<Message>,
    /// Sent as the pointer comes onto the day, and as it leaves.
    pub hover: Option<(Message, Message)>,
    pub pointer: mouse::Interaction,
}

/// The weekdays and days of `month`, each day as `cell` has it.
pub(crate) fn month_grid<'a, Message: Clone + 'a>(
    month: &MonthGrid,
    size: &GridSize,
    cell: impl Fn(u32) -> DayCell<Message>,
) -> Element<'a, Message> {
    // The letters repeat on purpose.
    let weekdays = ["S", "M", "T", "W", "T", "F", "S"].map(|letter| {
        container(
            text(letter)
                .size(size.weekday_text)
                .font(theme::ui_font())
                .color(theme::fg4()),
        )
        .width(Length::Fixed(size.cell.width))
        .height(Length::Fixed(size.weekday_height))
        .align_x(Alignment::Center)
        .align_y(Alignment::Center)
        .boxed()
    });
    let days = (1..=month.days_in_month).map(|day| day_cell(day, size, cell(day)));
    let mut cells: Vec<_> = (0..month.leading_blanks).map(|_| blank(size)).collect();
    cells.extend(days);
    let mut weeks = Vec::with_capacity(6);
    let mut cells = cells.into_iter().peekable();
    while cells.peek().is_some() {
        let mut week: Vec<_> = cells.by_ref().take(7).collect();
        week.resize_with(7, || blank(size));
        weeks.push(Row::with_children(week).spacing(size.gap).boxed());
    }
    column![
        Row::with_children(weekdays).spacing(size.gap),
        iced::widget::Column::with_children(weeks).spacing(size.gap),
    ]
    .spacing(size.weekday_gap)
    .boxed()
}

/// A place without a day. It is a `mouse_area` like a day is, so that a month
/// that starts on another weekday leaves each place its pointer state: a fresh
/// one hears of a pointer that rests on it as if it had just come.
fn blank<'a, Message: Clone + 'a>(size: &GridSize) -> Element<'a, Message> {
    mouse_area(
        iced::widget::Space::new()
            .width(Length::Fixed(size.cell.width))
            .height(Length::Fixed(size.cell.height)),
    )
    .boxed()
}

fn day_cell<'a, Message: Clone + 'a>(
    day: u32,
    size: &GridSize,
    cell: DayCell<Message>,
) -> Element<'a, Message> {
    let DayCell {
        fill,
        ink,
        bold,
        ring,
        radius,
        on_accent,
        press,
        hover,
        pointer,
    } = cell;
    let font = if bold {
        theme::weighted_ui_font(iced::font::Weight::Bold)
    } else {
        theme::ui_font()
    };
    let (ring_color, ring_width) = ring.unwrap_or((Color::TRANSPARENT, 0.0));
    let face = container(
        text(day.to_string())
            .size(size.day_text)
            .font(font)
            .color(ink),
    )
    .width(Length::Fixed(size.cell.width))
    .height(Length::Fixed(size.cell.height))
    .align_x(Alignment::Center)
    .align_y(Alignment::Center)
    .style(move |_theme| container::Style {
        background: fill.map(Into::into),
        border: iced::Border {
            color: ring_color,
            width: ring_width,
            radius,
        },
        ..Default::default()
    });
    // A day that can't be taken doesn't give under a press either.
    let face = if press.is_some() {
        HoverOverlay::new(face)
            .border_radius(radius)
            .on_accent_surface(on_accent)
            .boxed()
    } else {
        face.boxed()
    };
    let mut area = mouse_area(face).interaction(pointer);
    if let Some(press) = press {
        area = area.on_press(press);
    }
    if let Some((enter, exit)) = hover {
        area = area.on_enter(enter).on_exit(exit);
    }
    area.boxed()
}
