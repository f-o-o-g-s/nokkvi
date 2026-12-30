//! What the History view holds of the user's ListenBrainz listens: a stretch of
//! them without gaps, which grows a page at a time at either end.
//!
//! The server's log is read whole; ListenBrainz's can be twenty years long and
//! asks for no walk through it. So the view has the newest listens, or those
//! from a day that was jumped to, and reads on where the rows run out.

use std::{
    collections::{HashMap, HashSet},
    ops::Range,
    time::Instant,
};

use nokkvi_data::{
    backend::listens::ListensAsk,
    services::listenbrainz_history::{ListenMatcher, ListensError, ListensPage, splice_newest},
    types::{
        day_picker::{Month, MonthPlays},
        history::{Day, DaySpan, Play, day_of},
    },
};

/// How near its end the rows on show come before more are read.
const NEAR: usize = 60;

/// Which listens a read is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListensAim {
    /// The newest: a first page, or a look at what is new.
    Newest,
    /// Those from the end of a day down, in the place of what is held.
    Day(Day),
    /// On from the oldest held.
    Older,
    /// Up from the newest held.
    Newer,
}

/// The months ListenBrainz counted for the calendar, which outlive it: a month
/// is up to three requests of a thousand listens each.
#[derive(Debug, Default)]
pub struct MonthCounts {
    known: HashMap<Month, MonthPlays>,
    /// Asked for, with the answer still to come.
    on_their_way: HashSet<Month>,
}

impl MonthCounts {
    pub fn get(&self, month: Month) -> Option<MonthPlays> {
        self.known.get(&month).copied()
    }

    pub fn is_on_its_way(&self, month: Month) -> bool {
        self.on_their_way.contains(&month)
    }

    pub fn ask(&mut self, month: Month) {
        self.on_their_way.insert(month);
    }

    /// The answer for `month`; `None`: it failed. One asked for before a
    /// [`Self::forget`] is not kept.
    pub fn take(&mut self, month: Month, plays: Option<MonthPlays>) {
        if let (true, Some(plays)) = (self.on_their_way.remove(&month), plays) {
            self.known.insert(month, plays);
        }
    }

    /// Have the months from `first` on counted anew, or every one.
    pub fn forget(&mut self, first: Option<Month>) {
        let stays = |month: &Month| first.is_some_and(|first| *month < first);
        self.known.retain(|month, _| stays(month));
        self.on_their_way.retain(stays);
    }
}

/// The stretch held; its plays are `HistoryState::plays`.
#[derive(Debug, Default)]
pub struct Listens {
    /// Every listen before this second is held, down to the oldest one held.
    /// `None`: up to the newest there is.
    until: Option<i64>,
    /// There is none older than those held.
    reached_oldest: bool,
    /// When the oldest and the newest of all the user's listens were.
    whole: Option<(i64, i64)>,
    pub reading: Option<ListensAim>,
    /// Why the last read failed, until one lands.
    pub trouble: Option<ListensError>,
    /// When a failed read may be tried again without being asked to; `None`
    /// where another try would answer the same.
    again_at: Option<Instant>,
    pub months: MonthCounts,
    /// Finds the library songs. Its ids are one server's.
    pub matcher: ListenMatcher,
}

impl Listens {
    /// The newest listens are among those held.
    pub fn holds_newest(&self) -> bool {
        self.until.is_none()
    }

    /// Every listen of the user is held.
    pub fn is_whole(&self) -> bool {
        self.holds_newest() && self.reached_oldest
    }

    /// Whether every listen of `day` is held, `plays` being those that are.
    pub fn has_whole_day(&self, day: Day, plays: &[Play]) -> bool {
        DaySpan::of(day).is_none_or(|span| self.has_all_of(span.from..span.to, plays))
    }

    /// The same for the listens of some seconds.
    pub fn has_all_of(&self, seconds: Range<i64>, plays: &[Play]) -> bool {
        self.reaches(seconds.end)
            && (self.reached_oldest || plays.last().is_some_and(|last| last.at < seconds.start))
    }

    /// Whether the listens held go up to the second `end`.
    pub fn reaches(&self, end: i64) -> bool {
        self.until.is_none_or(|until| until >= end)
    }

    /// The days of the first and the last listen there is.
    pub fn whole_days(&self) -> Option<(Day, Day)> {
        let (oldest, newest) = self.whole?;
        let day = |at| Some(DaySpan::around(at)?.day);
        Some((day(oldest)?, day(newest)?))
    }

    /// What to read on with when `shown` of `rows` rows are on screen or near
    /// it.
    pub fn wants(&self, shown: &Range<usize>, rows: usize, now: Instant) -> Option<ListensAim> {
        let waits = self.trouble.is_some() && self.again_at.is_none_or(|again| now < again);
        if self.reading.is_some() || rows == 0 || waits {
            return None;
        }
        if !self.reached_oldest && shown.end + NEAR >= rows {
            Some(ListensAim::Older)
        } else if !self.holds_newest() && shown.start <= NEAR {
            Some(ListensAim::Newer)
        } else {
            None
        }
    }

