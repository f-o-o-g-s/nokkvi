//! The Stats view's numbers and which period they are of.

use std::{
    borrow::Cow,
    collections::{HashMap, HashSet},
    sync::Arc,
};

use nokkvi_data::{
    backend::listened_stats::ListenedPart,
    types::{
        day_picker::Month,
        history::{Day, HistorySong, HistorySource, Play, day_label, day_of},
        history_facts::date_text,
        play_record::RecordStats,
        song::Song,
        stats::{Bar, Period, PeriodKind, Ranked, Stats, Totals},
    },
    utils::noun::Noun,
};

use super::{
    HistoryState, Listened, Marks, PanelText, PartState, RevisedRows, counted_words, part_of,
};
use crate::{
    View,
    widgets::{count_with_commas, format_count_with_commas},
};

/// How many entries a list shows before all of them are asked for.
pub(crate) const TOP_FIRST: usize = 10;

/// How many new artists and how many skipped songs have a row.
const FEW_SHOWN: usize = 5;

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
    /// Whose counts the page shows: the server log's, or ListenBrainz's own.
    pub source: HistorySource,
    /// ListenBrainz's.
    pub listened: Listened,
    /// The numbers on show, and what of.
    pub shown: Option<(StatsStamp, Arc<Stats>)>,
    /// nokkvi's own play record, and over which period. Read it through
    /// [`Self::own_record`].
    pub record: Option<(Period, Arc<RecordStats>)>,
    /// The run on its way: one at a time.
    pub run: Option<StatsStamp>,
    /// The run that came to nothing, not to be tried over and over.
    pub failed: Option<StatsStamp>,
    /// Which of the lists is on show.
    pub tab: TopTab,
    /// What the page is built from, top to bottom.
    pub rows: RevisedRows<StatsRow>,
    /// The page has settled on a period since it was opened.
    pub opened: bool,
    /// The period is one the user went to: it stays until they pick another.
    pub stepped: bool,
    /// Every entry of the list shows, not the first [`TOP_FIRST`] alone.
    pub whole_list: bool,
    /// Songs of the log are still being read: what needs them is not there yet.
    pub waits_for_songs: bool,
    /// The same of the numbers being worked out.
    pub run_waits: bool,
    /// Where Left and Right went inside the stops.
    pub period_pick: Option<PeriodPick>,
    pub tile: Tile,
    /// `None`: the newest bar with plays.
    pub bar: Option<usize>,
    /// The bar under the pointer.
    pub pointed: Option<usize>,
    /// `weekday * 24 + hour`; `None`: the hour with the most plays.
    pub hour: Option<usize>,
    /// The hour under the pointer.
    pub hour_pointed: Option<usize>,
    /// The chart Left or Right moved in since the pointer last did: its heading
    /// is about the ring, not about what the pointer was left on.
    pub keys_in: Option<StatsRow>,
    /// The skipped songs that the server's log doesn't know, looked up for
    /// their covers.
    pub skipped_songs: HashMap<String, Arc<HistorySong>>,
    /// Those that were asked for.
    pub skipped_asked: HashSet<String>,
    /// What the play record was last read for.
    pub record_asked: Option<RecordAsk>,
    /// The play record the rows were laid out with.
    record_laid_out: Option<Arc<RecordStats>>,
    /// The year whose recap the page offers, and what it was looked up for.
    pub your_year: Option<(YearFor, Option<i32>)>,
    /// The period bar has room for that button.
    pub your_year_fits: bool,
    /// What the cover pane shows, and for what it was worked out.
    pub panel: Option<(PanelFor, Option<StatsPanel>)>,
    /// The view about to open from here, and the way back.
    pub leaving: Option<StatsReturn>,
    /// Loves and ratings no other list has.
    pub marks: Marks,
}

/// The rows' revision, the cursor's row, its pick inside it, today.
type PanelFor = (u64, Option<usize>, usize, Day);

/// What the page's part of the play record hangs on: the period, the log and
/// the day, and how often the record was written (`PlayRecorder::written`).
pub(crate) type RecordAsk = (StatsStamp, u64);

/// What the recap on offer hangs on: the newest year it may be of, and the
/// log.
pub(crate) type YearFor = (i32, u64);

/// The cover pane for a stop.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatsPanel {
    pub words: PanelText,
    /// The song whose cover it is.
    pub cover_song: Option<String>,
}

/// A button of the period bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PeriodPick {
    Kind(PeriodKind),
    Earlier,
    /// The period's name, which opens the calendar.
    Days,
    Later,
    /// Your Year.
    YourYear,
}

/// One of the numbers over the chart.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Tile {
    #[default]
    Plays,
    Hours,
    Songs,
    Artists,
    Albums,
    NewArtists,
    DaysInARow,
    BusiestDay,
}

impl Tile {
    pub const ALL: [Self; 8] = [
        Self::Plays,
        Self::Hours,
        Self::Songs,
        Self::Artists,
        Self::Albums,
        Self::NewArtists,
        Self::DaysInARow,
        Self::BusiestDay,
    ];

    /// The songs of the log have to be known for it.
    pub fn needs_songs(self) -> bool {
        !matches!(self, Self::Plays | Self::DaysInARow | Self::BusiestDay)
    }

    /// The number.
    pub fn figure(self, totals: &Totals) -> String {
        let count = match self {
            Self::Plays => totals.plays,
            Self::Hours => return estimate(totals.seconds).0,
            Self::Songs => totals.songs,
            Self::Artists => totals.artists,
            Self::Albums => totals.albums,
            Self::NewArtists => totals.new_artists,
            Self::DaysInARow => totals.longest_run,
            Self::BusiestDay => totals.busiest.map_or(0, |(_, plays)| plays),
        };
        format_count_with_commas(count)
    }

