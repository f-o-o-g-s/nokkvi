//! The two charts of Stats and Your Year: bars from one base line, and plays
//! by weekday and hour.
//!
//! One hue: the accent for size, the picked bar in full among fainter ones, a
//! ring round the picked hour, text in the text's own inks. A chart takes its numbers, its size and its look
//! ([`ChartLook`]) as plain input and holds no state, so it draws the same on
//! the page, in the recap and off screen. What the pointer is over goes out as
//! a message and comes back as input ([`Hands::point`]).

use iced::{
    Color, Element, Event, Font, Length, Pixels, Point, Rectangle, Size, Widget as _,
    advanced::{
        Layout, Renderer as _, Shell, Text, Widget, layout, mouse,
        renderer::{self, Quad},
        text::{self, Renderer as _},
        widget::Tree,
    },
    alignment,
    border::Radius,
    window,
};

use self::plan::{BarsPlan, DAYS, HOURS, HoursPlan, Labels, grid_values};
use crate::{
    theme,
    widgets::{
        format_count_with_commas,
        text_measure::{TextFace, text_width},
    },
};

mod plan;

const DAY_NAMES: [&str; DAYS] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];

/// The colours, letters and corners a chart is drawn with.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct ChartLook {
    /// A bar, and a cell of the most plays.
    pub mark: Color,
    /// The picked bar.
    pub picked: Color,
    /// A cell without plays; the other bars go toward it while one is picked.
    pub empty: Color,
    pub grid: Color,
    pub ink: Color,
    /// The picked bar's label, and the ring round a picked cell.
    pub picked_ink: Color,
    pub font: Font,
    pub picked_font: Font,
    pub letters: f32,
    /// Of a bar's upper end, and of a cell.
    pub radius: f32,
}

impl ChartLook {
    /// The theme's, for a chart on a list's ground.
    pub(crate) fn themed(letters: f32) -> Self {
        Self {
            mark: theme::accent(),
            picked: stronger(theme::accent(), theme::accent_bright(), theme::bg0()),
            empty: theme::bg1(),
            grid: Color {
                a: 0.14,
                ..theme::fg4()
            },
            ink: theme::fg3(),
            picked_ink: theme::fg0(),
            font: theme::ui_font(),
            picked_font: theme::weighted_ui_font(iced::font::Weight::Bold),
            letters,
            radius: theme::ui_radius_xs().top_left,
        }
    }

    fn line(&self) -> f32 {
        f32::from(theme::UI_LINE_HEIGHT.to_absolute(Pixels(self.letters)))
    }

    fn width_of(&self, words: &str) -> f32 {
        text_width(words, TextFace::new(self.letters, self.font))
    }

    /// A bar beside the picked one. The two accents are nearly alike in some
    /// themes, so it is the others that step back.
    fn rest(&self) -> Color {
        rest(self.mark, self.empty)
    }

    /// The mark under the pointer, where none is picked.
    fn pointed(&self, mark: Color) -> Color {
        pointed(mark, self.picked_ink, self.empty)
    }
}

/// `mark` toward the `ink`, or away from it where it is nearly that already: a
/// grey cover's accent is as light as the text.
fn pointed(mark: Color, ink: Color, empty: Color) -> Color {
    let nearer = mix(mark, ink, 0.3);
    if theme::contrast_ratio(nearer, mark) >= 1.2 {
        nearer
    } else {
        mix(mark, empty, 0.3)
    }
}

/// Of the two accents the one further from the `ground`: the bright one is the
/// fainter on some light grounds.
fn stronger(accent: Color, bright: Color, ground: Color) -> Color {
    let stands_out = |color| theme::contrast_ratio(color, ground);
    if stands_out(accent) > stands_out(bright) {
        accent
    } else {
        bright
    }
}

fn rest(mark: Color, empty: Color) -> Color {
    mix(mark, empty, 0.6)
}

/// What stands under a bar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct BarLabel {
    pub full: String,
    /// Where the full ones don't fit side by side.
    pub short: String,
}

/// Bars side by side from one base line.
#[derive(Debug, Clone)]
pub(crate) struct Bars {
    pub values: Vec<u32>,
    /// One for each.
    pub labels: Vec<BarLabel>,
}

