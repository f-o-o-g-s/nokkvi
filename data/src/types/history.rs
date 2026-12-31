//! Listening history: one [`Play`] per time a song was listened to.
//!
//! Two sources give the same shape: Navidrome's own log
//! (`services::api::scrobble_log`) and ListenBrainz
//! (`services::listenbrainz_history`). A play names a library song by id, or
//! carries the listen's own text when the library has no such song.
//!
//! The UI crate has no chrono, so days, clock times and their wording come
//! from here as finished values. A day is a local calendar day: it is asked of
//! the calendar and never counted as 86,400 seconds, which a daylight-saving
//! change breaks.

use chrono::{DateTime, Datelike, Local, LocalResult, NaiveDate, NaiveDateTime, TimeDelta};
use serde::{Deserialize, Serialize};

use crate::types::song::Song;

/// Plays stamped earlier than this are left out of the view: a client with no
/// clock submits 1969 or 1970. 2000-01-01T00:00:00Z.
pub const EARLIEST_PLAY: i64 = 946_684_800;

crate::define_labeled_enum! {
    /// Where the plays in the History view come from.
    #[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
    pub enum HistorySource {
        /// Navidrome's play log (`GET /api/scrobble`, 0.64 and newer).
        #[default]
        #[serde(rename = "server")]
        Server { label: "Server", wire: "server" },
        #[serde(rename = "listenbrainz")]
        ListenBrainz { label: "ListenBrainz", wire: "listenbrainz" },
    }
}

impl HistorySource {
    pub const ALL: [Self; 2] = [Self::Server, Self::ListenBrainz];
}

/// What tells one play from every other play of its source.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum PlayId {
    /// Navidrome's row id. Shared by every user of the server, so one user's
    /// ids have gaps.
    Server(i64),
    /// ListenBrainz has no row id: the second and the message id of what was
    /// submitted.
    Listen { at: i64, msid: String },
}

/// One time a song was played.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Play {
    pub id: PlayId,
    /// When, in unix seconds.
    pub at: i64,
    pub track: PlayTrack,
}

/// What was played.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlayTrack {
    /// A library song, by id. Its details are a [`HistorySong`] kept beside
    /// the log, once per song.
    Library(String),
    /// A listen that matches no library song.
    Unmatched(ListenText),
}

impl PlayTrack {
    /// The library song's id.
    pub fn song_id(&self) -> Option<&str> {
        match self {
            Self::Library(id) => Some(id),
            Self::Unmatched(_) => None,
        }
    }
}

/// A listen in its own words.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ListenText {
    pub title: String,
    pub artist: String,
    pub album: Option<String>,
    /// The MusicBrainz recording id the player sent, from the file it played.
    pub recording_mbid: Option<String>,
    /// The recording Last.fm or ListenBrainz took the listen for by its words,
    /// which can be another version of the song.
    pub guessed_mbid: Option<String>,
    /// The song's length in seconds, when the player sent it.
    pub length: Option<u32>,
}

/// An artist or a genre a song names.
#[derive(Debug, Clone, PartialEq, Eq, bincode_next::Encode, bincode_next::Decode)]
pub struct Credit {
    pub id: String,
    pub name: String,
}

impl Credit {
    /// The one of `id` and `name`, where both say something.
    fn of(id: Option<&str>, name: Option<&str>) -> Option<Self> {
        let said = |text: Option<&str>| text.filter(|text| !text.is_empty()).map(str::to_owned);
        Some(Self {
            id: said(id)?,
            name: said(name)?,
        })
    }
}

/// A library song as the history keeps it: once, however often it was played.
///
/// `song` is a full [`Song`] without its `tags`, `participants` and `comment`
/// (the bulk of a row, and read by nothing here), so queueing, menus, stars
/// and hearts work on it unchanged.
#[derive(Debug, Clone, Default, bincode_next::Encode, bincode_next::Decode)]
pub struct HistorySong {
    pub song: Song,
    /// The library still knows the song but its file is gone, so it can't be
    /// played.
    pub file_missing: bool,
    /// The song's MusicBrainz recording id, which a ListenBrainz listen is
    /// matched by first.
    pub recording_mbid: Option<String>,
    /// Title, artist and album, lowercased for the search.
    pub searchable_lower: String,
    /// Its artists, each once.
    pub artists: Vec<Credit>,
    pub genres: Vec<Credit>,
    /// How often it was played before the server kept a log. `None`: not
    /// known.
    pub before_log: Option<u32>,
}