    /// The request for `aim`, `plays` being those held; `None` where there is
    /// nothing to ask from.
    pub fn ask(&self, aim: ListensAim, plays: &[Play]) -> Option<ListensAsk> {
        Some(match aim {
            ListensAim::Newest => ListensAsk::Newest,
            ListensAim::Day(day) => ListensAsk::Before(DaySpan::of(day)?.to),
            ListensAim::Older => ListensAsk::Before(plays.last()?.at),
            ListensAim::Newer => ListensAsk::After(self.until? - 1),
        })
    }

    /// Put the `page` read for `aim` to the plays `held`.
    pub fn join(&mut self, aim: ListensAim, held: &mut Vec<Play>, page: ListensPage) {
        let newest = |whole: Option<(i64, i64)>| whole.map(|(_, newest)| newest);
        let was = newest(self.whole);
        self.whole = page.whole.or(self.whole);
        if let Some(was) = was.filter(|was| newest(self.whole) != Some(*was)) {
            // The new listens are in the month of the newest one before, or later.
            self.months.forget(day_of(was).map(Month::of));
        }
        self.trouble = None;
        let end = page.reached_end;
        match aim {
            ListensAim::Newest if self.holds_newest() => {
                let joined = splice_newest(held, page);
                self.reached_oldest = end || (joined && self.reached_oldest);
            }
            ListensAim::Newest => {
                *held = page.plays;
                self.until = None;
                self.reached_oldest = end;
            }
            ListensAim::Day(day) => {
                *held = page.plays;
                let newest = self.whole.map(|(_, newest)| newest);
                self.until = DaySpan::of(day)
                    .map(|span| span.to)
                    .filter(|until| newest.is_none_or(|newest| newest >= *until));
                self.reached_oldest = end;
            }
            ListensAim::Older => {
                held.extend(page.plays);
                self.reached_oldest = end;
            }
            ListensAim::Newer => {
                if end {
                    self.until = None;
                } else if let Some(first) = page.plays.first() {
                    self.until = Some(first.at + 1);
                }
                held.splice(..0, page.plays);
            }
        }
    }

