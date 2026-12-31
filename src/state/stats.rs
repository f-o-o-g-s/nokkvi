//! The Stats view's numbers and which period they are of.

use std::sync::Arc;

use nokkvi_data::types::{
    history::Day,
    play_record::RecordStats,
    stats::{Period, PeriodKind, Stats},
};

use crate::View;

/// What a run of the numbers was worked out from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StatsStamp {
    pub period: Period,
    /// `HistoryState::log_revision` at the time.
    pub log_revision: u64,
    pub today: Day,
}

#[derive(Debug)]
pub struct StatsState {
    pub period: Period,
    /// The numbers on show, and what of.
    pub shown: Option<(StatsStamp, Arc<Stats>)>,
    /// nokkvi's own play record over the same period.
    pub record: Option<Arc<RecordStats>>,
    /// The run on its way: one at a time.
    pub run: Option<StatsStamp>,
    /// The run that came to nothing, not to be tried over and over.
    pub failed: Option<StatsStamp>,
}

impl Default for StatsState {
    fn default() -> Self {
        Self {
            period: Period::holding(PeriodKind::default(), Day::today()),
            shown: None,
            record: None,
            run: None,
            failed: None,
        }
    }
}

impl StatsState {
    /// The end of a session: the numbers are one account's.
    pub fn reset_for_session(&mut self) {
        *self = Self::default();
    }
}

/// The lists of Most Played.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum TopTab {
    #[default]
    Songs,
    Artists,
    Albums,
    Genres,
}

/// A place the ring can be, by what it is: the numbers can be worked out again
/// under it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum StopKey {
    Period,
    Tiles,
    Chart,
    MostPlayed,
    /// An entry of a list, by its id.
    Row(TopTab, String),
    Hours,
    NewArtist(String),
    Record,
}

/// Where Escape leads back to from the view Stats opened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatsReturn {
    pub opened: View,
    pub stop: StopKey,
}
