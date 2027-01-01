//! What ListenBrainz counts of a user by itself (`GET /1/stats/user/{user}/...`
//! and the year in music). Read-only, through the pace and the errors of
//! [`ListensClient`].
//!
//! What the API does (checked against it on 2026-12-30):
//!
//! - It counts hours to months late, each range by itself. An answer says when
//!   (`last_updated`).
//! - Its days, months and hours are UTC's, and its weeks start on Monday.
//! - `to_ts` is the second after the stretch, except in the bars.
//! - `listening-activity` has the period before in the same list, in front, and
//!   its `from_ts` is where that one starts. A running period ends with the last
//!   whole day.
//! - Numbers it doesn't have are a 204 without a body.
//! - The year in music is 770 KB and names other users too: only the fields
//!   here are read, and the body is neither logged nor kept.

use chrono::{DateTime, Datelike, Days, Local, Months, NaiveDate, Offset};
use serde::{Deserialize, de::DeserializeOwned};

use crate::{
    services::listenbrainz_history::{ListensClient, ListensError, text},
    types::{
        day_picker::Month,
        history::Day,
        stats::{BarSpan, Period, PeriodKind, Totals, longest_run},
    },
};

/// The most entries ListenBrainz gives of a list.
const MOST_ENTRIES: u32 = 100;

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

impl StatsRange {
    fn param(self) -> &'static str {
        match self {
            Self::ThisWeek => "this_week",
            Self::LastWeek => "week",
            Self::ThisMonth => "this_month",
            Self::LastMonth => "month",
            Self::ThisYear => "this_year",
            Self::LastYear => "year",
            Self::AllTime => "all_time",
        }
    }

    /// The first day of the period after the one that starts on `day`; `None`
    /// for all time.
    fn next(self, day: NaiveDate) -> Option<NaiveDate> {
        match self {
            Self::ThisWeek | Self::LastWeek => day.checked_add_days(Days::new(7)),
            Self::ThisMonth | Self::LastMonth => day.checked_add_months(Months::new(1)),
            Self::ThisYear | Self::LastYear => day.checked_add_months(Months::new(12)),
            Self::AllTime => None,
        }
    }
}

impl StatsRange {
    /// The running one of a kind.
    pub fn this(kind: PeriodKind) -> Self {
        match kind {
            PeriodKind::Week => Self::ThisWeek,
            PeriodKind::Month => Self::ThisMonth,
            PeriodKind::Year => Self::ThisYear,
            PeriodKind::AllTime => Self::AllTime,
        }
    }

    pub fn kind(self) -> PeriodKind {
        match self {
            Self::ThisWeek | Self::LastWeek => PeriodKind::Week,
            Self::ThisMonth | Self::LastMonth => PeriodKind::Month,
            Self::ThisYear | Self::LastYear => PeriodKind::Year,
            Self::AllTime => PeriodKind::AllTime,
        }
    }

    /// What each bar of [`ListensClient::activity`] stands for.
    pub fn bar_span(self) -> BarSpan {
        match self.kind() {
            PeriodKind::Week | PeriodKind::Month => BarSpan::Day,
            PeriodKind::Year => BarSpan::Month,
            PeriodKind::AllTime => BarSpan::Year,
        }
    }

    /// The one before a running one: ListenBrainz goes back no further.
    pub fn earlier(self) -> Option<Self> {
        match self {
            Self::ThisWeek => Some(Self::LastWeek),
            Self::ThisMonth => Some(Self::LastMonth),
            Self::ThisYear => Some(Self::LastYear),
            Self::LastWeek | Self::LastMonth | Self::LastYear | Self::AllTime => None,
        }
    }

    /// The running one after a whole one.
    pub fn later(self) -> Option<Self> {
        match self {
            Self::LastWeek | Self::LastMonth | Self::LastYear => Some(Self::this(self.kind())),
            Self::ThisWeek | Self::ThisMonth | Self::ThisYear | Self::AllTime => None,
        }
    }

    /// The period that starts on `from`, the first day an answer is about. A
    /// week is by its Monday here.
    pub fn starting(self, from: Day) -> Period {
        match self.kind() {
            PeriodKind::Week => Period::Week(from),
            PeriodKind::Month => Period::Month(Month::of(from)),
            PeriodKind::Year => Period::Year(from.year),
            PeriodKind::AllTime => Period::AllTime,
        }
    }

