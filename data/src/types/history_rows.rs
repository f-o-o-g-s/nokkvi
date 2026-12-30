//! The rows of the History view, worked out from the plays in one pure
//! function: which days there are, which plays stand under each, what a search
//! leaves of them.
//!
//! The view keeps the answer and draws it, in slots and as a list alike, so a
//! row's index means the same everywhere. It is worked out again when the
//! plays, the songs, the search or the folded days change, never while drawing.

use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

use crate::types::history::{Day, DaySpan, EARLIEST_PLAY, HistorySong, Play, PlayTrack};

/// One row of the History view.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HistoryRow {
    /// The heading over a day's plays.
    Day {
        day: Day,
        /// Where the day's plays start in [`HistoryRows::shown`].
        first: usize,
        /// How many of them the search leaves, on show or folded away.
        plays: usize,
        folded: bool,
    },
    /// The play at this place in the log.
    Play(usize),
}

impl HistoryRow {
    /// Whether the row can be ticked: one that stands for others below it can't.
    pub fn takes_tick(&self) -> bool {
        match self {
            Self::Day { .. } => false,
            Self::Play(_) => true,
        }
    }
}

/// What the user asked to see of the log.
#[derive(Debug, Clone, Copy)]
pub struct HistoryFilter<'a> {
    /// The search as typed. A play matches by its song's title, artist or
    /// album.
    pub query: &'a str,
    /// The days whose plays are folded away.
    pub folded: &'a HashSet<Day>,
}

/// The rows, and how many plays they stand for.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HistoryRows {
    pub rows: Vec<HistoryRow>,
    /// The plays the search leaves, by their place in the log and newest
    /// first, those of folded days too: a heading's plays are a run of these.
    pub shown: Vec<usize>,
    /// Plays there are to search: every one whose song is known.
    pub known: usize,
}

/// The rows for `plays`, which come newest first. A play of a song that is not
/// in `songs` is left out: its details are still on their way, or the library
/// lost it. So is one from before [`EARLIEST_PLAY`].
pub fn build_rows(
    plays: &[Play],
    songs: &HashMap<String, Arc<HistorySong>>,
    filter: HistoryFilter<'_>,
) -> HistoryRows {
    let query = filter.query.trim().to_lowercase();
    let mut built = HistoryRows::default();
    // The day the last row belongs to, and the row of its heading.
    let mut open: Option<(DaySpan, usize)> = None;
    for (index, play) in plays.iter().enumerate() {
        if play.at < EARLIEST_PLAY {
            break;
        }
        let matches = match &play.track {
            PlayTrack::Library(id) => match songs.get(id) {
                Some(song) => song.searchable_lower.contains(&query),
                None => continue,
            },
            PlayTrack::Unmatched(text) => {
                query.is_empty()
                    || [Some(&text.title), Some(&text.artist), text.album.as_ref()]
                        .into_iter()
                        .flatten()
                        .any(|name| name.to_lowercase().contains(&query))
            }
        };
        built.known += 1;
        if !matches {
            continue;
        }
        let day = match open {
            Some((span, _)) if span.holds(play.at) => Some(span),
            _ => DaySpan::around(play.at),
        };
        let Some(span) = day else {
            continue;
        };
        let heading = match open {
            // Clocks that went back over midnight can put an earlier play on
            // the later date: a day has one heading.
            Some((opened, heading)) if opened.day <= span.day => heading,
            _ => {
                let heading = built.rows.len();
                built.rows.push(HistoryRow::Day {
                    day: span.day,
                    first: built.shown.len(),
                    plays: 0,
                    folded: filter.folded.contains(&span.day),
                });
                open = Some((span, heading));
                heading
            }
        };
        built.shown.push(index);
        if let Some(HistoryRow::Day { plays, folded, .. }) = built.rows.get_mut(heading) {
            *plays += 1;
            if *folded {
                continue;
            }
        }
        built.rows.push(HistoryRow::Play(index));
    }
    built
}

#[cfg(test)]
mod tests {
    use chrono::{Local, NaiveDate};

    use super::{HistoryRow::Play as Row, *};
    use crate::types::{
        history::{ListenText, PlayId},
        song::Song,
    };

    /// 2026-12-`day` at `hour`:00, local.
    fn at(day: u32, hour: u32) -> i64 {
        at_date(2026, 12, day, hour)
    }

    fn at_date(year: i32, month: u32, day: u32, hour: u32) -> i64 {
        NaiveDate::from_ymd_opt(year, month, day)
            .and_then(|d| d.and_hms_opt(hour, 0, 0))
            .and_then(|t| t.and_local_timezone(Local).earliest())
            .expect("a real local time")
            .timestamp()
    }

    fn play(id: i64, at: i64, song: &str) -> Play {
        Play {
            id: PlayId::Server(id),
            at,
            track: PlayTrack::Library(song.to_owned()),
        }
    }

