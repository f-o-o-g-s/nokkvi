//! The rows of the History view, worked out from the plays in one pure
//! function: which days there are, which plays stand under each, what a search
//! leaves of them.
//!
//! The view keeps the answer and draws it, in slots and as a list alike, so a
//! row's index means the same everywhere. It is worked out again when the
//! plays, the songs, the search or the folded days change, never while drawing.

use std::{
    collections::{HashMap, HashSet},
    ops::Range,
    sync::Arc,
};

use crate::types::history::{Day, DaySpan, EARLIEST_PLAY, HistorySong, Play, PlayId, PlayTrack};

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
    /// Plays of one album in a row, a day's at most: one row for them all.
    Run {
        /// Where they start in [`HistoryRows::shown`], the newest first.
        first: usize,
        plays: usize,
        /// Its plays follow, a [`Self::InRun`] each.
        open: bool,
    },
    /// The play at this place in the log, under its open run.
    InRun(usize),
    /// The last line of a log that goes on: older plays are still to be read.
    /// [`build_rows`] makes none, not knowing of any.
    More,
}

impl HistoryRow {
    /// The place in the log of a row that is one play.
    pub fn play(&self) -> Option<usize> {
        match self {
            Self::Play(play) | Self::InRun(play) => Some(*play),
            Self::Day { .. } | Self::Run { .. } | Self::More => None,
        }
    }

    /// The plays a day or a run stands for, as places in
    /// [`HistoryRows::shown`].
    pub fn holds(&self) -> Option<Range<usize>> {
        match self {
            Self::Day { first, plays, .. } | Self::Run { first, plays, .. } => {
                Some(*first..first + plays)
            }
            Self::Play(_) | Self::InRun(_) | Self::More => None,
        }
    }
}

impl HistoryRow {
    /// Whether the row can be ticked. A day's heading and an open run can't:
    /// their plays are, one by one, or an unticked one would come back in with
    /// them. A closed run is ticked for all of its plays.
    pub fn takes_tick(&self) -> bool {
        match self {
            Self::Day { .. } | Self::Run { open: true, .. } | Self::More => false,
            Self::Run { open: false, .. } | Self::Play(_) | Self::InRun(_) => true,
        }
    }
}

/// The fewest plays of one album in a row that make a run.
pub const RUN_LEAST: usize = 3;

/// What the user asked to see of the log.
#[derive(Debug, Clone, Copy)]
pub struct HistoryFilter<'a> {
    /// The search as typed. A play matches by its song's title, artist or
    /// album.
    pub query: &'a str,
    /// The days whose plays are folded away.
    pub folded: &'a HashSet<Day>,
    /// The runs that are open, each by any play of it; `None` shows every play
    /// as a row of its own. A search never makes runs: it is about plays.
    pub runs: Option<&'a HashSet<PlayId>>,
    /// Whose plays alone there are to see: the rest are not counted as known
    /// either. They are no runs.
    pub whose: Option<&'a Whose>,
}

/// A song or an artist by its id on the server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Whose {
    Song(String),
    /// Every song that names them among its artists.
    Artist(String),
}

impl Whose {
    /// The one song it is about.
    pub fn song(&self) -> Option<&str> {
        match self {
            Self::Song(id) => Some(id),
            Self::Artist(_) => None,
        }
    }

