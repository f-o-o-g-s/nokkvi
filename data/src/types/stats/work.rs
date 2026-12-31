//! Working the numbers out: one walk over the plays, which are in time order,
//! then sums over the songs they were of.

use std::{
    cmp::Ordering,
    collections::{HashMap, HashSet},
};

use chrono::{Datelike, Timelike};

use super::{
    Bar, BarSpan, MOST_LISTED, NewArtist, Period, PlaysInput, RECAP_PLAYS, Ranked, Recap, Stats,
    Totals,
    period::{last_of, plus},
};
use crate::types::{
    day_picker::Month,
    history::{Credit, Day, DaySpan, EARLIEST_PLAY, HistorySong, Play, day_of, local},
};

/// What Navidrome files songs without these tags under. Neither is an artist
/// or an album somebody listened to.
const UNKNOWN_ARTIST: &str = "[Unknown Artist]";
const UNKNOWN_ALBUM: &str = "[Unknown Album]";

/// The most days a span of the user's own is drawn day by day.
const DAY_BARS: i32 = 62;
/// The most months that are drawn month by month.
const MONTH_BARS: i32 = 24;

/// The first and the last day of `plays`, newest first, as the History counts
/// them. `None` without a play.
pub fn log_reach(plays: &[Play]) -> Option<(Day, Day)> {
    let plays = counted(plays);
    Some((day_of(plays.last()?.at)?, day_of(plays.first()?.at)?))
}

/// The newest year up to `up_to` with enough plays for a recap.
pub fn recap_year(plays: &[Play], up_to: i32) -> Option<i32> {
    let (first, last) = log_reach(plays)?;
    (first.year..=last.year.min(up_to)).rev().find(|year| {
        let (from, to) = Period::Year(*year).days(first, last);
        count(between(plays, from, to)) >= RECAP_PLAYS
    })
}

/// The numbers of `period`, read on `today`.
///
/// Where songs of the log are still missing, everything that comes from them
/// (all but the plays, the days and the hours) is too low.
pub fn work_out(input: &PlaysInput, period: Period, today: Day) -> Stats {
    let Some((first, newest)) = log_reach(&input.plays) else {
        return Stats::default();
    };
    // A client whose clock is ahead plays tomorrow; the History shows it.
    let end = match period {
        Period::AllTime => today.max(newest),
        Period::Week(_) | Period::Month(_) | Period::Year(_) | Period::Days { .. } => today,
    };
    let (from, to) = period.days(first, end);
    let plays = between(&input.plays, from, to);

    let (days, hours) = days_and_hours(plays);
    let tallies = Tallies::of(plays, &input.songs);
    let new_artists = tallies.new_artists(input, from);
    let artists = tallies.rank(|song| Entry::artists(song).collect());
    let albums = tallies.rank(|song| Entry::album(song).into_iter().collect());
    let genres = tallies.rank(|song| song.genres.iter().map(Entry::plain).collect());
    let songs = tallies.songs();
    let totals = Totals {
        plays: count(plays),
        seconds: tallies.seconds(),
        songs: small(songs.len()),
        artists: small(artists.len()),
        albums: small(albums.len()),
        new_artists: small(new_artists.len()),
        longest_run: longest_run(&days),
        // Of two alike the later one, as in the lists.
        busiest: days.iter().copied().max_by_key(|(_, plays)| *plays),
        before: plays_before(&input.plays, period, first, today),
    };
    let span = span_of(period, from, to);
    Stats {
        totals,
        bars: bars(input, span, from, to),
        span,
        songs: listed(songs),
        artists: listed(artists),
        albums: listed(albums),
        genres: listed(genres),
        hours: Some(hours),
        new_artists: listed(new_artists),
        days,
    }
}

/// The recap of `year`; `None` under [`RECAP_PLAYS`].
pub fn recap(input: &PlaysInput, year: i32, today: Day) -> Option<Recap> {
    let (first, last) = log_reach(&input.plays)?;
    let period = Period::Year(year);
    let (from, to) = period.days(first, last);
    if count(between(&input.plays, from, to)) < RECAP_PLAYS {
        return None;
    }
    let stats = work_out(input, period, today);
    Some(Recap {
        year,
        since: (first > from && first <= to).then_some(first),
        so_far: period.is_running(today),
        months: stats.bars.iter().map(|bar| bar.top_album.clone()).collect(),
        stats,
    })
}