    fn songs() -> HashMap<String, Arc<HistorySong>> {
        [
            ("bus", "Night Bus", "The Examples", "Demo Tape"),
            ("tea", "Green Tea", "Sample Trio", "Kettle Songs"),
            ("red", "Red", "The Examples", "Colours"),
        ]
        .into_iter()
        .map(|(id, title, artist, album)| {
            let song = Song {
                id: id.to_owned(),
                title: title.to_owned(),
                artist: artist.to_owned(),
                album: album.to_owned(),
                ..Song::default()
            };
            (id.to_owned(), Arc::new(HistorySong::new(song, false, None)))
        })
        .collect()
    }

    fn heading(day: u32, first: usize, plays: usize, folded: bool) -> HistoryRow {
        HistoryRow::Day {
            day: Day::new(2026, 12, day),
            first,
            plays,
            folded,
        }
    }

    fn rows(plays: &[Play], query: &str, folded: &[Day]) -> HistoryRows {
        let folded = folded.iter().copied().collect();
        build_rows(
            plays,
            &songs(),
            HistoryFilter {
                query,
                folded: &folded,
            },
        )
    }

    fn log() -> Vec<Play> {
        vec![
            play(9, at(30, 10), "bus"),
            play(8, at(30, 0), "tea"),
            play(7, at(29, 23), "bus"),
            play(6, at(29, 22), "bus"),
            play(5, at(27, 9), "red"),
        ]
    }

    #[test]
    fn plays_stand_under_their_days_a_repeat_as_its_own_row() {
        let built = rows(&log(), "", &[]);
        assert_eq!(
            built.rows,
            [
                heading(30, 0, 2, false),
                Row(0),
                Row(1),
                heading(29, 2, 2, false),
                Row(2),
                Row(3),
                heading(27, 4, 1, false),
                Row(4),
            ]
        );
        assert_eq!((built.shown, built.known), (vec![0, 1, 2, 3, 4], 5));
    }

    #[test]
    fn a_folded_day_keeps_its_heading_and_its_count() {
        let built = rows(&log(), "", &[Day::new(2026, 12, 29)]);
        assert_eq!(
            built.rows,
            [
                heading(30, 0, 2, false),
                Row(0),
                Row(1),
                heading(29, 2, 2, true),
                heading(27, 4, 1, false),
                Row(4),
            ]
        );
        assert_eq!(built.shown, [0, 1, 2, 3, 4], "folded plays still count");
    }

    #[test]
    fn a_search_goes_over_title_artist_and_album_and_drops_empty_days() {
        for (query, shown) in [
            ("night", &[0, 2, 3][..]),
            ("SAMPLE trio", &[1]),
            ("  colours ", &[4]),
            ("the examples", &[0, 2, 3, 4]),
            ("nothing here", &[]),
        ] {
            let built = rows(&log(), query, &[]);
            let found: Vec<_> = built
                .rows
                .iter()
                .filter_map(|row| match row {
                    Row(index) => Some(*index),
                    HistoryRow::Day { .. } => None,
                })
                .collect();
            assert_eq!(found, shown, "{query}");
            assert_eq!((&built.shown[..], built.known), (shown, 5), "{query}");
        }
        assert_eq!(
            rows(&log(), "tea", &[]).rows,
            [heading(30, 0, 1, false), Row(1)]
        );
    }

    /// The first load knows the newest songs first.
    #[test]
    fn a_play_waits_for_its_song_and_one_without_a_clock_stays_out() {
        let plays = [
            play(3, at(30, 9), "unheard of"),
            play(2, at(30, 8), "tea"),
            play(1, -31_536_000, "tea"),
        ];
        let built = rows(&plays, "", &[]);
        assert_eq!(built.rows, [heading(30, 0, 1, false), Row(1)]);
        assert_eq!((built.shown, built.known), (vec![1], 1));
        assert_eq!(rows(&plays[..1], "", &[]), HistoryRows::default());
    }

    /// New Year, and the same date a year apart.
    #[test]
    fn a_day_belongs_to_its_year() {
        let plays = [
            play(3, at_date(2027, 1, 1, 0), "tea"),
            play(2, at(31, 23), "tea"),
            play(1, at_date(2025, 12, 31, 23), "tea"),
        ];
        let days: Vec<_> = rows(&plays, "", &[])
            .rows
            .into_iter()
            .filter_map(|row| match row {
                HistoryRow::Day { day, .. } => Some((day.year, day.month, day.day)),
                Row(_) => None,
            })
            .collect();
        assert_eq!(days, [(2027, 1, 1), (2026, 12, 31), (2025, 12, 31)]);
    }

    #[test]
    fn a_listen_the_library_lacks_is_searched_by_its_own_words() {
        let listen = |album: Option<&str>| Play {
            id: PlayId::Listen {
                at: at(30, 9),
                msid: "m".to_owned(),
            },
            at: at(30, 9),
            track: PlayTrack::Unmatched(ListenText {
                title: "Far Away".to_owned(),
                artist: "Nobody Here".to_owned(),
                album: album.map(str::to_owned),
                recording_mbid: None,
            }),
        };
        let plays = [listen(Some("Lost Tapes")), listen(None)];
        assert_eq!(rows(&plays, "", &[]).shown.len(), 2);
        assert_eq!(rows(&plays, "nobody", &[]).shown.len(), 2);
        assert_eq!(rows(&plays, "lost tapes", &[]).shown.len(), 1);
    }
}