    /// The period it should be on `today`, before an answer says which it is:
    /// ListenBrainz can be months behind.
    pub fn expected(self, today: Day) -> Period {
        let holding = |date: NaiveDate| match self.kind() {
            PeriodKind::Week => {
                let monday = u64::from(date.weekday().num_days_from_monday());
                self.starting(day(date
                    .checked_sub_days(Days::new(monday))
                    .unwrap_or(date)))
            }
            PeriodKind::Month | PeriodKind::Year | PeriodKind::AllTime => self.starting(day(date)),
        };
        let Some(date) = today.date() else {
            return self.starting(today);
        };
        let before = match self {
            Self::LastWeek => date.checked_sub_days(Days::new(7)),
            Self::LastMonth => date.checked_sub_months(Months::new(1)),
            Self::LastYear => date.checked_sub_months(Months::new(12)),
            Self::ThisWeek | Self::ThisMonth | Self::ThisYear | Self::AllTime => None,
        };
        holding(before.unwrap_or(date))
    }
}

/// An answer with the days it is about, both among them and UTC's, and the
/// second it was counted in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Counted<T> {
    pub value: T,
    pub from: Day,
    pub to: Day,
    pub counted_at: i64,
}

impl<T> Counted<T> {
    pub fn map<U>(self, read: impl FnOnce(T) -> U) -> Counted<U> {
        Counted {
            value: read(self.value),
            from: self.from,
            to: self.to,
            counted_at: self.counted_at,
        }
    }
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
    /// A song's: which of the recordings of its name it is.
    pub album: Option<String>,
    /// Of the recording, the artist or the release. `None` for the albums of a
    /// [`YearInMusic`]: those are release groups, which no library file names.
    pub mbid: Option<String>,
    pub plays: u32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Top {
    /// The first hundred, the most played first.
    pub entries: Vec<TopEntry>,
    /// How many there are in all.
    pub total: u32,
}

/// The listens of a day, a month or a year.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ActivityBar {
    pub from: Day,
    pub to: Day,
    pub plays: u32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Activity {
    /// Up to the last day counted: a running period has no bars for the rest,
    /// and none at all on its first day.
    pub bars: Vec<ActivityBar>,
    /// The listens of the period before, over as many days of it. `None` for
    /// all time, for a running year, whose months can't be cut in the middle,
    /// and where there were none.
    pub before: Option<u32>,
}

/// A finished year.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct YearInMusic {
    /// Without `before`.
    pub totals: Totals,
    pub songs: Vec<TopEntry>,
    pub artists: Vec<TopEntry>,
    pub albums: Vec<TopEntry>,
    /// The days with a listen, the first first.
    pub days: Vec<(Day, u32)>,
}

/// `None` in an answer: ListenBrainz has no such numbers (yet).
type Answered<T> = Result<Option<T>, ListensError>;

impl ListensClient {
    /// The most played of `range`.
    pub async fn top(&self, kind: TopKind, range: StatsRange) -> Answered<Counted<Top>> {
        let what = match kind {
            TopKind::Songs => "recordings",
            TopKind::Artists => "artists",
            TopKind::Albums => "releases",
        };
        let count = ("count", MOST_ENTRIES.to_string());
        let Some(counted) = self.counted::<TopPayload>(what, range, Some(count)).await? else {
            return Ok(None);
        };
        counted.with(|payload| Top {
            entries: entries(kind, payload.entries),
            total: payload.total,
        })
    }

    /// The listens of each day, month or year of `range`.
    pub async fn activity(&self, range: StatsRange) -> Answered<Counted<Activity>> {
        let Some(counted) =
            (self.counted::<ActivityPayload>("listening-activity", range, None)).await?
        else {
            return Ok(None);
        };
        // The list starts with the period before.
        let start = utc_date(counted.from_ts)?;
        let first = range.next(start).unwrap_or(start);
        let mut bars = Vec::with_capacity(counted.payload.listening_activity.len());
        for bar in &counted.payload.listening_activity {
            bars.push(ActivityBar {
                from: day(utc_date(bar.from_ts)?),
                to: day(utc_date(bar.to_ts)?),
                plays: bar.listen_count,
            });
        }
        let earlier: Vec<_> = bars.extract_if(.., |bar| bar.from < day(first)).collect();
        let before = match range {
            StatsRange::ThisYear | StatsRange::AllTime => None,
            StatsRange::LastWeek | StatsRange::LastMonth | StatsRange::LastYear => {
                Some(earlier.len())
            }
            StatsRange::ThisWeek | StatsRange::ThisMonth => Some(bars.len()),
        };
        let before = before
            .map(|bars| earlier.iter().take(bars).map(|bar| bar.plays).sum())
            .filter(|plays| *plays > 0);
        if range == StatsRange::AllTime {
            // It counts from 2002, whenever the first listen was.
            let empty = bars.iter().take_while(|bar| bar.plays == 0).count();
            bars.drain(..empty);
        }
        let mut answer = counted.with(|_| Activity { bars, before })?;
        if let Some(counted) = &mut answer {
            counted.from = (counted.value.bars.first()).map_or_else(|| day(first), |bar| bar.from);
            counted.to = counted.to.max(counted.from);
        }
        Ok(answer)
    }

