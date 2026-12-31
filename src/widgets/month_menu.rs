//! The calendar menu: a month to jump to a day of the listening history.
//!
//! What it holds is `nokkvi_data::types::day_picker`'s; this draws it as the
//! one panel of a [`MenuRows::Month`](super::checkbox_dropdown::MenuRows) menu,
//! which `update/day_picker.rs` works.

use iced::{
    Alignment, Color, Element, Length, Size, Widget as _, mouse,
    widget::{Space, column, container, mouse_area, row, svg, text},
};
use nokkvi_data::{
    types::{
        day_picker::{DayPicker, DayPickerMessage, Month, MonthState, day_text},
        history::Day,
        stats::Period,
    },
    utils::{calendar::MonthGrid, noun::Noun},
};

use super::{
    count_with_commas,
    hover_overlay::HoverOverlay,
    menu_chrome,
    menu_constants::MENU_TEXT_SIZE,
    month_grid::{DayCell, GridSize, month_grid},
};
use crate::{app_message::Message, theme};

const SIZE: GridSize = GridSize {
    cell: Size::new(34.0, 28.0),
    gap: 3.0,
    weekday_gap: 3.0,
    weekday_height: 14.0,
    weekday_text: 10.0,
    day_text: 12.0,
};
const PADDING: f32 = 12.0;
/// The menu's width.
pub(super) const PANEL_W: f32 = SIZE.width() + 2.0 * PADDING;
/// Text size of the month's count and of the foot line.
const NOTE_SIZE: f32 = MENU_TEXT_SIZE - 2.0;
/// An arrow of the title line: its square, and the chevron in it.
const ARROW: f32 = 24.0;
const ARROW_ICON: f32 = 15.0;

/// How far a day's ground goes from the menu's to the accent: with the fewest
/// plays, and on the month's busiest day.
const SHADE_LEAST: f32 = 0.10;
const SHADE_MOST: f32 = 0.72;

/// An open calendar: its state, and what the view it hangs from hears of it.
#[derive(Debug, Clone)]
pub struct DayMenu {
    pub picker: DayPicker,
    /// A day was taken, or both ends of a span; the menu has closed. One day is
    /// both.
    pub on_pick: fn(Day, Day) -> Message,
    /// A month's plays are wanted. Always answer with
    /// `Message::DayPicker(DayPickerMessage::Counted(..))`, at once or later.
    pub on_ask: fn(Month) -> Message,
}

/// Two are the same menu when they show the same.
impl PartialEq for DayMenu {
    fn eq(&self, other: &Self) -> bool {
        self.picker == other.picker
    }
}

/// What the menu shows.
#[derive(Debug, Clone, Copy)]
pub(crate) struct MonthMenu {
    pub month: Month,
    pub plays: MonthState,
    /// The day the list is on.
    pub picked: Option<Day>,
    /// The day the keyboard is on.
    pub cursor: Day,
    /// The day the foot line is about.
    pub named: Day,
    /// Whether there is a month to go back to, and on to.
    pub back: bool,
    pub forward: bool,
    /// Whether there are steps of a year too.
    pub years: bool,
    /// Two days are taken here, not one.
    pub span: Option<SpanMenu>,
}

/// What a calendar that takes a span shows besides.
#[derive(Debug, Clone, Copy)]
pub(crate) struct SpanMenu {
    /// The span to mark.
    marked: Option<(Day, Day)>,
    /// One end is taken, so the marked span is the one a press would take.
    has_start: bool,
    /// The days of the month on show that can be an end, by the first and the
    /// last of them.
    open: (Day, Day),
}

impl MonthMenu {
    pub(crate) fn of(picker: &DayPicker) -> Self {
        Self {
            month: picker.month(),
            plays: picker.plays(),
            picked: picker.picked(),
            cursor: picker.cursor(),
            named: picker.named(),
            back: picker.can_turn(false),
            forward: picker.can_turn(true),
            years: picker.has_years(),
            span: picker.takes_span().then(|| {
                let month = picker.month();
                let mut open = (1..=month.grid().days_in_month)
                    .map(|day| month.day(day))
                    .filter(|day| picker.takes(*day));
                let first = open.next().unwrap_or_else(|| picker.cursor());
                SpanMenu {
                    marked: picker.span(),
                    has_start: picker.span_start().is_some(),
                    open: (first, open.next_back().unwrap_or(first)),
                }
            }),
        }
    }

    /// "December 2026"; "Dec 2026" beside the steps of a year, whose arrows
    /// take the room the month's count needs. The foot line has it in full.
    fn title(&self) -> String {
        let MonthGrid {
            month_name, year, ..
        } = self.month.grid();
        let letters = if self.years { 3 } else { month_name.len() };
        let name: String = month_name.chars().take(letters).collect();
        format!("{name} {year}")
    }