/// Plays by weekday (Sunday first) and hour of the day.
#[derive(Debug, Clone, Copy)]
pub(crate) struct HourGrid {
    pub plays: [[u32; HOURS]; DAYS],
}

/// What a chart answers to the pointer. The default is a picture.
#[derive(Debug)]
pub(crate) struct Hands<M> {
    pub press: Option<fn(usize) -> M>,
    /// Sent when the pointer comes over another mark than `pointed`.
    pub point: Option<fn(Option<usize>) -> M>,
    pub pointed: Option<usize>,
}

impl<M> Default for Hands<M> {
    fn default() -> Self {
        Self {
            press: None,
            point: None,
            pointed: None,
        }
    }
}

/// As wide as its place. While a bar is `picked` the others are fainter.
pub(crate) fn bars<'a, M: 'a>(
    bars: Bars,
    height: f32,
    look: ChartLook,
    picked: Option<usize>,
    hands: Hands<M>,
) -> Element<'a, M> {
    Chart {
        kind: Kind::Bars(bars),
        height,
        look,
        picked,
        hands,
    }
    .boxed()
}

/// Cells are numbered day by day: `weekday * 24 + hour`.
pub(crate) fn hour_grid<'a, M: 'a>(
    grid: HourGrid,
    height: f32,
    look: ChartLook,
    picked: Option<usize>,
    hands: Hands<M>,
) -> Element<'a, M> {
    Chart {
        kind: Kind::Hours(Box::new(grid)),
        height,
        look,
        picked,
        hands,
    }
    .boxed()
}

enum Kind {
    Bars(Bars),
    Hours(Box<HourGrid>),
}

enum Plan {
    Bars(BarsPlan),
    Hours(HoursPlan),
}

struct Chart<M> {
    kind: Kind,
    height: f32,
    look: ChartLook,
    picked: Option<usize>,
    hands: Hands<M>,
}

impl<M> Chart<M> {
    fn plan(&self, room: Size) -> Plan {
        let look = &self.look;
        match &self.kind {
            Kind::Bars(bars) => {
                let most = bars.values.iter().copied().max().unwrap_or(0);
                let numbers = (grid_values(most).into_iter())
                    .map(|value| look.width_of(&format_count_with_commas(value)))
                    .fold(0.0, f32::max);
                Plan::Bars(BarsPlan::new(room, &bars.values, numbers, look.line()))
            }
            Kind::Hours(_) => {
                let days = DAY_NAMES.map(|day| look.width_of(day));
                let widest = days.into_iter().fold(0.0, f32::max);
                Plan::Hours(HoursPlan::new(room, widest, look.line()))
            }
        }
    }

    /// The mark under the pointer.
    fn under(&self, layout: Layout, cursor: mouse::Cursor, viewport: &Rectangle) -> Option<usize> {
        let bounds = layout.bounds();
        let at = cursor.position_over(bounds.intersection(viewport)?)?;
        let at = Point::new(at.x - bounds.x, at.y - bounds.y);
        match self.plan(bounds.size()) {
            Plan::Bars(plan) => plan.at(at),
            Plan::Hours(plan) => plan.at(at),
        }
    }

    fn mark(&self, index: usize) -> Color {
        let look = &self.look;
        let is_pointed = self.hands.pointed == Some(index);
        match self.picked {
            Some(picked) if picked == index => look.picked,
            Some(_) if is_pointed => mix(look.rest(), look.mark, 0.6),
            Some(_) => look.rest(),
            None if is_pointed => look.pointed(look.mark),
            None => look.mark,
        }
    }
}

/// `share` of the way from one colour to another.
fn mix(from: Color, to: Color, share: f32) -> Color {
    let of = |from: f32, to: f32| from + (to - from) * share;
    Color {
        r: of(from.r, to.r),
        g: of(from.g, to.g),
        b: of(from.b, to.b),
        a: of(from.a, to.a),
    }
}

/// What a chart draws with, moved to its place.
struct Pen<'r> {
    renderer: &'r mut iced::Renderer,
    look: ChartLook,
    place: Rectangle,
    clip: Rectangle,
}