    /// The listens by weekday (Sunday first) and hour, on this machine's clock
    /// as it was in the middle of `range`: ListenBrainz's hours are UTC's, and
    /// a clock change inside can't be told from them.
    pub async fn hours(&self, range: StatsRange) -> Answered<Counted<[[u32; 24]; 7]>> {
        let Some(counted) = (self.counted::<HoursPayload>("daily-activity", range, None)).await?
        else {
            return Ok(None);
        };
        // All time is counted from 2002, so its middle says little.
        let middle = if range == StatsRange::AllTime {
            counted.to_ts
        } else {
            counted.from_ts.midpoint(counted.to_ts)
        };
        let offset = DateTime::from_timestamp(middle, 0).map_or(0, |at| {
            at.with_timezone(&Local).offset().fix().local_minus_utc()
        });
        counted.with(|payload| {
            let days = payload.daily_activity;
            on_clock(
                [
                    days.sunday,
                    days.monday,
                    days.tuesday,
                    days.wednesday,
                    days.thursday,
                    days.friday,
                    days.saturday,
                ],
                offset,
            )
        })
    }

    /// ListenBrainz's summary of a finished `year`. It makes them in the first
    /// days of the next one, and until then has a 404 for the year as it has for
    /// a user it doesn't know. The token named the user, so it is the year.
    pub async fn year_in_music(&self, year: i32) -> Answered<YearInMusic> {
        let path = ["year-in-music", &year.to_string()];
        let answer: Option<Answer<YearPayload>> = match self.stats(&path, &[]).await {
            Err(ListensError::UnknownUser) => None,
            answer => answer?,
        };
        let Some(data) = answer.and_then(|answer| answer.payload.data) else {
            return Ok(None);
        };
        // Without its count it is no summary: a year nobody listened in.
        let Some(plays) = data.total_listen_count.filter(|plays| *plays > 0) else {
            return Ok(None);
        };
        let mut days = Vec::with_capacity(data.listens_per_day.len());
        for bar in data
            .listens_per_day
            .iter()
            .filter(|bar| bar.listen_count > 0)
        {
            days.push((day(utc_date(bar.from_ts)?), bar.listen_count));
        }
        days.sort_unstable();
        Ok(Some(YearInMusic {
            totals: Totals {
                plays,
                // From a float to whole seconds; a negative one is none.
                seconds: data.total_listening_time.round() as u64,
                songs: data.total_recordings_count,
                artists: data.total_artists_count,
                albums: data.total_release_groups_count,
                new_artists: data.total_new_artists_discovered,
                longest_run: longest_run(&days),
                busiest: days.iter().copied().max_by_key(|(_, plays)| *plays),
                before: None,
            },
            songs: entries(TopKind::Songs, data.top_recordings),
            artists: entries(TopKind::Artists, data.top_artists),
            albums: entries(TopKind::Albums, data.top_release_groups),
            days,
        }))
    }

    async fn counted<T: DeserializeOwned>(
        &self,
        what: &str,
        range: StatsRange,
        more: Option<(&str, String)>,
    ) -> Answered<Payload<T>> {
        let query: Vec<_> = std::iter::once(("range", range.param().to_owned()))
            .chain(more)
            .collect();
        let answer: Option<Answer<Payload<T>>> = self.stats(&[what], &query).await?;
        Ok(answer.map(|answer| answer.payload))
    }
}

/// `utc`, the weekdays Sunday first, on a clock `offset` seconds ahead of it, to
/// the full hour below. Hours go over into the next day, Saturday's into Sunday.
fn on_clock(utc: [Vec<HourPayload>; 7], offset: i32) -> [[u32; 24]; 7] {
    let mut hours = [[0; 24]; 7];
    for (weekday, listens) in (0_i32..).zip(utc) {
        for HourPayload { hour, listen_count } in listens {
            let there = (weekday * 24 + i32::from(hour) + offset.div_euclid(3600)).rem_euclid(168);
            let (day, hour) = (there as usize / 24, there as usize % 24);
            if let Some(count) = hours.get_mut(day).and_then(|day| day.get_mut(hour)) {
                *count += listen_count;
            }
        }
    }
    hours
}

fn utc_date(at: i64) -> Result<NaiveDate, ListensError> {
    let time = DateTime::from_timestamp(at, 0);
    (time.map(|time| time.date_naive()))
        .ok_or_else(|| ListensError::Unreadable("a time no calendar has".to_owned()))
}