    /// What the number is of, the fullest wording first: the first that fits
    /// is shown.
    pub fn says(self, totals: &Totals, period: Period, is_running: bool) -> Vec<String> {
        let counted = |noun: Noun, n: u32| vec![noun.word(n as usize).to_owned()];
        match self {
            Self::Plays => {
                let word = Noun::PLAY.word(totals.plays as usize);
                let mut says = Vec::new();
                if let Some(before) = totals.before {
                    let before = format_count_with_commas(before);
                    let one = match period {
                        Period::Week(_) => "week",
                        Period::Month(_) => "month",
                        Period::Year(_) => "year",
                        Period::AllTime | Period::Days { .. } => "",
                    };
                    // While it runs, the one before is counted up to the same
                    // point: "before" alone would mean all of it.
                    match (is_running, period.own_days()) {
                        (true, Some(days)) => {
                            let days = Noun::new("day", "days").count(days);
                            says.push(format!("{word}, {before} by then in the {days} before"));
                        }
                        (true, None) if !one.is_empty() => {
                            says.push(format!("{word}, {before} by now last {one}"));
                        }
                        (false, _) if !one.is_empty() => {
                            says.push(format!("{word}, {before} the {one} before"));
                        }
                        (true | false, _) => {}
                    }
                    let when = if is_running { "by then" } else { "before" };
                    says.push(format!("{word}, {before} {when}"));
                }
                says.push(word.to_owned());
                says
            }
            Self::Hours => vec![estimate(totals.seconds).1.to_owned()],
            Self::Songs => counted(Noun::SONG, totals.songs),
            Self::Artists => counted(Noun::ARTIST, totals.artists),
            Self::Albums => counted(Noun::ALBUM, totals.albums),
            Self::NewArtists => counted(Noun::new("new artist", "new artists"), totals.new_artists),
            Self::DaysInARow => counted(
                Noun::new("day in a row", "days in a row"),
                totals.longest_run,
            ),
            Self::BusiestDay => {
                let Some((day, _)) = totals.busiest else {
                    return vec!["busiest day".to_owned()];
                };
                let short = format!("{} {}", short_month(day), day.day);
                let mut says = vec![format!("busiest day, {short}")];
                if period == Period::AllTime {
                    says.insert(0, format!("busiest day, {short}, {}", day.year));
                }
                says.push(short);
                says
            }
        }
    }
}

/// What the songs' lengths add up to, and in what: "~1,350" and "estimated
/// hours", to a tenth where there are few, or minutes for less than one.
fn estimate(seconds: u64) -> (String, &'static str) {
    const MINUTES: Noun = Noun::new("estimated minute", "estimated minutes");
    const HOURS: &str = "estimated hours";
    let few = seconds as f64 / 3600.0;
    if seconds < 3600 {
        let minutes = (((seconds + 30) / 60) as u32).max(1);
        (format!("~{minutes}"), MINUTES.word(minutes))
    } else if seconds < 36_000 {
        (format!("~{few:.1}"), HOURS)
    } else {
        let whole = u32::try_from((seconds + 1800) / 3600).unwrap_or(u32::MAX);
        (format!("~{}", format_count_with_commas(whole)), HOURS)
    }
}

fn short_month(day: Day) -> &'static str {
    let name = Month::of(day).grid().month_name;
    name.get(..3).unwrap_or(name)
}

/// The bars of a period, by what one of them covers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BarSpan {
    Day,
    Month,
    Year,
}

impl BarSpan {
    pub(crate) fn of(bar: &Bar) -> Self {
        if bar.from == bar.to {
            Self::Day
        } else if Month::of(bar.from) == Month::of(bar.to) {
            Self::Month
        } else {
            Self::Year
        }
    }

    pub(crate) fn title(self) -> &'static str {
        match self {
            Self::Day => "Plays by Day",
            Self::Month => "Plays by Month",
            Self::Year => "Plays by Year",
        }
    }
}

/// The name of a bar beside its value: "July", "July 24", "2026". With its
/// year where the page shows more than one.
pub(crate) fn bar_name(bar: &Bar, period: Period) -> String {
    let month = Month::of(bar.from).grid().month_name;
    let year = match period {
        Period::AllTime | Period::Days { .. } => format!(" {}", bar.from.year),
        Period::Week(_) | Period::Month(_) | Period::Year(_) => String::new(),
    };
    match BarSpan::of(bar) {
        BarSpan::Day if year.is_empty() => format!("{month} {}", bar.from.day),
        BarSpan::Day => format!("{month} {},{year}", bar.from.day),
        BarSpan::Month => format!("{month}{year}"),
        BarSpan::Year => bar.from.year.to_string(),
    }
}

/// What stands under a bar, in full and short.
pub(crate) fn bar_labels(bar: &Bar, period: Period) -> (String, String) {
    let month = short_month(bar.from);
    let letter = month.get(..1).unwrap_or(month).to_owned();
    match (BarSpan::of(bar), period) {
        (BarSpan::Day, Period::Week(_)) => {
            const DAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
            let day = DAYS[bar.from.weekday() % 7];
            (format!("{day} {}", bar.from.day), day[..1].to_owned())
        }
        (BarSpan::Day, _) => (bar.from.day.to_string(), bar.from.day.to_string()),
        (BarSpan::Month, Period::Year(_)) => (month.to_owned(), letter),
        // Months of several years: January says which one begins.
        (BarSpan::Month, _) => {
            let year = bar.from.year.rem_euclid(100);
            (format!("{month} {year:02}"), letter)
        }
        (BarSpan::Year, _) => (
            bar.from.year.to_string(),
            format!("{:02}", bar.from.year.rem_euclid(100)),
        ),
    }
}