    /// The read failed. Whether that is news: one tried again by itself fails
    /// quietly.
    pub fn failed(&mut self, error: ListensError, now: Instant) -> bool {
        /// Between two tries nobody asked for.
        const REST: std::time::Duration = std::time::Duration::from_secs(15);
        self.reading = None;
        self.again_at = match &error {
            ListensError::RateLimited { retry_in } => Some(now + REST.max(*retry_in)),
            ListensError::Offline(_)
            | ListensError::ServerDown(_)
            | ListensError::Unreadable(_) => Some(now + REST),
            ListensError::TokenRefused
            | ListensError::UnknownUser
            | ListensError::Refused { .. } => None,
        };
        self.trouble.replace(error).is_none()
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use nokkvi_data::types::history::{ListenText, PlayId, PlayTrack};

    use super::*;
    use crate::test_helpers::history_time;

    fn listens(days: &[i64]) -> Vec<Play> {
        let play = |day: &i64| Play {
            id: PlayId::Listen {
                at: history_time(*day),
                msid: "m".to_owned(),
            },
            at: history_time(*day),
            track: PlayTrack::Unmatched(ListenText::default()),
        };
        days.iter().map(play).collect()
    }

    fn page(days: &[i64], reached_end: bool) -> ListensPage {
        ListensPage {
            plays: listens(days),
            reached_end,
            whole: Some((history_time(1), history_time(28))),
        }
    }

    fn day(number: i64) -> Day {
        day_of(history_time(number)).expect("a day")
    }

    fn days_of(held: &[Play]) -> Vec<Day> {
        held.iter().filter_map(|play| day_of(play.at)).collect()
    }

    /// Jumped to the 20th: the stretch grows down and up until it is the whole
    /// history, and says at each step what it is short of.
    #[test]
    fn a_stretch_grows_at_both_ends_until_it_is_whole() {
        let (mut held, mut stretch, now) = (listens(&[27]), Listens::default(), Instant::now());
        stretch.join(ListensAim::Day(day(20)), &mut held, page(&[20, 19], false));
        assert_eq!(days_of(&held), [day(20), day(19)], "what was held is gone");
        assert!(stretch.has_whole_day(day(20), &held));
        assert!(
            !stretch.has_whole_day(day(19), &held),
            "older ones may follow"
        );
        assert_eq!(stretch.whole_days(), Some((day(1), day(28))));

        // All of it in sight: the older end first.
        assert_eq!(stretch.wants(&(0..4), 4, now), Some(ListensAim::Older));
        let from = history_time(19);
        assert_eq!(
            stretch.ask(ListensAim::Older, &held),
            Some(ListensAsk::Before(from))
        );
        stretch.join(ListensAim::Older, &mut held, page(&[1], true));
        assert!(stretch.has_whole_day(day(1), &held));
        assert!(!stretch.is_whole());

        assert_eq!(stretch.wants(&(0..4), 400, now), Some(ListensAim::Newer));
        assert_eq!(stretch.wants(&(200..220), 400, now), None);
        // Everything before the 21st is held, so the first second of it is next.
        let next = DaySpan::of(day(20)).expect("a day").to - 1;
        assert_eq!(
            stretch.ask(ListensAim::Newer, &held),
            Some(ListensAsk::After(next))
        );
        stretch.join(ListensAim::Newer, &mut held, page(&[22, 21], false));
        assert!(!stretch.has_whole_day(day(22), &held));
        assert!(stretch.has_whole_day(day(21), &held));
        let top = history_time(22);
        assert_eq!(
            stretch.ask(ListensAim::Newer, &held),
            Some(ListensAsk::After(top))
        );
        stretch.join(ListensAim::Newer, &mut held, page(&[28], true));
        assert!(stretch.is_whole());
        assert_eq!(days_of(&held), [28, 22, 21, 20, 19, 1].map(day));
        assert_eq!(stretch.wants(&(0..9), 9, now), None);
    }

    /// New listens on top have their month counted anew; what was counted of
    /// the months before stays.
    #[test]
    fn a_new_listen_has_its_month_counted_anew() {
        let (mut held, mut stretch) = (Vec::new(), Listens::default());
        stretch.join(ListensAim::Newest, &mut held, page(&[28], false));
        let this = Month::of(day(28));
        let before = Month::of(day(-28));
        assert!(before < this);
        let count = |stretch: &mut Listens, month| {
            stretch.months.ask(month);
            assert!(stretch.months.is_on_its_way(month));
            stretch.months.take(month, Some(MonthPlays::default()));
            assert!(!stretch.months.is_on_its_way(month));
        };
        for month in [this, before] {
            count(&mut stretch, month);
        }
        let counted =
            |stretch: &Listens| [this, before].map(|month| stretch.months.get(month).is_some());
        stretch.join(ListensAim::Newest, &mut held, page(&[28], false));
        assert_eq!(counted(&stretch), [true, true], "nothing new");
        let mut news = page(&[28], false);
        news.whole = Some((history_time(1), history_time(28) + 60));
        // Asked for before the news, and answered after it.
        stretch.months.ask(this);
        stretch.join(ListensAim::Newest, &mut held, news);
        assert_eq!(counted(&stretch), [false, true]);
        stretch.months.take(this, Some(MonthPlays::default()));
        assert_eq!(counted(&stretch), [false, true], "it may lack the new one");
        count(&mut stretch, this);
        stretch.months.forget(None);
        assert_eq!(counted(&stretch), [false, false]);
    }

    /// The newest day there is, jumped to, is the top.
    #[test]
    fn a_jump_to_the_newest_day_has_nothing_above_it() {
        let (mut held, mut stretch) = (Vec::new(), Listens::default());
        stretch.join(ListensAim::Day(day(28)), &mut held, page(&[28, 27], false));
        assert!(stretch.holds_newest());
    }

    /// A look at the newest joins on, or starts over when too many came.
    #[test]
    fn a_fresh_top_page_keeps_what_it_joins_on_to() {
        let (mut held, mut stretch) = (Vec::new(), Listens::default());
        stretch.join(ListensAim::Newest, &mut held, page(&[20, 10], false));
        stretch.join(ListensAim::Older, &mut held, page(&[1], true));
        stretch.join(ListensAim::Newest, &mut held, page(&[21, 20], false));
        assert_eq!(days_of(&held), [21, 20, 10, 1].map(day));
        assert!(stretch.is_whole());
        stretch.join(ListensAim::Newest, &mut held, page(&[28, 27], false));
        assert_eq!(days_of(&held), [28, 27].map(day));
        assert!(!stretch.is_whole(), "the older ones left with the rest");
    }

    /// A failed read isn't tried again at every message: after a rest by
    /// itself, or never where the answer would be the same.
    #[test]
    fn a_failed_read_rests_before_the_next_try() {
        let now = Instant::now();
        let later = |seconds| now + Duration::from_secs(seconds);
        let limited = ListensError::RateLimited {
            retry_in: Duration::from_secs(40),
        };
        for (error, tries_at) in [
            (ListensError::Offline("no route".into()), Some(15)),
            (ListensError::ServerDown(502), Some(15)),
            (limited, Some(40)),
            (ListensError::TokenRefused, None),
        ] {
            let mut stretch = Listens {
                reading: Some(ListensAim::Older),
                ..Listens::default()
            };
            assert!(stretch.failed(error.clone(), now), "the first is news");
            assert!(!stretch.failed(error.clone(), now));
            let wants = |at| stretch.wants(&(0..4), 4, at).is_some();
            assert!(!wants(later(tries_at.unwrap_or(9_999) - 1)), "{error}");
            assert_eq!(wants(later(tries_at.unwrap_or(9_999))), tries_at.is_some());
        }
    }
}