fn day(date: NaiveDate) -> Day {
    Day::new(date.year(), date.month(), date.day())
}

/// Without those ListenBrainz has no name for: a recording that lacks one still
/// names its release.
fn entries(kind: TopKind, payload: Vec<EntryPayload>) -> Vec<TopEntry> {
    payload
        .into_iter()
        .filter_map(|entry| {
            let artist = entry.artist_name;
            let album = (kind == TopKind::Songs)
                .then(|| entry.release_name.clone())
                .flatten();
            let (name, artist, mbid) = match kind {
                TopKind::Songs => (entry.track_name?, artist, entry.recording_mbid),
                TopKind::Artists => (artist?, None, entry.artist_mbid),
                TopKind::Albums => match entry.release_name {
                    Some(release) => (release, artist, entry.release_mbid),
                    // A year's albums are release groups.
                    None => (entry.group?, artist, None),
                },
            };
            Some(TopEntry {
                name,
                artist: artist.unwrap_or_default(),
                album,
                mbid,
                plays: entry.listen_count,
            })
        })
        .collect()
}

// ── The answers ─────────────────────────────────────────────────────────────

#[derive(Deserialize)]
struct Answer<T> {
    payload: T,
}

#[derive(Deserialize)]
struct Payload<T> {
    from_ts: i64,
    /// The second after the last one counted.
    to_ts: i64,
    last_updated: i64,
    #[serde(flatten)]
    payload: T,
}

impl<T> Payload<T> {
    fn with<U>(self, read: impl FnOnce(T) -> U) -> Answered<Counted<U>> {
        Ok(Some(Counted {
            from: day(utc_date(self.from_ts)?),
            to: day(utc_date(self.to_ts.saturating_sub(1))?),
            counted_at: self.last_updated,
            value: read(self.payload),
        }))
    }
}

#[derive(Deserialize)]
struct TopPayload {
    #[serde(alias = "recordings", alias = "artists", alias = "releases")]
    entries: Vec<EntryPayload>,
    #[serde(
        default,
        alias = "total_recording_count",
        alias = "total_artist_count",
        alias = "total_release_count"
    )]
    total: u32,
}

/// A recording, an artist, a release or a release group, each with the names it
/// has.
#[derive(Deserialize)]
struct EntryPayload {
    #[serde(default, deserialize_with = "text")]
    track_name: Option<String>,
    #[serde(default, deserialize_with = "text")]
    release_name: Option<String>,
    #[serde(default, rename = "release_group_name", deserialize_with = "text")]
    group: Option<String>,
    #[serde(default, deserialize_with = "text")]
    artist_name: Option<String>,
    #[serde(default, deserialize_with = "text")]
    recording_mbid: Option<String>,
    #[serde(default, deserialize_with = "text")]
    release_mbid: Option<String>,
    #[serde(default, deserialize_with = "text")]
    artist_mbid: Option<String>,
    listen_count: u32,
}

#[derive(Deserialize)]
struct ActivityPayload {
    listening_activity: Vec<BarPayload>,
}

/// `to_ts` is the last second of the bar.
#[derive(Deserialize)]
struct BarPayload {
    from_ts: i64,
    to_ts: i64,
    listen_count: u32,
}

#[derive(Deserialize)]
struct HoursPayload {
    daily_activity: WeekPayload,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase", default)]
#[derive(Default)]
struct WeekPayload {
    sunday: Vec<HourPayload>,
    monday: Vec<HourPayload>,
    tuesday: Vec<HourPayload>,
    wednesday: Vec<HourPayload>,
    thursday: Vec<HourPayload>,
    friday: Vec<HourPayload>,
    saturday: Vec<HourPayload>,
}

#[derive(Deserialize)]
struct HourPayload {
    hour: u8,
    listen_count: u32,
}

#[derive(Deserialize)]
struct YearPayload {
    data: Option<YearData>,
}

/// A user with few listens has some of these only.
#[derive(Default, Deserialize)]
#[serde(default)]
struct YearData {
    total_listen_count: Option<u32>,
    /// Seconds.
    total_listening_time: f64,
    total_recordings_count: u32,
    total_artists_count: u32,
    total_release_groups_count: u32,
    total_new_artists_discovered: u32,
    top_recordings: Vec<EntryPayload>,
    top_artists: Vec<EntryPayload>,
    top_release_groups: Vec<EntryPayload>,
    listens_per_day: Vec<BarPayload>,
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;
    use crate::services::api::test_server::{Recorded, ScriptedServer};

    async fn server(
        answer: impl Fn(&Recorded) -> (u16, String) + Send + Sync + 'static,
    ) -> (ScriptedServer, ListensClient) {
        let server = ScriptedServer::start(answer).await;
        let client = ListensClient::of_test_server(&server.base_url);
        (server, client)
    }