/// `plays` without those the History leaves out.
fn counted(plays: &[Play]) -> &[Play] {
    let end = plays.partition_point(|play| play.at >= EARLIEST_PLAY);
    plays.get(..end).unwrap_or_default()
}

/// The plays of the days `from` to `to`, both among them.
fn between(plays: &[Play], from: Day, to: Day) -> &[Play] {
    let plays = counted(plays);
    let (Some(from), Some(to)) = (DaySpan::of(from), DaySpan::of(to)) else {
        return &[];
    };
    let start = plays.partition_point(|play| play.at >= to.to);
    let end = plays.partition_point(|play| play.at >= from.from);
    plays.get(start..end).unwrap_or_default()
}

fn small(count: usize) -> u32 {
    u32::try_from(count).unwrap_or(u32::MAX)
}

fn count(plays: &[Play]) -> u32 {
    small(plays.len())
}

fn listed<T>(mut list: Vec<T>) -> Vec<T> {
    list.truncate(MOST_LISTED);
    list
}

/// The days with plays, in order, and the plays by weekday and hour, both as
/// the local clock had it at each play.
fn days_and_hours(plays: &[Play]) -> (Vec<(Day, u32)>, [[u32; 24]; 7]) {
    let mut days: Vec<(Day, u32)> = Vec::new();
    let mut hours = [[0; 24]; 7];
    for at in plays.iter().rev().filter_map(|play| local(play.at)) {
        let day = Day::new(at.year(), at.month(), at.day());
        match days.last_mut() {
            Some((last, plays)) if *last == day => *plays += 1,
            _ => days.push((day, 1)),
        }
        let weekday = at.weekday().num_days_from_sunday() as usize;
        if let Some(plays) =
            (hours.get_mut(weekday)).and_then(|day| day.get_mut(at.hour() as usize))
        {
            *plays += 1;
        }
    }
    (days, hours)
}

/// The most of `days` that follow one another.
pub(crate) fn longest_run(days: &[(Day, u32)]) -> u32 {
    let (mut longest, mut run) = (0, 0);
    let mut before = None;
    for (day, _) in days {
        run = if before == Some(*day) { run + 1 } else { 1 };
        longest = longest.max(run);
        before = Some(plus(*day, 1));
    }
    longest
}

/// The plays of the period before, up to the same day of it while `period`
/// still runs; `None` where the log begins later.
fn plays_before(plays: &[Play], period: Period, first: Day, today: Day) -> Option<u32> {
    let (from, to) = period.days(first, today);
    let (from_before, to_before) = match period {
        // The same number of days, right before.
        Period::Days { .. } => (plus(from, -days_from(from, to) - 1), plus(from, -1)),
        Period::Week(_) | Period::Month(_) | Period::Year(_) | Period::AllTime => {
            period.stepped(false)?.days(first, today)
        }
    };
    if first > from_before {
        return None;
    }
    let to_before = if period.is_running(today) {
        let same_day = match period {
            // March 30 is February's last day at the most, and February 29
            // the 28th of a year without it.
            Period::Month(_) => same_day_of(Month::of(from_before), today),
            Period::Year(_) => same_day_of(Month::new(from_before.year, today.month), today),
            Period::Week(_) | Period::Days { .. } | Period::AllTime => {
                plus(from_before, days_from(from, today))
            }
        };
        same_day.min(to_before)
    } else {
        to_before
    };
    Some(count(between(plays, from_before, to_before)))
}

/// The day of `month` that `day` is of its own.
fn same_day_of(month: Month, day: Day) -> Day {
    month.day(day.day).min(last_of(month))
}

pub(super) fn days_from(from: Day, to: Day) -> i64 {
    let days = |day: Day| {
        day.date()
            .map_or(0, |date| i64::from(date.num_days_from_ce()))
    };
    days(to) - days(from)
}

// ── Over time ───────────────────────────────────────────────────────────────

