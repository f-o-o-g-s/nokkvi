//! Listening stats: what the plays of a period add up to, and a year's recap.
//!
//! Pure: the History's log goes in, finished numbers come out. Going through
//! a long log takes a while, so callers work it out off the UI thread.

mod period;
#[cfg(any(test, feature = "hermetic-test-dirs"))]
pub mod sample;
mod work;
mod year;

use std::{collections::HashMap, sync::Arc};

pub use period::{Period, PeriodKind};
pub(crate) use work::longest_run;
pub use work::{log_reach, recap, recap_year, work_out};
pub use year::{DaySquare, MONTH_NAMES, YearSquares, long_date};

use crate::types::history::{Day, HistorySong, Play};

/// How many entries a list of the most played has.
pub const MOST_LISTED: usize = 100;

/// Fewer plays than this make no recap.
pub const RECAP_PLAYS: u32 = 30;

/// The log the numbers are worked out from: the server's, whole.
#[derive(Debug, Clone, Default)]
pub struct PlaysInput {
    /// Newest first.
    pub plays: Arc<Vec<Play>>,
    pub songs: HashMap<String, Arc<HistorySong>>,
    /// How many songs of the log are still being read: while there are any, the
    /// lists and the hours are too low.
    pub songs_missing: usize,
}

/// A song, artist, album or genre with its plays.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Ranked {
    /// `None`: the library lacks it (a ListenBrainz entry).
    pub id: Option<String>,
    /// The MusicBrainz id ListenBrainz has for one the library lacks, where that
    /// tells it from others of its name.
    pub mbid: Option<String>,
    pub name: String,
    /// The artist of a song or an album.
    pub by: String,
    pub plays: u32,
    /// The lengths of the songs played, summed: an estimate.
    pub seconds: u64,
    /// The song whose cover stands for it.
    pub cover_song: Option<String>,
    /// When it was last played in the period, in unix seconds.
    pub last: i64,
}

/// One bar of the plays over time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bar {
    pub from: Day,
    /// Its last day; `from` where a bar is a day.
    pub to: Day,
    pub plays: u32,
    /// An estimate, as in [`Ranked`].
    pub seconds: u64,
    pub top_album: Option<Ranked>,
}

/// What one bar of the plays over time stands for. The first and the last are
/// cut to the days there are, so a bar's own days don't tell.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum BarSpan {
    Day,
    #[default]
    Month,
    Year,
}

/// An artist never played before the period.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewArtist {
    pub artist: Ranked,
    /// When they were first played, in unix seconds.
    pub first: i64,
    /// The title of the song that was.
    pub first_song: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Totals {
    pub plays: u32,
    /// An estimate, as in [`Ranked`].
    pub seconds: u64,
    pub songs: u32,
    pub artists: u32,
    pub albums: u32,
    pub new_artists: u32,
    /// The most days in a row with a play.
    pub longest_run: u32,
    pub busiest: Option<(Day, u32)>,
    /// The plays of the period before, over the same part of it. `None` where
    /// the log doesn't cover that.
    pub before: Option<u32>,
}

/// What the plays of a period add up to.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Stats {
    pub totals: Totals,
    pub bars: Vec<Bar>,
    /// What each of `bars` stands for.
    pub span: BarSpan,
    /// The four lists go up to [`MOST_LISTED`], the most played first.
    pub songs: Vec<Ranked>,
    pub artists: Vec<Ranked>,
    pub albums: Vec<Ranked>,
    pub genres: Vec<Ranked>,
    /// Plays by weekday (Sunday first) and hour of the day.
    pub hours: Option<[[u32; 24]; 7]>,
    /// The most played first, up to [`MOST_LISTED`].
    pub new_artists: Vec<NewArtist>,
    /// The days with plays, in order.
    pub days: Vec<(Day, u32)>,
}

/// A year in numbers.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Recap {
    pub year: i32,
    /// The log's first day, where it begins in this year.
    pub since: Option<Day>,
    /// The year still runs.
    pub so_far: bool,
    pub stats: Stats,
    /// The most played album of each month; `None` for a month without plays.
    pub months: Vec<Option<Ranked>>,
}

#[cfg(test)]
mod tests;