    /// The words beside the month's name.
    fn note(&self) -> String {
        match &self.plays {
            MonthState::Loading => "Loading...".to_owned(),
            MonthState::Failed => "Couldn't load".to_owned(),
            MonthState::Loaded(plays) => plays_text(plays.total()),
        }
    }

    /// The foot line: a day, and its plays once they are known. For a span it
    /// says which end the next press takes, then what that makes.
    fn foot(&self) -> (String, String) {
        if let Some(span) = self.span {
            return match span.marked.filter(|_| span.has_start) {
                Some((from, to)) => {
                    let span = Period::Days { from, to };
                    let days = span.own_days().unwrap_or_default();
                    (span.label(), Noun::new("day", "days").count(days))
                }
                None => {
                    let (from, to) = (self.named, self.named);
                    let day = Period::Days { from, to }.label();
                    (day, "First or last day".to_owned())
                }
            };
        }
        let plays = self.plays.on(self.named.day);
        (
            day_text(self.named),
            plays.map_or_else(String::new, plays_text),
        )
    }
}

fn plays_text(plays: u32) -> String {
    if plays == 0 {
        "No plays".to_owned()
    } else {
        count_with_commas(plays as usize, Noun::PLAY)
    }
}

/// The ground and the ink of a day that is `share` as busy as the busiest.
fn shade(share: f32) -> (Color, Color) {
    shade_of(menu_chrome::fill(), theme::accent(), theme::fg0(), share)
}

/// [`shade`] in the colours handed over.
fn shade_of(menu: Color, accent: Color, ink: Color, share: f32) -> (Color, Color) {
    let factor = SHADE_LEAST + (SHADE_MOST - SHADE_LEAST) * share;
    let ground = theme::blend_toward(menu, accent, factor);
    let reads = theme::contrast_ratio(ink, ground) >= 4.5;
    let ink = if reads {
        ink
    } else {
        theme::legible_text_on(ground)
    };
    (ground, ink)
}

fn day_cell<Message>(
    menu: &MonthMenu,
    day: u32,
    send: fn(DayPickerMessage) -> Message,
) -> DayCell<Message> {
    let date = menu.month.day(day);
    let share = match &menu.plays {
        MonthState::Loaded(plays) if plays.on(day) > 0 => Some(plays.share(day)),
        MonthState::Loaded(_) | MonthState::Loading | MonthState::Failed => None,
    };
    let (fill, ink) = match share.map(shade) {
        Some((ground, ink)) => (Some(ground), ink),
        None => (None, theme::fg4()),
    };
    let marked = menu.span.and_then(|span| span.marked);
    let picked =
        menu.picked == Some(date) || marked.is_some_and(|(from, to)| date == from || date == to);
    let between = marked.is_some_and(|(from, to)| (from..=to).contains(&date));
    let can_press = menu.span.map_or_else(
        || share.is_some(),
        |span| (span.open.0..=span.open.1).contains(&date),
    );
    let ink = if can_press && share.is_none() {
        theme::fg2()
    } else {
        ink
    };
    let ring = if picked {
        let ground = fill.unwrap_or_else(menu_chrome::fill);
        Some((theme::selection_ring_on(ground), 2.0))
    } else if menu.cursor == date {
        Some((theme::fg2(), 1.0))
    } else {
        between.then(|| (theme::accent(), 1.0))
    };
    DayCell {
        fill,
        ink,
        bold: picked,
        ring,
        radius: theme::ui_radius_xs(),
        on_accent: false,
        press: can_press.then(|| send(DayPickerMessage::Pick(date))),
        hover: Some((
            send(DayPickerMessage::Point(date)),
            send(DayPickerMessage::Unpoint(date)),
        )),
        pointer: if can_press {
            mouse::Interaction::Pointer
        } else {
            mouse::Interaction::None
        },
    }
}

/// An arrow of the title line; `press` is `None` at the end of the log.
fn arrow<'a, Message: Clone + 'a>(
    icon: &'static str,
    press: Option<Message>,
) -> Element<'a, Message> {
    let ink = if press.is_some() {
        theme::fg2()
    } else {
        theme::fg4()
    };
    let glyph = crate::embedded_svg::svg_widget(icon)
        .width(Length::Fixed(ARROW_ICON))
        .height(Length::Fixed(ARROW_ICON))
        .opacity(if press.is_some() { 1.0_f32 } else { 0.5 })
        .style(move |_theme, _status| svg::Style { color: Some(ink) });
    let face = container(glyph)
        .width(Length::Fixed(ARROW))
        .height(Length::Fixed(ARROW))
        .align_x(Alignment::Center)
        .align_y(Alignment::Center);
    let Some(press) = press else {
        return face.boxed();
    };
    mouse_area(HoverOverlay::new(face).border_radius(theme::ui_radius_xs()))
        .on_press(press)
        .interaction(mouse::Interaction::Pointer)
        .boxed()
}