fn bars(input: &PlaysInput, span: BarSpan, from: Day, to: Day) -> Vec<Bar> {
    stretches(span, from, to)
        .into_iter()
        .map(|(from, to)| {
            let plays = between(&input.plays, from, to);
            let tallies = Tallies::of(plays, &input.songs);
            let albums = tallies.rank(|song| Entry::album(song).into_iter().collect());
            Bar {
                from,
                to,
                plays: count(plays),
                seconds: tallies.seconds(),
                top_album: albums.into_iter().next(),
            }
        })
        .collect()
}

/// What a bar stands for in the chart of the days `from` to `to`.
fn span_of(period: Period, from: Day, to: Day) -> BarSpan {
    let months = (to.year - from.year) * 12 + to.month as i32 - from.month as i32 + 1;
    let by_day = match period {
        Period::Week(_) | Period::Month(_) => true,
        Period::Year(_) | Period::AllTime => false,
        Period::Days { .. } => days_from(from, to) < i64::from(DAY_BARS),
    };
    if by_day {
        BarSpan::Day
    } else if months <= MONTH_BARS {
        BarSpan::Month
    } else {
        BarSpan::Year
    }
}

/// What each bar covers of the days `from` to `to`.
fn stretches(span: BarSpan, from: Day, to: Day) -> Vec<(Day, Day)> {
    let last = |start: Day| match span {
        BarSpan::Day => start,
        BarSpan::Month => last_of(Month::of(start)),
        BarSpan::Year => Day::new(start.year, 12, 31),
    };
    let next = |(_, end): &(Day, Day)| {
        let start = plus(*end, 1);
        // The calendar's own end: `plus` stays where it is there.
        (start > *end && start <= to).then(|| (start, last(start).min(to)))
    };
    std::iter::successors(Some((from, last(from).min(to))), next).collect()
}

// ── Who and what ────────────────────────────────────────────────────────────

/// How a song was played in a stretch.
struct Tally<'a> {
    song: &'a HistorySong,
    plays: u32,
    first: i64,
    last: i64,
}

impl Tally<'_> {
    fn seconds(&self) -> u64 {
        u64::from(self.plays) * u64::from(self.song.song.duration)
    }
}

/// The songs played in a stretch, those the library still has.
struct Tallies<'a>(Vec<Tally<'a>>);

/// One an entry of a list is about.
struct Entry<'a> {
    id: &'a str,
    name: &'a str,
    by: &'a str,
}

impl<'a> Entry<'a> {
    fn plain(credit: &'a Credit) -> Self {
        Self {
            id: &credit.id,
            name: &credit.name,
            by: "",
        }
    }

    fn artists(song: &'a HistorySong) -> impl Iterator<Item = Self> {
        artists_of(song).map(Self::plain)
    }

    fn album(song: &'a HistorySong) -> Option<Self> {
        let song = &song.song;
        let id = song.album_id.as_deref().filter(|id| !id.is_empty())?;
        let of_the_album = song.album_artist.as_deref().filter(|by| !by.is_empty());
        (song.album != UNKNOWN_ALBUM).then(|| Self {
            id,
            name: &song.album,
            by: of_the_album.unwrap_or(&song.artist),
        })
    }
}

/// The artists `song` names, but for the one that stands for none.
fn artists_of(song: &HistorySong) -> impl Iterator<Item = &Credit> {
    (song.artists.iter()).filter(|artist| artist.name != UNKNOWN_ARTIST)
}

impl<'a> Tallies<'a> {
    fn of(plays: &[Play], songs: &'a HashMap<String, std::sync::Arc<HistorySong>>) -> Self {
        let mut places: HashMap<&str, usize> = HashMap::new();
        let mut tallies: Vec<Tally<'a>> = Vec::new();
        for play in plays {
            let Some(id) = play.track.song_id() else {
                continue;
            };
            if let Some(tally) = places.get(id).and_then(|place| tallies.get_mut(*place)) {
                tally.plays += 1;
                // The plays go back in time.
                tally.first = play.at;
            } else if let Some(song) = songs.get(id) {
                places.insert(id, tallies.len());
                tallies.push(Tally {
                    song,
                    plays: 1,
                    first: play.at,
                    last: play.at,
                });
            }
        }
        Self(tallies)
    }