    fn has(&self, play: &Play, songs: &HashMap<String, Arc<HistorySong>>) -> bool {
        let Some(song) = play.track.song_id() else {
            return false;
        };
        match self {
            Self::Song(id) => id == song,
            Self::Artist(id) => (songs.get(song))
                .is_some_and(|song| song.artists.iter().any(|artist| artist.id == *id)),
        }
    }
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
        if filter.whose.is_some_and(|whose| !whose.has(play, songs)) {
            continue;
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
    if let Some(open) = filter
        .runs
        .filter(|_| query.is_empty() && filter.whose.is_none())
    {
        built.rows = with_runs(&built, plays, songs, open);
    }
    built
}

/// The rows of `built` with each run of an album as one row.
fn with_runs(
    built: &HistoryRows,
    plays: &[Play],
    songs: &HashMap<String, Arc<HistorySong>>,
    open: &HashSet<PlayId>,
) -> Vec<HistoryRow> {
    let album = |play: &usize| {
        let song = songs.get(plays[*play].track.song_id()?)?;
        song.song.album_id.as_deref().filter(|id| !id.is_empty())
    };
    let mut rows = Vec::with_capacity(built.rows.len());
    for heading in &built.rows {
        // The plays of a day come after its heading, in the order of `shown`.
        let HistoryRow::Day { folded, .. } = heading else {
            continue;
        };
        rows.push(*heading);
        let day = heading.holds().filter(|_| !folded).unwrap_or(0..0);
        let mut first = day.start;
        for run in built.shown[day].chunk_by(|a, b| album(a).is_some() && album(a) == album(b)) {
            if run.len() < RUN_LEAST {
                rows.extend(run.iter().map(|play| HistoryRow::Play(*play)));
            } else {
                let open = run.iter().any(|play| open.contains(&plays[*play].id));
                rows.push(HistoryRow::Run {
                    first,
                    plays: run.len(),
                    open,
                });
                rows.extend(
                    run.iter()
                        .filter(|_| open)
                        .map(|play| HistoryRow::InRun(*play)),
                );
            }
            first += run.len();
        }
    }
    rows
}

#[cfg(test)]
mod tests {
    use chrono::{Local, NaiveDate};