    /// A server with this one payload for everything.
    async fn with_payload(payload: Value) -> (ScriptedServer, ListensClient) {
        server(move |_| (200, json!({"payload": payload}).to_string())).await
    }

    fn utc(year: i32, month: u32, day: u32) -> i64 {
        let date = NaiveDate::from_ymd_opt(year, month, day).and_then(|d| d.and_hms_opt(0, 0, 0));
        date.expect("a date").and_utc().timestamp()
    }

    /// A bar for each day of `from` up to `to`, with 1, 2, 3.. listens.
    fn daily(from: i64, to: i64) -> Value {
        let bars = (from..to).step_by(86_400).zip(1..);
        bars.map(|(at, n)| json!({"from_ts": at, "to_ts": at + 86_399, "listen_count": n, "time_range": "a day"}))
            .collect()
    }

    fn activity(from: i64, to: i64, bars: Value) -> Value {
        json!({
            "user_id": "some one/else", "range": "made up", "from_ts": from, "to_ts": to,
            "last_updated": 1_798_600_000, "listening_activity": bars,
        })
    }

    /// Before the first answer the page says which period it asks for.
    #[test]
    fn a_range_is_the_period_the_calendar_says() {
        let on = |range: StatsRange, day| range.expected(day);
        let friday = Day::new(2027, 1, 1);
        let week = |month, day| Period::Week(Day::new(2026, month, day));
        assert_eq!(on(StatsRange::ThisWeek, friday), week(12, 28));
        assert_eq!(on(StatsRange::LastWeek, friday), week(12, 21));
        let month = |year, month| Period::Month(Month::new(year, month));
        assert_eq!(on(StatsRange::ThisMonth, friday), month(2027, 1));
        assert_eq!(on(StatsRange::LastMonth, friday), month(2026, 12));
        // March has more days than the month before.
        assert_eq!(
            on(StatsRange::LastMonth, Day::new(2026, 3, 31)),
            month(2026, 2)
        );
        assert_eq!(on(StatsRange::ThisYear, friday), Period::Year(2027));
        assert_eq!(on(StatsRange::LastYear, friday), Period::Year(2026));
        assert_eq!(on(StatsRange::AllTime, friday), Period::AllTime);
    }

    #[test]
    fn a_step_leads_from_the_running_period_to_the_one_before_and_back() {
        for kind in PeriodKind::ALL {
            let this = StatsRange::this(kind);
            assert_eq!((this.kind(), this.later()), (kind, None));
            let Some(last) = this.earlier() else {
                assert_eq!(kind, PeriodKind::AllTime);
                continue;
            };
            assert_eq!((last.kind(), last.earlier()), (kind, None));
            assert_eq!(last.later(), Some(this));
        }
    }

    #[tokio::test]
    async fn the_most_played_come_with_their_names_ids_and_stretch() {
        let (server, client) = server(|request| {
            let list = match request.path.rsplit('/').next() {
                Some("recordings") => json!({
                    "total_recording_count": 812,
                    "recordings": [
                        {"track_name": "Green Tea", "artist_name": "Trio", "release_name": "Kettle",
                         "recording_mbid": "rec-1", "release_mbid": "rel-1", "listen_count": 9},
                        {"track_name": "", "artist_name": null, "listen_count": 8},
                        {"track_name": "", "artist_name": "Trio", "release_name": "Kettle",
                         "release_mbid": "rel-1", "listen_count": 8},
                        {"track_name": "Steam", "artist_name": "Trio", "recording_mbid": "",
                         "listen_count": 7},
                    ],
                }),
                Some("artists") => json!({
                    "total_artist_count": 95,
                    "artists": [{"artist_name": "Trio", "artist_mbid": "art-1", "listen_count": 16}],
                }),
                _ => json!({
                    "total_release_count": 140,
                    "releases": [{"release_name": "Kettle", "artist_name": "Trio",
                                  "release_mbid": "rel-1", "listen_count": 12}],
                }),
            };
            let mut payload = json!({
                "from_ts": utc(2025, 1, 1), "to_ts": utc(2026, 1, 1),
                "last_updated": 1_798_600_000, "count": 1, "offset": 0,
            });
            let fields = payload.as_object_mut().expect("an object");
            fields.extend(list.as_object().expect("an object").clone());
            (200, json!({"payload": payload}).to_string())
        })
        .await;
        let entry = |name: &str, artist: &str, mbid: Option<&str>, plays| TopEntry {
            name: name.to_owned(),
            artist: artist.to_owned(),
            mbid: mbid.map(str::to_owned),
            plays,
            ..TopEntry::default()
        };
        let top = async |kind| {
            let answer = client.top(kind, StatsRange::LastYear).await;
            answer.expect("an answer").expect("numbers")
        };
        let songs = top(TopKind::Songs).await;
        assert_eq!(songs.value.total, 812);
        assert_eq!(
            songs.value.entries,
            [
                TopEntry {
                    album: Some("Kettle".to_owned()),
                    ..entry("Green Tea", "Trio", Some("rec-1"), 9)
                },
                entry("Steam", "Trio", None, 7)
            ]
        );
        assert_eq!(songs.from, Day::new(2025, 1, 1));
        assert_eq!(songs.to, Day::new(2025, 12, 31));
        assert_eq!(songs.counted_at, 1_798_600_000);
        let artists = top(TopKind::Artists).await.value;
        assert_eq!(artists.total, 95);
        assert_eq!(artists.entries, [entry("Trio", "", Some("art-1"), 16)]);
        let albums = top(TopKind::Albums).await.value;
        assert_eq!(albums.total, 140);
        assert_eq!(albums.entries, [entry("Kettle", "Trio", Some("rel-1"), 12)]);

        let asked = server.requests();
        assert_eq!(asked.len(), 3);
        assert!(
            asked[0]
                .path
                .starts_with("/1/stats/user/some%20one%2Felse/"),
            "{}",
            asked[0].path
        );
        assert_eq!(asked[0].param("range").as_deref(), Some("year"));
        assert_eq!(asked[0].param("count").as_deref(), Some("100"));
    }

