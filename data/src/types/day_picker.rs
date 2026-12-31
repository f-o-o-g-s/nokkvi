//! Jumping to a day of the listening history: which month is on show, where
//! the keyboard is in it, and how many plays its days have. Pure state; the
//! menu that draws it is the UI crate's `widgets/month_menu.rs`.
//!
//! The plays of a month are asked for one month at a time
//! ([`DayPickerAction::Ask`]), because one source has to fetch them: until the
//! answer is in, the month is loading, which is something else than empty. One
//! ask is out at a time, so paging through ten months asks for the one it
//! started on and the one it ended on, and whoever counts can let a month go
//! that was only passed ([`DayPickerMessage::Passed`]). An ask can also wait for
//! the end of a load ([`DayPickerMessage::Grown`]).

use std::collections::BTreeMap;

use crate::{
    types::history::Day,
    utils::calendar::{self, MonthGrid},
};

const WEEKDAYS: [&str; 7] = [
    "Sunday",
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
];

/// A calendar month.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Month {
    pub year: i32,
    pub month: u32,
}

impl Month {
    pub const fn new(year: i32, month: u32) -> Self {
        Self { year, month }
    }

    /// The month `day` is in.
    pub const fn of(day: Day) -> Self {
        Self::new(day.year, day.month)
    }

    /// This month's `day`th.
    pub const fn day(self, day: u32) -> Day {
        Day::new(self.year, self.month, day)
    }

    /// What drawing it takes.
    pub fn grid(self) -> MonthGrid {
        calendar::month_grid(self.year, self.month)
    }

    pub(crate) fn stepped(self, forward: bool) -> Self {
        let (year, month) = calendar::shift_month(self.year, self.month, forward);
        Self::new(year, month)
    }

    /// The same month of the next year, or of the one before.
    fn year_stepped(self, forward: bool) -> Self {
        let years = if forward { 1 } else { -1 };
        Self::new(self.year + years, self.month)
    }
}

/// How many plays each day of one month has.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MonthPlays([u32; 31]);

impl MonthPlays {
    /// Counts the plays of `month` among `days`, one entry per play; those of
    /// other months are left out.
    pub fn count(month: Month, days: impl IntoIterator<Item = Day>) -> Self {
        let mut plays = Self::default();
        for day in days.into_iter().filter(|day| Month::of(*day) == month) {
            plays.add(day.day, 1);
        }
        plays
    }

    /// `more` plays on the month's `day`th.
    pub fn add(&mut self, day: u32, more: u32) {
        if let Some(plays) = self.0.get_mut(day.wrapping_sub(1) as usize) {
            *plays = plays.saturating_add(more);
        }
    }

    /// The plays on the month's `day`th.
    pub fn on(&self, day: u32) -> u32 {
        let index = day.wrapping_sub(1) as usize;
        self.0.get(index).copied().unwrap_or_default()
    }

    /// The whole month's plays.
    pub fn total(&self) -> u32 {
        self.0.iter().fold(0, |sum, day| sum.saturating_add(*day))
    }

    /// How the `day`th compares with the month's busiest day: 0 without a
    /// play, 1 on the busiest.
    pub fn share(&self, day: u32) -> f32 {
        let busiest = self.0.iter().copied().max().unwrap_or_default();
        if busiest == 0 {
            0.0
        } else {
            self.on(day) as f32 / busiest as f32
        }
    }
}

/// What is known of a month's plays.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MonthState {
    /// On their way.
    Loading,
    /// The last ask failed. Coming back to the month asks again.
    Failed,
    Loaded(MonthPlays),
}

