//! The stretch of time Stats is about: a calendar week, month or year of the
//! local zone, all of the log, or a from-to of the user's own.

use chrono::Datelike;
use serde::{Deserialize, Serialize};

use super::work::days_from;
use crate::{
    types::{day_picker::Month, history::Day},
    utils::calendar,
};

crate::define_labeled_enum! {
    /// Which stretch the page steps through.
    #[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
    pub enum PeriodKind {
        #[serde(rename = "week")]
        Week { label: "Week", wire: "week" },
        #[serde(rename = "month")]
        Month { label: "Month", wire: "month" },
        #[default]
        #[serde(rename = "year")]
        Year { label: "Year", wire: "year" },
        #[serde(rename = "all_time")]
        AllTime { label: "All Time", wire: "all_time" },
    }
}

impl PeriodKind {
    pub const ALL: [Self; 4] = [Self::Week, Self::Month, Self::Year, Self::AllTime];
}

/// One of them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Period {
    /// By its Sunday.
    Week(Day),
    Month(Month),
    Year(i32),
    AllTime,
    /// Both days are in it.
    Days {
        from: Day,
        to: Day,
    },
}

impl Period {
    /// The week, month or year `day` is in.
    pub fn holding(kind: PeriodKind, day: Day) -> Self {
        match kind {
            PeriodKind::Week => {
                let into_week = day.date().map_or(0, |d| d.weekday().num_days_from_sunday());
                Self::Week(plus(day, -i64::from(into_week)))
            }
            PeriodKind::Month => Self::Month(Month::of(day)),
            PeriodKind::Year => Self::Year(day.year),
            PeriodKind::AllTime => Self::AllTime,
        }
    }

    /// The one to open on: the running one, or the newest one with a play while
    /// that has none yet. On January 1 a new year is empty.
    pub fn opening(kind: PeriodKind, today: Day, newest_play: Option<Day>) -> Self {
        let running = Self::holding(kind, today);
        let Some(newest) = newest_play else {
            return running;
        };
        let (starts, _) = running.days(newest, today);
        if newest >= starts {
            return running;
        }
        Self::holding(kind, newest)
    }

    /// Which of the page's kinds it is; `None` for days of the user's own.
    pub fn kind(self) -> Option<PeriodKind> {
        match self {
            Self::Week(_) => Some(PeriodKind::Week),
            Self::Month(_) => Some(PeriodKind::Month),
            Self::Year(_) => Some(PeriodKind::Year),
            Self::AllTime => Some(PeriodKind::AllTime),
            Self::Days { .. } => None,
        }
    }

    /// Its first and its last day, those still to come included. All of the
    /// log goes from its `first` play's day to `today`.
    pub fn days(self, first: Day, today: Day) -> (Day, Day) {
        match self {
            Self::Week(sunday) => (sunday, plus(sunday, 6)),
            Self::Month(month) => (month.day(1), last_of(month)),
            Self::Year(year) => (Day::new(year, 1, 1), Day::new(year, 12, 31)),
            Self::AllTime => (first.min(today), today),
            Self::Days { from, to } => (from.min(to), from.max(to)),
        }
    }

    /// The one before, unless the log starts after it. `first` is the day of
    /// the first play.
    pub fn earlier(self, first: Day) -> Option<Self> {
        (self.stepped(false)).filter(|before| before.days(first, first).1 >= first)
    }

    /// The one after, unless it is still to come.
    pub fn later(self, today: Day) -> Option<Self> {
        (self.stepped(true)).filter(|after| after.days(today, today).0 <= today)
    }

    /// Whether `today` is in it.
    pub fn is_running(self, today: Day) -> bool {
        let (from, to) = self.days(today, today);
        (from..=to).contains(&today)
    }

    /// How many days a span of the user's own has; `None` for the calendar's.
    pub fn own_days(self) -> Option<usize> {
        match self {
            Self::Days { from, to } => {
                usize::try_from(days_from(from.min(to), from.max(to)) + 1).ok()
            }
            Self::Week(_) | Self::Month(_) | Self::Year(_) | Self::AllTime => None,
        }
    }

