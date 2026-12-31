//! ListenBrainz's own counts on the Stats page: what is held of them for the
//! session, and which part is asked for next.
//!
//! ListenBrainz takes one request a second and counts late, so a stretch comes
//! in five parts, one after another in the page's order, and stays until a
//! Refresh. What it has no answer for is left out of the page.

use std::{collections::HashMap, sync::Arc};

use nokkvi_data::{
    backend::listened_stats::{ListenedNumbers, ListenedPart, ListenedTop},
    services::{
        listenbrainz_history::{ListenMatcher, ListensError},
        listenbrainz_stats::{Activity, Counted, StatsRange, TopKind},
    },
    types::{
        history::{Day, HistorySong, day_of},
        song::Song,
        stats::{Bar, MONTH_NAMES, Period, PeriodKind, Ranked, Stats, Totals},
    },
};

use super::{StaleDropGen, TopTab};

/// One part, as far as it has come.
#[derive(Debug, Default)]
enum Got<T> {
    #[default]
    Waiting,
    /// ListenBrainz has no such numbers.
    Nothing,
    Failed,
    Here {
        value: T,
        /// A unix second.
        counted_at: i64,
    },
}

impl<T> Got<T> {
    fn here(&self) -> Option<&T> {
        match self {
            Self::Here { value, .. } => Some(value),
            Self::Waiting | Self::Nothing | Self::Failed => None,
        }
    }

    fn counted_at(&self) -> Option<i64> {
        match self {
            Self::Here { counted_at, .. } => Some(*counted_at),
            Self::Waiting | Self::Nothing | Self::Failed => None,
        }
    }

    /// The numbers held outlive a try that failed.
    fn fail(&mut self) {
        if !matches!(self, Self::Here { .. }) {
            *self = Self::Failed;
        }
    }
}

/// How a part stands, for whoever draws its place.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PartState {
    Waiting,
    Nothing,
    Failed,
    Here,
}

impl<T> From<&Got<T>> for PartState {
    fn from(got: &Got<T>) -> Self {
        match got {
            Got::Waiting => Self::Waiting,
            Got::Nothing => Self::Nothing,
            Got::Failed => Self::Failed,
            Got::Here { .. } => Self::Here,
        }
    }
}

/// What is held of one stretch.
#[derive(Debug)]
struct Stretch {
    /// The day it was asked on: "this week" is another one a week later.
    asked_on: Day,
    period: Period,
    /// An answer said which period it is; until then it is the calendar's.
    is_dated: bool,
    activity: Got<Activity>,
    songs: Got<ListenedTop>,
    artists: Got<ListenedTop>,
    albums: Got<ListenedTop>,
    hours: Got<[[u32; 24]; 7]>,
    /// Still to be asked for, the next first.
    due: Vec<ListenedPart>,
    /// Why the last part that failed did.
    trouble: Option<String>,
}

impl Stretch {
    fn new(range: StatsRange, today: Day) -> Self {
        Self {
            asked_on: today,
            period: range.expected(today),
            is_dated: false,
            activity: Got::Waiting,
            songs: Got::Waiting,
            artists: Got::Waiting,
            albums: Got::Waiting,
            hours: Got::Waiting,
            due: ListenedPart::ALL.to_vec(),
            trouble: None,
        }
    }

    fn top(&self, kind: TopKind) -> &Got<ListenedTop> {
        match kind {
            TopKind::Songs => &self.songs,
            TopKind::Artists => &self.artists,
            TopKind::Albums => &self.albums,
        }
    }

    fn top_mut(&mut self, kind: TopKind) -> &mut Got<ListenedTop> {
        match kind {
            TopKind::Songs => &mut self.songs,
            TopKind::Artists => &mut self.artists,
            TopKind::Albums => &mut self.albums,
        }
    }

    fn state(&self, part: ListenedPart) -> PartState {
        match part {
            ListenedPart::Activity => (&self.activity).into(),
            ListenedPart::Top(kind) => self.top(kind).into(),
            ListenedPart::Hours => (&self.hours).into(),
        }
    }

    fn fail(&mut self, part: ListenedPart) {
        match part {
            ListenedPart::Activity => self.activity.fail(),
            ListenedPart::Top(kind) => self.top_mut(kind).fail(),
            ListenedPart::Hours => self.hours.fail(),
        }
    }

    fn set_nothing(&mut self, part: ListenedPart) {
        match part {
            ListenedPart::Activity => self.activity = Got::Nothing,
            ListenedPart::Top(kind) => *self.top_mut(kind) = Got::Nothing,
            ListenedPart::Hours => self.hours = Got::Nothing,
        }
    }