/// One stop of the page: a row of its list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatsRow {
    Period,
    Tiles,
    /// The plays over time, under their heading.
    Chart,
    /// The heading of the lists.
    MostPlayed,
    /// An entry of the list on show.
    Top(usize),
    /// All the list has, or the first of it again.
    ShowMore,
    /// The hours of the week, under their heading.
    Hours,
    /// The heading of the artists never played before.
    NewArtists,
    NewArtist(usize),
    /// nokkvi's own play record, under its heading.
    Record,
    /// The heading of the songs left early.
    MostSkipped,
    Skipped(usize),
    ClearRecord,
}

/// What a row of the page is about, with its place among its kind.
#[derive(Debug, Clone, Copy)]
pub struct Entry<'a> {
    pub kind: TopTab,
    pub ranked: &'a Ranked,
}

impl Default for StatsState {
    fn default() -> Self {
        Self {
            period: Period::holding(PeriodKind::default(), Day::today()),
            source: HistorySource::Server,
            listened: Listened::default(),
            shown: None,
            record: None,
            run: None,
            failed: None,
            tab: TopTab::default(),
            rows: RevisedRows::default(),
            opened: false,
            stepped: false,
            whole_list: false,
            waits_for_songs: false,
            run_waits: false,
            period_pick: None,
            tile: Tile::default(),
            bar: None,
            pointed: None,
            hour: None,
            hour_pointed: None,
            keys_in: None,
            skipped_songs: HashMap::new(),
            skipped_asked: HashSet::new(),
            record_asked: None,
            record_laid_out: None,
            your_year: None,
            your_year_fits: false,
            panel: None,
            leaving: None,
            marks: Marks::default(),
        }
    }
}

impl StatsState {
    /// nokkvi's own play record over the period on show; `None` until it is
    /// read, or when it can't be.
    pub fn own_record(&self) -> Option<&Arc<RecordStats>> {
        let (period, record) = self.record.as_ref()?;
        (*period == self.period).then_some(record)
    }

    /// The end of a session: the numbers are one account's.
    pub fn reset_for_session(&mut self) {
        *self = Self {
            listened: self.listened.forgotten(),
            ..Self::default()
        };
    }

    /// The page shows ListenBrainz's own counts.
    pub fn is_listens(&self) -> bool {
        self.source == HistorySource::ListenBrainz
    }

    /// A song of the page's: ListenBrainz's lists and Most Skipped name some
    /// the server's log lacks.
    pub fn song<'a>(&'a self, history: &'a HistoryState, id: &str) -> Option<&'a Arc<HistorySong>> {
        (self.is_listens().then(|| self.listened.song(id)).flatten())
            .or_else(|| history.server_song(id))
            .or_else(|| self.skipped_songs.get(id))
    }

    /// The song `id` was loved or rated: in the songs the log lacks, too.
    pub fn update_song(&mut self, id: &str, change: impl Fn(&mut Song)) {
        if let Some(song) = self.skipped_songs.get_mut(id) {
            change(&mut Arc::make_mut(song).song);
        }
        self.listened.update_song(id, change);
    }

    /// The skipped songs on show that nothing on the page knows and nobody
    /// asked for yet.
    pub fn skipped_unknown(&self, history: &HistoryState) -> Vec<String> {
        let skipped = self.own_record().into_iter();
        (skipped.flat_map(|record| record.most_skipped.iter().take(FEW_SHOWN)))
            .filter_map(|(song, _)| song.id.clone())
            .filter(|id| self.song(history, id).is_none() && !self.skipped_asked.contains(id))
            .collect()
    }

    /// The bar the chart's heading is about: the one under the pointer or, with
    /// the ring on the chart, the picked one. The last to move has the say.
    pub fn bar_named(&self, has_ring: bool) -> Option<usize> {
        self.named(StatsRow::Chart, self.pointed, self.bar_picked(), has_ring)
    }

    /// [`Self::bar_named`] for the hours.
    pub fn hour_named(&self, has_ring: bool) -> Option<usize> {
        let picked = self.hour_picked();
        self.named(StatsRow::Hours, self.hour_pointed, picked, has_ring)
    }

    fn named(
        &self,
        chart: StatsRow,
        pointed: Option<usize>,
        picked: Option<usize>,
        has_ring: bool,
    ) -> Option<usize> {
        let picked = picked.filter(|_| has_ring);
        if self.keys_in == Some(chart) {
            picked.or(pointed)
        } else {
            pointed.or(picked)
        }
    }

    /// The numbers over the chart: of ListenBrainz's, those it has.
    pub fn tiles(&self) -> Vec<Tile> {
        let has = |tile: &Tile| {
            let state = self.tile_state(*tile);
            !matches!(state, PartState::Nothing | PartState::Failed)
        };
        Tile::ALL.into_iter().filter(has).collect()
    }

    /// Whether `tile`'s number is here.
    pub fn tile_state(&self, tile: Tile) -> PartState {
        if !self.is_listens() {
            return if tile.needs_songs() && self.waits_for_songs {
                PartState::Waiting
            } else {
                PartState::Here
            };
        }
        let list = |tab| part_of(tab).map_or(PartState::Nothing, |it| self.listened.state_of(it));
        match tile {
            Tile::Plays => self.listened.state_of(ListenedPart::Activity),
            Tile::Songs => list(TopTab::Songs),
            Tile::Artists => list(TopTab::Artists),
            Tile::Albums => list(TopTab::Albums),
            // It gives no lengths and no single days of a year.
            Tile::Hours | Tile::NewArtists | Tile::DaysInARow | Tile::BusiestDay => {
                PartState::Nothing
            }
        }
    }

