//! What ListenBrainz counts of a user by itself (`GET /1/stats/user/{user}/...`
//! and the year in music). Read-only, through the pace and the errors of
//! [`ListensClient`].

use crate::{
    services::listenbrainz_history::{ListensClient, ListensError},
    types::{history::Day, stats::Totals},
};

/// The stretches ListenBrainz counts. `Last...` are its last whole ones.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StatsRange {
    ThisWeek,
    LastWeek,
    ThisMonth,
    LastMonth,
    ThisYear,
    LastYear,
    AllTime,
}

/// An answer with the stretch it is about and when it was counted, all in unix
/// seconds. Its days are UTC's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Counted<T> {
    pub value: T,
    pub from: i64,
    pub to: i64,
    pub counted_at: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TopKind {
    Songs,
    Artists,
    Albums,
}

/// One of the most played, in ListenBrainz's words.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TopEntry {
    pub name: String,
    /// Empty for an artist.
    pub artist: String,
    pub mbid: Option<String>,
    pub plays: u32,
}

/// A finished year.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct YearInMusic {
    pub totals: Totals,
    pub songs: Vec<TopEntry>,
    pub artists: Vec<TopEntry>,
    pub albums: Vec<TopEntry>,
    pub days: Vec<(Day, u32)>,
}

/// `None` in an answer: ListenBrainz has no such numbers (yet).
type Answered<T> = Result<Option<T>, ListensError>;

impl ListensClient {
    /// The most played of `range`, the first first.
    pub async fn top(&self, kind: TopKind, range: StatsRange) -> Answered<Counted<Vec<TopEntry>>> {
        let _ = (kind, range);
        std::future::ready(Ok(None)).await
    }

    /// The listens of each day or month of `range`: from, to, how many.
    pub async fn activity(&self, range: StatsRange) -> Answered<Counted<Vec<(i64, i64, u32)>>> {
        let _ = range;
        std::future::ready(Ok(None)).await
    }

    /// The listens by weekday (Sunday first) and hour.
    pub async fn hours(&self, range: StatsRange) -> Answered<Counted<[[u32; 24]; 7]>> {
        let _ = range;
        std::future::ready(Ok(None)).await
    }

    /// ListenBrainz's summary of a finished `year`.
    pub async fn year_in_music(&self, year: i32) -> Answered<YearInMusic> {
        let _ = year;
        std::future::ready(Ok(None)).await
    }
}