    fn plays(&self) -> u32 {
        let bars = self.activity.here().map(|activity| &activity.bars);
        bars.map_or(0, |bars| bars.iter().map(|bar| bar.plays).sum())
    }

    /// Nobody listened, or nothing is counted yet.
    fn is_empty(&self) -> bool {
        match self.activity {
            Got::Nothing => true,
            Got::Here { .. } => self.plays() == 0,
            Got::Waiting | Got::Failed => false,
        }
    }

    fn take(&mut self, range: StatsRange, counted: Counted<ListenedNumbers>) {
        let counted_at = counted.counted_at;
        let period = range.starting(counted.from);
        let is_other = self.is_dated && period != self.period;
        match counted.value {
            ListenedNumbers::Activity(value) => {
                self.activity = Got::Here { value, counted_at };
                if is_other {
                    // The rest is the old stretch's.
                    (self.songs, self.artists) = (Got::Waiting, Got::Waiting);
                    (self.albums, self.hours) = (Got::Waiting, Got::Waiting);
                    self.due = ListenedPart::ALL[1..].to_vec();
                }
                if self.plays() == 0 {
                    for part in std::mem::take(&mut self.due) {
                        self.set_nothing(part);
                    }
                }
            }
            // ListenBrainz counts each part by itself: one about another week
            // than the bars has no place under this week's name.
            ListenedNumbers::Top(value) => {
                let place = self.top_mut(value.kind);
                if is_other {
                    *place = Got::Nothing;
                    return;
                }
                *place = Got::Here { value, counted_at };
            }
            ListenedNumbers::Hours(value) => {
                if is_other {
                    self.hours = Got::Nothing;
                    return;
                }
                let value = *value;
                self.hours = Got::Here { value, counted_at };
            }
        }
        self.period = period;
        self.is_dated = true;
    }

    fn stats(&self) -> Stats {
        let activity = self.activity.here();
        let bars: Vec<Bar> = (activity.iter())
            .flat_map(|activity| &activity.bars)
            .map(|bar| Bar {
                from: bar.from,
                to: bar.to,
                plays: bar.plays,
                seconds: 0,
                top_album: None,
            })
            .collect();
        let total = |kind| self.top(kind).here().map_or(0, |top| top.total);
        let list = |kind| {
            (self.top(kind).here()).map_or_else(Vec::<Ranked>::new, |top| top.entries.clone())
        };
        Stats {
            totals: Totals {
                plays: self.plays(),
                songs: total(TopKind::Songs),
                artists: total(TopKind::Artists),
                albums: total(TopKind::Albums),
                before: activity.and_then(|activity| activity.before),
                ..Totals::default()
            },
            // The last day with a listen, as far as the bars tell: the History
            // goes on down from the end of one that has none.
            days: (bars.iter().filter(|bar| bar.plays > 0))
                .map(|bar| (bar.to, bar.plays))
                .collect(),
            bars,
            songs: list(TopKind::Songs),
            artists: list(TopKind::Artists),
            albums: list(TopKind::Albums),
            hours: (self.hours.here().copied())
                .filter(|hours| hours.iter().flatten().any(|plays| *plays > 0)),
            ..Stats::default()
        }
    }
}

/// ListenBrainz's counts.
#[derive(Debug)]
pub struct Listened {
    /// The stretch on show.
    pub range: StatsRange,
    held: HashMap<StatsRange, Stretch>,
    /// Whose numbers these are: another token can be another user's.
    pub token: Option<u64>,
    /// The page opened on the running stretch by itself, and goes on to the one
    /// before while that is empty.
    pub falls_back: bool,
    /// The part on its way, and its task, which ends with this.
    asking: Option<(ListenedPart, iced::task::Handle)>,
    generation: StaleDropGen,
    /// The page shows what is held.
    pub is_shown: bool,
    /// Finds the library songs, where the History has none of its own yet.
    pub matcher: ListenMatcher,
}

impl Default for Listened {
    fn default() -> Self {
        Self {
            range: StatsRange::this(PeriodKind::default()),
            held: HashMap::new(),
            token: None,
            falls_back: true,
            asking: None,
            generation: StaleDropGen::default(),
            is_shown: false,
            matcher: ListenMatcher::default(),
        }
    }
}

impl Listened {
    /// Nothing held any more: another user's token, or the end of a session.
    pub fn forgotten(&self) -> Self {
        Self {
            generation: self.generation.carried_forward(),
            ..Self::default()
        }
    }