    /// The lists there are.
    pub fn tabs(&self) -> &'static [TopTab] {
        if self.is_listens() {
            const LISTENED: [TopTab; 3] = [TopTab::Songs, TopTab::Artists, TopTab::Albums];
            &LISTENED
        } else {
            &TopTab::ALL
        }
    }

    /// The period goes on: its numbers are still to come.
    pub fn is_running(&self, today: Day) -> bool {
        if self.is_listens() {
            self.listened.range.earlier().is_some()
        } else {
            self.period.is_running(today)
        }
    }

    /// When ListenBrainz counted, for the line that says whose numbers these
    /// are; `None` for the server's.
    pub fn counted_words(&self, today: Day) -> Option<String> {
        (self.is_listens()).then(|| counted_words(self.listened.counted_on(), today))
    }

    /// The same for the chart, whose days are ListenBrainz's: an evening west of
    /// Greenwich counts for the day after, while the hours are the clock's here.
    pub fn chart_words(&self, today: Day) -> Option<String> {
        let words = self.counted_words(today)?;
        let bars = &self.stats()?.bars;
        let by_day = bars.first().is_some_and(|bar| bar.from == bar.to);
        Some(if by_day {
            format!("{words}, days in UTC")
        } else {
            words
        })
    }

    /// The first day of all the plays, for All Time.
    pub fn since(&self, reach: Option<(Day, Day)>) -> Option<Day> {
        if self.is_listens() {
            Some(self.stats()?.bars.first()?.from)
        } else {
            reach.map(|(first, _)| first)
        }
    }

    /// The entries of the list on show.
    pub fn top(&self) -> &[Ranked] {
        let Some((_, stats)) = &self.shown else {
            return &[];
        };
        match self.tab {
            TopTab::Songs => &stats.songs,
            TopTab::Artists => &stats.artists,
            TopTab::Albums => &stats.albums,
            TopTab::Genres => &stats.genres,
        }
    }

    /// The entry the row at `index` is of.
    pub fn entry_at(&self, index: usize) -> Option<Entry<'_>> {
        self.entry_of(*self.rows.get(index)?)
    }

    pub fn entry_of(&self, row: StatsRow) -> Option<Entry<'_>> {
        let (kind, ranked) = match row {
            StatsRow::Top(place) => (self.tab, self.top().get(place)?),
            StatsRow::NewArtist(place) => {
                let new = self.stats()?.new_artists.get(place)?;
                (TopTab::Artists, &new.artist)
            }
            StatsRow::Skipped(place) => {
                let (song, _) = self.own_record()?.most_skipped.get(place)?;
                (TopTab::Songs, song)
            }
            StatsRow::Period
            | StatsRow::Tiles
            | StatsRow::Chart
            | StatsRow::MostPlayed
            | StatsRow::ShowMore
            | StatsRow::Hours
            | StatsRow::NewArtists
            | StatsRow::Record
            | StatsRow::MostSkipped
            | StatsRow::ClearRecord => return None,
        };
        Some(Entry { kind, ranked })
    }

    /// The entries under the heading `row`: what its menu plays and adds.
    pub fn entries_under(&self, row: StatsRow) -> Vec<Entry<'_>> {
        (self.rows.iter())
            .filter(|each| match row {
                StatsRow::MostPlayed => matches!(each, StatsRow::Top(_)),
                StatsRow::NewArtists => matches!(each, StatsRow::NewArtist(_)),
                StatsRow::MostSkipped => matches!(each, StatsRow::Skipped(_)),
                StatsRow::Period
                | StatsRow::Tiles
                | StatsRow::Chart
                | StatsRow::Top(_)
                | StatsRow::ShowMore
                | StatsRow::Hours
                | StatsRow::NewArtist(_)
                | StatsRow::Record
                | StatsRow::Skipped(_)
                | StatsRow::ClearRecord => false,
            })
            .filter_map(|each| self.entry_of(*each))
            .collect()
    }

    /// Something was heard in nokkvi in the period.
    pub fn record_has_numbers(&self) -> bool {
        (self.own_record()).is_some_and(|record| record.plays > 0 || record.radio > 0)
    }

    /// Whether the record changed since the rows were laid out.
    pub fn record_is_news(&self) -> bool {
        match (self.own_record(), &self.record_laid_out) {
            (Some(now), Some(then)) => !Arc::ptr_eq(now, then),
            (now, then) => now.is_some() != then.is_some(),
        }
    }
}

impl StatsState {
    pub fn stats(&self) -> Option<&Stats> {
        self.shown.as_ref().map(|(_, stats)| &**stats)
    }