impl HistorySong {
    /// Keep `song` for the history, dropping what the history never reads.
    pub fn new(mut song: Song, file_missing: bool, recording_mbid: Option<String>) -> Self {
        song.tags = None;
        song.participants = None;
        song.comment = None;
        let artist = Credit::of(song.artist_id.as_deref(), Some(&song.artist));
        // A row says its genre's name alone.
        let genre = Credit::of(song.genre.as_deref(), song.genre.as_deref());
        let searchable_lower =
            crate::utils::search::build_searchable_lower(&[&song.title, &song.artist, &song.album]);
        Self {
            song,
            file_missing,
            recording_mbid: recording_mbid.filter(|id| !id.is_empty()),
            searchable_lower,
            artists: artist.into_iter().collect(),
            genres: genre.into_iter().collect(),
            before_log: None,
        }
    }
}

impl HistorySong {
    /// The artists and genres the server lists for it, each once: an artist
    /// comes again with every sub role. Where it lists none, those of
    /// [`Self::new`] stay.
    #[must_use]
    pub fn credited(
        mut self,
        artists: impl Iterator<Item = Credit>,
        genres: impl Iterator<Item = Credit>,
    ) -> Self {
        fn each_once(credits: impl Iterator<Item = Credit>) -> Vec<Credit> {
            let mut kept: Vec<Credit> = Vec::new();
            for credit in credits {
                let says = !credit.id.is_empty() && !credit.name.is_empty();
                if says && kept.iter().all(|other| other.id != credit.id) {
                    kept.push(credit);
                }
            }
            kept
        }
        let (artists, genres) = (each_once(artists), each_once(genres));
        if !artists.is_empty() {
            self.artists = artists;
        }
        if !genres.is_empty() {
            self.genres = genres;
        }
        self
    }
}

/// A local calendar day.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Day {
    pub year: i32,
    pub month: u32,
    pub day: u32,
}

impl Day {
    pub const fn new(year: i32, month: u32, day: u32) -> Self {
        Self { year, month, day }
    }

    /// Today, by the local clock.
    pub fn today() -> Self {
        Self::of_date(Local::now().date_naive())
    }

    fn of_date(date: NaiveDate) -> Self {
        Self::new(date.year(), date.month(), date.day())
    }

    /// Days since Sunday.
    pub fn weekday(self) -> usize {
        self.date()
            .map_or(0, |date| date.weekday().num_days_from_sunday() as usize)
    }

    pub(crate) fn date(self) -> Option<NaiveDate> {
        NaiveDate::from_ymd_opt(self.year, self.month, self.day)
    }
}

/// The local day `at` (unix seconds) falls on; `None` for a time no calendar
/// holds.
pub fn day_of(at: i64) -> Option<Day> {
    Some(Day::of_date(local(at)?.date_naive()))
}

/// The unix second of a time as Navidrome writes one (`playDate`).
pub fn unix_of(written: &str) -> Option<i64> {
    Some(DateTime::parse_from_rfc3339(written).ok()?.timestamp())
}

/// The clock time of a play. The one place that decides how it reads.
pub fn clock_text(at: i64) -> String {
    local(at).map_or_else(String::new, |t| t.format("%H:%M").to_string())
}

/// A day header's title and the dim note beside it: "Today" with its date, or
/// the date itself and no note. The number of plays is the caller's to add.
/// Another year than `today`'s is named.
pub fn day_label(day: Day, today: Day) -> (String, String) {
    let Some(date) = day.date() else {
        return (String::new(), String::new());
    };
    let format = if day.year == today.year {
        "%A, %B %-d"
    } else {
        "%A, %B %-d, %Y"
    };
    let written = date.format(format).to_string();
    let days_ago = today.date().map(|t| (t - date).num_days());
    match days_ago {
        Some(0) => ("Today".to_owned(), written),
        Some(1) => ("Yesterday".to_owned(), written),
        _ => (written, String::new()),
    }
}