    fn stretch(&self) -> Option<&Stretch> {
        self.held.get(&self.range)
    }

    /// The range goes on show, `falls_back` where the user didn't step to it.
    /// What still waits for the one before is dropped.
    pub fn show(&mut self, range: StatsRange, falls_back: bool, today: Day) {
        self.stop_asking();
        (self.range, self.falls_back) = (range, falls_back);
        self.is_shown = false;
        let stretch = (self.held.entry(range)).or_insert_with(|| Stretch::new(range, today));
        if stretch.asked_on != today {
            *stretch = Stretch::new(range, today);
        }
        // What failed gets another try with every visit, and with a Refresh, which
        // has it due already.
        let failed = (ListenedPart::ALL.into_iter())
            .filter(|part| stretch.state(*part) == PartState::Failed)
            .collect::<Vec<_>>();
        if !failed.is_empty() {
            stretch.trouble = None;
        }
        for part in failed {
            match part {
                ListenedPart::Activity => stretch.activity = Got::Waiting,
                ListenedPart::Top(kind) => *stretch.top_mut(kind) = Got::Waiting,
                ListenedPart::Hours => stretch.hours = Got::Waiting,
            }
            if !stretch.due.contains(&part) {
                stretch.due.push(part);
            }
        }
    }

    /// Have everything asked for again. The numbers on show stay until others
    /// are here.
    pub fn refresh(&mut self, today: Day) {
        self.stop_asking();
        self.held.retain(|range, _| *range == self.range);
        if let Some(stretch) = self.held.get_mut(&self.range) {
            stretch.asked_on = today;
            stretch.due = ListenedPart::ALL.to_vec();
            stretch.trouble = None;
        }
        self.show(self.range, false, today);
    }

    /// Whether the stretch on show was asked for on another day.
    pub fn is_of_another_day(&self, today: Day) -> bool {
        self.stretch()
            .is_none_or(|stretch| stretch.asked_on != today)
    }

    pub fn stop_asking(&mut self) {
        self.asking = None;
        self.generation.bump();
    }

    /// The part to ask for now: the next one due, unless one is on its way.
    pub fn next_part(&self) -> Option<(ListenedPart, u64)> {
        let due = self.stretch()?.due.first().copied()?;
        (self.asking.is_none()).then(|| (due, self.generation.current()))
    }

    /// The ask on its way, for a test to answer.
    #[cfg(test)]
    pub fn asked(&self) -> Option<(ListenedPart, u64)> {
        let (part, _) = self.asking.as_ref()?;
        Some((*part, self.generation.current()))
    }

    pub fn asks(&mut self, part: ListenedPart, task: iced::task::Handle) {
        self.asking = Some((part, task.abort_on_drop()));
    }

    /// The answer to the ask of `generation`. `Err` holds the words for what went
    /// wrong; they come back where the page itself has no place to say them.
    pub fn take(
        &mut self,
        generation: u64,
        part: ListenedPart,
        answer: Result<Option<Counted<ListenedNumbers>>, (ListensError, String)>,
    ) -> Option<String> {
        if !self.generation.accepts(generation) {
            return None;
        }
        self.asking = None;
        self.is_shown = false;
        let range = self.range;
        let stretch = self.held.get_mut(&range)?;
        stretch.due.retain(|due| *due != part);
        match answer {
            Ok(Some(counted)) => stretch.take(range, counted),
            Ok(None) => stretch.set_nothing(part),
            Err((error, words)) => {
                let held = stretch.state(part) == PartState::Here;
                stretch.fail(part);
                if ends_the_asking(&error) {
                    for part in std::mem::take(&mut stretch.due) {
                        stretch.fail(part);
                    }
                }
                stretch.trouble = Some(words.clone());
                return held.then_some(words);
            }
        }
        None
    }

    /// The stretch before the running one, where the page opened on that by
    /// itself and there is nothing in it: "this week" on a Monday.
    pub fn falls_back_to(&self) -> Option<StatsRange> {
        let is_empty = self.stretch().is_some_and(Stretch::is_empty);
        (self.falls_back && is_empty)
            .then(|| self.range.earlier())
            .flatten()
    }

    pub fn period(&self, today: Day) -> Period {
        self.stretch()
            .map_or_else(|| self.range.expected(today), |stretch| stretch.period)
    }

    pub fn stats(&self) -> Stats {
        let stats = self.stretch().map(Stretch::stats).unwrap_or_default();
        Stats {
            span: self.range.bar_span(),
            ..stats
        }
    }