    /// Build the page's rows again from the numbers on show.
    pub fn lay_out(&mut self) {
        let mut rows = Vec::new();
        if let Some(stats) = self.stats() {
            rows.push(StatsRow::Period);
            if stats.totals.plays > 0 || (self.is_listens() && self.listened.has_numbers()) {
                rows.push(StatsRow::Tiles);
                if !stats.bars.is_empty() {
                    rows.push(StatsRow::Chart);
                }
                rows.push(StatsRow::MostPlayed);
                let listed = if self.waits_for_songs {
                    0
                } else {
                    self.top().len()
                };
                let shown = if self.whole_list {
                    listed
                } else {
                    listed.min(TOP_FIRST)
                };
                rows.extend((0..shown).map(StatsRow::Top));
                if listed > TOP_FIRST {
                    rows.push(StatsRow::ShowMore);
                }
                if stats.hours.is_some() {
                    rows.push(StatsRow::Hours);
                }
                if !self.waits_for_songs && !stats.new_artists.is_empty() {
                    let shown = stats.new_artists.len().min(FEW_SHOWN);
                    rows.push(StatsRow::NewArtists);
                    rows.extend((0..shown).map(StatsRow::NewArtist));
                }
            }
            // It has its own say: radio is in no log.
            if let Some(record) = self.own_record() {
                rows.push(StatsRow::Record);
                if !record.most_skipped.is_empty() {
                    let shown = record.most_skipped.len().min(FEW_SHOWN);
                    rows.push(StatsRow::MostSkipped);
                    rows.extend((0..shown).map(StatsRow::Skipped));
                }
                if record.since.is_some() {
                    rows.push(StatsRow::ClearRecord);
                }
            }
        }
        self.record_laid_out = self.own_record().cloned();
        self.rows = rows.into();
    }

