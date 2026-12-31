//! A year's days as a calendar laid on its side: a column per week, from
//! Sunday down, for the square per day of Your Year.

use chrono::{Datelike, NaiveDate};

use super::Recap;
use crate::types::history::Day;

/// The months in three letters.
pub const MONTH_NAMES: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// One day of the year.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DaySquare {
    /// Its column.
    pub week: u32,
    /// Its row: 0 is Sunday.
    pub weekday: u32,
    /// `None` for a day nothing was counted on: before the log began, or
    /// still to come.
    pub plays: Option<u32>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct YearSquares {
    /// How many columns there are.
    pub weeks: u32,
    /// Every day of the year, in order.
    pub squares: Vec<DaySquare>,
    /// The column of each month's name: that of its first Sunday, so a name
    /// stands over a week that is all its own.
    pub months: [u32; 12],
    /// The plays that take the full colour. A few days well over the others
    /// (one in twenty) share it, or they would leave the rest looking alike.
    pub full: u32,
}

impl YearSquares {
    /// The days of `recap`'s year, read on `today`.
    pub fn of(recap: &Recap, today: Day) -> Self {
        let Some(first) = NaiveDate::from_ymd_opt(recap.year, 1, 1) else {
            return Self::default();
        };
        let lead = first.weekday().num_days_from_sunday();
        let column = |date: NaiveDate| (date.ordinal0() + lead) / 7;

        let mut counted = recap.stats.days.iter().peekable();
        let mut squares = Vec::with_capacity(366);
        for date in first
            .iter_days()
            .take_while(|date| date.year() == recap.year)
        {
            let day = Day::new(date.year(), date.month(), date.day());
            let plays = counted
                .next_if(|(of, _)| *of == day)
                .map(|(_, plays)| *plays);
            let is_counted = day <= today && recap.since.is_none_or(|since| day >= since);
            squares.push(DaySquare {
                week: column(date),
                weekday: date.weekday().num_days_from_sunday(),
                plays: plays.or_else(|| is_counted.then_some(0)),
            });
        }

        let mut busiest: Vec<u32> = recap.stats.days.iter().map(|(_, plays)| *plays).collect();
        busiest.sort_unstable();
        let full = (busiest.len().saturating_sub(1)) * 19 / 20;

        Self {
            weeks: squares.last().map_or(0, |last| last.week + 1),
            months: std::array::from_fn(|month| {
                (1..=7)
                    .filter_map(|day| NaiveDate::from_ymd_opt(recap.year, month as u32 + 1, day))
                    .find(|date| date.weekday().num_days_from_sunday() == 0)
                    .map_or(0, column)
            }),
            squares,
            full: busiest.get(full).copied().unwrap_or(1).max(1),
        }
    }
}

/// `day` written out: "December 11, 2025".
pub fn long_date(day: Day) -> String {
    NaiveDate::from_ymd_opt(day.year, day.month, day.day)
        .map_or_else(String::new, |date| date.format("%B %-d, %Y").to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::stats::Stats;

    fn recap(year: i32, since: Option<Day>, days: Vec<(Day, u32)>) -> Recap {
        Recap {
            year,
            since,
            stats: Stats {
                days,
                ..Stats::default()
            },
            ..Recap::default()
        }
    }

    #[test]
    fn every_day_has_its_square_under_its_weekday() {
        // January 1, 2026 is a Thursday.
        let days = vec![(Day::new(2026, 1, 1), 7), (Day::new(2026, 1, 4), 3)];
        let year = YearSquares::of(&recap(2026, None, days), Day::new(2026, 12, 31));
        assert_eq!(year.squares.len(), 365);
        assert_eq!(year.weeks, 53);
        let at = |week, weekday, plays| DaySquare {
            week,
            weekday,
            plays: Some(plays),
        };
        assert_eq!(year.squares[0], at(0, 4, 7));
        assert_eq!(year.squares[2], at(0, 6, 0));
        // Sunday begins the next column.
        assert_eq!(year.squares[3], at(1, 0, 3));
        assert_eq!(year.squares[364], at(52, 4, 0));
        // February 1 is a Sunday; March's first Sunday is the 1st too.
        assert_eq!(year.months[..3], [1, 5, 9]);
        // June begins on a Monday, in May's last column.
        assert_eq!(year.months[5], 23);
        assert_eq!(year.months[11], 49);
    }

    #[test]
    fn a_leap_year_that_starts_on_a_saturday_needs_54_columns() {
        let year = YearSquares::of(&recap(2028, None, Vec::new()), Day::new(2028, 12, 31));
        assert_eq!((year.squares.len(), year.weeks), (366, 54));
        assert_eq!(year.months[0], 1);
        assert_eq!(year.full, 1, "no plays, and nothing divides by none");
    }

    #[test]
    fn days_that_were_never_counted_are_no_empty_days() {
        let since = Day::new(2026, 3, 2);
        let days = vec![(since, 5)];
        let year = YearSquares::of(&recap(2026, Some(since), days), Day::new(2026, 3, 4));
        // January has 31 days and February 28: March 1 is the 60th.
        let plays: Vec<_> = year.squares[59..64].iter().map(|day| day.plays).collect();
        assert_eq!(plays, [None, Some(5), Some(0), Some(0), None]);
    }

    #[test]
    fn a_few_days_far_over_the_rest_leave_the_scale_alone() {
        let mut days: Vec<_> = (1..=28)
            .map(|day| (Day::new(2026, 2, day), 10 + day))
            .collect();
        days[0].1 = 900;
        let year = YearSquares::of(&recap(2026, None, days), Day::new(2026, 12, 31));
        assert_eq!(year.full, 37);
    }

    #[test]
    fn a_date_is_written_out() {
        assert_eq!(long_date(Day::new(2025, 12, 11)), "December 11, 2025");
        assert_eq!(long_date(Day::new(2026, 3, 4)), "March 4, 2026");
        assert_eq!(long_date(Day::new(2025, 2, 30)), "");
    }
}