impl Pen<'_> {
    fn fill(&mut self, shape: Rectangle, radius: Radius, color: Color) {
        self.fill_ringed(shape, radius, color, 0.0);
    }

    /// With a line `ring` px wide round it in the text's strong ink.
    fn fill_ringed(&mut self, shape: Rectangle, radius: Radius, color: Color, ring: f32) {
        self.renderer.fill_quad(
            Quad {
                bounds: Rectangle {
                    x: self.place.x + shape.x,
                    y: self.place.y + shape.y,
                    ..shape
                },
                border: iced::Border {
                    color: self.look.picked_ink,
                    width: ring,
                    radius,
                },
                shadow: iced::Shadow::default(),
                snap: true,
            },
            color,
        );
    }

    /// One line of text, its left end and its middle at `x` and `y`.
    fn write(&mut self, words: String, x: f32, y: f32, font: Font, color: Color) {
        let line = self.look.line();
        self.renderer.fill_text(
            Text {
                content: words,
                bounds: Size::new(f32::INFINITY, line),
                size: Pixels(self.look.letters),
                line_height: theme::UI_LINE_HEIGHT,
                font,
                align_x: text::Alignment::Left,
                align_y: alignment::Vertical::Top,
                shaping: text::Shaping::default(),
                wrapping: text::Wrapping::None,
                ellipsis: text::Ellipsis::None,
                hint_factor: self.renderer.hint_factor(),
            },
            Point::new(
                (self.place.x + x).round(),
                (self.place.y + y - line / 2.0).round(),
            ),
            color,
            self.clip,
        );
    }

    fn bars(
        &mut self,
        chart: &Bars,
        plan: &BarsPlan,
        picked: Option<usize>,
        mark: impl Fn(usize) -> Color,
    ) {
        let look = self.look;
        let most = chart.values.iter().copied().max().unwrap_or(0);
        for value in grid_values(most) {
            let y = plan.y_of(value).round();
            let line = Rectangle {
                y,
                height: 1.0,
                ..plan.plot
            };
            self.fill(line, Radius::default(), look.grid);
            let words = format_count_with_commas(value);
            let x = plan.plot.x - 10.0 - look.width_of(&words);
            self.write(words, x, y, look.font, look.ink);
        }
        for (index, value) in chart.values.iter().enumerate() {
            if let Some(bar) = plan.bar(index, *value) {
                let round = look.radius.min(bar.width / 2.0).min(bar.height);
                let radius = Radius::default().top(round);
                self.fill(bar, radius, mark(index));
            }
        }
        let widest = |of: fn(&BarLabel) -> &String| {
            (chart.labels.iter())
                .map(|label| look.width_of(of(label)))
                .fold(0.0, f32::max)
        };
        let fit = Labels::fitting(
            plan.slot(),
            widest(|label| &label.full),
            widest(|label| &label.short),
        );
        let foot = plan.plot.y + plan.plot.height + look.line() * 0.85;
        for (index, label) in chart.labels.iter().enumerate() {
            if !fit.shows(index, picked) {
                continue;
            }
            let words = if fit == Labels::Full {
                &label.full
            } else {
                &label.short
            };
            let (font, ink) = if picked == Some(index) {
                (look.picked_font, look.picked_ink)
            } else {
                (look.font, look.ink)
            };
            let width = text_width(words, TextFace::new(look.letters, font));
            let x = plan.middle(index) - width / 2.0;
            self.write(words.clone(), x, foot, font, ink);
        }
    }

    fn hours(
        &mut self,
        grid: &HourGrid,
        plan: &HoursPlan,
        picked: Option<usize>,
        pointed: Option<usize>,
    ) {
        let look = self.look;
        let most = grid.plays.iter().flatten().copied().max().unwrap_or(0);
        for (index, plays) in grid.plays.iter().flatten().enumerate() {
            let share = *plays as f32 / most.max(1) as f32;
            let size = if *plays == 0 {
                look.empty
            } else {
                // One play is told from none.
                mix(look.empty, look.mark, 0.12 + 0.88 * share)
            };
            let is_picked = picked == Some(index);
            let color = if pointed == Some(index) && !is_picked {
                look.pointed(size)
            } else {
                size
            };
            let cell = plan.cell(index);
            let round = look.radius.min(cell.width / 4.0).min(cell.height / 4.0);
            // Its colour is its number, so a picked one keeps it.
            let ring = if is_picked { 2.0 } else { 0.0 };
            self.fill_ringed(cell, round.into(), color, ring);
        }
        for (day, name) in DAY_NAMES.into_iter().enumerate() {
            let y = plan.cell(day * HOURS).center_y();
            self.write(name.to_owned(), 10.0, y, look.font, look.ink);
        }
        let label = |hour: usize| format!("{hour:02}:00");
        let y = plan.cells.y + plan.cells.height + look.line() * 0.7;
        for hour in (0..HOURS).step_by(plan.hours_apart(look.width_of("00:00"))) {
            self.write(label(hour), plan.cell(hour).x, y, look.font, look.ink);
        }
    }
}