    #[tokio::test]
    async fn every_range_goes_by_its_own_name() {
        let (server, client) = server(|_| (204, String::new())).await;
        for range in [
            StatsRange::ThisWeek,
            StatsRange::LastWeek,
            StatsRange::ThisMonth,
            StatsRange::LastMonth,
            StatsRange::ThisYear,
            StatsRange::LastYear,
            StatsRange::AllTime,
        ] {
            assert_eq!(client.hours(range).await, Ok(None));
        }
        let asked: Vec<_> = (server.requests().iter())
            .filter_map(|request| request.param("range"))
            .collect();
        assert_eq!(
            asked,
            [
                "this_week",
                "week",
                "this_month",
                "month",
                "this_year",
                "year",
                "all_time"
            ]
        );
    }

    /// Both months in one list, November and December: December's part, and as
    /// many days of November to hold against it.
    #[tokio::test]
    async fn an_activity_is_cut_at_the_start_of_its_period() {
        let (from, to) = (utc(2026, 11, 1), utc(2026, 12, 11));
        let (_server, client) = with_payload(activity(from, to, daily(from, to))).await;
        let month = async |range| {
            client
                .activity(range)
                .await
                .expect("read")
                .expect("numbers")
        };
        let running = month(StatsRange::ThisMonth).await;
        assert_eq!(running.value.bars.len(), 10);
        let first = ActivityBar {
            from: Day::new(2026, 12, 1),
            to: Day::new(2026, 12, 1),
            plays: 31,
        };
        assert_eq!(running.value.bars[0], first);
        assert_eq!(running.value.before, Some((1..=10).sum()));
        assert_eq!(running.from, Day::new(2026, 12, 1));
        assert_eq!(running.to, Day::new(2026, 12, 10));

        // A whole month against all of the one before, however long that is.
        let whole = month(StatsRange::LastMonth).await;
        assert_eq!(whole.value.before, Some((1..=30).sum()));

        // On its first day a week has nothing yet: not last week's days.
        let monday = utc(2026, 12, 28);
        let from = utc(2026, 12, 21);
        let (_server, client) = with_payload(activity(from, monday, daily(from, monday))).await;
        let answer = client.activity(StatsRange::ThisWeek).await;
        let week = answer.expect("read").expect("numbers");
        assert_eq!(week.value, Activity::default());
        assert_eq!(
            (week.from, week.to),
            (Day::new(2026, 12, 28), Day::new(2026, 12, 28))
        );
    }