    /// A line of plain words under the heading `row`, where what belongs there
    /// is missing. It is a part of that row: nothing in it can be picked.
    pub fn note_under(&self, row: StatsRow) -> Option<Cow<'static, str>> {
        if self.is_listens() {
            return match row {
                StatsRow::Period if !self.listened.has_numbers() => {
                    Some(self.listened.note().into())
                }
                StatsRow::MostPlayed if self.top().is_empty() => Some(
                    (self.listened.list_note(self.tab))
                        .map_or_else(|| "Nothing to list here.".into(), Into::into),
                ),
                _ => None,
            };
        }
        let says = match row {
            StatsRow::Period if self.stats()?.totals.plays == 0 => "No plays in this period.",
            StatsRow::MostPlayed if self.waits_for_songs => "Loading...",
            // Songs without an album or a genre, or gone from the server.
            StatsRow::MostPlayed if self.top().is_empty() => "Nothing to list here.",
            _ => return None,
        };
        Some(says.into())
    }

    /// The stop at row `index`.
    pub fn stop_at(&self, index: usize) -> Option<StopKey> {
        Some(match self.rows.get(index)? {
            StatsRow::Period => StopKey::Period,
            StatsRow::Tiles => StopKey::Tiles,
            StatsRow::Chart => StopKey::Chart,
            StatsRow::MostPlayed => StopKey::MostPlayed,
            StatsRow::Top(place) => StopKey::Row(self.tab, row_id(self.top().get(*place)?)),
            StatsRow::ShowMore => StopKey::ShowMore,
            StatsRow::Hours => StopKey::Hours,
            StatsRow::NewArtists => StopKey::NewArtists,
            row @ StatsRow::NewArtist(_) => StopKey::NewArtist(row_id(self.entry_of(*row)?.ranked)),
            StatsRow::Record => StopKey::Record,
            StatsRow::MostSkipped => StopKey::MostSkipped,
            row @ StatsRow::Skipped(_) => StopKey::Skipped(row_id(self.entry_of(*row)?.ranked)),
            StatsRow::ClearRecord => StopKey::ClearRecord,
        })
    }

    /// Where the stop is now. An entry that left the list has its heading.
    pub fn row_of(&self, stop: &StopKey) -> Option<usize> {
        let find = |wanted: StatsRow| self.rows.iter().position(|row| *row == wanted);
        match stop {
            StopKey::Period => find(StatsRow::Period),
            StopKey::Tiles => find(StatsRow::Tiles),
            StopKey::Chart => find(StatsRow::Chart),
            StopKey::MostPlayed => find(StatsRow::MostPlayed),
            StopKey::ShowMore => find(StatsRow::ShowMore).or_else(|| find(StatsRow::MostPlayed)),
            StopKey::Row(tab, id) => (*tab == self.tab)
                .then(|| self.top().iter().position(|entry| row_id(entry) == *id))
                .flatten()
                .and_then(|place| find(StatsRow::Top(place)))
                .or_else(|| find(StatsRow::MostPlayed)),
            StopKey::Hours => find(StatsRow::Hours),
            StopKey::NewArtists => find(StatsRow::NewArtists),
            StopKey::NewArtist(id) => (self.rows.iter())
                .position(|row| matches!(row, StatsRow::NewArtist(_)) && self.is_of(*row, id))
                .or_else(|| find(StatsRow::NewArtists)),
            StopKey::Record => find(StatsRow::Record),
            StopKey::MostSkipped => find(StatsRow::MostSkipped).or_else(|| find(StatsRow::Record)),
            StopKey::Skipped(id) => (self.rows.iter())
                .position(|row| matches!(row, StatsRow::Skipped(_)) && self.is_of(*row, id))
                .or_else(|| find(StatsRow::MostSkipped))
                .or_else(|| find(StatsRow::Record)),
            StopKey::ClearRecord => find(StatsRow::ClearRecord).or_else(|| find(StatsRow::Record)),
        }
        // What only a period with plays has.
        .or_else(|| find(StatsRow::Period))
    }

    fn is_of(&self, row: StatsRow, id: &str) -> bool {
        (self.entry_of(row)).is_some_and(|entry| row_id(entry.ranked) == id)
    }

    /// The buttons of the period bar that do something, left to right.
    pub fn period_picks(&self, reach: Option<(Day, Day)>, today: Day) -> Vec<PeriodPick> {
        let mut picks: Vec<_> = PeriodKind::ALL.into_iter().map(PeriodPick::Kind).collect();
        let first = reach.map_or(today, |(first, _)| first);
        let (earlier, later) = if self.is_listens() {
            let range = self.listened.range;
            (range.earlier().is_some(), range.later().is_some())
        } else {
            (
                self.period.earlier(first).is_some(),
                self.period.later(today).is_some(),
            )
        };
        if earlier {
            picks.push(PeriodPick::Earlier);
        }
        // ListenBrainz counts for its own periods alone.
        if !self.is_listens() {
            picks.push(PeriodPick::Days);
        }
        if later {
            picks.push(PeriodPick::Later);
        }
        if self.your_year_fits && self.your_year().is_some() {
            picks.push(PeriodPick::YourYear);
        }
        picks
    }

    /// The year whose recap is on offer.
    pub fn your_year(&self) -> Option<i32> {
        self.your_year?.1
    }

    /// The newest year a recap may be of: the one on show, else the running
    /// one from December on.
    pub fn newest_your_year(&self, today: Day) -> i32 {
        match self.period {
            Period::Year(year) => year,
            Period::Week(_) | Period::Month(_) | Period::AllTime | Period::Days { .. } => {
                if today.month == 12 {
                    today.year
                } else {
                    today.year - 1
                }
            }
        }
    }

    /// The hour the grid's stop is on.
    pub fn hour_picked(&self) -> Option<usize> {
        self.hour.or_else(|| self.most_hour())
    }

    /// The hour of the week with the most plays; of two alike the earlier.
    pub fn most_hour(&self) -> Option<usize> {
        let hours = self.stats()?.hours.as_ref()?;
        let plays = || hours.iter().flatten().copied();
        let most = plays().max().filter(|most| *most > 0)?;
        plays().position(|each| each == most)
    }

    pub fn plays_at(&self, hour: usize) -> u32 {
        let hours = self.stats().and_then(|stats| stats.hours.as_ref());
        (hours.and_then(|hours| hours.get(hour / 24)?.get(hour % 24)))
            .copied()
            .unwrap_or(0)
    }

    /// Where exactly this stop is now; an entry that left the list is nowhere.
    pub fn row_still_of(&self, stop: &StopKey) -> Option<usize> {
        self.row_of(stop)
            .filter(|row| self.stop_at(*row).as_ref() == Some(stop))
    }

    /// The button of the period bar the ring is on.
    pub fn period_picked(&self) -> Option<PeriodPick> {
        self.period_pick
            .or_else(|| self.period.kind().map(PeriodPick::Kind))
    }

    /// The bar the chart's stop is on.
    pub fn bar_picked(&self) -> Option<usize> {
        let bars = &self.stats()?.bars;
        self.bar
            .filter(|bar| *bar < bars.len())
            .or_else(|| bars.iter().rposition(|bar| bar.plays > 0))
    }

    /// Another period: what was picked inside the old one is gone.
    pub fn show_period(&mut self, period: Period) {
        self.period = period;
        self.bar = None;
        self.pointed = None;
        self.hour = None;
        self.hour_pointed = None;
        self.keys_in = None;
        self.record = None;
        self.record_asked = None;
    }

    /// The newest day with plays in `from` to `to`.
    pub fn newest_day(&self, from: Day, to: Day) -> Option<Day> {
        let days = &self.stats()?.days;
        (days.iter().rev())
            .map(|(day, _)| *day)
            .find(|day| (from..=to).contains(day))
    }

    /// Where the row at `row` has a pick inside, its number.
    fn pick_in(&self, row: Option<usize>) -> usize {
        match row.and_then(|row| self.rows.get(row)) {
            Some(StatsRow::Chart) => self.bar_picked().unwrap_or(usize::MAX),
            Some(StatsRow::Hours) => self.hour_picked().unwrap_or(usize::MAX),
            _ => 0,
        }
    }

    /// Work out what the cover pane says for the row at the cursor, unless it
    /// is known. `plays` is the whole log, gone through for a song: never in a
    /// draw.
    pub fn settle_panel(
        &mut self,
        row: Option<usize>,
        today: Day,
        plays: &[Play],
        album_of: impl Fn(&str) -> Option<String>,
    ) {
        let wanted = (self.rows.revision(), row, self.pick_in(row), today);
        if self.panel.as_ref().is_some_and(|(held, _)| *held == wanted) {
            return;
        }
        let panel = self.panel_for(row, today, plays, album_of);
        self.panel = Some((wanted, panel));
    }

    pub fn panel(&self) -> Option<&StatsPanel> {
        self.panel.as_ref()?.1.as_ref()
    }

    fn panel_for(
        &self,
        row: Option<usize>,
        today: Day,
        plays: &[Play],
        album_of: impl Fn(&str) -> Option<String>,
    ) -> Option<StatsPanel> {
        let (stamp, stats) = self.shown.as_ref()?;
        let period = stamp.period;
        let row = *self.rows.get(row.unwrap_or(0))?;
        // Of the period's most played, where the row has no cover of its own.
        let top = stats.albums.first().filter(|_| !self.waits_for_songs);
        let top_cover = || top.and_then(|top| top.cover_song.clone());
        match row {
            StatsRow::Chart => {
                let bar = stats.bars.get(self.bar_picked()?)?;
                let mut panel = self.bar_panel(bar, period, today);
                if self.is_listens() {
                    // Which album led a month it doesn't say.
                    panel.cover_song = top_cover();
                }
                Some(panel)
            }
            StatsRow::Top(place) => {
                let entry = self.top().get(place)?;
                let mut panel = self.entry_panel(entry, period, plays, album_of);
                if self.is_listens() {
                    // When it was played last it doesn't say, and the server's
                    // log would say something else.
                    panel.words.before = self.counted_words(today);
                }
                Some(panel)
            }
            StatsRow::Hours => {
                let hour = self.hour_picked()?;
                let most = self.most_hour().filter(|most| *most != hour);
                Some(StatsPanel {
                    words: PanelText {
                        title: hour_name(hour),
                        subtitle: count_with_commas(self.plays_at(hour) as usize, Noun::PLAY),
                        facts: (most.into_iter())
                            .map(|most| {
                                let plays = self.plays_at(most) as usize;
                                let plays = count_with_commas(plays, Noun::PLAY);
                                format!("Most: {}, {plays}", hour_name(most))
                            })
                            .collect(),
                        before: Some(period.label()),
                    },
                    cover_song: top_cover(),
                })
            }
            StatsRow::NewArtists => Some(StatsPanel {
                words: PanelText {
                    title: "New Artists".to_owned(),
                    subtitle: period.label(),
                    facts: vec![new_artists_note(stats.totals.new_artists)],
                    before: None,
                },
                cover_song: (stats.new_artists.first())
                    .and_then(|new| new.artist.cover_song.clone()),
            }),
            StatsRow::NewArtist(place) => {
                let new = stats.new_artists.get(place)?;
                let plays = count_with_commas(new.artist.plays as usize, Noun::PLAY);
                Some(StatsPanel {
                    words: PanelText {
                        title: new.artist.name.clone(),
                        subtitle: match period {
                            Period::Month(_) | Period::Year(_) => {
                                format!("New in {}", period.label())
                            }
                            Period::Week(_) | Period::AllTime | Period::Days { .. } => {
                                "New artist".to_owned()
                            }
                        },
                        facts: vec![
                            format!("First: {}, {}", date_text(new.first), new.first_song),
                            if self.is_running(today) {
                                format!("{plays} since")
                            } else {
                                format!("{plays}, {}", period.label())
                            },
                        ],
                        before: None,
                    },
                    cover_song: new.artist.cover_song.clone(),
                })
            }
            StatsRow::Record | StatsRow::MostSkipped | StatsRow::ClearRecord => {
                let record = self.own_record()?;
                let mut facts = Vec::new();
                if record.plays > 0 {
                    facts.push(format!(
                        "{} to the end, {} skipped",
                        count_with_commas(record.finished as usize, Noun::SONG),
                        format_count_with_commas(record.skipped)
                    ));
                }
                if record.radio > 0 {
                    facts.push(format!("Radio: {}", time_heard(record.radio)));
                }
                Some(StatsPanel {
                    words: PanelText {
                        title: "Heard in nokkvi".to_owned(),
                        subtitle: time_heard(record.heard),
                        facts,
                        before: Some(period.label()),
                    },
                    cover_song: top_cover(),
                })
            }
            StatsRow::Skipped(place) => {
                let (song, skips) = self.own_record()?.most_skipped.get(place)?;
                let skips = Noun::new("skip", "skips").count(*skips as usize);
                Some(StatsPanel {
                    words: PanelText {
                        title: song.name.clone(),
                        subtitle: song.by.clone(),
                        facts: vec![
                            format!("{skips} in {}", Noun::PLAY.count(song.plays as usize)),
                            format!("Heard for {}", time_heard(song.seconds)),
                        ],
                        before: Some(format!("Last: {}", date_text(song.last))),
                    },
                    cover_song: song.cover_song.clone(),
                })
            }
            StatsRow::Period | StatsRow::Tiles | StatsRow::MostPlayed | StatsRow::ShowMore => {
                Some(StatsPanel {
                    words: PanelText {
                        title: period.label(),
                        subtitle: match self.tile_state(Tile::Plays) {
                            PartState::Waiting => "Loading...".to_owned(),
                            PartState::Failed => String::new(),
                            PartState::Nothing | PartState::Here => {
                                self.sum(stats.totals.plays, stats.totals.seconds)
                            }
                        },
                        facts: most_played(top),
                        before: self.counted_words(today),
                    },
                    cover_song: top_cover(),
                })
            }
        }
    }

    /// "1,850 plays, ~120 estimated hours".
    fn sum(&self, plays: u32, seconds: u64) -> String {
        let plays = count_with_commas(plays as usize, Noun::PLAY);
        if self.waits_for_songs || seconds == 0 {
            plays
        } else {
            let (figure, unit) = estimate(seconds);
            format!("{plays}, {figure} {unit}")
        }
    }

    fn bar_panel(&self, bar: &Bar, period: Period, today: Day) -> StatsPanel {
        let (title, enter) = match BarSpan::of(bar) {
            BarSpan::Day => {
                let (name, date) = day_label(bar.from, today);
                let title = if date.is_empty() { name } else { date };
                (title, "Enter shows the day in History")
            }
            BarSpan::Month => (
                Period::Month(Month::of(bar.from)).label(),
                "Enter shows the month in History",
            ),
            BarSpan::Year => (bar_name(bar, period), "Enter shows the year in History"),
        };
        let top = (bar.top_album.as_ref()).filter(|_| !self.waits_for_songs);
        StatsPanel {
            words: PanelText {
                title,
                subtitle: self.sum(bar.plays, bar.seconds),
                facts: most_played(top),
                before: (bar.plays > 0).then(|| enter.to_owned()),
            },
            cover_song: top.and_then(|top| top.cover_song.clone()),
        }
    }

    fn entry_panel(
        &self,
        entry: &Ranked,
        period: Period,
        plays: &[Play],
        album_of: impl Fn(&str) -> Option<String>,
    ) -> StatsPanel {
        let counted = count_with_commas(entry.plays as usize, Noun::PLAY);
        let mut counted = match period {
            Period::Year(_) | Period::Month(_) => format!("{counted} in {}", period.label()),
            Period::AllTime => format!("{counted} in all"),
            Period::Week(_) | Period::Days { .. } => format!("{counted}, {}", period.label()),
        };
        let mut facts = Vec::new();
        let mut last = format!("Last: {}", date_text(entry.last));
        if self.tab == TopTab::Songs {
            let song = entry.id.as_deref();
            facts.extend(song.and_then(album_of).filter(|album| !album.is_empty()));
            if let Some(found) = song.and_then(|id| SongPlays::of(id, plays, period)) {
                if let Some(month) = found.best_month {
                    let name = match period {
                        Period::AllTime => Period::Month(month).label(),
                        _ => month.grid().month_name.to_owned(),
                    };
                    counted = format!("{counted} • Most in {name}");
                }
                if found.first != entry.last {
                    last = format!("First: {} • {last}", date_text(found.first));
                }
            }
        } else if entry.seconds > 0 {
            let (figure, unit) = estimate(entry.seconds);
            facts.push(format!("{figure} {unit}"));
        }
        facts.push(counted);
        StatsPanel {
            words: PanelText {
                title: entry.name.clone(),
                subtitle: entry.by.clone(),
                facts,
                before: Some(last),
            },
            cover_song: entry.cover_song.clone(),
        }
    }
}