/// A line of the menu's small text, cut at its end where it has no room.
fn note<'a>(words: String, ink: Color) -> iced::widget::Text<'a> {
    text(words)
        .size(NOTE_SIZE)
        .font(theme::ui_font())
        .color(ink)
        .wrapping(text::Wrapping::None)
        .ellipsis(text::Ellipsis::End)
}

/// The whole menu.
pub(super) fn panel<'a, Message: Clone + 'a>(
    menu: &MonthMenu,
    send: fn(DayPickerMessage) -> Message,
) -> Element<'a, Message> {
    let grid = menu.month.grid();
    let turn = |icon, on: bool, message| arrow(icon, on.then(|| send(message)));
    let year = |icon, on, forward| {
        if menu.years {
            turn(icon, on, DayPickerMessage::TurnYear { forward })
        } else {
            Space::new().boxed()
        }
    };
    let month = |icon, on, forward| turn(icon, on, DayPickerMessage::Turn { forward });
    let head = row![
        text(menu.title())
            .size(MENU_TEXT_SIZE)
            .font(theme::weighted_ui_font(iced::font::Weight::Bold))
            .color(theme::fg0())
            .wrapping(text::Wrapping::None),
        container(note(menu.note(), theme::fg2()))
            .width(Length::Fill)
            .padding(iced::Padding::ZERO.left(8.0)),
        year("assets/icons/chevrons-left.svg", menu.back, false),
        month("assets/icons/chevron-left.svg", menu.back, false),
        month("assets/icons/chevron-right.svg", menu.forward, true),
        year("assets/icons/chevrons-right.svg", menu.forward, true),
    ]
    .align_y(Alignment::Center);
    let days = month_grid(&grid, &SIZE, |day| day_cell(menu, day, send));
    let (day, plays) = menu.foot();
    let foot = row![
        note(day, theme::fg2()).width(Length::Fill),
        note(plays, theme::fg2()),
    ]
    .spacing(8);
    container(column![head, days, foot].spacing(8))
        .width(Length::Fixed(PANEL_W))
        .padding(PADDING)
        .style(menu_chrome::container_style)
        .boxed()
}

#[cfg(test)]
mod tests {
    use iced::{Point, Rectangle};
    use nokkvi_data::types::day_picker::MonthPlays;

    use super::*;
    use crate::{
        View,
        app_message::OpenMenu,
        test_helpers::{Hand, picture, software_renderer},
        views::header_row::shown::texts,
        widgets::{checkbox_dropdown::HeaderMenu, view_header::IconCell},
    };

    const FIRST: Day = Day::new(2025, 11, 20);
    const LAST: Day = Day::new(2026, 12, 30);
    const DECEMBER: Month = Month::new(2026, 12);

    /// December 2026 with 40 plays on the 18th, the list's day, and 1,002 on
    /// the 3rd; or still on its way.
    fn december(counted: bool) -> DayPicker {
        let mut picker = DayPicker::new(FIRST, LAST, Some(DECEMBER.day(18)));
        let _ = picker.ask();
        if counted {
            let mut plays = MonthPlays::default();
            plays.add(18, 40);
            plays.add(3, 1002);
            let _ = picker.update(DayPickerMessage::Counted(DECEMBER, Some(plays)));
        }
        picker
    }

    fn same(message: DayPickerMessage) -> DayPickerMessage {
        message
    }