    #[tokio::test]
    async fn a_year_is_twelve_months_and_all_time_starts_with_a_listen() {
        let bar = |from: i64, to: i64, plays: u32| json!({"from_ts": from, "to_ts": to - 1, "listen_count": plays});
        let months: Value = (0..24)
            .map(|n| {
                let start = |n: i32| utc(2024 + n / 12, n as u32 % 12 + 1, 1);
                bar(start(n), start(n + 1), n as u32 + 1)
            })
            .collect();
        let payload = activity(utc(2024, 1, 1), utc(2026, 1, 1), months);
        let (_server, client) = with_payload(payload).await;
        let year = client
            .activity(StatsRange::LastYear)
            .await
            .expect("read")
            .expect("numbers");
        assert_eq!(year.value.bars.len(), 12);
        assert_eq!(year.value.bars[1].from, Day::new(2025, 2, 1));
        assert_eq!(year.value.bars[1].to, Day::new(2025, 2, 28));
        assert_eq!(year.value.before, Some((1..=12).sum()));
        let running = client
            .activity(StatsRange::ThisYear)
            .await
            .expect("read")
            .expect("numbers");
        assert_eq!(running.value.before, None, "a month can't be cut");

        let years: Value = [0, 0, 5, 0, 7]
            .iter()
            .zip(2002..)
            .map(|(plays, year)| bar(utc(year, 1, 1), utc(year + 1, 1, 1), *plays))
            .collect();
        let payload = activity(utc(2002, 1, 1), utc(2006, 8, 9), years);
        let (_server, client) = with_payload(payload).await;
        let all = client
            .activity(StatsRange::AllTime)
            .await
            .expect("read")
            .expect("numbers");
        let plays: Vec<_> = all.value.bars.iter().map(|bar| bar.plays).collect();
        assert_eq!((plays, all.value.before), (vec![5, 0, 7], None));
        assert_eq!(
            (all.from, all.to),
            (Day::new(2004, 1, 1), Day::new(2006, 8, 8))
        );
    }

    #[tokio::test]
    async fn hours_are_moved_from_utc_to_this_clock() {
        let (from, to) = (utc(2026, 7, 1), utc(2026, 8, 1));
        let (_server, client) = with_payload(json!({
            "from_ts": from, "to_ts": to, "last_updated": 1_798_600_000,
            "daily_activity": {
                "Monday": [{"hour": 0, "listen_count": 3}, {"hour": 13, "listen_count": 4}],
                "Saturday": [{"hour": 23, "listen_count": 5}],
            },
        }))
        .await;
        let hours = client
            .hours(StatsRange::LastMonth)
            .await
            .expect("read")
            .expect("numbers");
        // Monday July 6 2026, 13:00 in UTC, on the clock of whoever runs this.
        let at = utc(2026, 7, 6) + 13 * 3600;
        let there = DateTime::from_timestamp(at, 0)
            .expect("a time")
            .with_timezone(&Local);
        let (day, hour) = (
            there.weekday().num_days_from_sunday(),
            chrono::Timelike::hour(&there),
        );
        assert_eq!(hours.value[day as usize][hour as usize], 4);
        assert_eq!(hours.value.as_flattened().iter().sum::<u32>(), 12);
        assert_eq!(hours.to, Day::new(2026, 7, 31));
    }

    #[test]
    fn a_week_of_hours_is_a_ring() {
        let moved = |offset: i32| {
            let hour = |hour, listen_count| HourPayload { hour, listen_count };
            let mut week: [Vec<HourPayload>; 7] = Default::default();
            week[0] = vec![hour(1, 2)];
            week[6] = vec![hour(23, 3), hour(77, 9)];
            let hours = on_clock(week, offset);
            let cells = hours.as_flattened().iter().zip(0..);
            let filled: Vec<(i32, u32)> = cells
                .filter(|(n, _)| **n > 0)
                .map(|(n, cell)| (cell, *n))
                .collect();
            filled
        };
        assert_eq!(moved(0)[..2], [(1, 2), (77 - 24, 9)]);
        // West of UTC, Sunday's first hours are Saturday's evening.
        let west = moved(-7 * 3600);
        assert!(west.contains(&(6 * 24 + 18, 2)) && west.contains(&(6 * 24 + 16, 3)));
        // East, Saturday's last hour is Sunday's; half an hour counts down.
        assert!(moved(5 * 3600 + 1800).contains(&(4, 3)));
        assert!(moved(-3 * 3600 - 1800).contains(&(6 * 24 + 21, 2)));
    }