/// The seconds a local day covers: `from` up to, and not with, `to`. A log in
/// time order asks the calendar once per day with it, rather than once per
/// play.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DaySpan {
    pub day: Day,
    pub from: i64,
    pub to: i64,
}

impl DaySpan {
    /// The seconds of `day`; `None` for a date no calendar has.
    pub fn of(day: Day) -> Option<Self> {
        let date = day.date()?;
        Some(Self {
            day,
            from: first_second(date)?,
            to: first_second(date.succ_opt()?)?,
        })
    }

    /// The day `at` falls on.
    pub fn around(at: i64) -> Option<Self> {
        let date = local(at)?.date_naive();
        Some(Self {
            day: Day::of_date(date),
            from: first_second(date)?,
            to: first_second(date.succ_opt()?)?,
        })
    }

    pub fn holds(&self, at: i64) -> bool {
        (self.from..self.to).contains(&at)
    }
}

pub(super) fn local(at: i64) -> Option<DateTime<Local>> {
    Some(DateTime::from_timestamp(at, 0)?.with_timezone(&Local))
}

/// The first second of `date` in the local zone, or of the date after it where
/// the zone skipped `date` whole. Where the clocks jump over midnight the day
/// starts after the jump; where they go back over it, at the first moment whose
/// own date is `date`: that is the earlier one if midnight comes twice, and the
/// later one if the earlier still belongs to the day before.
fn first_second(date: NaiveDate) -> Option<i64> {
    /// A skipped date and the longest jump over a midnight after it.
    const QUARTERS: i64 = 27 * 4;
    let midnight: NaiveDateTime = date.and_hms_opt(0, 0, 0)?;
    (0..=QUARTERS).find_map(|quarters| {
        let clock = midnight + TimeDelta::minutes(15 * quarters);
        // Of a time that comes twice, chrono names either one first.
        let twice = match clock.and_local_timezone(Local) {
            LocalResult::Single(t) => [Some(t), None],
            LocalResult::Ambiguous(one, other) => [Some(one), Some(other)],
            LocalResult::None => [None, None],
        };
        twice
            .into_iter()
            .flatten()
            .map(|t| t.timestamp())
            .filter(|at| local(*at).is_some_and(|t| t.date_naive() >= date))
            .min()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(year: i32, month: u32, day: u32, hour: u32, minute: u32) -> i64 {
        NaiveDate::from_ymd_opt(year, month, day)
            .and_then(|d| d.and_hms_opt(hour, minute, 0))
            .and_then(|t| t.and_local_timezone(Local).earliest())
            .expect("a real local time")
            .timestamp()
    }

    #[test]
    fn a_play_belongs_to_its_local_day_and_reads_as_a_24_hour_clock() {
        assert_eq!(
            day_of(at(2026, 12, 29, 23, 59)),
            Some(Day::new(2026, 12, 29))
        );
        assert_eq!(day_of(at(2026, 12, 30, 0, 1)), Some(Day::new(2026, 12, 30)));
        assert_eq!(clock_text(at(2026, 12, 29, 21, 5)), "21:05");
        assert_eq!(day_of(i64::MAX), None);
        assert_eq!(clock_text(i64::MAX), "");
    }

    #[test]
    fn a_day_is_named_from_today() {
        let today = Day::new(2027, 1, 1);
        let label = |day| day_label(day, today);
        assert_eq!(
            label(today),
            ("Today".to_owned(), "Friday, January 1".to_owned())
        );
        assert_eq!(
            label(Day::new(2026, 12, 31)),
            (
                "Yesterday".to_owned(),
                "Thursday, December 31, 2026".to_owned()
            )
        );
        assert_eq!(
            label(Day::new(2026, 12, 28)),
            ("Monday, December 28, 2026".to_owned(), String::new())
        );
        assert_eq!(
            day_label(Day::new(2026, 12, 28), Day::new(2026, 12, 30)).0,
            "Monday, December 28"
        );
    }

    /// The year [`day_spans_cover_a_year_without_gaps`] walks, when a zone's
    /// own year is the point.
    const YEAR_WALKED: &str = "NOKKVI_TEST_YEAR";

    /// Every day of a year, both clock changes included wherever the tests
    /// run: the spans touch, and every quarter of an hour is in the span of its
    /// own day.
    #[test]
    fn day_spans_cover_a_year_without_gaps() {
        let year = std::env::var(YEAR_WALKED).map_or(2026, |year| year.parse().expect("a year"));
        let mut span = DaySpan::around(at(year, 1, 1, 12, 0)).expect("a day");
        for _ in 0..366 {
            for at in (span.from..span.to).step_by(900).chain([span.to - 1]) {
                assert_eq!(day_of(at), Some(span.day), "{at}");
                assert_eq!(DaySpan::around(at), Some(span), "{at}");
            }
            assert!(!span.holds(span.to));
            let next = DaySpan::around(span.to).expect("the next day");
            assert_eq!(next.from, span.to);
            assert!(next.day > span.day);
            span = next;
        }
    }

    /// The same where a midnight comes twice (Havana, the Azores), where the
    /// clocks go back from it into the day before (Santiago, Beirut), and where
    /// a whole date was skipped (Apia, 2011-12-30). The zone is read once a
    /// process, so each is a run of its own.
    #[test]
    fn day_spans_hold_in_zones_that_change_at_midnight() {
        let mut walked = 0;
        for (zone, year) in [
            ("America/Havana", "2025"),
            ("Atlantic/Azores", "2025"),
            ("America/Santiago", "2025"),
            ("Asia/Beirut", "2025"),
            ("Pacific/Apia", "2011"),
        ] {
            if !std::path::Path::new("/usr/share/zoneinfo")
                .join(zone)
                .exists()
            {
                continue;
            }
            let run = std::process::Command::new(std::env::current_exe().expect("this test"))
                .args(["day_spans_cover_a_year_without_gaps", "--nocapture"])
                .env("TZ", zone)
                .env(YEAR_WALKED, year)
                .output()
                .expect("it runs");
            let said = String::from_utf8_lossy(&run.stdout);
            let failed = String::from_utf8_lossy(&run.stderr);
            assert!(run.status.success(), "{zone}: {failed}");
            assert!(said.contains("1 passed"), "{zone}: {said}");
            walked += 1;
        }
        assert!(walked > 0, "no zone files here: nothing was tested");
    }

    /// The names in config.toml and app.redb.
    #[test]
    fn a_source_is_saved_by_a_name_of_its_own() {
        let saved = HistorySource::ALL.map(|source| serde_json::json!(source));
        assert_eq!(saved, ["server", "listenbrainz"]);
        for (source, name) in HistorySource::ALL.into_iter().zip(saved) {
            assert_eq!(source.to_string(), name);
            assert_eq!(
                serde_json::from_value::<HistorySource>(name).ok(),
                Some(source)
            );
        }
    }

    #[test]
    fn a_kept_song_is_slim_and_searchable() {
        let song = Song {
            id: "s1".to_owned(),
            title: "Night Bus".to_owned(),
            artist: "The Examples".to_owned(),
            album: "Demo Tape".to_owned(),
            suffix: Some("flac".to_owned()),
            comment: Some("ripped by hand".to_owned()),
            tags: Some(std::collections::HashMap::new()),
            participants: Some(std::collections::HashMap::new()),
            ..Song::default()
        };
        let kept = HistorySong::new(song, true, Some(String::new()));
        assert!(kept.song.tags.is_none() && kept.song.participants.is_none());
        assert_eq!(kept.song.comment, None);
        assert_eq!(kept.song.suffix.as_deref(), Some("flac"));
        assert_eq!(
            kept.recording_mbid, None,
            "an empty id would match every untagged listen"
        );
        for word in ["night bus", "examples", "demo tape"] {
            assert!(kept.searchable_lower.contains(word));
        }
    }
}