    fn drawn(picker: &DayPicker) -> Element<'static, DayPickerMessage> {
        panel(&MonthMenu::of(picker), same)
    }

    #[tokio::test]
    async fn a_press_takes_a_day_with_plays_and_turns_the_month() {
        let renderer = software_renderer().await;
        let mut hand = Hand::new(&renderer, drawn(&december(true)), (300.0, 320.0));
        let presses = |sent: Vec<DayPickerMessage>| -> Vec<_> {
            sent.into_iter()
                .filter(|message| {
                    !matches!(
                        message,
                        DayPickerMessage::Point(_) | DayPickerMessage::Unpoint(_)
                    )
                })
                .collect()
        };
        for day in [3, 18] {
            let sent = presses(hand.click_on(&day.to_string()));
            assert_eq!(sent, [DayPickerMessage::Pick(DECEMBER.day(day))]);
        }
        for empty in ["4", "31"] {
            assert_eq!(presses(hand.click_on(empty)), [], "{empty} has no plays");
        }
        let back = DayPickerMessage::Turn { forward: false };
        let year_back = DayPickerMessage::TurnYear { forward: false };
        let head = presses(hand.across(Some("Dec 2026")));
        assert_eq!(head, [year_back, back], "nothing after the last play's");

        let mut november = december(true);
        let _ = november.update(back);
        let mut hand = Hand::new(&renderer, drawn(&november), (300.0, 320.0));
        let head = presses(hand.across(Some("Nov 2026")));
        let on = DayPickerMessage::Turn { forward: true };
        let year_on = DayPickerMessage::TurnYear { forward: true };
        assert_eq!(head, [year_back, back, on, year_on]);

        // Within one year the months alone are stepped through.
        let mut short = DayPicker::new(Day::new(2026, 1, 1), LAST, None);
        let _ = short.update(back);
        let mut hand = Hand::new(&renderer, drawn(&short), (300.0, 320.0));
        assert_eq!(presses(hand.across(Some("November 2026"))), [back, on]);
    }

    /// Its ends can be days without plays, and the foot line says how far it is.
    #[tokio::test]
    async fn a_span_takes_any_day_of_the_log() {
        let renderer = software_renderer().await;
        let mut picker = DayPicker::for_span(FIRST, LAST, None);
        let _ = picker.ask();
        let none = DayPickerMessage::Counted(DECEMBER, Some(MonthPlays::default()));
        let _ = picker.update(none);
        let mut hand = Hand::new(&renderer, drawn(&picker), (300.0, 320.0));
        let pick = |day| DayPickerMessage::Pick(DECEMBER.day(day));
        assert!(hand.click_on("4").contains(&pick(4)));
        assert!(!hand.click_on("31").contains(&pick(31)), "after the log");
        let foot = |picker: &DayPicker| MonthMenu::of(picker).foot();
        let says = |day: &str, count: &str| (day.to_owned(), count.to_owned());
        let first = says("Dec 30, 2026", "First or last day");
        assert_eq!(foot(&picker), first);
        let _ = picker.update(pick(4));
        assert_eq!(foot(&picker), says("Dec 4, 2026", "1 day"));
        let _ = picker.update(DayPickerMessage::Point(DECEMBER.day(1)));
        assert_eq!(foot(&picker), says("Dec 1 to 4, 2026", "4 days"));
    }

    #[tokio::test]
    async fn the_pointer_says_which_day_it_is_on() {
        let renderer = software_renderer().await;
        let mut hand = Hand::new(&renderer, drawn(&december(true)), (300.0, 320.0));
        let sent = hand.across(Some("18"));
        for day in 13..=19 {
            let point = DayPickerMessage::Point(DECEMBER.day(day));
            assert!(sent.contains(&point), "{day}: {sent:?}");
        }
    }

    #[tokio::test]
    async fn a_month_on_its_way_reads_as_loading_and_not_as_empty() {
        let renderer = software_renderer().await;
        let says = |picker: &DayPicker| {
            let words = texts(drawn(picker), PANEL_W, 400.0, &renderer);
            let words = words.into_iter().map(|(word, _)| word);
            // The days and their weekdays are one or two characters.
            words.filter(|word| word.len() > 2).collect::<Vec<_>>()
        };
        let mut picker = december(false);
        let title = "Dec 2026";
        let day = "Friday, December 18";
        assert_eq!(says(&picker), [title, "Loading...", day]);
        let _ = picker.update(DayPickerMessage::Counted(DECEMBER, None));
        assert_eq!(says(&picker), [title, "Couldn't load", day]);
        let empty = DayPickerMessage::Counted(DECEMBER, Some(MonthPlays::default()));
        let _ = picker.update(empty);
        assert_eq!(says(&picker), [title, "No plays", day, "No plays"]);
        assert_eq!(
            says(&december(true)),
            [title, "1,042 plays", day, "40 plays"]
        );
        let _ = picker.update(DayPickerMessage::Point(DECEMBER.day(3)));
        assert_eq!(says(&picker)[2], "Thursday, December 3");
        assert_eq!(plays_text(1), "1 play");
    }

    /// The colour in a day's corner, inside its ring's reach.
    fn ground(picture: &[u8], size: Size<u32>, at: Point) -> [u8; 3] {
        let pixel = (at.y as u32 * size.width + at.x as u32) as usize * 4;
        [picture[pixel], picture[pixel + 1], picture[pixel + 2]]
    }

    #[tokio::test]
    async fn a_day_is_shaded_by_its_plays() {
        let mut renderer = software_renderer().await;
        let size = Size::new(PANEL_W as u32, 280);
        let mut month = MonthPlays::default();
        for (day, plays) in [(13, 1), (14, 50), (15, 100)] {
            month.add(day, plays);
        }
        let mut picker = DayPicker::new(FIRST, LAST, None);
        let _ = picker.update(DayPickerMessage::Counted(DECEMBER, Some(month)));
        let picture = picture(&mut renderer, drawn(&picker), size);
        // The week of the 13th is the third, and starts at the left edge.
        let top = PADDING + ARROW + 8.0 + SIZE.weekday_height + SIZE.weekday_gap;
        let y = top + 2.0 * (SIZE.cell.height + SIZE.gap) + 5.0;
        let [few, some, most, none] = [0.0, 1.0, 2.0, 3.0].map(|column| {
            let x = PADDING + column * (SIZE.cell.width + SIZE.gap) + 6.0;
            ground(&picture, size, Point::new(x, y))
        });
        let of = |color: Color| color.into_rgba8()[..3].to_vec();
        assert!(few != some && some != most, "{few:?} {some:?} {most:?}");
        assert_eq!(none.to_vec(), of(menu_chrome::fill()));
        assert_eq!(few.to_vec(), of(shade(0.01).0));
        assert_eq!(some.to_vec(), of(shade(0.5).0));
        assert_eq!(most.to_vec(), of(shade(1.0).0));
    }

    /// Every shade carries its number, on every shipped theme.
    #[test]
    fn a_days_number_reads_on_every_shade() {
        for (name, mode, palette) in theme::tests::all_builtin_palettes() {
            for step in 0..=10 {
                let share = step as f32 / 10.0;
                let (ground, ink) = shade_of(palette.bg1, palette.accent, palette.fg0, share);
                let contrast = theme::contrast_ratio(ink, ground);
                assert!(contrast >= 4.5, "{name} {mode} at {share}: {contrast}");
            }
        }
    }

    /// The toolbar's button: its press opens the calendar of its own view, and
    /// the open one hangs from it.
    #[tokio::test]
    async fn the_button_opens_the_calendar_and_a_day_in_it_is_taken() {
        #[derive(Debug, Clone)]
        enum Sent {
            Menu(Option<OpenMenu>),
            Day(DayPickerMessage),
        }
        let renderer = software_renderer().await;
        let menu = || DayMenu {
            picker: december(true),
            on_pick: |_, _| Message::ToggleSettings,
            on_ask: |_| Message::ToggleSettings,
        };
        let button = |open: Option<&OpenMenu>| {
            HeaderMenu::days(
                "assets/icons/calendar.svg",
                "Jump to a Day",
                View::Songs,
                open,
                menu,
                Sent::Menu,
                Sent::Day,
            )
            .button(IconCell::full())
        };
        let mut hand = Hand::new(&renderer, button(None), (400.0, 400.0));
        let sent = hand.click();
        let [Sent::Menu(Some(open @ OpenMenu::Days { view, .. }))] = sent.as_slice() else {
            panic!("{sent:?}");
        };
        assert_eq!(*view, View::Songs);

        let at = |x, y| {
            let press = iced::mouse::Event::ButtonPressed(iced::mouse::Button::Left);
            (press, Point::new(x, y))
        };
        // The window's 5 px inset, then the 3rd's place in the first week.
        let x = 5.0 + PADDING + 4.0 * (SIZE.cell.width + SIZE.gap) + 10.0;
        let head = ARROW + 8.0 + SIZE.weekday_height + SIZE.weekday_gap;
        let OpenMenu::Days { trigger_bounds, .. } = open else {
            panic!("{open:?}");
        };
        let y = trigger_bounds.y + trigger_bounds.height + 4.0 + PADDING + head + 10.0;
        let mut hand = Hand::new(&renderer, button(Some(open)), (400.0, 400.0));
        let sent = hand.gesture(&[at(x, y)]);
        let third = DayPickerMessage::Pick(DECEMBER.day(3));
        assert!(
            matches!(sent.last(), Some(Sent::Day(message)) if *message == third),
            "{sent:?}"
        );
        // Another view's calendar is not this button's.
        let elsewhere = OpenMenu::Days {
            view: View::Albums,
            trigger_bounds: Rectangle::with_size(Size::new(10.0, 10.0)),
            days: Box::new(menu()),
        };
        let mut hand = Hand::new(&renderer, button(Some(&elsewhere)), (400.0, 400.0));
        let sent = hand.gesture(&[at(x, y)]);
        assert!(sent.is_empty(), "{sent:?}");
    }
}
