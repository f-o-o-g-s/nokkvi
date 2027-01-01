//! What the History view holds of the user's ListenBrainz listens: a stretch of
//! them without gaps, which grows a page at a time at either end.
//!
//! The server's log is read whole; ListenBrainz's can be twenty years long and
//! asks for no walk through it. So the view has the newest listens, or those
//! from a day that was jumped to, and reads on where the rows run out.

use std::{
    collections::{HashMap, HashSet},
    ops::Range,
    time::{Duration, Instant},
};

use nokkvi_data::{
    backend::listens::{ListensAsk, MonthCount},
    services::listenbrainz_history::{ListenMatcher, ListensError, ListensPage, splice_newest},
    types::{
        day_picker::{Month, MonthPlays},
        history::{Day, DaySpan, Play, day_of},
    },
};

/// How near its end the rows on show come before more are read.
const NEAR: usize = 60;

/// How long a first failure rests.
const FIRST_REST: Duration = Duration::from_secs(15);

/// How long nothing is asked again by itself after `failures` in a row, the last
/// of them `error`: twice as long after each, five minutes at the most. `None`
/// where another try would answer the same.
fn rest_after(error: &ListensError, failures: u32) -> Option<Duration> {
    const LONGEST: Duration = Duration::from_secs(300);
    let doubled = 1 << failures.saturating_sub(1).min(8);
    let rest = (FIRST_REST * doubled).min(LONGEST);
    match error {
        ListensError::RateLimited { retry_in } => Some(rest.max(*retry_in)),
        ListensError::Offline(_) | ListensError::ServerDown(_) | ListensError::Unreadable(_) => {
            Some(rest)
        }
        ListensError::TokenRefused | ListensError::UnknownUser | ListensError::Refused { .. } => {
            None
        }
    }
}

/// Which listens a read is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListensAim {
    /// The newest: a first page, or a look at what is new.
    Newest,
    /// Those from the end of a day down, in the place of what is held.
    Day(Day),
    /// The same for a day that is held, at a Refresh: in with the others.
    Again(Day),
    /// On from the oldest held.
    Older,
    /// Up from the newest held.
    Newer,
}

/// The months ListenBrainz counted for the calendar, which outlive it: a month
/// is up to three requests of a thousand listens each.
#[derive(Debug, Default)]
pub struct MonthCounts {
    /// Some only in part: the calendar went on to another month.
    known: HashMap<Month, MonthCount>,
    /// Asked for, with the answer still to come.
    on_their_way: HashSet<Month>,
    /// Failed once, and when each is asked for again.
    second_try: HashMap<Month, Instant>,
}

impl MonthCounts {
    pub fn get(&self, month: Month) -> Option<MonthPlays> {
        let counted = self.known.get(&month)?;
        counted.rest.is_none().then_some(counted.plays)
    }

    pub fn is_on_its_way(&self, month: Month) -> bool {
        self.on_their_way.contains(&month)
    }

    /// `month` is asked for. What is counted of it, to go on from.
    pub fn ask(&mut self, month: Month) -> MonthCount {
        self.on_their_way.insert(month);
        self.known.get(&month).copied().unwrap_or_default()
    }

    /// The answer for `month`, or a part of it. One asked for before a
    /// [`Self::forget`] is not kept.
    pub fn take(&mut self, month: Month, count: MonthCount) {
        self.second_try.remove(&month);
        if self.on_their_way.remove(&month) {
            self.known.insert(month, count);
        }
    }

    /// `month` couldn't be counted. Whether it is asked for once more by itself:
    /// after a first failure, where another try can end better.
    pub fn failed(&mut self, month: Month, error: &ListensError, now: Instant) -> bool {
        self.on_their_way.remove(&month);
        let first = self.second_try.remove(&month).is_none();
        let rest = rest_after(error, 1).filter(|_| first);
        self.second_try.extend(rest.map(|rest| (month, now + rest)));
        rest.is_some()
    }

    /// Whether `month` waits for its second try.
    pub fn rests(&self, month: Month, now: Instant) -> bool {
        self.second_try.get(&month).is_some_and(|at| now < *at)
    }