    /// Its name: "2026", "July 2026", "Dec 27, 2026 to Jan 2, 2027".
    pub fn label(self) -> String {
        match self {
            Self::Week(sunday) => span_label(sunday, plus(sunday, 6)),
            Self::Month(month) => format!("{} {}", month.grid().month_name, month.year),
            Self::Year(year) => year.to_string(),
            Self::AllTime => PeriodKind::AllTime.as_label().to_owned(),
            Self::Days { from, to } => span_label(from.min(to), from.max(to)),
        }
    }

    /// Its name where it has a place of its own to fit in, the longest first:
    /// "Dec 27 to Jan 2, 2027", "Dec 27 to Jan 2" and "Dec 27-Jan 2".
    pub fn short_labels(self) -> [String; 3] {
        let [long, short] = self.two_labels();
        let shortest = short.replace(" to ", "-");
        [long, short, shortest]
    }

    fn two_labels(self) -> [String; 2] {
        match self {
            Self::Week(sunday) => {
                let saturday = plus(sunday, 6);
                let to = if sunday.month == saturday.month {
                    saturday.day.to_string()
                } else {
                    short_day(saturday)
                };
                let short = format!("{} to {to}", short_day(sunday));
                [format!("{short}, {}", saturday.year), short]
            }
            Self::Month(month) => {
                let name = month.grid().month_name;
                let short = format!("{} {}", name.get(..3).unwrap_or(name), month.year);
                [self.label(), short]
            }
            Self::Days { from, to } => {
                let (from, to) = (from.min(to), from.max(to));
                let short = if from.year == to.year {
                    let label = self.label();
                    let year = format!(", {}", to.year);
                    label.strip_suffix(&year).unwrap_or(&label).to_owned()
                } else {
                    let month = |day: Day| {
                        let name = Month::of(day).grid().month_name;
                        format!("{} {}", name.get(..3).unwrap_or(name), day.year)
                    };
                    format!("{} to {}", month(from), month(to))
                };
                [self.label(), short]
            }
            Self::Year(_) | Self::AllTime => [self.label(), self.label()],
        }
    }

    /// Others of its kind, for the widest name of them.
    pub fn alike(self) -> Vec<Self> {
        let months = || (1..=12).map(|month| Month::new(2026, month));
        match self {
            // One that ends in the next month, where there are two names.
            Self::Week(_) => (months())
                .map(|month| Self::holding(PeriodKind::Week, last_of(month)))
                .chain(months().map(|month| Self::holding(PeriodKind::Week, month.day(20))))
                .collect(),
            Self::Month(_) => months().map(Self::Month).collect(),
            // The names it gets on its way through the year.
            Self::Days { from, to } => {
                let more = days_from(from.min(to), from.max(to));
                let starting = |from| Self::Days {
                    from,
                    to: plus(from, more),
                };
                (months())
                    .flat_map(|month| [month.day(10), last_of(month)])
                    .map(starting)
                    .collect()
            }
            Self::Year(_) | Self::AllTime => vec![self],
        }
    }

    /// The one before or after, for days of the user's own as many days; all of
    /// the log has none.
    pub(super) fn stepped(self, forward: bool) -> Option<Self> {
        match self {
            Self::Week(sunday) => Some(Self::Week(plus(sunday, if forward { 7 } else { -7 }))),
            Self::Month(month) => Some(Self::Month(month.stepped(forward))),
            Self::Year(year) => Some(Self::Year(if forward { year + 1 } else { year - 1 })),
            Self::Days { from, to } => {
                let (from, to) = (from.min(to), from.max(to));
                let days = days_from(from, to) + 1;
                let by = if forward { days } else { -days };
                Some(Self::Days {
                    from: plus(from, by),
                    to: plus(to, by),
                })
            }
            Self::AllTime => None,
        }
    }
}

/// `day` moved by whole calendar days.
pub(super) fn plus(day: Day, days: i64) -> Day {
    let (year, month, day) = calendar::add_days(day.year, day.month, day.day, days);
    Day::new(year, month, day)
}

pub(super) fn last_of(month: Month) -> Day {
    month.day(calendar::days_in_month(month.year, month.month))
}