    use super::{HistoryRow::Play as Row, *};
    use crate::types::{
        history::{Credit, ListenText, PlayId},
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
                runs: None,
                whose: None,
            },
        )
    }

    /// Two albums over two days: "bus" three times and "red" once (Demo Tape
    /// and Colours are albums "d" and "c"), a day's end between two plays of
    /// "d", and then the album again.
    fn runs(query: &str, folded: &[Day], open: &[i64]) -> HistoryRows {
        let mut songs = songs();
        for (id, album) in [("bus", "d"), ("tea", "d"), ("red", "c")] {
            let kept = Arc::make_mut(songs.get_mut(id).expect("a song"));
            kept.song.album_id = Some(album.to_owned());
        }
        let plays = [
            play(9, at(30, 10), "red"),
            play(8, at(30, 9), "bus"),
            play(7, at(30, 8), "tea"),
            play(6, at(30, 7), "bus"),
            play(5, at(30, 6), "red"),
            play(4, at(30, 5), "tea"),
            play(3, at(30, 4), "bus"),
            play(2, at(29, 23), "tea"),
        ];
        build_rows(
            &plays,
            &songs,
            HistoryFilter {
                query,
                folded: &folded.iter().copied().collect(),
                runs: Some(&open.iter().map(|id| PlayId::Server(*id)).collect()),
                whose: None,
            },
        )
    }

    /// Two in a row are two plays, and so are three with a midnight between.
    #[test]
    fn three_plays_of_an_album_in_a_row_are_one_row() {
        let run = |open| HistoryRow::Run {
            first: 1,
            plays: 3,
            open,
        };
        let closed = [
            heading(30, 0, 7, false),
            Row(0),
            run(false),
            Row(4),
            Row(5),
            Row(6),
            heading(29, 7, 1, false),
            Row(7),
        ];
        let built = runs("", &[], &[]);
        assert_eq!(built.rows, closed);
        assert_eq!((built.shown.len(), built.known), (8, 8), "plays count");
        // Open by any play of it, whichever was its oldest then.
        for id in [8, 7, 6] {
            let rows = runs("", &[], &[id]).rows;
            let opened = [run(true), HistoryRow::InRun(1), HistoryRow::InRun(2)];
            assert_eq!(rows[2..5], opened, "{id}");
            assert_eq!(rows[5..7], [HistoryRow::InRun(3), Row(4)], "{id}");
        }
        assert_eq!(runs("", &[], &[9]).rows, closed, "a play of no run");
        let folded = runs("", &[Day::new(2026, 12, 30)], &[7]).rows;
        assert_eq!(folded, [heading(30, 0, 7, true), closed[6], closed[7]]);
    }

    #[test]
    fn a_search_and_songs_without_an_album_make_no_runs() {
        let plays_alone = |built: HistoryRows| {
            let mut rows = built.rows.iter();
            rows.all(|row| matches!(row, Row(_) | HistoryRow::Day { .. }))
        };
        assert!(plays_alone(runs("demo", &[], &[7])));
        let lone: Vec<_> = (0..4).map(|n| play(9 - n, at(30, 10), "bus")).collect();
        let built = build_rows(
            &lone,
            &songs(),
            HistoryFilter {
                query: "",
                folded: &HashSet::new(),
                runs: Some(&HashSet::new()),
                whose: None,
            },
        );
        assert!(plays_alone(built));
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
                    HistoryRow::Day { .. }
                    | HistoryRow::Run { .. }
                    | HistoryRow::InRun(_)
                    | HistoryRow::More => None,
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
                Row(_) | HistoryRow::Run { .. } | HistoryRow::InRun(_) | HistoryRow::More => None,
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
                ..ListenText::default()
            }),
        };
        let plays = [listen(Some("Lost Tapes")), listen(None)];
        assert_eq!(rows(&plays, "", &[]).shown.len(), 2);
        assert_eq!(rows(&plays, "nobody", &[]).shown.len(), 2);
        assert_eq!(rows(&plays, "lost tapes", &[]).shown.len(), 1);
    }

    /// One song's plays are all there is then: counted, searched, by day.
    #[test]
    fn one_songs_plays_are_all_there_is() {
        let plays = [
            play(4, at(30, 10), "bus"),
            play(3, at(30, 9), "red"),
            play(2, at(29, 8), "red"),
            play(1, at(28, 8), "bus"),
        ];
        let of = |query, song: &str| {
            let whose = Whose::Song(song.to_owned());
            let filter = HistoryFilter {
                query,
                folded: &HashSet::new(),
                runs: Some(&HashSet::new()),
                whose: Some(&whose),
            };
            build_rows(&plays, &songs(), filter)
        };
        let built = of("", "bus");
        let rows = [
            heading(30, 0, 1, false),
            Row(0),
            heading(28, 1, 1, false),
            Row(3),
        ];
        assert_eq!(built.rows, rows);
        assert_eq!((built.known, built.shown), (2, vec![0, 3]));
        let none = of("nothing like it", "bus");
        assert_eq!((none.known, none.shown.len()), (2, 0));
        assert_eq!(of("", "never").known, 0);
    }

    /// An artist's are those of every song that credits them.
    #[test]
    fn an_artists_plays_are_of_all_their_songs() {
        let plays = [
            play(3, at(30, 10), "bus"),
            play(2, at(30, 9), "red"),
            play(1, at(29, 8), "gone"),
        ];
        let mut songs = songs();
        for (song, artists) in [("bus", &["a", "guest"][..]), ("red", &["a"][..])] {
            let made = Arc::make_mut(songs.get_mut(song).expect("a song"));
            made.artists = (artists.iter())
                .map(|id| Credit {
                    id: (*id).to_owned(),
                    name: String::new(),
                })
                .collect();
        }
        let of = |artist: &str| {
            let whose = Whose::Artist(artist.to_owned());
            let filter = HistoryFilter {
                query: "",
                folded: &HashSet::new(),
                runs: None,
                whose: Some(&whose),
            };
            build_rows(&plays, &songs, filter).shown
        };
        assert_eq!(
            (of("a"), of("guest"), of("b")),
            (vec![0, 1], vec![0], vec![])
        );
    }
}
