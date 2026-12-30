//! The user's ListenBrainz listens for the History view: a page of them with the
//! library songs they were of, and the plays of a calendar's month. Read-only.

use std::{collections::HashMap, sync::Arc};

use crate::{
    backend::app_service::AppService,
    services::listenbrainz_history::{ListenMatcher, ListensError, ListensPage},
    types::{
        day_picker::{Month, MonthPlays},
        error::NokkviError,
        history::{DaySpan, HistorySong, Play, day_of},
    },
};

/// Listens to a page. ListenBrainz asks for no walk through a whole history, so
/// a page is what a scroll needs.
const PAGE: u32 = 200;

/// Which listens to read, seconds as [`ListensClient`] takes them.
///
/// [`ListensClient`]: crate::services::listenbrainz_history::ListensClient
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListensAsk {
    Newest,
    Before(i64),
    After(i64),
}

/// A page of listens, each with its library song where there is one.
#[derive(Debug, Clone)]
pub struct ListensRead {
    pub page: ListensPage,
    /// The songs the server gave for them. A play can name one that is not
    /// here: the matcher had it at hand.
    pub songs: HashMap<String, Arc<HistorySong>>,
    /// Navidrome no longer takes this session.
    pub session_ended: bool,
}

impl AppService {
    /// Read a page of listens. `known` are songs at hand to match them with
    /// first, and `unmatched` listens read before, whose songs are looked for
    /// again.
    pub async fn read_listens(
        &self,
        ask: ListensAsk,
        matcher: ListenMatcher,
        known: Vec<Arc<HistorySong>>,
        unmatched: Vec<Play>,
    ) -> Result<ListensRead, ListensError> {
        let client = self.own_listens_client().await?;
        let mut page = match ask {
            ListensAsk::Newest => client.before(None, PAGE).await,
            ListensAsk::Before(at) => client.before(Some(at), PAGE).await,
            ListensAsk::After(at) => client.after(at, PAGE).await,
        }?;
        matcher.learn(known.iter().map(Arc::as_ref));
        let mut read = ListensRead {
            page: ListensPage::default(),
            songs: HashMap::new(),
            session_ended: false,
        };
        match self.songs_api().await {
            Ok(songs) => {
                for plays in [&mut page.plays, &mut { unmatched }] {
                    let found = matcher.resolve(&songs, std::mem::take(plays)).await;
                    *plays = found.plays;
                    let found_songs = found.songs.into_iter();
                    (read.songs).extend(found_songs.map(|(id, song)| (id, Arc::new(song))));
                    read.note_failure(found.failed);
                }
            }
            Err(e) => read.note_failure(Some(e)),
        }
        read.page = page;
        Ok(read)
    }

    /// How many listens each day of `month` has, going on from `so_far`: one
    /// request, so that another month can go before the rest of this one.
    pub async fn count_listens(
        &self,
        month: Month,
        so_far: MonthCount,
    ) -> Result<MonthCount, ListensError> {
        let Some((from, to)) = month_span(month) else {
            return Ok(MonthCount::default());
        };
        let client = self.own_listens_client().await?;
        let (plays, rest) = client.span(from, so_far.rest.unwrap_or(to)).await?;
        Ok(so_far.with(month, &plays, rest))
    }
}

/// The plays of a month as far as ListenBrainz has counted them: it gives a
/// thousand listens at a time, from the month's end.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MonthCount {
    pub plays: MonthPlays,
    /// The second whose earlier listens are still to be counted; `None` before
    /// the first answer and after the last.
    pub rest: Option<i64>,
}

impl MonthCount {
    /// With `more` listens of `month` counted, and `rest` still to come.
    fn with(mut self, month: Month, more: &[Play], rest: Option<i64>) -> Self {
        for day in more.iter().filter_map(|play| day_of(play.at)) {
            if Month::of(day) == month {
                self.plays.add(day.day, 1);
            }
        }
        self.rest = rest;
        self
    }
}

/// The first second of `month` and the first one after it.
pub fn month_span(month: Month) -> Option<(i64, i64)> {
    let first = |month: Month| Some(DaySpan::of(month.day(1))?.from);
    Some((first(month)?, first(month.stepped(true))?))
}

impl ListensRead {
    /// Navidrome answered no lookup: those listens keep their own words.
    fn note_failure(&mut self, failed: Option<anyhow::Error>) {
        if let Some(e) = failed {
            // Not the error: a request's address has the titles in it.
            tracing::warn!(" [HISTORY] Some listens weren't looked up in the library");
            self.session_ended |= NokkviError::is_unauthorized(&e);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::history::{Day, ListenText, PlayId, PlayTrack};

    /// The parts of a month add up, and its end is where nothing is left.
    #[test]
    fn a_month_is_counted_in_parts() {
        let month = Month::new(2024, 2);
        let (from, to) = month_span(month).expect("a month");
        let play = |at| Play {
            id: PlayId::Server(at),
            at,
            track: PlayTrack::Unmatched(ListenText::default()),
        };
        let first = MonthCount::default().with(month, &[play(to - 1), play(to - 2)], Some(to - 2));
        assert_eq!((first.plays.total(), first.rest), (2, Some(to - 2)));
        let whole = first.with(month, &[play(to - 3), play(from), play(from - 1)], None);
        let (last, first) = (whole.plays.on(29), whole.plays.on(1));
        assert_eq!((last, first, whole.rest), (3, 1, None));
    }

    #[test]
    fn a_month_is_every_second_of_its_days() {
        for (month, days) in [(Month::new(2024, 2), 29), (Month::new(2026, 12), 31)] {
            let (from, to) = month_span(month).expect("a month");
            assert_eq!(day_of(from), Some(month.day(1)));
            assert_eq!(day_of(from - 1).map(Month::of), Some(month.stepped(false)));
            assert_eq!(day_of(to - 1), Some(month.day(days)));
            assert_eq!(day_of(to).map(|day| day.day), Some(1));
        }
        assert_eq!(month_span(Month::of(Day::new(2026, 13, 1))), None);
    }
}