impl MonthState {
    /// The plays on the month's `day`th; `None` while nobody knows.
    pub fn on(&self, day: u32) -> Option<u32> {
        match self {
            Self::Loaded(plays) => Some(plays.on(day)),
            Self::Loading | Self::Failed => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DayPickerMessage {
    /// Move the cursor by this many days (a week is seven).
    Move(i64),
    /// Show the next month, or the one before.
    Turn { forward: bool },
    /// Show the same month of the next year, or of the one before; the last or
    /// the first month with plays where that lies past it.
    TurnYear { forward: bool },
    /// Take the day the cursor is on.
    PickCursor,
    /// Take this day.
    Pick(Day),
    /// The pointer came onto this day.
    Point(Day),
    /// The pointer left this day.
    Unpoint(Day),
    /// This month was asked for and left before anybody counted it: whichever
    /// is on show by now is asked for in its place.
    Passed(Month),
    /// The plays of a month, asked for or not; `None` where they could not be
    /// had. Every [`DayPickerAction::Ask`] has to get one, or a `Passed`, or a
    /// `Grown`, or no other month is asked for.
    Counted(Month, Option<MonthPlays>),
    /// There are more plays than were known, from `first` to `last`: every
    /// month is to be counted again.
    Grown { first: Day, last: Day },
}

/// What a message asks of whoever holds the picker.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[must_use]
pub enum DayPickerAction {
    None,
    /// Count this month's plays and answer with
    /// [`DayPickerMessage::Counted`].
    Ask(Month),
    /// A day with plays was taken.
    Picked(Day),
    /// Both ends of a span were, the earlier one first.
    PickedSpan(Day, Day),
}

/// The ends of a span as they are picked.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Span {
    /// The one on show at the opening.
    chosen: Option<(Day, Day)>,
    /// The first end taken; the next day taken is the other one.
    start: Option<Day>,
}

/// See the module docs.
#[derive(Debug, Clone, PartialEq)]
pub struct DayPicker {
    /// The first and the last day with plays. Nothing outside is reached.
    first: Day,
    last: Day,
    picked: Option<Day>,
    /// The keyboard's day. The month on show is always this day's.
    cursor: Day,
    /// The day of the month a turn aims at: the last one stepped to, whatever
    /// a shorter month between made of it.
    aim: u32,
    pointed: Option<Day>,
    /// Two days are taken in place of one, with plays or without.
    span: Option<Span>,
    known: BTreeMap<Month, MonthState>,
    asked: Option<Month>,
}

impl DayPicker {
    /// A picker over a log whose plays go from `first` to `last`, open on
    /// `picked` (the day the list is on), or on the last day. Follow with
    /// [`Self::ask`].
    pub fn new(first: Day, last: Day, picked: Option<Day>) -> Self {
        let first = first.min(last);
        let picked = picked.filter(|day| (first..=last).contains(day));
        Self {
            first,
            last,
            picked,
            cursor: picked.unwrap_or(last),
            aim: picked.unwrap_or(last).day,
            pointed: None,
            span: None,
            known: BTreeMap::new(),
            asked: None,
        }
    }

    /// The same for the first and the last day of a span, in either order.
    /// `chosen` is the one on show.
    pub fn for_span(first: Day, last: Day, chosen: Option<(Day, Day)>) -> Self {
        Self {
            span: Some(Span {
                chosen,
                start: None,
            }),
            picked: None,
            ..Self::new(first, last, chosen.map(|(_, to)| to))
        }
    }

    /// Whether it takes two days.
    pub fn takes_span(&self) -> bool {
        self.span.is_some()
    }

    /// The end of a span that is taken already.
    pub fn span_start(&self) -> Option<Day> {
        self.span?.start
    }

    /// The span to mark: from the end that is taken to the day named, or the one
    /// on show.
    pub fn span(&self) -> Option<(Day, Day)> {
        let span = self.span?;
        let Some(start) = span.start else {
            return span.chosen;
        };
        let end = self.named().clamp(self.first, self.last);
        Some((start.min(end), start.max(end)))
    }

    /// The month on show.
    pub fn month(&self) -> Month {
        Month::of(self.cursor)
    }

    /// What is known of the month on show.
    pub fn plays(&self) -> MonthState {
        let known = self.known.get(&self.month()).copied();
        known.unwrap_or(MonthState::Loading)
    }

    /// The day the list is on.
    pub fn picked(&self) -> Option<Day> {
        self.picked
    }

    /// The day the keyboard is on.
    pub fn cursor(&self) -> Day {
        self.cursor
    }

    /// The day the foot line names: the pointer's, else the cursor's.
    pub fn named(&self) -> Day {
        self.pointed.unwrap_or(self.cursor)
    }

    /// Whether there is a month with plays that way.
    pub fn can_turn(&self, forward: bool) -> bool {
        let end = if forward { self.last } else { self.first };
        self.month() != Month::of(end)
    }

    /// Whether the plays reach over a year, so that a step of one leads
    /// somewhere the first and the last month don't.
    pub fn has_years(&self) -> bool {
        Month::of(self.first).year_stepped(true) <= Month::of(self.last)
    }

    /// Whether the month on show is `month` and waits to be counted.
    pub fn waits_for(&self, month: Month) -> bool {
        self.asked == Some(month) && self.month() == month
    }

    /// Whether `day` can be taken: it is known to have plays. A span can end on
    /// a day without.
    pub fn takes(&self, day: Day) -> bool {
        if self.takes_span() {
            return (self.first..=self.last).contains(&day);
        }
        let known = self.known.get(&Month::of(day));
        known.is_some_and(|month| month.on(day.day).is_some_and(|plays| plays > 0))
    }

    /// The month on show, where its plays are neither known nor asked for.
    pub fn ask(&mut self) -> DayPickerAction {
        let month = self.month();
        let has = matches!(self.known.get(&month), Some(MonthState::Loaded(_)));
        if has || self.asked.is_some() {
            return DayPickerAction::None;
        }
        self.asked = Some(month);
        self.known.insert(month, MonthState::Loading);
        DayPickerAction::Ask(month)
    }

    pub fn update(&mut self, message: DayPickerMessage) -> DayPickerAction {
        match message {
            DayPickerMessage::Move(days) => {
                let Day { year, month, day } = self.cursor;
                let (year, month, day) = calendar::add_days(year, month, day, days);
                let action = self.go_to(Day::new(year, month, day));
                self.aim = self.cursor.day;
                action
            }
            DayPickerMessage::Turn { forward } => self.turn_to(self.month().stepped(forward)),
            DayPickerMessage::TurnYear { forward } => {
                self.turn_to(self.month().year_stepped(forward))
            }
            DayPickerMessage::Passed(month) => {
                if self.asked != Some(month) {
                    return DayPickerAction::None;
                }
                self.asked = None;
                self.ask()
            }
            DayPickerMessage::Grown { first, last } => {
                (self.first, self.last) = (first.min(last), last);
                self.cursor = self.cursor.clamp(self.first, self.last);
                let month = self.month();
                // The one on show keeps its numbers until the new ones are in.
                self.known.retain(|known, _| *known == month);
                self.known.entry(month).or_insert(MonthState::Loading);
                self.asked = Some(month);
                DayPickerAction::Ask(month)
            }
            // The other end is the day the span is marked to.
            DayPickerMessage::PickCursor if self.span_start().is_some() => {
                self.take(self.named().clamp(self.first, self.last))
            }
            DayPickerMessage::PickCursor => self.take(self.cursor),
            DayPickerMessage::Pick(day) => self.take(day),
            DayPickerMessage::Point(day) => {
                self.pointed = Some(day);
                DayPickerAction::None
            }
            DayPickerMessage::Unpoint(day) => {
                // The next day can hear of the pointer before this one does.
                if self.pointed == Some(day) {
                    self.pointed = None;
                }
                DayPickerAction::None
            }
            DayPickerMessage::Counted(month, plays) => {
                let state = plays.map_or(MonthState::Failed, MonthState::Loaded);
                self.known.insert(month, state);
                if self.asked == Some(month) {
                    self.asked = None;
                }
                // A failed month is asked for again on the next visit, not
                // over and over while it is on show.
                if month == self.month() {
                    DayPickerAction::None
                } else {
                    self.ask()
                }
            }
        }
    }

    fn take(&mut self, day: Day) -> DayPickerAction {
        if !self.takes(day) {
            return DayPickerAction::None;
        }
        let Some(span) = &mut self.span else {
            return DayPickerAction::Picked(day);
        };
        if let Some(start) = span.start {
            return DayPickerAction::PickedSpan(start.min(day), start.max(day));
        }
        span.start = Some(day);
        // The arrows go on from the end just taken.
        (self.cursor, self.aim) = (day, day.day);
        DayPickerAction::None
    }

    /// The cursor to the day aimed at in `month`, or in the last month that way
    /// with plays.
    fn turn_to(&mut self, month: Month) -> DayPickerAction {
        let month = month.clamp(Month::of(self.first), Month::of(self.last));
        if month == self.month() {
            return DayPickerAction::None;
        }
        let day = calendar::clamp_day(month.year, month.month, self.aim);
        self.go_to(month.day(day))
    }

    /// The cursor to `day`, or as far that way as there are plays.
    fn go_to(&mut self, day: Day) -> DayPickerAction {
        let before = self.month();
        self.cursor = day.clamp(self.first, self.last);
        self.pointed = None;
        if self.month() == before {
            DayPickerAction::None
        } else {
            self.ask()
        }
    }
}

/// "Friday, December 18": the year is the month's title's to say.
pub fn day_text(day: Day) -> String {
    let grid = Month::of(day).grid();
    let weekday = (grid.leading_blanks + day.day.saturating_sub(1)) % 7;
    let weekday = WEEKDAYS[weekday as usize];
    format!("{weekday}, {} {}", grid.month_name, day.day)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIRST: Day = Day::new(2025, 11, 20);
    const LAST: Day = Day::new(2026, 3, 9);

    fn month_with(days: &[(u32, u32)]) -> MonthPlays {
        let mut plays = MonthPlays::default();
        for (day, count) in days {
            plays.add(*day, *count);
        }
        plays
    }

    /// Open on `day`, its month counted: the 9th has 4 plays, the 10th none.
    fn open_on(day: Day) -> DayPicker {
        let mut picker = DayPicker::new(FIRST, LAST, Some(day));
        assert_eq!(picker.ask(), DayPickerAction::Ask(Month::of(day)));
        let counted = DayPickerMessage::Counted(Month::of(day), Some(month_with(&[(9, 4)])));
        assert_eq!(picker.update(counted), DayPickerAction::None);
        picker
    }

    /// Either end comes first, and a day without plays is as good as any.
    #[test]
    fn a_span_takes_two_days_in_either_order() {
        let (first, last) = (Day::new(2026, 3, 9), Day::new(2026, 12, 20));
        let day = |month, day| Day::new(2026, month, day);
        let mut picker = DayPicker::for_span(first, last, Some((day(12, 1), day(12, 6))));
        assert_eq!(picker.cursor(), day(12, 6), "it opens where it was");
        assert_eq!(picker.span(), Some((day(12, 1), day(12, 6))));
        let none = DayPickerAction::None;
        assert_eq!(picker.update(DayPickerMessage::Pick(day(12, 25))), none);
        assert_eq!(picker.span_start(), None, "after the last play");

        assert_eq!(picker.update(DayPickerMessage::Pick(day(12, 18))), none);
        assert_eq!(picker.span_start(), Some(day(12, 18)));
        let _ = picker.update(DayPickerMessage::Point(day(12, 3)));
        assert_eq!(picker.span(), Some((day(12, 3), day(12, 18))));
        let _ = picker.update(DayPickerMessage::Point(day(12, 29)));
        assert_eq!(picker.span(), Some((day(12, 18), last)));
        // By the keys, from the day clicked, into another month.
        let _ = picker.update(DayPickerMessage::Move(-21));
        let ends = DayPickerAction::PickedSpan(day(11, 27), day(12, 18));
        assert_eq!(picker.update(DayPickerMessage::PickCursor), ends);

        // With the pointer on a day, Enter takes what is marked.
        let mut picker = DayPicker::for_span(first, last, None);
        let _ = picker.update(DayPickerMessage::Pick(day(12, 4)));
        let _ = picker.update(DayPickerMessage::Point(day(12, 10)));
        assert_eq!(picker.span(), Some((day(12, 4), day(12, 10))));
        let ends = DayPickerAction::PickedSpan(day(12, 4), day(12, 10));
        assert_eq!(picker.update(DayPickerMessage::PickCursor), ends);

        // One day twice is that day.
        let mut picker = DayPicker::for_span(first, last, None);
        assert_eq!(picker.span(), None);
        let _ = picker.update(DayPickerMessage::PickCursor);
        let ends = DayPickerAction::PickedSpan(last, last);
        assert_eq!(picker.update(DayPickerMessage::PickCursor), ends);
    }

    #[test]
    fn it_opens_on_the_lists_day_or_on_the_last_one() {
        let day = Day::new(2026, 1, 9);
        assert_eq!(open_on(day).cursor(), day);
        let last = DayPicker::new(FIRST, LAST, None);
        assert_eq!((last.cursor(), last.picked()), (LAST, None));
        let outside = DayPicker::new(FIRST, LAST, Some(Day::new(2020, 1, 1)));
        assert_eq!((outside.cursor(), outside.picked()), (LAST, None));
    }

    #[test]
    fn the_cursor_walks_days_and_weeks_over_month_borders() {
        let mut picker = open_on(Day::new(2026, 1, 31));
        for (by, lands) in [
            (1, Day::new(2026, 2, 1)),
            (-1, Day::new(2026, 1, 31)),
            (7, Day::new(2026, 2, 7)),
            (-7, Day::new(2026, 1, 31)),
            (-31, Day::new(2025, 12, 31)),
        ] {
            let _ = picker.update(DayPickerMessage::Move(by));
            assert_eq!(picker.cursor(), lands, "{by}");
            assert_eq!(picker.month(), Month::of(lands));
        }
        assert_eq!(picker.picked(), Some(Day::new(2026, 1, 31)));
    }

    #[test]
    fn nothing_goes_past_the_first_and_the_last_play() {
        let mut picker = open_on(Day::new(2026, 3, 5));
        assert!(!picker.can_turn(true) && picker.can_turn(false));
        let _ = picker.update(DayPickerMessage::Turn { forward: true });
        assert_eq!(picker.cursor(), Day::new(2026, 3, 5));
        let _ = picker.update(DayPickerMessage::Move(7));
        assert_eq!(picker.cursor(), LAST);
        for _ in 0..9 {
            let _ = picker.update(DayPickerMessage::Turn { forward: false });
        }
        assert_eq!(picker.cursor(), FIRST, "the 9th of November has no plays");
        assert!(picker.can_turn(true) && !picker.can_turn(false));
    }

    #[test]
    fn a_turn_keeps_the_day_or_takes_the_shorter_months_last() {
        let mut picker = open_on(Day::new(2026, 1, 31));
        let _ = picker.update(DayPickerMessage::Turn { forward: true });
        assert_eq!(picker.cursor(), Day::new(2026, 2, 28));
        let _ = picker.update(DayPickerMessage::Turn { forward: false });
        assert_eq!(
            picker.cursor(),
            Day::new(2026, 1, 31),
            "not February's 28th"
        );
        // A day stepped to is the one to keep from there on.
        let _ = picker.update(DayPickerMessage::Turn { forward: true });
        let _ = picker.update(DayPickerMessage::Move(-1));
        let _ = picker.update(DayPickerMessage::Turn { forward: false });
        assert_eq!(picker.cursor(), Day::new(2026, 1, 27));
    }

    /// Where the cursor is over plays from `first` to `last`, from `day` after the
    /// steps in `years` (`true`: forward).
    fn after_years(first: Day, last: Day, day: Day, years: &[bool]) -> Day {
        let mut picker = DayPicker::new(first, last, Some(day));
        for forward in years {
            let _ = picker.update(DayPickerMessage::TurnYear { forward: *forward });
        }
        picker.cursor()
    }

    #[test]
    fn a_year_step_keeps_the_month_and_stops_at_the_ends() {
        let (first, last) = (Day::new(2023, 5, 20), Day::new(2026, 3, 9));
        let after = |day, years: &[bool]| after_years(first, last, day, years);
        let leap = Day::new(2024, 2, 29);
        assert_eq!(after(leap, &[true]), Day::new(2025, 2, 28));
        assert_eq!(after(leap, &[true, false]), leap, "the day aimed at");
        let (july, march) = (Day::new(2024, 7, 25), Day::new(2025, 4, 5));
        assert_eq!(after(july, &[false]), Day::new(2023, 7, 25));
        let may = Day::new(2023, 5, 25);
        assert_eq!(after(july, &[false, false]), may, "the first month");
        assert_eq!(after(july, &[false, false, false]), may);
        assert_eq!(after(march, &[true]), Day::new(2026, 3, 5), "the last");
        assert_eq!(after(march, &[true, true]), Day::new(2026, 3, 5));
        assert_eq!(after(march, &[false, false]), first, "its days before");
    }

    #[test]
    fn there_are_year_steps_from_a_year_of_months_on() {
        let has = |first, last| DayPicker::new(first, last, None).has_years();
        let december = Day::new(2026, 12, 1);
        assert!(!has(Day::new(2026, 1, 1), december));
        assert!(!has(FIRST, LAST), "two calendar years, five months");
        assert!(has(Day::new(2025, 12, 31), december));
        assert!(has(Day::new(2009, 6, 17), december));
    }

    /// Whoever counts let the month go because it was only passed.
    #[test]
    fn a_passed_month_is_let_go_for_the_one_on_show() {
        let mut picker = open_on(Day::new(2026, 3, 1));
        let back = DayPickerMessage::Turn { forward: false };
        let (february, january) = (Month::new(2026, 2), Month::new(2026, 1));
        assert_eq!(picker.update(back), DayPickerAction::Ask(february));
        assert!(picker.waits_for(february));
        assert_eq!(picker.update(back), DayPickerAction::None);
        assert!(!picker.waits_for(february) && !picker.waits_for(january));
        let passed = DayPickerMessage::Passed;
        let next = picker.update(passed(february));
        assert_eq!(next, DayPickerAction::Ask(january));
        assert_eq!(picker.update(passed(february)), DayPickerAction::None);
        assert!(picker.waits_for(january), "a late word changes nothing");
        // February is still to be counted.
        let _ = picker.update(DayPickerMessage::Counted(january, None));
        let forward = DayPickerMessage::Turn { forward: true };
        assert_eq!(picker.update(forward), DayPickerAction::Ask(february));
    }

    /// Opened on part of a log, then told of all of it: the months are counted
    /// again and there are more of them. What was known stays on show until the
    /// new count is in.
    #[test]
    fn a_grown_log_is_counted_again() {
        let mut picker = open_on(Day::new(2026, 1, 9));
        let back = DayPickerMessage::Turn { forward: false };
        let december = Month::new(2025, 12);
        assert_eq!(picker.update(back), DayPickerAction::Ask(december));
        let _ = picker.update(DayPickerMessage::Counted(
            december,
            Some(month_with(&[(9, 1)])),
        ));
        let (first, last) = (Day::new(2024, 2, 1), Day::new(2026, 4, 1));
        let grown = DayPickerMessage::Grown { first, last };
        assert_eq!(picker.update(grown), DayPickerAction::Ask(december));
        assert_eq!(picker.plays().on(9), Some(1));
        let counted = DayPickerMessage::Counted(december, Some(month_with(&[(9, 8)])));
        assert_eq!(picker.update(counted), DayPickerAction::None);
        assert_eq!((picker.plays().on(9), picker.cursor().day), (Some(8), 9));
        let on = picker.update(DayPickerMessage::Turn { forward: true });
        assert_eq!(
            on,
            DayPickerAction::Ask(Month::new(2026, 1)),
            "known before"
        );
        for _ in 0..40 {
            let _ = picker.update(back);
        }
        assert_eq!(picker.month(), Month::of(first));
    }

    /// A month asked for while the log was read has no answer yet: it is asked
    /// for again, and shows as on its way until then.
    #[test]
    fn a_month_without_an_answer_is_asked_for_when_the_log_is_whole() {
        let mut picker = DayPicker::new(LAST, LAST, None);
        assert_eq!(picker.ask(), DayPickerAction::Ask(Month::of(LAST)));
        let grown = DayPickerMessage::Grown {
            first: FIRST,
            last: LAST,
        };
        assert_eq!(picker.update(grown), DayPickerAction::Ask(Month::of(LAST)));
        assert_eq!(picker.plays(), MonthState::Loading);
        assert!(picker.can_turn(false));
    }

    #[test]
    fn only_a_day_known_to_have_plays_is_taken() {
        let ninth = Day::new(2026, 1, 9);
        let mut picker = open_on(ninth);
        let enter = DayPickerMessage::PickCursor;
        assert_eq!(picker.update(enter), DayPickerAction::Picked(ninth));
        let click = |day| DayPickerMessage::Pick(Day::new(2026, 1, day));
        assert_eq!(picker.update(click(9)), DayPickerAction::Picked(ninth));
        assert_eq!(picker.update(click(10)), DayPickerAction::None);
        let _ = picker.update(DayPickerMessage::Move(1));
        assert_eq!(picker.update(enter), DayPickerAction::None, "no plays");
        let _ = picker.update(DayPickerMessage::Turn { forward: true });
        assert_eq!(picker.plays(), MonthState::Loading);
        assert_eq!(picker.update(enter), DayPickerAction::None, "loading");
    }

    #[test]
    fn a_month_is_asked_for_once_and_one_at_a_time() {
        let mut picker = open_on(Day::new(2026, 3, 1));
        let back = DayPickerMessage::Turn { forward: false };
        let (february, january) = (Month::new(2026, 2), Month::new(2026, 1));
        assert_eq!(picker.update(back), DayPickerAction::Ask(february));
        assert_eq!(picker.update(back), DayPickerAction::None, "one is out");
        assert_eq!(picker.plays(), MonthState::Loading);
        let counted = |month| DayPickerMessage::Counted(month, Some(month_with(&[(2, 7)])));
        assert_eq!(
            picker.update(counted(february)),
            DayPickerAction::Ask(january),
            "the answer lets the month on show be asked for"
        );
        assert_eq!(picker.update(counted(january)), DayPickerAction::None);
        assert_eq!(picker.plays().on(2), Some(7));
        let forward = DayPickerMessage::Turn { forward: true };
        assert_eq!(picker.update(forward), DayPickerAction::None, "known");
    }

    #[test]
    fn a_failed_month_is_asked_for_again_on_the_next_visit() {
        let mut picker = DayPicker::new(FIRST, LAST, None);
        let march = Month::of(LAST);
        assert_eq!(picker.ask(), DayPickerAction::Ask(march));
        let failed = DayPickerMessage::Counted(march, None);
        assert_eq!(picker.update(failed), DayPickerAction::None);
        assert_eq!(picker.plays(), MonthState::Failed);
        let february = Month::new(2026, 2);
        let away = picker.update(DayPickerMessage::Turn { forward: false });
        assert_eq!(away, DayPickerAction::Ask(february));
        let _ = picker.update(DayPickerMessage::Counted(february, None));
        let again = picker.update(DayPickerMessage::Turn { forward: true });
        assert_eq!(again, DayPickerAction::Ask(march));
        assert_eq!(picker.plays(), MonthState::Loading);
    }

    #[test]
    fn the_foot_names_whichever_moved_last_of_pointer_and_keyboard() {
        let mut picker = open_on(Day::new(2026, 1, 9));
        let (a, b) = (Day::new(2026, 1, 12), Day::new(2026, 1, 11));
        let _ = picker.update(DayPickerMessage::Point(a));
        assert_eq!(picker.named(), a);
        let _ = picker.update(DayPickerMessage::Point(b));
        let _ = picker.update(DayPickerMessage::Unpoint(a));
        assert_eq!(picker.named(), b, "the day before let go late");
        let _ = picker.update(DayPickerMessage::Move(1));
        assert_eq!(picker.named(), Day::new(2026, 1, 10));
        let _ = picker.update(DayPickerMessage::Point(a));
        let _ = picker.update(DayPickerMessage::Unpoint(a));
        assert_eq!(picker.named(), picker.cursor());
    }

    #[test]
    fn a_months_plays_are_counted_by_day() {
        let days = [(1, 31), (2, 1), (2, 28), (2, 28), (3, 1)];
        let days = days.map(|(month, day)| Day::new(2026, month, day));
        let plays = MonthPlays::count(Month::new(2026, 2), days);
        assert_eq!((plays.on(1), plays.on(28), plays.on(31)), (1, 2, 0));
        assert_eq!(plays.total(), 3);
        assert_eq!((plays.share(28), plays.share(1)), (1.0, 0.5));
        assert_eq!(MonthPlays::default().share(1), 0.0);
        assert_eq!((plays.on(0), plays.on(32)), (0, 0));
    }

    #[test]
    fn a_day_reads_with_its_weekday() {
        assert_eq!(day_text(Day::new(2026, 12, 18)), "Friday, December 18");
        assert_eq!(day_text(Day::new(2026, 2, 1)), "Sunday, February 1");
        assert_eq!(day_text(Day::new(2026, 1, 31)), "Saturday, January 31");
    }
}
