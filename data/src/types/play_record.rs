//! nokkvi's own play record: how long each play was really heard, and how it
//! ended. Kept on this PC only (`services::play_record_store`).

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::types::{
    history::{Day, DaySpan, day_of},
    stats::Ranked,
};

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

impl PlayRow {
    /// When it began, in unix seconds.
    pub fn started_at(&self) -> i64 {
        self.started_ms.div_euclid(1000)
    }
}

/// What is to be done to the kept record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecordWrite {
    /// Write the row, over an earlier state of the same play.
    Put(PlayRow),
    /// Delete the play that began at this `started_ms`.
    Delete(i64),
    /// Delete every row of the account.
    Clear,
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

/// What `rows` (the oldest first) add up to, those that began on one of `days`
/// (both ends among them) or all.
pub fn record_stats(rows: &[PlayRow], days: Option<(Day, Day)>) -> RecordStats {
    let mut stats = RecordStats {
        since: rows.first().and_then(|row| day_of(row.started_at())),
        ..RecordStats::default()
    };
    let span = match days {
        Some((first, last)) => match (DaySpan::of(first), DaySpan::of(last)) {
            (Some(first), Some(last)) => first.from..last.to,
            // Days no calendar has: nothing was played on them.
            _ => return stats,
        },
        None => i64::MIN..i64::MAX,
    };
    let mut songs: HashMap<&str, (Ranked, u32)> = HashMap::new();
    for row in rows.iter().filter(|row| span.contains(&row.started_at())) {
        let seconds = u64::from(row.seconds);
        let (id, title, artist) = match &row.what {
            Heard::Radio { .. } => {
                stats.radio += seconds;
                continue;
            }
            Heard::Song {
                id, title, artist, ..
            } => (id, title, artist),
        };
        stats.heard += seconds;
        stats.plays += 1;
        let (song, skips) = songs.entry(id).or_default();
        song.plays += 1;
        song.seconds += seconds;
        // In the words of its latest play.
        song.name.clone_from(title);
        song.by.clone_from(artist);
        song.last = row.started_at();
        match row.ended {
            Some(HowEnded::Finished) => stats.finished += 1,
            Some(HowEnded::Skipped) => {
                stats.skipped += 1;
                *skips += 1;
            }
            Some(HowEnded::Stopped) | None => {}
        }
    }
    stats.most_skipped = songs
        .into_iter()
        .filter(|(_, (_, skips))| *skips >= 2)
        .map(|(id, (mut song, skips))| {
            song.id = Some(id.to_owned());
            song.cover_song = Some(id.to_owned());
            (song, skips)
        })
        .collect();
    stats.most_skipped.sort_by(|(a, a_skips), (b, b_skips)| {
        b_skips
            .cmp(a_skips)
            .then_with(|| b.last.cmp(&a.last))
            .then_with(|| a.id.cmp(&b.id))
    });
    stats
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Noon of a day in March 2026, so that no zone moves it to another day.
    fn noon(day: u32) -> i64 {
        DaySpan::of(Day::new(2026, 3, day)).unwrap().from + 12 * 3600
    }

    fn song(at: i64, id: &str, seconds: u32, ended: Option<HowEnded>) -> PlayRow {
        PlayRow {
            started_ms: at * 1000 + 7,
            what: Heard::Song {
                id: id.to_owned(),
                title: format!("Title {id}"),
                artist: format!("Artist {id}"),
                album: "Album".to_owned(),
                length: 200,
            },
            seconds,
            left_at: seconds,
            ended,
        }
    }

    fn radio(at: i64, seconds: u32) -> PlayRow {
        PlayRow {
            started_ms: at * 1000,
            what: Heard::Radio {
                station: "Station".to_owned(),
            },
            seconds,
            left_at: 0,
            ended: Some(HowEnded::Stopped),
        }
    }

    #[test]
    fn seconds_and_ends_are_added_up_and_radio_stands_apart() {
        use HowEnded::{Finished, Skipped, Stopped};
        let rows = [
            radio(noon(1), 1000),
            song(noon(2), "a", 200, Some(Finished)),
            song(noon(2) + 300, "b", 10, Some(Skipped)),
            song(noon(3), "c", 31, Some(Stopped)),
            // A crash: neither finished nor skipped.
            song(noon(4), "c", 60, None),
        ];
        let stats = record_stats(&rows, None);
        assert_eq!(stats.since, Some(Day::new(2026, 3, 1)));
        assert_eq!((stats.heard, stats.radio), (301, 1000));
        assert_eq!((stats.plays, stats.finished, stats.skipped), (4, 1, 1));
        assert_eq!(stats.most_skipped, [], "one skip is no habit");
    }

    #[test]
    fn the_days_asked_for_are_both_counted_and_since_stays() {
        let rows: Vec<PlayRow> = (1..=5)
            .map(|day| song(noon(day), "a", 1 << day, None))
            .collect();
        let days = (Day::new(2026, 3, 2), Day::new(2026, 3, 4));
        let stats = record_stats(&rows, Some(days));
        assert_eq!((stats.plays, stats.heard), (3, 4 + 8 + 16));
        assert_eq!(stats.since, Some(Day::new(2026, 3, 1)));
        assert_eq!(record_stats(&[], None), RecordStats::default());
    }

    #[test]
    fn the_most_skipped_come_first_then_the_one_heard_last() {
        let skipped = |at, id: &str| song(at, id, 5, Some(HowEnded::Skipped));
        let mut renamed = skipped(noon(9), "twice-late");
        if let Heard::Song { title, .. } = &mut renamed.what {
            *title = "New title".to_owned();
        }
        let rows = [
            skipped(noon(1), "thrice"),
            skipped(noon(1) + 10, "thrice"),
            skipped(noon(1) + 20, "thrice"),
            skipped(noon(2), "twice-early"),
            skipped(noon(3), "twice-late"),
            skipped(noon(4), "twice-early"),
            skipped(noon(5), "once"),
            renamed,
        ];
        let stats = record_stats(&rows, None);
        let order: Vec<(&str, u32)> = stats
            .most_skipped
            .iter()
            .map(|(song, skips)| (song.id.as_deref().unwrap(), *skips))
            .collect();
        assert_eq!(
            order,
            [("thrice", 3), ("twice-late", 2), ("twice-early", 2)]
        );
        let late = &stats.most_skipped[1].0;
        assert_eq!(late.name, "New title");
        assert_eq!((late.plays, late.seconds, late.last), (2, 10, noon(9)));
        assert_eq!(late.cover_song.as_deref(), Some("twice-late"));
    }
}
