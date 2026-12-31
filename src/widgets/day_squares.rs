//! A square per day of a year, a column per week, the busier the day the more
//! of the accent in it. Under them the months.
//!
//! It takes the width it is given and is as high as seven squares of it, so
//! one drawing serves Your Year's opening and its picture.

use iced::{
    Element, Font, Length, Point, Rectangle, Size, Widget as _,
    advanced::{
        Layout, Renderer as _, Widget, layout::Limits, mouse, renderer, text::Renderer as _,
        widget::Tree,
    },
    alignment,
};
use nokkvi_data::types::stats::{DaySquare, MONTH_NAMES, YearSquares};

use crate::theme;

/// How much of its place a square takes; the rest is the gap.
const FILL: f32 = 0.84;

struct DaySquares<'a> {
    year: &'a YearSquares,
    label: f32,
    ink: iced::Color,
    font: Font,
}

/// The squares of `year`, the months' names `label` high.
pub(crate) fn day_squares<'a, M: 'a>(year: &'a YearSquares, label: f32) -> Element<'a, M> {
    DaySquares {
        year,
        label,
        ink: theme::fg3(),
        font: theme::ui_font(),
    }
    .boxed()
}

/// The height of the squares and the months in `width`.
pub(crate) fn height_in(weeks: u32, width: f32, label: f32) -> f32 {
    pitch_in(weeks, width) * 7.0 + months_height(label)
}

/// From one square to the next.
fn pitch_in(weeks: u32, width: f32) -> f32 {
    width / weeks.max(1) as f32
}

fn months_height(label: f32) -> f32 {
    (label * 1.7).ceil()
}

/// To the half pixel, a whole one of a picture drawn at twice its size, so no
/// edge is blurred.
fn snapped(at: f32) -> f32 {
    (at * 2.0).round() / 2.0
}

/// What `plays` look like where `full` take the whole accent.
fn color_of(plays: Option<u32>, full: u32) -> iced::Color {
    match plays {
        None => theme::blend_toward(theme::bg0_hard(), theme::bg1(), 0.5),
        Some(0) => theme::bg1(),
        Some(plays) => {
            let share = (plays as f32 / full.max(1) as f32).min(1.0);
            theme::blend_toward(theme::bg1(), theme::accent_bright(), 0.18 + 0.82 * share)
        }
    }
}

impl iced::advanced::widget::Meta for DaySquares<'_> {}

impl<M> Widget<M, iced::Theme, iced::Renderer> for DaySquares<'_> {
    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Shrink)
    }

    fn layout(&mut self, tree: &mut Tree, _renderer: &iced::Renderer, limits: &Limits) {
        let width = limits.max.width;
        let height = height_in(self.year.weeks, width, self.label);
        tree.size = limits.resolve(Length::Fill, Length::Shrink, Size::new(width, height));
    }

    fn draw(
        &self,
        _tree: &Tree,
        renderer: &mut iced::Renderer,
        _theme: &iced::Theme,
        _style: &renderer::Style,
        layout: Layout,
        _cursor: mouse::Cursor,
        _viewport: &Rectangle,
    ) {
        let bounds = layout.bounds();
        let pitch = pitch_in(self.year.weeks, bounds.width);
        // Every square the same, whatever is left goes to the gaps.
        let side = ((pitch * FILL * 2.0).floor() / 2.0).max(1.0);
        let corner = if theme::is_rounded_mode() {
            (side * 0.2).min(4.0)
        } else {
            0.0
        };
        for DaySquare {
            week,
            weekday,
            plays,
        } in &self.year.squares
        {
            renderer.fill_quad(
                renderer::Quad {
                    bounds: Rectangle {
                        x: bounds.x + snapped(*week as f32 * pitch),
                        y: bounds.y + snapped(*weekday as f32 * pitch),
                        width: side,
                        height: side,
                    },
                    border: iced::Border {
                        radius: corner.into(),
                        ..iced::Border::default()
                    },
                    ..renderer::Quad::default()
                },
                color_of(*plays, self.year.full),
            );
        }
        for (week, name) in self.year.months.iter().zip(MONTH_NAMES) {
            renderer.fill_text(
                iced::advanced::Text {
                    content: name.to_owned(),
                    bounds: Size::new(pitch * 5.0, months_height(self.label)),
                    size: self.label.into(),
                    line_height: theme::UI_LINE_HEIGHT,
                    font: self.font,
                    align_x: alignment::Horizontal::Left.into(),
                    align_y: alignment::Vertical::Bottom,
                    shaping: iced::advanced::text::Shaping::default(),
                    wrapping: iced::advanced::text::Wrapping::None,
                    ellipsis: iced::advanced::text::Ellipsis::default(),
                    hint_factor: Some(1.0),
                },
                Point::new(
                    bounds.x + snapped(*week as f32 * pitch),
                    bounds.y + bounds.height,
                ),
                self.ink,
                bounds,
            );
        }
    }
}