    fn seconds(&self) -> u64 {
        self.0.iter().map(Tally::seconds).sum()
    }

    fn songs(&self) -> Vec<Ranked> {
        let mut songs: Vec<Ranked> = (self.0.iter())
            .map(|tally| {
                let song = &tally.song.song;
                Ranked {
                    mbid: None,
                    id: Some(song.id.clone()),
                    name: song.title.clone(),
                    by: song.artist.clone(),
                    plays: tally.plays,
                    seconds: tally.seconds(),
                    cover_song: Some(song.id.clone()),
                    last: tally.last,
                }
            })
            .collect();
        songs.sort_unstable_by(most_played);
        songs
    }

    /// The most played of what each song counts for, each entry once a play.
    /// Its cover is that of its most played song.
    fn rank(&self, of: impl Fn(&'a HistorySong) -> Vec<Entry<'a>>) -> Vec<Ranked> {
        let mut entries: HashMap<&str, (Ranked, &Tally<'a>)> = HashMap::new();
        for tally in &self.0 {
            for entry in of(tally.song) {
                let (ranked, best) = entries.entry(entry.id).or_insert_with(|| {
                    let ranked = Ranked {
                        id: Some(entry.id.to_owned()),
                        name: entry.name.to_owned(),
                        by: entry.by.to_owned(),
                        ..Ranked::default()
                    };
                    (ranked, tally)
                });
                ranked.plays += tally.plays;
                ranked.seconds += tally.seconds();
                ranked.last = ranked.last.max(tally.last);
                let place = |of: &Tally<'_>| (of.plays, of.last);
                if place(tally) > place(best) {
                    *best = tally;
                }
            }
        }
        let mut ranked: Vec<Ranked> = (entries.into_values())
            .map(|(ranked, best)| Ranked {
                cover_song: Some(best.song.song.id.clone()),
                ..ranked
            })
            .collect();
        ranked.sort_unstable_by(most_played);
        ranked
    }

    /// The artists first played on `from` or later, the most played first. One
    /// with a song that was played before the log began, or of which that is
    /// not known, is not among them.
    fn new_artists(&self, input: &PlaysInput, from: Day) -> Vec<NewArtist> {
        let mut old: HashSet<&str> = (input.songs.values())
            .filter(|song| song.before_log != Some(0))
            .flat_map(|song| artists_of(song))
            .map(|artist| artist.id.as_str())
            .collect();
        let earlier = DaySpan::of(from).map_or(&[][..], |from| {
            let plays = counted(&input.plays);
            let start = plays.partition_point(|play| play.at >= from.from);
            plays.get(start..).unwrap_or_default()
        });
        let seen: HashSet<&str> = (earlier.iter())
            .filter_map(|play| play.track.song_id())
            .collect();
        old.extend(
            (seen.into_iter())
                .filter_map(|id| input.songs.get(id))
                .flat_map(|song| artists_of(song))
                .map(|artist| artist.id.as_str()),
        );
        let mut firsts: HashMap<&str, &Tally<'a>> = HashMap::new();
        for tally in &self.0 {
            for artist in artists_of(tally.song) {
                let first = firsts.entry(artist.id.as_str()).or_insert(tally);
                if tally.first < first.first {
                    *first = tally;
                }
            }
        }
        self.rank(|song| {
            Entry::artists(song)
                .filter(|artist| !old.contains(artist.id))
                .collect()
        })
        .into_iter()
        .filter_map(|artist| {
            let first = firsts.get(artist.id.as_deref()?)?;
            Some(NewArtist {
                first: first.first,
                first_song: first.song.song.title.clone(),
                artist,
            })
        })
        .collect()
    }
}

/// More plays first, then the one played last; the rest only keeps the order
/// the same from one run to the next.
fn most_played(a: &Ranked, b: &Ranked) -> Ordering {
    (b.plays.cmp(&a.plays))
        .then_with(|| b.last.cmp(&a.last))
        .then_with(|| a.name.cmp(&b.name))
        .then_with(|| a.id.cmp(&b.id))
}