/// "Jul 5".
fn short_day(day: Day) -> String {
    let name = Month::of(day).grid().month_name;
    format!("{} {}", name.get(..3).unwrap_or(name), day.day)
}

/// "Jul 5 to 11, 2026", with whatever the two don't share said twice.
fn span_label(from: Day, to: Day) -> String {
    let short = short_day;
    if from == to {
        format!("{}, {}", short(from), from.year)
    } else if from.year != to.year {
        format!(
            "{}, {} to {}, {}",
            short(from),
            from.year,
            short(to),
            to.year
        )
    } else if from.month != to.month {
        format!("{} to {}, {}", short(from), short(to), to.year)
    } else {
        format!("{} to {}, {}", short(from), to.day, to.year)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TODAY: Day = Day::new(2026, 12, 30);

    #[test]
    fn days_of_ones_own_step_by_as_many_days() {
        let span = |from, to| Period::Days { from, to };
        let (first, today) = (Day::new(2026, 2, 20), Day::new(2026, 3, 20));
        let march = span(Day::new(2026, 3, 10), Day::new(2026, 3, 3));
        let before = span(Day::new(2026, 2, 23), Day::new(2026, 3, 2));
        assert_eq!(march.earlier(first), Some(before));
        // The one before that ends after the first play and is worth a step.
        let oldest = span(Day::new(2026, 2, 15), Day::new(2026, 2, 22));
        assert_eq!(before.earlier(first), Some(oldest));
        assert_eq!(oldest.earlier(first), None);
        let after = span(Day::new(2026, 3, 11), Day::new(2026, 3, 18));
        assert_eq!(march.later(today), Some(after));
        let day = span(today, today);
        assert_eq!((day.later(today), day.is_running(today)), (None, true));

        let names = |from, to| span(from, to).short_labels()[1].clone();
        assert_eq!(names(march.days(today, today).0, today), "Mar 3 to 20");
        assert_eq!(names(first, today), "Feb 20 to Mar 20");
        let old = Day::new(2025, 12, 30);
        assert_eq!(names(old, today), "Dec 2025 to Mar 2026");
        assert!(
            march
                .alike()
                .contains(&span(Day::new(2026, 6, 30), Day::new(2026, 7, 7)))
        );
    }

    #[test]
    fn a_period_is_the_calendars_and_a_week_starts_on_sunday() {
        let holding = |kind| Period::holding(kind, TODAY);
        assert_eq!(
            holding(PeriodKind::Week),
            Period::Week(Day::new(2026, 12, 27))
        );
        assert_eq!(
            holding(PeriodKind::Month),
            Period::Month(Month::new(2026, 12))
        );
        assert_eq!(holding(PeriodKind::Year), Period::Year(2026));
        let sunday = Day::new(2026, 12, 27);
        assert_eq!(
            Period::holding(PeriodKind::Week, sunday),
            Period::Week(sunday)
        );

        let first = Day::new(2025, 3, 9);
        let days = |period: Period| period.days(first, TODAY);
        assert_eq!(days(Period::Week(sunday)), (sunday, Day::new(2027, 1, 2)));
        assert_eq!(
            days(Period::Month(Month::new(2028, 2))),
            (Day::new(2028, 2, 1), Day::new(2028, 2, 29))
        );
        assert_eq!(days(Period::AllTime), (first, TODAY));
        let (from, to) = (Day::new(2026, 5, 1), Day::new(2026, 5, 3));
        assert_eq!(days(Period::Days { from: to, to: from }), (from, to));
    }

    #[test]
    fn steps_end_at_the_first_play_and_at_today() {
        let first = Day::new(2025, 12, 31);
        let week = Period::Week(Day::new(2025, 12, 28));
        assert_eq!(week.earlier(first), None);
        assert_eq!(week.later(TODAY), Some(Period::Week(Day::new(2026, 1, 4))));
        assert_eq!(Period::Year(2026).earlier(first), Some(Period::Year(2025)));
        assert_eq!(Period::Year(2025).earlier(first), None);
        assert_eq!(Period::Year(2026).later(TODAY), None);
        assert_eq!(
            Period::Month(Month::new(2026, 1)).earlier(first),
            Some(Period::Month(Month::new(2025, 12)))
        );
        assert_eq!(Period::AllTime.earlier(first), None);
        assert_eq!(Period::AllTime.later(TODAY), None);
    }

    /// On January 1 the new year has nothing to show.
    #[test]
    fn the_page_opens_on_the_running_period_once_it_has_a_play() {
        let new_year = Day::new(2027, 1, 1);
        let open = |kind, newest| Period::opening(kind, new_year, newest);
        let year = PeriodKind::Year;
        assert_eq!(open(year, Some(TODAY)), Period::Year(2026));
        assert_eq!(open(year, Some(new_year)), Period::Year(2027));
        assert_eq!(open(year, None), Period::Year(2027));
        assert_eq!(
            open(PeriodKind::Month, Some(TODAY)),
            Period::Month(Month::new(2026, 12))
        );
        // The week goes on over it.
        assert_eq!(
            open(PeriodKind::Week, Some(TODAY)),
            Period::Week(Day::new(2026, 12, 27))
        );
        assert_eq!(open(PeriodKind::AllTime, Some(TODAY)), Period::AllTime);
    }

    #[test]
    fn a_period_runs_while_today_is_in_it() {
        assert!(Period::Year(2026).is_running(TODAY));
        assert!(!Period::Year(2025).is_running(TODAY));
        assert!(Period::AllTime.is_running(TODAY));
        assert!(Period::Week(Day::new(2026, 12, 27)).is_running(TODAY));
        assert!(!Period::Week(Day::new(2026, 12, 20)).is_running(TODAY));
    }

    #[test]
    fn a_period_says_its_name() {
        let days = |from, to| Period::Days { from, to }.label();
        assert_eq!(Period::Year(2026).label(), "2026");
        assert_eq!(Period::Month(Month::new(2026, 7)).label(), "July 2026");
        assert_eq!(Period::AllTime.label(), "All Time");
        assert_eq!(
            Period::Week(Day::new(2026, 7, 5)).label(),
            "Jul 5 to 11, 2026"
        );
        assert_eq!(
            Period::Week(Day::new(2026, 6, 28)).label(),
            "Jun 28 to Jul 4, 2026"
        );
        assert_eq!(
            Period::Week(Day::new(2026, 12, 27)).label(),
            "Dec 27, 2026 to Jan 2, 2027"
        );
        assert_eq!(days(TODAY, TODAY), "Dec 30, 2026");
    }

    /// The names in config.toml and app.redb.
    #[test]
    fn a_period_is_saved_by_a_name_of_its_own() {
        let saved = PeriodKind::ALL.map(|kind| serde_json::json!(kind));
        assert_eq!(saved, ["week", "month", "year", "all_time"]);
        for (kind, name) in PeriodKind::ALL.into_iter().zip(saved) {
            assert_eq!(kind.to_string(), name);
        }
    }

    /// After weeks without a play it opens on the last one that has any.
    #[test]
    fn a_long_break_opens_on_the_last_period_with_plays() {
        let newest = Day::new(2026, 12, 8);
        for kind in [PeriodKind::Week, PeriodKind::Month] {
            assert_eq!(
                Period::opening(kind, Day::new(2027, 2, 3), Some(newest)),
                Period::holding(kind, newest)
            );
        }
    }

    #[test]
    fn a_name_for_a_place_of_its_own() {
        let names = |period: Period| period.short_labels();
        let new_year = Period::Week(Day::new(2026, 12, 27));
        assert_eq!(
            names(new_year),
            ["Dec 27 to Jan 2, 2027", "Dec 27 to Jan 2", "Dec 27-Jan 2"]
        );
        let one_month = Period::Week(Day::new(2026, 12, 20));
        assert_eq!(
            names(one_month),
            ["Dec 20 to 26, 2026", "Dec 20 to 26", "Dec 20-26"]
        );
        let september = Period::Month(Month::new(2026, 9));
        assert_eq!(names(september), ["September 2026", "Sep 2026", "Sep 2026"]);
        assert_eq!(new_year.alike().len(), 24);
        assert!(
            new_year
                .alike()
                .iter()
                .any(|week| names(*week)[1] == "Sep 27 to Oct 3")
        );
    }
}