    /// Have the months from `first` on counted anew, or every one.
    pub fn forget(&mut self, first: Option<Month>) {
        let stays = |month: &Month| first.is_some_and(|first| *month < first);
        self.known.retain(|month, _| stays(month));
        self.on_their_way.retain(stays);
        self.second_try.retain(|month, _| stays(month));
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
    /// The read on its way, which ends with this: one that nobody waits for any
    /// more would hold up the next, at one request a second.
    task: Option<iced::task::Handle>,
    /// Why the last read failed, until one lands.
    pub trouble: Option<ListensError>,
    /// When a failed read may be tried again without being asked to; `None`
    /// where another try would answer the same.
    again_at: Option<Instant>,
    /// Failures since a read last landed.
    failures: u32,
    /// The songs of a page couldn't be read: nothing older or newer is read by
    /// itself before this. Plays without their song have no row, so the view
    /// would read on down the years for nothing.
    without_songs: Option<Instant>,
    /// The day of a jump that failed, for Refresh to try again.
    failed_jump: Option<Day>,
    pub months: MonthCounts,
    /// Finds the library songs. Its ids are one server's.
    pub matcher: ListenMatcher,
}

impl Listens {
    /// A read for `aim` is on its way, in the place of any other.
    pub fn reads(&mut self, aim: ListensAim, task: iced::task::Handle) {
        self.reading = Some(aim);
        self.task = Some(task.abort_on_drop());
    }

    /// Nobody waits for the read on its way any more.
    pub fn stop_reading(&mut self) {
        self.reading = None;
        self.task = None;
    }

    /// The user asks for another try: nothing rests. The day of a jump that
    /// failed, which is to be tried again.
    pub fn try_again(&mut self) -> Option<Day> {
        self.without_songs = None;
        self.recovered()
    }

    /// A read landed, or is asked for anew: [`Self::try_again`] but for the
    /// songs, which are the server's to give.
    fn recovered(&mut self) -> Option<Day> {
        self.trouble = None;
        self.failures = 0;
        self.failed_jump.take()
    }

    /// The library songs the last page names couldn't be read from the server.
    /// Whether that is news.
    pub fn songs_failed(&mut self, now: Instant) -> bool {
        self.without_songs.replace(now + FIRST_REST).is_none()
    }

    /// Every library song named is here.
    pub fn songs_read(&mut self) {
        self.without_songs = None;
    }

    /// Nothing is being read, as the last read failed.
    pub fn has_stopped(&self) -> bool {
        self.reading.is_none() && (self.trouble.is_some() || self.without_songs.is_some())
    }

    /// There is none older than those held.
    pub fn reaches_oldest(&self) -> bool {
        self.reached_oldest
    }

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
    /// it. A look at what is new gives way to it.
    pub fn wants(&self, shown: &Range<usize>, rows: usize, now: Instant) -> Option<ListensAim> {
        let waits = (self.trouble.is_some() && self.again_at.is_none_or(|again| now < again))
            || self.without_songs.is_some_and(|again| now < again);
        let reads = self.reading.is_some_and(|aim| aim != ListensAim::Newest);
        if reads || rows == 0 || waits {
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
            ListensAim::Day(day) | ListensAim::Again(day) => {
                ListensAsk::Before(DaySpan::of(day)?.to)
            }
            ListensAim::Older => ListensAsk::Before(plays.last()?.at),
            ListensAim::Newer => ListensAsk::After(self.until? - 1),
        })
    }