/// "Fridays from 20:00 to 21:00", for `weekday * 24 + hour`.
pub(crate) fn hour_name(hour: usize) -> String {
    const DAYS: [&str; 7] = [
        "Sundays",
        "Mondays",
        "Tuesdays",
        "Wednesdays",
        "Thursdays",
        "Fridays",
        "Saturdays",
    ];
    let (day, hour) = (DAYS[(hour / 24) % 7], hour % 24);
    format!("{day} from {hour:02}:00 to {:02}:00", hour + 1)
}

/// "29 you had not played before".
pub(crate) fn new_artists_note(count: u32) -> String {
    let count = format_count_with_commas(count);
    format!("{count} you had not played before")
}

/// Time really heard: "31 h 12 min", "12 min", "1.6 min", "40 s". Never beside
/// a "~", and never more than was heard.
pub(crate) fn time_heard(seconds: u64) -> String {
    let (hours, minutes) = (seconds / 3600, seconds / 60 % 60);
    if hours > 0 {
        let hours = format_count_with_commas(u32::try_from(hours).unwrap_or(u32::MAX));
        format!("{hours} h {minutes:02} min")
    } else if minutes >= 10 || (minutes > 0 && seconds % 60 < 6) {
        format!("{minutes} min")
    } else if minutes > 0 {
        // Few of them grow slowly.
        format!("{minutes}.{} min", seconds % 60 / 6)
    } else {
        format!("{seconds} s")
    }
}