    #[tokio::test]
    async fn a_year_in_music_is_read_for_what_is_shown_of_it() {
        let day = |n: i64, plays: u32| {
            let from = utc(2025, 1, 1) + n * 86_400;
            json!({"from_ts": from, "to_ts": from + 86_399, "listen_count": plays, "time_range": "a day"})
        };
        let (server, client) = with_payload(json!({
            "user_name": "some one/else", "year": 2025,
            "data": {
                "total_listen_count": 60, "total_listening_time": 14_400.6,
                "total_recordings_count": 41, "total_artists_count": 12,
                "total_release_groups_count": 17, "total_new_artists_discovered": 5,
                "similar_users": {"another": 0.4},
                "top_recordings": [{"track_name": "Steam", "artist_name": "Trio",
                                    "release_name": "Kettle", "recording_mbid": "rec-2",
                                    "listen_count": 6}],
                "top_artists": [{"artist_name": "Trio", "artist_mbid": null, "listen_count": 20}],
                "top_release_groups": [{"release_group_name": "Kettle", "artist_name": "Trio",
                                        "release_group_mbid": "group-1", "listen_count": 11}],
                "listens_per_day": [day(0, 4), day(1, 0), day(2, 7), day(3, 7), day(4, 1)],
            },
        }))
        .await;
        let year = client
            .year_in_music(2025)
            .await
            .expect("read")
            .expect("a year");
        let january = |day| Day::new(2025, 1, day);
        assert_eq!(
            year.totals,
            Totals {
                plays: 60,
                seconds: 14_401,
                songs: 41,
                artists: 12,
                albums: 17,
                new_artists: 5,
                longest_run: 3,
                busiest: Some((january(4), 7)),
                before: None,
            }
        );
        assert_eq!(
            year.days,
            [
                (january(1), 4),
                (january(3), 7),
                (january(4), 7),
                (january(5), 1)
            ]
        );
        assert_eq!(
            (year.songs[0].name.as_str(), year.songs[0].mbid.as_deref()),
            ("Steam", Some("rec-2"))
        );
        assert_eq!(
            (year.artists[0].name.as_str(), year.artists[0].plays),
            ("Trio", 20)
        );
        let album = &year.albums[0];
        assert_eq!(
            (album.name.as_str(), album.artist.as_str()),
            ("Kettle", "Trio")
        );
        assert_eq!(album.mbid, None, "a release group is no release");
        assert!(server.requests()[0].path.ends_with("/year-in-music/2025"));

        for nothing in [
            json!({"data": {}}),
            json!({"data": null}),
            json!({"year": 2025}),
        ] {
            let (_server, client) = with_payload(nothing).await;
            assert_eq!(client.year_in_music(2025).await, Ok(None));
        }
    }

    /// Asked for once: an empty answer is no garbled one, which is asked for
    /// again.
    #[tokio::test]
    async fn numbers_listenbrainz_lacks_are_none_at_once() {
        let (server, client) = server(|_| (204, String::new())).await;
        let range = StatsRange::AllTime;
        assert_eq!(client.top(TopKind::Songs, range).await, Ok(None));
        assert_eq!(client.activity(range).await, Ok(None));
        assert_eq!(client.hours(range).await, Ok(None));
        assert_eq!(client.year_in_music(2026).await, Ok(None));
        assert_eq!(server.requests().len(), 4);
    }

    /// The two differ in their words alone, which can change.
    #[tokio::test]
    async fn a_year_without_a_summary_is_no_unknown_user() {
        let (server, client) = server(|_| {
            let says = "Cannot find Year in Music report for year: 2026";
            (404, json!({"code": 404, "error": says}).to_string())
        })
        .await;
        assert_eq!(client.year_in_music(2026).await, Ok(None));
        assert_eq!(server.requests().len(), 1);
        let answer = client.top(TopKind::Songs, StatsRange::AllTime).await;
        assert_eq!(answer, Err(ListensError::UnknownUser), "about the user");
    }

    /// Its errors name neither the user nor what they listened to.
    #[tokio::test]
    async fn trouble_is_said_as_for_the_listens() {
        let (_server, client) = server(|_| (503, "down".to_owned())).await;
        let answer = client.top(TopKind::Songs, StatsRange::AllTime).await;
        assert_eq!(answer, Err(ListensError::ServerDown(503)));
        let (server, client) = with_payload(json!({"from_ts": 1})).await;
        let answer = client.hours(StatsRange::AllTime).await;
        assert!(matches!(&answer, Err(ListensError::Unreadable(why)) if !why.contains("some one")));
        assert_eq!(server.requests().len(), 2, "once more, then it is said");
    }

    /// The JSON reader quotes the value it stumbled over.
    #[tokio::test]
    async fn an_unreadable_answer_quotes_nothing_listened_to() {
        for payload in [
            json!({"total_recording_count": "Green Tea"}),
            json!({"recordings": [{"track_name": "Green Tea", "listen_count": "Green Tea"}]}),
        ] {
            let (_server, client) = with_payload(payload).await;
            let answer = client.top(TopKind::Songs, StatsRange::AllTime).await;
            let Err(ListensError::Unreadable(why)) = answer else {
                panic!("{answer:?}");
            };
            assert!(!why.contains("Green Tea"), "{why}");
            assert!(why.contains("line 1"), "{why}");
        }
        let (_server, client) = server(|_| (200, "\"Green Tea\"".to_owned())).await;
        let answer = client.top(TopKind::Songs, StatsRange::AllTime).await;
        assert!(
            matches!(&answer, Err(ListensError::Unreadable(why)) if !why.contains("Green Tea"))
        );
    }
}
