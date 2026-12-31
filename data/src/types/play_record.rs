//! nokkvi's own play record: how long each play was really heard, and how it
//! ended. Kept on this PC only (`services::play_record_store`).

use serde::{Deserialize, Serialize};

use crate::types::{history::Day, stats::Ranked};

/// How a play came to its end.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HowEnded {
    /// It went on by itself, or was left at 90 % or later.
    Finished,
    /// Another song was picked before that.
    Skipped,
    /// Stop, quit, logout, a station, an error, a crash.
    Stopped,
}

/// What was heard.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Heard {
    /// A song in the words it had then.
    Song {
        id: String,
        #[serde(default)]
        title: String,
        #[serde(default)]
        artist: String,
        #[serde(default)]
        album: String,
        /// In seconds; 0 where it isn't known.
        #[serde(default)]
        length: u32,
    },
    /// One sitting at a station.
    Radio { station: String },
}

/// One play.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlayRow {
    /// When it began, in unix milliseconds: its key.
    pub started_ms: i64,
    pub what: Heard,
    /// The seconds heard, without pauses and jumps.
    #[serde(default)]
    pub seconds: u32,
    /// The place in the song where it was left.
    #[serde(default)]
    pub left_at: u32,
    /// `None` while it plays; kept so by a crash, it reads as stopped.
    #[serde(default)]
    pub ended: Option<HowEnded>,
}

/// What the record adds up to.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RecordStats {
    /// The day of the record's first row, whatever days were asked for.
    pub since: Option<Day>,
    /// Seconds of songs.
    pub heard: u64,
    /// Plays of songs.
    pub plays: u32,
    pub finished: u32,
    pub skipped: u32,
    /// Seconds of radio.
    pub radio: u64,
    /// Songs with two skips or more, and how many: the most skipped first.
    pub most_skipped: Vec<(Ranked, u32)>,
}

/// What `rows` add up to, those of `days` (both among them) or all.
pub fn record_stats(rows: &[PlayRow], days: Option<(Day, Day)>) -> RecordStats {
    let _ = (rows, days);
    RecordStats::default()
}