impl<M> iced::advanced::widget::Meta for Chart<M> {}

impl<M> Widget<M, iced::Theme, iced::Renderer> for Chart<M> {
    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fixed(self.height))
    }

    fn layout(&mut self, tree: &mut Tree, _renderer: &iced::Renderer, limits: &layout::Limits) {
        tree.size = limits.resolve(Length::Fill, Length::Fixed(self.height), Size::ZERO);
    }

    fn update(
        &mut self,
        _tree: &mut Tree,
        event: &Event,
        layout: Layout,
        cursor: mouse::Cursor,
        _renderer: &iced::Renderer,
        shell: &mut Shell<'_, M>,
        viewport: &Rectangle,
    ) {
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                if let Some(press) = self.hands.press
                    && let Some(mark) = self.under(layout, cursor, viewport)
                {
                    shell.publish(press(mark));
                    shell.capture_event();
                }
            }
            // A frame too: a scroll takes the chart away under a pointer at
            // rest.
            Event::Mouse(mouse::Event::CursorMoved { .. } | mouse::Event::CursorLeft)
            | Event::Window(window::Event::RedrawRequested(_)) => {
                if let Some(point) = self.hands.point {
                    let over = self.under(layout, cursor, viewport);
                    if over != self.hands.pointed {
                        shell.publish(point(over));
                    }
                }
            }
            _ => {}
        }
    }

    fn mouse_interaction(
        &self,
        _tree: &Tree,
        layout: Layout,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        _renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        if self.hands.press.is_some() && self.under(layout, cursor, viewport).is_some() {
            mouse::Interaction::Pointer
        } else {
            mouse::Interaction::None
        }
    }

    fn draw(
        &self,
        _tree: &Tree,
        renderer: &mut iced::Renderer,
        _theme: &iced::Theme,
        _style: &renderer::Style,
        layout: Layout,
        _cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let place = layout.bounds();
        let Some(clip) = place.intersection(viewport) else {
            return;
        };
        let mut pen = Pen {
            renderer,
            look: self.look,
            place,
            clip,
        };
        match (&self.kind, self.plan(place.size())) {
            (Kind::Bars(bars), Plan::Bars(plan)) => {
                pen.bars(bars, &plan, self.picked, |index| self.mark(index));
            }
            (Kind::Hours(grid), Plan::Hours(plan)) => {
                pen.hours(grid, &plan, self.picked, self.hands.pointed);
            }
            // A plan is always of its own kind.
            (Kind::Bars(_), Plan::Hours(_)) | (Kind::Hours(_), Plan::Bars(_)) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_helpers::{Hand, picture, software_renderer};

    const HEIGHT: f32 = 150.0;

    fn look() -> ChartLook {
        ChartLook {
            mark: Color::from_rgb8(200, 0, 0),
            picked: Color::from_rgb8(0, 200, 0),
            empty: Color::from_rgb8(0, 0, 40),
            grid: Color::from_rgb8(60, 60, 60),
            ink: Color::from_rgb8(0, 0, 200),
            picked_ink: Color::from_rgb8(0, 200, 200),
            ..ChartLook::themed(12.0)
        }
    }

    fn months() -> Bars {
        Bars {
            values: (1..=12).map(|month| month * 10).collect(),
            labels: (1..=12)
                .map(|month| BarLabel {
                    full: format!("M{month}"),
                    short: "M".to_owned(),
                })
                .collect(),
        }
    }

    /// How many pixels of the picture are `color`.
    fn count(picture: &[u8], color: Color) -> usize {
        let [r, g, b, _] = color.into_rgba8();
        let (pixels, _) = picture.as_chunks::<4>();
        (pixels.iter())
            .filter(|pixel| pixel[..3] == [r, g, b])
            .count()
    }

    #[tokio::test]
    async fn a_press_says_which_bar_and_a_picture_says_nothing() {
        let renderer = software_renderer().await;
        let hands = Hands {
            press: Some(|bar| bar),
            ..Hands::default()
        };
        let chart = bars(months(), HEIGHT, look(), None, hands);
        let sent = Hand::new(&renderer, chart, (600.0, HEIGHT)).across(None);
        assert_eq!(sent, (0..12).collect::<Vec<_>>());

        let still: Element<'_, usize> = bars(months(), HEIGHT, look(), None, Hands::default());
        let sent = Hand::new(&renderer, still, (600.0, HEIGHT)).across(None);
        assert_eq!(sent, [0; 0]);
    }

    #[tokio::test]
    async fn a_press_on_the_hours_says_day_and_hour() {
        let renderer = software_renderer().await;
        let hands = Hands {
            press: Some(|cell| cell),
            ..Hands::default()
        };
        let grid = HourGrid {
            plays: [[1; HOURS]; DAYS],
        };
        let chart = hour_grid(grid, HEIGHT, look(), None, hands);
        let mut hand = Hand::new(&renderer, chart, (600.0, HEIGHT));
        let across = hand.across(None);
        assert_eq!(across.len(), HOURS);
        assert!(across.iter().all(|cell| cell / HOURS == across[0] / HOURS));
        let down = hand.down(None);
        let days: Vec<_> = down.iter().map(|cell| cell / HOURS).collect();
        assert_eq!(days, [0, 1, 2, 3, 4, 5, 6]);
    }

    /// The page scrolls and the pointer rests: the next frame tells.
    #[tokio::test]
    async fn a_chart_that_moves_away_lets_go_of_its_bar() {
        let renderer = software_renderer().await;
        for (y, told) in [(HEIGHT + 60.0, vec![None]), (60.0, vec![])] {
            let hands = Hands {
                press: None,
                point: Some(|over| over),
                pointed: Some(11),
            };
            let mut chart = bars(months(), HEIGHT, look(), None, hands);
            let room = Size::new(600.0, HEIGHT);
            let mut tree = crate::test_helpers::mount(&renderer, &mut chart, room);
            let laid_out = Layout::new(tree.size);
            let frame = Event::Window(window::Event::RedrawRequested(std::time::Instant::now()));
            let cursor = mouse::Cursor::Available(Point::new(580.0, y));
            let sent = crate::test_helpers::answer(|shell| {
                let whole = Rectangle::with_size(room);
                chart.update(
                    &mut tree, &frame, laid_out, cursor, &renderer, shell, &whole,
                );
            });
            assert_eq!(sent.sent, told);
        }
    }

    /// The pointer over the bar it is known to be over sends nothing more: a
    /// message a move would redraw the window for as long as it moves.
    #[tokio::test]
    async fn the_pointer_is_told_once_per_bar_and_once_as_it_leaves() {
        let renderer = software_renderer().await;
        let moves = |pointed: Option<usize>, at: Point| {
            let hands = Hands {
                press: None,
                point: Some(|over| over),
                pointed,
            };
            let chart = bars(months(), HEIGHT, look(), None, hands);
            let event = mouse::Event::CursorMoved { position: at };
            Hand::new(&renderer, chart, (600.0, HEIGHT)).gesture(&[(event, at)])
        };
        let (last, gutter) = (Point::new(580.0, 60.0), Point::new(2.0, 60.0));
        assert_eq!(moves(None, last), [Some(11)]);
        assert_eq!(moves(Some(11), last), []);
        assert_eq!(moves(Some(11), gutter), [None]);
        assert_eq!(moves(None, gutter), []);
    }

    #[tokio::test]
    async fn the_picked_bar_stands_in_full_among_fainter_ones() {
        let mut renderer = software_renderer().await;
        let mut drawn = |picked| {
            let chart: Element<'_, ()> = bars(months(), HEIGHT, look(), picked, Hands::default());
            picture(&mut renderer, chart, Size::new(600, 150))
        };
        let (none, last) = (drawn(None), drawn(Some(11)));
        assert_eq!(count(&none, look().picked), 0);
        let bright = count(&last, look().picked);
        assert!(bright > 500, "{bright}");
        // The first is a twelfth as high.
        let first = count(&drawn(Some(0)), look().picked);
        assert!(first > 0 && first * 8 < bright, "{first} of {bright}");
        // The others are all fainter, and there still.
        assert_eq!(count(&last, look().mark), 0);
        let (full, faint) = (count(&none, look().mark), count(&last, look().rest()));
        assert!(
            (full - faint).abs_diff(bright) < 20,
            "{full}, {faint}, {bright}"
        );
    }

    /// In some themes the two accents are nearly alike, and on light grounds
    /// the bright one can be the fainter.
    #[test]
    fn the_picked_bar_stands_out_in_every_theme() {
        for (name, mode, palette) in crate::theme::tests::all_builtin_palettes() {
            let picked = stronger(palette.accent, palette.accent_bright, palette.bg0);
            let rest = rest(palette.accent, palette.bg1);
            let apart = theme::contrast_ratio(picked, rest);
            assert!(apart >= 1.5, "{name} {mode}: {apart:.2}");
            let there = theme::contrast_ratio(rest, palette.bg0);
            assert!(there >= 1.25, "{name} {mode}: {there:.2} on the ground");
        }
    }

    /// The one under the pointer too, also where a grey cover gives the accent.
    #[test]
    fn the_bar_under_the_pointer_stands_out_in_every_theme() {
        for (name, mode, palette) in crate::theme::tests::all_builtin_palettes() {
            let grey = |of: Color| Color::from_rgb(of.g, of.g, of.g);
            let accents = [palette.accent, grey(palette.fg2), grey(palette.fg0)];
            for accent in accents {
                let pointed = pointed(accent, palette.fg0, palette.bg1);
                let apart = theme::contrast_ratio(pointed, accent);
                assert!(apart >= 1.2, "{name} {mode} {accent:?}: {apart:.2}");
            }
        }
    }

    #[tokio::test]
    async fn a_picked_hour_keeps_its_colour_inside_a_ring() {
        let mut renderer = software_renderer().await;
        let mut plays = [[0; HOURS]; DAYS];
        plays[2][5] = 9;
        let mut drawn = |picked| {
            let grid: Element<'_, ()> =
                hour_grid(HourGrid { plays }, HEIGHT, look(), picked, Hands::default());
            let drawn = picture(&mut renderer, grid, Size::new(600, 150));
            (count(&drawn, look().mark), count(&drawn, look().picked_ink))
        };
        let (none, picked) = (drawn(None), drawn(Some(2 * HOURS + 5)));
        assert_eq!(none.1, 0);
        assert!(
            picked.0 > none.0 / 4 && picked.0 < none.0,
            "{none:?} {picked:?}"
        );
        assert!(picked.1 > 20, "{picked:?}");
    }

    #[tokio::test]
    async fn hours_without_plays_show_no_accent_and_a_chart_without_any_draws() {
        let mut renderer = software_renderer().await;
        let mut plays = [[0; HOURS]; DAYS];
        plays[2][5] = 9;
        let grid: Element<'_, ()> =
            hour_grid(HourGrid { plays }, HEIGHT, look(), None, Hands::default());
        let one = picture(&mut renderer, grid, Size::new(600, 150));
        let full = count(&one, look().mark);
        assert!((50..600).contains(&full), "{full}");
        assert!(count(&one, look().empty) > full * 100);

        let nothing = Bars {
            values: Vec::new(),
            labels: Vec::new(),
        };
        let chart: Element<'_, ()> = bars(nothing, HEIGHT, look(), None, Hands::default());
        let empty = picture(&mut renderer, chart, Size::new(600, 150));
        assert_eq!(count(&empty, look().mark), 0);
    }
}