    /// Put the `page` read for `aim` to the plays `held`. Whether they are still
    /// there; the page alone is held otherwise.
    pub fn join(&mut self, aim: ListensAim, held: &mut Vec<Play>, page: ListensPage) -> bool {
        let newest = |whole: Option<(i64, i64)>| whole.map(|(_, newest)| newest);
        let was = newest(self.whole);
        self.whole = page.whole.or(self.whole);
        if let Some(was) = was.filter(|was| newest(self.whole) != Some(*was)) {
            // The new listens are in the month of the newest one before, or later.
            self.months.forget(day_of(was).map(Month::of));
        }
        self.recovered();
        let newest = newest(self.whole);
        // Where the stretch ends that has every listen of `day`.
        let end_of = |day: Day| {
            (DaySpan::of(day).map(|span| span.to))
                .filter(|until| newest.is_none_or(|newest| newest >= *until))
        };
        let end = page.reached_end;
        match aim {
            ListensAim::Newest if self.holds_newest() => {
                let joined = splice_newest(held, page);
                self.reached_oldest = end || (joined && self.reached_oldest);
                return joined;
            }
            ListensAim::Newest => {
                *held = page.plays;
                self.until = None;
                self.reached_oldest = end;
                return false;
            }
            ListensAim::Day(day) => {
                *held = page.plays;
                self.until = end_of(day);
                self.reached_oldest = end;
                return false;
            }
            ListensAim::Again(day) => {
                let until = end_of(day);
                let top = until.unwrap_or(i64::MAX);
                let oldest = page.plays.last().map(|play| play.at);
                let meets = oldest.is_some_and(|at| self.reaches(at + 1));
                if held.is_empty() || !(end || meets) {
                    *held = page.plays;
                    self.until = until;
                    self.reached_oldest = end;
                    return false;
                }
                // Those of the page's oldest second can go on below it.
                let newer = held.partition_point(|play| play.at >= top);
                let older = if end {
                    held.len()
                } else {
                    held.partition_point(|play| oldest.is_none_or(|oldest| play.at >= oldest))
                };
                held.splice(newer..older.max(newer), page.plays);
                if !self.reaches(top) {
                    self.until = until;
                }
                self.reached_oldest |= end;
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
        true
    }

    /// The read for `aim` failed. Whether that is news: one tried again by itself
    /// fails quietly.
    pub fn failed(&mut self, aim: ListensAim, error: ListensError, now: Instant) -> bool {
        self.stop_reading();
        self.failures += 1;
        self.again_at = rest_after(&error, self.failures).map(|rest| now + rest);
        if let ListensAim::Day(day) = aim {
            self.failed_jump = Some(day);
        }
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
            stretch.months.take(month, MonthCount::default());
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
        stretch.months.take(this, MonthCount::default());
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
            let older = ListensAim::Older;
            assert!(
                stretch.failed(older, error.clone(), now),
                "the first is news"
            );
            let wants = |at| stretch.wants(&(0..4), 4, at).is_some();
            assert!(!wants(later(tries_at.unwrap_or(9_999) - 1)), "{error}");
            assert_eq!(wants(later(tries_at.unwrap_or(9_999))), tries_at.is_some());
            assert!(!stretch.failed(older, error, now));
        }
    }

    /// While ListenBrainz stays down the tries grow apart, up to five minutes. A
    /// page that lands, and a Refresh, start over.
    #[test]
    fn the_rests_grow_while_listenbrainz_is_down() {
        let now = Instant::now();
        let mut stretch = Listens::default();
        let rest = |stretch: &mut Listens| {
            let _ = stretch.failed(ListensAim::Older, ListensError::ServerDown(502), now);
            let waits = |seconds: &u64| {
                let at = now + Duration::from_secs(*seconds);
                stretch.wants(&(0..4), 4, at).is_none()
            };
            (0..=1_000).take_while(waits).count()
        };
        let rests: Vec<_> = (0..7).map(|_| rest(&mut stretch)).collect();
        assert_eq!(rests, [15, 30, 60, 120, 240, 300, 300]);
        let _ = stretch.try_again();
        assert_eq!(rest(&mut stretch), 15, "after a Refresh");
        let _ = rest(&mut stretch);
        stretch.join(ListensAim::Older, &mut Vec::new(), page(&[1], false));
        assert_eq!(rest(&mut stretch), 15, "after a page");
    }

    /// A day read again takes the place of its listens and leaves those around
    /// it; a page that doesn't reach the others is held alone.
    #[test]
    fn a_day_read_again_goes_in_with_the_others() {
        let stretch = || {
            let (mut held, mut stretch) = (Vec::new(), Listens::default());
            stretch.join(
                ListensAim::Day(day(20)),
                &mut held,
                page(&[20, 19, 18, 17], false),
            );
            stretch.join(ListensAim::Newer, &mut held, page(&[22, 21], false));
            (held, stretch)
        };
        let again = |read, plays: &[i64], end| {
            let (mut held, mut stretch) = stretch();
            let joined = stretch.join(ListensAim::Again(day(read)), &mut held, page(plays, end));
            let days: Vec<_> = held
                .iter()
                .filter_map(|play| Some(day_of(play.at)?.day))
                .collect();
            let first = day(1).day;
            let days: Vec<_> = days.into_iter().map(|of| of + 1 - first).collect();
            (joined, days, stretch)
        };
        let (joined, days, stretch) = again(19, &[19, 19, 18], false);
        assert!(joined);
        assert_eq!(days, [22, 21, 20, 19, 19, 18, 17]);
        assert!(!stretch.holds_newest() && !stretch.reaches_oldest());

        let (joined, days, stretch) = again(19, &[19], true);
        assert_eq!(
            (joined, days),
            (true, vec![22, 21, 20, 19]),
            "the oldest is gone"
        );
        assert!(stretch.reaches_oldest());

        // The first day held can have more than a page above what is held of it.
        let (joined, days, stretch) = again(27, &[27, 26], false);
        assert_eq!((joined, days), (false, vec![27, 26]));
        assert!(!stretch.holds_newest());
    }
}