    pub fn state_of(&self, part: ListenedPart) -> PartState {
        self.stretch()
            .map_or(PartState::Waiting, |stretch| stretch.state(part))
    }

    /// Anything to show under the period bar.
    pub fn has_numbers(&self) -> bool {
        self.stretch().is_some_and(|stretch| {
            stretch.plays() > 0
                || (!stretch.is_empty_here())
                    && ListenedPart::ALL[1..]
                        .iter()
                        .any(|part| stretch.state(*part) == PartState::Here)
        })
    }

    /// Why there is nothing under the period bar.
    pub fn note(&self) -> String {
        let Some(stretch) = self.stretch() else {
            return "Loading...".to_owned();
        };
        let waits = !stretch.due.is_empty() || self.asking.is_some();
        match (&stretch.trouble, waits) {
            (_, true) => "Loading...".to_owned(),
            (Some(trouble), false) => trouble.clone(),
            (None, false) => "ListenBrainz has counted no listens in this period yet.".to_owned(),
        }
    }

    /// Why the list of `tab` has no rows.
    pub fn list_note(&self, tab: TopTab) -> Option<String> {
        let part = part_of(tab)?;
        match self.state_of(part) {
            PartState::Waiting => Some("Loading...".to_owned()),
            PartState::Failed => self.stretch()?.trouble.clone(),
            PartState::Nothing => Some("ListenBrainz has no such list here.".to_owned()),
            PartState::Here => None,
        }
    }

    /// The day the numbers on show were counted, of the oldest of them.
    pub fn counted_on(&self) -> Option<Day> {
        let stretch = self.stretch()?;
        let tops = [&stretch.songs, &stretch.artists, &stretch.albums];
        let at = (tops.into_iter().map(Got::counted_at))
            .chain([stretch.activity.counted_at(), stretch.hours.counted_at()])
            .flatten()
            .min()?;
        day_of(at)
    }

    /// The song `id` was loved or rated.
    pub fn update_song(&mut self, id: &str, change: impl Fn(&mut Song)) {
        for stretch in self.held.values_mut() {
            for top in [
                &mut stretch.songs,
                &mut stretch.artists,
                &mut stretch.albums,
            ] {
                if let Got::Here { value, .. } = top
                    && let Some(song) = value.songs.get_mut(id)
                {
                    change(&mut Arc::make_mut(song).song);
                }
            }
        }
    }

    pub fn song(&self, id: &str) -> Option<&Arc<HistorySong>> {
        let stretch = self.stretch()?;
        [&stretch.songs, &stretch.artists, &stretch.albums]
            .into_iter()
            .find_map(|top| top.here()?.songs.get(id))
    }
}

impl Stretch {
    /// The bars are here and say that there is nothing.
    fn is_empty_here(&self) -> bool {
        matches!(self.activity, Got::Here { .. }) && self.plays() == 0
    }
}

/// The part a list of Most Played comes in; ListenBrainz has no genres.
pub(crate) fn part_of(tab: TopTab) -> Option<ListenedPart> {
    match tab {
        TopTab::Songs => Some(ListenedPart::Top(TopKind::Songs)),
        TopTab::Artists => Some(ListenedPart::Top(TopKind::Artists)),
        TopTab::Albums => Some(ListenedPart::Top(TopKind::Albums)),
        TopTab::Genres => None,
    }
}

/// Whether the next part would fail the same way. An answer that can't be read
/// or was refused is about that part alone.
fn ends_the_asking(error: &ListensError) -> bool {
    match error {
        ListensError::Offline(_)
        | ListensError::RateLimited { .. }
        | ListensError::ServerDown(_)
        | ListensError::TokenRefused
        | ListensError::UnknownUser => true,
        ListensError::Refused { .. } | ListensError::Unreadable(_) => false,
    }
}

/// "ListenBrainz, counted Dec 27", with the year where it is another one.
pub(crate) fn counted_words(counted_on: Option<Day>, today: Day) -> String {
    let Some(day) = counted_on else {
        return "ListenBrainz".to_owned();
    };
    let month = (day.month as usize)
        .checked_sub(1)
        .and_then(|month| MONTH_NAMES.get(month));
    let month = month.and_then(|name| name.get(..3)).unwrap_or_default();
    let year = if day.year == today.year {
        String::new()
    } else {
        format!(", {}", day.year)
    };
    format!("ListenBrainz, counted {month} {}{year}", day.day)
}