/// "Most played: Night Bus", "Sample Trio • 45 plays".
fn most_played(top: Option<&Ranked>) -> Vec<String> {
    let Some(top) = top else {
        return Vec::new();
    };
    let plays = count_with_commas(top.plays as usize, Noun::PLAY);
    vec![
        format!("Most played: {}", top.name),
        if top.by.is_empty() {
            plays
        } else {
            format!("{} • {plays}", top.by)
        },
    ]
}

/// What the plays of one song in a period say.
#[derive(Debug, PartialEq, Eq)]
struct SongPlays {
    first: i64,
    /// The month with the most of them, where there are several.
    best_month: Option<Month>,
}

impl SongPlays {
    /// `plays` is the log, newest first.
    fn of(id: &str, plays: &[Play], period: Period) -> Option<Self> {
        let mut first = None;
        let mut months: Vec<(Month, u32)> = Vec::new();
        for play in plays.iter().filter(|play| play.track.song_id() == Some(id)) {
            let Some(day) = day_of(play.at) else {
                continue;
            };
            if period != Period::AllTime {
                let (from, to) = period.days(day, day);
                if !(from..=to).contains(&day) {
                    continue;
                }
            }
            first = Some(play.at);
            let month = Month::of(day);
            match months.last_mut().filter(|(held, _)| *held == month) {
                Some((_, count)) => *count += 1,
                None => months.push((month, 1)),
            }
        }
        let most = months.iter().map(|(_, count)| *count).max()?;
        // One play here and one there have no best month.
        let alone = months.iter().filter(|(_, count)| *count == most).count() == 1;
        let best = months.iter().find(|(_, count)| *count == most);
        Some(Self {
            first: first?,
            best_month: best
                .filter(|_| months.len() > 1 && alone)
                .map(|(month, _)| *month),
        })
    }
}

/// What an entry is known by; one the library lacks by its name, and its
/// MusicBrainz id, as two can share a name.
fn row_id(entry: &Ranked) -> String {
    let mbid = entry.mbid.as_deref().unwrap_or_default();
    (entry.id.clone()).unwrap_or_else(|| format!("{}\n{}\n{mbid}", entry.name, entry.by))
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

impl TopTab {
    pub const ALL: [Self; 4] = [Self::Songs, Self::Artists, Self::Albums, Self::Genres];

    pub fn label(self) -> &'static str {
        match self {
            Self::Songs => "Songs",
            Self::Artists => "Artists",
            Self::Albums => "Albums",
            Self::Genres => "Genres",
        }
    }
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
    ShowMore,
    Hours,
    NewArtists,
    NewArtist(String),
    Record,
    MostSkipped,
    Skipped(String),
    ClearRecord,
}

/// Where Escape leads back to from the view Stats opened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatsReturn {
    pub opened: View,
    pub stop: StopKey,
}
