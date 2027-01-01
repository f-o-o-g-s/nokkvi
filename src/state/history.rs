//! The History view's plays, their songs and the rows they make.
//!
//! The rows are a flat vector with the day headings among them
//! ([`nokkvi_data::types::history_rows`]), worked out here whenever the plays,
//! the songs, the search or the folded days change. They are not a
//! `PagedBuffer`: the whole log is read at once, so there is no next page. Nor
//! are they an `ExpansionState`: that opens one parent at a time, and here
//! every day is open until it is folded.

use std::{
    collections::{BTreeSet, HashMap, HashSet},
    sync::Arc,
    time::Instant,
};

use nokkvi_data::{
    types::{
        day_picker::{Month, MonthPlays},
        history::{
            Day, EARLIEST_PLAY, HistorySong, HistorySource, ListenText, Play, PlayId, PlayTrack,
            clock_text, day_label, day_of, unix_of,
        },
        history_facts::{date_text, moment_text, play_facts},
        history_rows::{HistoryFilter, HistoryRow, build_rows},
        song::Song,
        stats::{PlaysInput, log_reach},
    },
    utils::{formatters::format_time, noun::Noun},
};
use tracing::debug;

use crate::{
    state::{Listens, ListensAim, RevisedRows, StaleDropGen},
    views::{row_menu::PlaysOf, song_cover_key},
    widgets::{SlotListView, count_with_commas, slot_list_view::Stand},
};

/// Songs asked for first, so the newest days show soon.
const FIRST_SONGS: usize = 200;
/// Songs asked for at a time after that.
const MORE_SONGS: usize = 2000;

/// How far the play log has come.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum HistoryLoad {
    /// Not asked for in this session.
    #[default]
    Idle,
    Loading,
    Ready,
    /// The server keeps no log an app can read (before Navidrome 0.64).
    ServerTooOld,
    Failed,
}

/// What the cover pane says under the cover.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PanelText {
    pub title: String,
    /// The artist, or a day's date.
    pub subtitle: String,
    pub facts: Vec<String>,
    /// The plays before this one, in a fainter ink.
    pub before: Option<String>,
}

/// What a [`PanelText`] was worked out for: the rows' revision, the row, today.
type PanelFor = (u64, Option<usize>, Day);

/// Where rows went when others were laid out, by their old numbers.
#[derive(Debug, Default)]
pub struct Moved {
    /// The very same row.
    pub same: HashMap<usize, usize>,
    /// Those without a row any more. What stands for one is looked for only
    /// when asked ([`HistoryState::place_now`]).
    lost: HashMap<usize, RowId>,
}

/// A row by what it is, to find it again among other rows.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum RowId {
    Day(Day),
    /// By its oldest play.
    Run(PlayId),
    Play(PlayId),
}

/// Where the view stood before a search, by what its rows are: while it lasts
/// they are others, and new ones can come in.
#[derive(Debug, Clone)]
pub struct Place {
    stand: Stand,
    rows: HashMap<usize, RowId>,
}

/// What a run's row says.
#[derive(Debug, Clone)]
pub struct RunSaid<'a> {
    /// The first one played, for the album's name and cover.
    pub song: &'a Song,
    /// Whose album it is, and their id where it is known.
    pub artist: &'a str,
    pub artist_id: Option<&'a str>,
    /// When the first and the last one were played.
    pub from: i64,
    pub until: i64,
    /// "10 songs in a row".
    pub count: String,
}

/// How often the log has a song.
#[derive(Debug, Clone, Copy, Default)]
struct Logged {
    /// As the view shows it.
    plays: u32,
    /// Every row of it, those too that the view leaves out as from a client
    /// without a clock. The server counted them.
    rows: u32,
}

#[derive(Debug, Default)]
pub struct HistoryState {
    /// Whose log this is. The other one waits in `aside`.
    source: HistorySource,
    /// The log of the source not on show, as it was left.
    aside: Option<Box<HistoryState>>,
    /// The row the cursor was on when this log went aside: more can land in it
    /// there.
    left_on: Option<RowId>,
    /// Which ListenBrainz token is set, as a hash: another one can be another
    /// user's. Without one the view has no trace of ListenBrainz.
    pub listens_token: Option<u64>,
    /// Which listens are held, while `source` is ListenBrainz.
    pub listens: Listens,
    /// The whole log, newest first; of ListenBrainz's what is held.
    pub plays: Arc<Vec<Play>>,
    /// The songs it names, by id; one still missing has not been read yet, or
    /// the library lost it.
    pub songs: HashMap<String, Arc<HistorySong>>,
    pub rows: RevisedRows<HistoryRow>,
    /// The log `rows` holds places in: `plays`, but for the moment between a
    /// new log and its rows, when the old rows are asked what they were.
    laid_out: Arc<Vec<Play>>,
    /// The plays the search leaves, folded ones too: places in `plays`.
    pub shown: Vec<usize>,
    /// Plays there are to search.
    pub known: usize,
    folded: HashSet<Day>,
    /// The days folded in the search made now. A search starts unfolded, or it
    /// would hide what it found.
    folded_in_search: HashSet<Day>,
    /// Where the view stood before the search made now, and the same for a
    /// search under Show Plays.
    before_search: Option<Place>,
    before_search_of_one: Option<Place>,
    /// The hit the search put the cursor on: one that is still there was not
    /// moved.
    first_hit: Option<RowId>,
    /// The one song whose plays are shown (Show Plays).
    one_song: Option<PlaysOf>,
    /// The search Show Plays was picked under, which comes back after it.
    pub search_left: Option<String>,
    /// Where the view stood as Show Plays was picked in it.
    pub before_one_song: Option<Place>,
    /// The rows are those of a search, or one song's.
    narrowed: bool,
    /// Plays of one album in a row are one row (the columns menu's Albums
    /// Played in a Row).
    pub shows_runs: bool,
    /// The runs that are open, each by one of its plays: more can come at its
    /// end.
    open_runs: HashSet<PlayId>,
    pub load: HistoryLoad,
    pub generation: StaleDropGen,
    /// The first load of a log nothing was kept of: the rows are not all here,
    /// and neither is their count.
    pub filling: bool,
    /// How often the log has each song: its count here, where the server's own
    /// also has the plays from before there was a log.
    counts: HashMap<String, Logged>,
    /// Songs still to ask for, those of the newest plays first.
    wanted: Vec<String>,
    /// Songs the server was asked for and doesn't know. Not asked for again,
    /// unless it says that they changed.
    unknown: HashSet<String>,
    /// Songs whose last answer was ahead of the log ([`Self::plays_before_log`]),
    /// each with the time of the newest row then. Asked for again once the log
    /// has moved on: one that stands still (its server keeps no history any
    /// more) would have them read at every look.
    ahead: HashMap<String, Option<i64>>,
    /// The kept copy on disk is behind what is held here.
    pub unsaved: bool,
    /// The log may have new plays: looked at once the view is on screen and
    /// nothing else is being read (`Nokkvi::settle_history`).
    pub news_due: bool,
    /// New plays, or the songs they name, are being read.
    pub news_running: bool,
    /// Other rows came on show, or songs changed on the server: see whether
    /// some on show are to be read again.
    pub songs_due: bool,
    /// Songs as the server had them in this session. The rest came off the
    /// disk, and may have changed since.
    checked: HashSet<String>,
    /// Songs being read again. One that changes meanwhile leaves, or the
    /// answer would put back what it was.
    checking: HashSet<String>,
    /// Which read of those is the newest: the last song can leave one that is
    /// still on its way, and the next starts beside it.
    check: StaleDropGen,
    /// Counts the changes of what Stats is worked out from: other plays, or
    /// their songs. Not hearts, stars and play counts.
    log_revision: u64,
    panel: Option<(PanelFor, Option<PanelText>)>,
    /// How often [`Self::row_near`] went through the rows.
    #[cfg(test)]
    pub searches: std::cell::Cell<usize>,
}

impl HistoryState {
    /// The end of a session: the log is one account's.
    pub fn reset_for_session(&mut self) {
        *self = Self {
            generation: self.generation.carried_forward(),
            check: self.check.carried_forward(),
            log_revision: self.log_revision() + 1,
            ..Self::default()
        };
    }

    pub fn source(&self) -> HistorySource {
        self.source
    }

    pub fn is_listens(&self) -> bool {
        self.source == HistorySource::ListenBrainz
    }

    /// Put the log of `source` on show and the other aside. Answers still on
    /// their way are dropped, so no row of one ends up among the other's. The
    /// cursor is on `row`.
    pub fn show_source(&mut self, source: HistorySource, row: usize) {
        if self.source == source {
            return;
        }
        let mut next = self.aside.take().map_or_else(
            || {
                let mut next = Self {
                    source,
                    ..Self::default()
                };
                if source == HistorySource::ListenBrainz {
                    // Most listens are of songs the server's log has too.
                    next.songs = self.songs.clone();
                    next.checked = self.checked.clone();
                }
                next
            },
            |aside| *aside,
        );
        // A look for its news from the side ([`Self::server_aside`]) is over.
        next.stop_reading();
        next.generation = self.generation;
        next.generation.bump();
        next.check = self.check;
        next.listens_token = self.listens_token;
        next.shows_runs = self.shows_runs;
        next.one_song = self.one_song.take();
        next.search_left = self.search_left.take();
        let mut left = std::mem::replace(self, next);
        left.stop_reading();
        // The top is where a log starts anyway.
        left.left_on = (row > 0).then(|| left.id_at(row)).flatten();
        self.aside = Some(Box::new(left));
    }

    /// The row the cursor was on when this log last went aside.
    pub fn row_left_on(&mut self) -> Option<usize> {
        let row = self.left_on.take()?;
        self.row_now(&row)
    }

    /// No answer to what was asked will be taken.
    fn stop_reading(&mut self) {
        if self.load == HistoryLoad::Loading {
            self.load = HistoryLoad::Idle;
        }
        self.filling = false;
        self.news_due |= std::mem::take(&mut self.news_running);
        self.drop_check();
        self.listens.stop_reading();
    }

    /// The answer to the check of songs on its way won't be taken: they are due
    /// again. Left in `checking`, they would end all checks.
    pub fn drop_check(&mut self) {
        self.songs_due |= !self.checking.is_empty();
        self.checking.clear();
    }

    /// The server may have logged a play. ListenBrainz hears of it later, if at
    /// all, and is asked when the view is entered.
    pub fn server_may_have_news(&mut self) {
        match (self.source, &mut self.aside) {
            (HistorySource::Server, _) => self.news_due = true,
            (HistorySource::ListenBrainz, Some(server)) => server.news_due = true,
            (HistorySource::ListenBrainz, None) => {}
        }
    }

    /// The state with the server's log: this one, or the one aside. `None`
    /// before that log was on show.
    fn of_server(&self) -> Option<&Self> {
        if self.is_listens() {
            self.aside.as_deref()
        } else {
            Some(self)
        }
    }

    /// The server's log for Stats, wherever it is held; `None` while there is
    /// nothing of it.
    pub fn server_log(&self) -> Option<PlaysInput> {
        let server = (self.of_server()).filter(|server| !server.plays.is_empty())?;
        Some(PlaysInput {
            plays: Arc::clone(&server.plays),
            songs: server.songs.clone(),
            songs_missing: server.songs_missing(),
        })
    }

    /// A song the server's log names, wherever that is held.
    pub fn server_song(&self, id: &str) -> Option<&Arc<HistorySong>> {
        self.of_server()?.songs.get(id)
    }

    /// The songs at hand to match listens with. One the log no longer names can
    /// have left the library, and would win over its new copy.
    pub fn songs_to_match(&self) -> Vec<Arc<HistorySong>> {
        let server = self.of_server();
        let named = |id: &String| server.is_none_or(|it| it.counts.contains_key(id));
        (server.unwrap_or(self).songs.iter())
            .filter(|(id, _)| named(id))
            .map(|(_, song)| Arc::clone(song))
            .collect()
    }

    /// The server's log itself, newest play first.
    pub fn server_plays(&self) -> &[Play] {
        self.of_server().map_or(&[], |server| &server.plays[..])
    }

    /// The server's log while ListenBrainz's plays are on show.
    pub fn server_aside(&mut self) -> Option<&mut Self> {
        if self.is_listens() {
            self.aside.as_deref_mut()
        } else {
            None
        }
    }

    /// Whether the server's log is still being read, or about to be.
    pub fn server_reads(&self) -> bool {
        self.of_server().is_none_or(|server| {
            matches!(server.load, HistoryLoad::Idle | HistoryLoad::Loading)
                || server.filling
                || server.news_due
                || server.news_running
        })
    }

    /// Whether the songs of the server's log are on their way.
    pub fn server_fills(&self) -> bool {
        (self.of_server()).is_some_and(|it| it.filling || it.load == HistoryLoad::Loading)
    }

    /// How the server's log came on, wherever it is held.
    pub fn server_load(&self) -> HistoryLoad {
        self.of_server()
            .map_or(HistoryLoad::Idle, |server| server.load)
    }

    /// How many songs of the log are still to be read. After a failed load they
    /// stay missing.
    fn songs_missing(&self) -> usize {
        let there = |id: &String| self.songs.contains_key(id) || self.unknown.contains(id);
        self.counts.keys().filter(|id| !there(id)).count()
    }

    /// Whether songs of the server's log are on their way. Those a failed load
    /// left out are not.
    pub fn is_reading_songs(&self) -> bool {
        (self.of_server())
            .is_some_and(|server| server.load == HistoryLoad::Loading && server.songs_missing() > 0)
    }

    /// The first and the last day of the server's log.
    pub fn log_reach(&self) -> Option<(Day, Day)> {
        log_reach(&self.of_server()?.plays)
    }

    /// Moves whenever [`Self::server_log`] gives other numbers.
    pub fn log_revision(&self) -> u64 {
        self.of_server().map_or(0, |server| server.log_revision)
    }

    /// What is held of ListenBrainz's plays, on show or aside; `None` before
    /// they were shown.
    pub fn listens_held(&mut self) -> Option<&mut Listens> {
        if self.is_listens() {
            Some(&mut self.listens)
        } else {
            self.aside.as_mut().map(|aside| &mut aside.listens)
        }
    }

    /// Whether older plays follow those on show, for a scroll to read.
    fn goes_on(&self) -> bool {
        self.is_listens() && !self.narrowed && !self.listens.reaches_oldest()
    }

    /// Whether the log on show is all there is of it.
    pub fn has_whole_log(&self) -> bool {
        !self.is_listens() || self.listens.is_whole()
    }

    /// Whether every play of `day` is held: ListenBrainz's pages end anywhere
    /// in a day.
    pub fn has_whole_day(&self, day: Day) -> bool {
        !self.is_listens() || self.listens.has_whole_day(day, &self.plays)
    }

    /// The rows are what a search left, or one song's.
    pub fn is_narrowed(&self) -> bool {
        self.narrowed
    }

    /// The listens held, on show or aside, are another user's, or nobody's any
    /// more. On show they leave a ListenBrainz log nothing was read of; the
    /// songs stay, which are the library's.
    pub fn forget_listens(&mut self) {
        if !self.is_listens() {
            self.aside = None;
            return;
        }
        let mut generation = self.generation;
        generation.bump();
        *self = Self {
            source: self.source,
            aside: self.aside.take(),
            listens_token: self.listens_token,
            songs: std::mem::take(&mut self.songs),
            checked: std::mem::take(&mut self.checked),
            shows_runs: self.shows_runs,
            generation,
            check: self.check,
            ..Self::default()
        };
    }

    /// Take the listens read for `aim`. Whether the others held are still there.
    pub fn take_listens(
        &mut self,
        aim: ListensAim,
        page: nokkvi_data::services::listenbrainz_history::ListensPage,
        songs: HashMap<String, Arc<HistorySong>>,
    ) -> bool {
        self.take_songs(songs);
        let mut held = Vec::clone(&self.plays);
        let joined = self.listens.join(aim, &mut held, page);
        self.listens.matcher.match_known(&mut held);
        self.take_log(Arc::new(held));
        joined
    }

    /// The listens held that no library song was found for.
    pub fn unmatched(&self) -> Vec<Play> {
        (self.plays.iter())
            .filter(|play| play.track.song_id().is_none())
            .cloned()
            .collect()
    }

    /// Whether no play can be shown. The log comes first, and no play has a row
    /// before its song is here.
    fn has_nothing(&self) -> bool {
        self.plays.is_empty() || self.known == 0
    }

    /// Whether the view has nothing to show but that it is loading.
    pub fn shows_loading(&self) -> bool {
        // Nor does the log kept on disk say that a song was never played.
        self.has_nothing() && matches!(self.load, HistoryLoad::Idle | HistoryLoad::Loading)
    }

    /// Whether the view has nothing to show but why the log can't be read.
    pub fn shows_failure(&self) -> bool {
        let failed = matches!(self.load, HistoryLoad::Failed | HistoryLoad::ServerTooOld);
        self.has_nothing() && failed
    }

    /// Take `plays` as the log and note the songs it names that are not held.
    pub fn take_log(&mut self, plays: Arc<Vec<Play>>) {
        if *self.plays != *plays {
            self.plays = plays;
            self.unsaved = true;
            self.counts.clear();
            self.log_revision += 1;
            for play in self.plays.iter() {
                if let Some(id) = play.track.song_id() {
                    if !self.counts.contains_key(id) {
                        self.counts.insert(id.to_owned(), Logged::default());
                    }
                    if let Some(count) = self.counts.get_mut(id) {
                        count.rows += 1;
                        count.plays += u32::from(play.at >= EARLIEST_PLAY);
                    }
                }
            }
        }
        self.want_missing_songs();
    }

    /// Note the songs the log names that are not held, worked out anew at every
    /// look at the log: [`Self::next_songs`] forgets those it hands out,
    /// whatever becomes of the read. The song of Show Plays is one of them,
    /// played or not. So is one whose answer was ahead of the log, once that
    /// has moved on ([`Self::ahead`]).
    pub fn want_missing_songs(&mut self) {
        let mut seen = HashSet::new();
        let one = self.one_song.iter().filter_map(|of| of.whose.song());
        let newest = self.newest_play();
        let held = |id: &str| {
            let song = self.songs.get(id);
            song.is_some_and(|song| {
                song.before_log.is_some()
                    || self.is_listens()
                    || self.ahead.get(id).is_some_and(|then| *then == newest)
            })
        };
        self.wanted = one
            .chain(self.plays.iter().filter_map(|play| play.track.song_id()))
            .filter(|id| !held(id) && !self.unknown.contains(*id))
            .filter(|id| seen.insert(*id))
            .map(str::to_owned)
            .collect();
    }

    /// The next songs to ask for; empty once all have been.
    pub fn next_songs(&mut self) -> Vec<String> {
        let chunk = if self.songs.is_empty() {
            FIRST_SONGS
        } else {
            MORE_SONGS
        };
        let rest = self.wanted.split_off(chunk.min(self.wanted.len()));
        std::mem::replace(&mut self.wanted, rest)
    }

    /// The server's answer for the songs `asked`; it leaves out those it
    /// doesn't know.
    pub fn take_asked_songs(
        &mut self,
        asked: Vec<String>,
        songs: HashMap<String, Arc<HistorySong>>,
    ) {
        let known = self.unknown.len();
        let lacking = asked.into_iter().filter(|id| !songs.contains_key(id));
        self.unknown.extend(lacking);
        self.log_revision += u64::from(self.unknown.len() > known);
        self.take_songs(songs);
    }

    pub fn take_songs(&mut self, mut songs: HashMap<String, Arc<HistorySong>>) {
        self.unsaved |= !songs.is_empty();
        let mut same_numbers = true;
        for (id, song) in &mut songs {
            self.note_before_log(song);
            let held = self.songs.get(id);
            same_numbers &= held.is_some_and(|held| counts_alike(held, song));
        }
        self.log_revision += u64::from(!same_numbers);
        self.checked.extend(songs.keys().cloned());
        self.songs.extend(songs);
    }

    /// Note on `song`, as the server just gave it, how often it was played
    /// before there was a log. The true number never grows, so the smallest of
    /// several answers stands.
    fn note_before_log(&mut self, song: &mut Arc<HistorySong>) {
        if self.is_listens() {
            return;
        }
        let known = (self.songs.get(&song.song.id)).and_then(|held| held.before_log);
        let before = known.into_iter().chain(self.plays_before_log(song)).min();
        if before.is_some() {
            self.ahead.remove(&song.song.id);
        } else {
            let newest = self.newest_play();
            self.ahead.insert(song.song.id.clone(), newest);
        }
        if song.before_log != before {
            Arc::make_mut(song).before_log = before;
        }
    }

    /// The plays the server counted of `song` and the log doesn't have. `None`
    /// where the server's last one is newer than the whole log held: that one
    /// is on its way into it.
    fn plays_before_log(&self, song: &HistorySong) -> Option<u32> {
        let last = song.song.play_date.as_deref().and_then(unix_of);
        if last > self.newest_play() {
            return None;
        }
        let rows = (self.counts.get(&song.song.id)).map_or(0, |count| count.rows);
        Some(song.song.play_count.unwrap_or(0).saturating_sub(rows))
    }

    fn newest_play(&self) -> Option<i64> {
        self.plays.first().map(|play| play.at)
    }

    /// A load starts, which reads what the smaller reads were for.
    pub fn start_load(&mut self) -> u64 {
        self.load = HistoryLoad::Loading;
        self.filling = self.plays.is_empty();
        self.news_due = false;
        self.news_running = false;
        self.drop_check();
        self.generation.bump()
    }

    /// The songs in `rows` to read again: held ones the server was not asked
    /// about in this session, and the number of this check. None while others
    /// are being read.
    pub fn songs_to_check(
        &mut self,
        rows: impl Iterator<Item = usize>,
    ) -> Option<(u64, Vec<String>)> {
        if self.is_checking_songs() {
            return None;
        }
        let wanted: HashSet<String> = rows
            .filter_map(|row| self.song_at(row))
            .map(|song| song.song.id.as_str())
            .filter(|id| !self.checked.contains(*id))
            .map(str::to_owned)
            .collect();
        if wanted.is_empty() {
            return None;
        }
        self.checking.clone_from(&wanted);
        Some((self.check.bump(), wanted.into_iter().collect()))
    }

    /// Whether `check` is the newest: an older one's answer is of songs that
    /// changed since, and the newer one asks for them.
    pub fn accepts_check(&self, check: u64) -> bool {
        self.check.accepts(check)
    }

    pub fn is_checking_songs(&self) -> bool {
        !self.checking.is_empty()
    }

    /// The answer to [`Self::songs_to_check`]. Whether the rows are to be
    /// worked out again for it.
    pub fn take_checked(&mut self, mut songs: HashMap<String, Arc<HistorySong>>) -> bool {
        let mut other_rows = false;
        for id in std::mem::take(&mut self.checking) {
            // One the server left out is gone from the library: the next whole
            // log says which plays go with it.
            if let Some(mut song) = songs.remove(&id) {
                self.note_before_log(&mut song);
                let held = self.songs.get(&id);
                other_rows |= held.is_none_or(|held| !lists_alike(held, &song));
                let same_numbers = held.is_some_and(|held| counts_alike(held, &song));
                self.log_revision += u64::from(!same_numbers);
                self.songs.insert(id.clone(), song);
                self.unsaved = true;
            }
            self.checked.insert(id);
        }
        other_rows
    }

    pub fn checking_failed(&mut self) {
        self.checking.clear();
    }

    /// The server says these songs changed (`None`: any may have).
    pub fn songs_changed(&mut self, ids: Option<&[String]>) {
        if let Some(aside) = &mut self.aside {
            aside.songs_changed(ids);
        }
        match ids {
            Some(ids) => {
                for id in ids {
                    self.checked.remove(id);
                    self.checking.remove(id);
                    self.unknown.remove(id);
                }
            }
            None => {
                self.checked.clear();
                self.checking.clear();
                self.unknown.clear();
            }
        }
        self.songs_due = true;
    }

    /// Work the rows out again for the search `query`.
    pub fn rebuild(&mut self, query: &str) {
        let start = Instant::now();
        self.narrowed = self.one_song.is_some() || !query.trim().is_empty();
        let built = build_rows(
            &self.plays,
            &self.songs,
            HistoryFilter {
                query,
                folded: if self.narrowed {
                    &self.folded_in_search
                } else {
                    &self.folded
                },
                runs: self.shows_runs.then_some(&self.open_runs),
                whose: self.one_song.as_ref().map(|of| &of.whose),
            },
        );
        let mut rows = built.rows;
        if self.goes_on() && !rows.is_empty() {
            rows.push(HistoryRow::More);
        }
        self.rows = rows.into();
        self.laid_out = Arc::clone(&self.plays);
        self.shown = built.shown;
        self.known = built.known;
        debug!(
            " [HISTORY] {} rows for {} of {} plays in {:?}",
            self.rows.len(),
            self.shown.len(),
            self.known,
            start.elapsed()
        );
    }

    /// [`Self::rebuild`], and where the rows at `places` went. A run with some of
    /// its plays `ticked` and not all is open after it: a closed one would lose
    /// their ticks.
    pub fn rebuild_following(
        &mut self,
        query: &str,
        places: impl IntoIterator<Item = usize>,
        ticked: Option<&[bool]>,
    ) -> Moved {
        let held: Vec<(usize, RowId)> = places
            .into_iter()
            .filter_map(|place| Some((place, self.row_id(self.rows.get(place)?)?)))
            .collect();
        self.rebuild(query);
        if ticked.is_some_and(|ticked| self.open_part_ticked(ticked)) {
            self.rebuild(query);
        }
        let wanted: HashSet<&RowId> = held.iter().map(|(_, id)| id).collect();
        let now: HashMap<RowId, usize> = (self.rows.iter().enumerate())
            .filter_map(|(place, row)| Some((self.row_id(row)?, place)))
            .filter(|(id, _)| wanted.contains(id))
            .collect();
        let mut moved = Moved::default();
        for (place, id) in held {
            if let Some(row) = now.get(&id) {
                moved.same.insert(place, *row);
            } else {
                moved.lost.insert(place, id);
            }
        }
        moved
    }

    /// Which plays the rows at `rows` stand for, by their place in the log there
    /// is now: a new one can wait for its rows.
    pub fn plays_ticked(&self, rows: impl IntoIterator<Item = usize>) -> Vec<bool> {
        let of_these = self.plays_for(rows);
        if Arc::ptr_eq(&self.laid_out, &self.plays) {
            let mut ticked = vec![false; self.plays.len()];
            for play in of_these {
                if let Some(tick) = ticked.get_mut(play) {
                    *tick = true;
                }
            }
            return ticked;
        }
        let ids: HashSet<&PlayId> = of_these
            .filter_map(|play| self.laid_out.get(play))
            .map(|play| &play.id)
            .collect();
        let plays = self.plays.iter();
        plays.map(|play| ids.contains(&play.id)).collect()
    }

    /// How many of the plays of `row` are among `ticked`, and whether that is
    /// all of them.
    fn ticks_of(&self, row: &HistoryRow, ticked: &[bool]) -> (usize, bool) {
        let plays = self.plays_of_row(row);
        let count = (plays.iter())
            .filter(|play| ticked.get(**play).is_some_and(|tick| *tick))
            .count();
        (count, count > 0 && count == plays.len())
    }

    /// The rows that take a tick and have all their plays among `ticked`.
    pub fn rows_ticked(&self, ticked: &[bool]) -> BTreeSet<usize> {
        (self.rows.iter().enumerate())
            .filter(|(_, row)| row.takes_tick() && self.ticks_of(row, ticked).1)
            .map(|(place, _)| place)
            .collect()
    }

    /// Open the closed runs with only some of their plays among `ticked`.
    /// Whether there were any.
    fn open_part_ticked(&mut self, ticked: &[bool]) -> bool {
        let split: Vec<PlayId> = (self.rows.iter())
            .filter(|row| matches!(row, HistoryRow::Run { open: false, .. }))
            .filter(|row| matches!(self.ticks_of(row, ticked), (1.., false)))
            .filter_map(|row| Some(self.oldest_play(row)?.id.clone()))
            .collect();
        let any = !split.is_empty();
        self.open_runs.extend(split);
        any
    }

    /// The newest play of the run at `row`; `None` for any other row.
    pub fn newest_of_run(&self, row: usize) -> Option<PlayId> {
        let row = self.rows.get(row)?;
        let newest = self.laid_out.get(*self.plays_of_row(row).first()?)?;
        matches!(row, HistoryRow::Run { .. }).then(|| newest.id.clone())
    }

    /// The row of `play`, or of the closed run or folded day it is in.
    pub fn row_with(&self, play: &PlayId) -> Option<usize> {
        self.row_near(&RowId::Play(play.clone()))
    }

    /// Where the row at `place` is after `moved`, or the one that stands for it.
    /// For a cursor's few places: the second goes through all rows, and with
    /// everything ticked that held the window up.
    pub fn place_now(&self, moved: &Moved, place: usize) -> Option<usize> {
        (moved.same.get(&place).copied()).or_else(|| self.row_near(moved.lost.get(&place)?))
    }

    /// The row that stands for a play without a row of its own: the closed run
    /// or the folded day it went into. For a run that is none any more, that of
    /// its oldest play.
    fn row_near(&self, id: &RowId) -> Option<usize> {
        #[cfg(test)]
        self.searches.set(self.searches.get() + 1);
        let (RowId::Play(play) | RowId::Run(play)) = id else {
            return None;
        };
        let own = RowId::Play(play.clone());
        let is = |row: &HistoryRow| match row {
            HistoryRow::Day { folded: false, .. } | HistoryRow::More => false,
            HistoryRow::Day { .. } | HistoryRow::Run { open: false, .. } => {
                (self.plays_of_row(row).iter())
                    .any(|held| (self.laid_out.get(*held)).is_some_and(|held| held.id == *play))
            }
            HistoryRow::Run { .. } | HistoryRow::Play(_) | HistoryRow::InRun(_) => {
                self.row_id(row).as_ref() == Some(&own)
            }
        };
        self.rows.iter().position(is)
    }

    fn row_id(&self, row: &HistoryRow) -> Option<RowId> {
        Some(match row {
            HistoryRow::Day { day, .. } => RowId::Day(*day),
            HistoryRow::Run { .. } => RowId::Run(self.oldest_play(row)?.id.clone()),
            HistoryRow::Play(play) | HistoryRow::InRun(play) => {
                RowId::Play(self.laid_out.get(*play)?.id.clone())
            }
            // The rows that come in take its place: whoever was on it stays there.
            HistoryRow::More => return None,
        })
    }

    /// What the row at `place` is.
    pub fn id_at(&self, place: usize) -> Option<RowId> {
        self.row_id(self.rows.get(place)?)
    }

    /// The row of `id` now, or the one that stands for it.
    pub fn row_now(&self, id: &RowId) -> Option<usize> {
        (self.rows.iter())
            .position(|row| self.row_id(row).as_ref() == Some(id))
            .or_else(|| self.row_near(id))
    }

    /// Where `slots` stands in the rows.
    pub fn place(&self, slots: &SlotListView) -> Place {
        let stand = slots.stand(self.rows.len());
        let rows = (stand.rows())
            .filter_map(|row| Some((row, self.id_at(row)?)))
            .collect();
        Place { stand, rows }
    }

    /// Have `slots` stand at `place` again. False where that is gone.
    pub fn stand_at(&self, place: &Place, slots: &mut SlotListView) -> bool {
        let now = |row: usize| self.row_now(place.rows.get(&row)?);
        slots.stand_again(&place.stand, now, self.rows.len())
    }

    /// Where the view stood before the search made now.
    pub fn before_search(&mut self) -> &mut Option<Place> {
        if self.one_song.is_some() {
            &mut self.before_search_of_one
        } else {
            &mut self.before_search
        }
    }

    /// The first play of the rows a search or Show Plays left.
    pub fn first_hit(&self) -> Option<usize> {
        let is_play = |row: &HistoryRow| row.play().is_some();
        (self.rows.iter().position(is_play)).filter(|_| self.narrowed)
    }

    /// The cursor was put on `row` as the hit to start from; `None`: the user
    /// chose where it is.
    pub fn starts_from(&mut self, row: Option<usize>) {
        self.first_hit = row.and_then(|row| self.id_at(row));
    }

    /// Whether `id` is the hit the search put the cursor on.
    pub fn is_first_hit(&self, id: &RowId) -> bool {
        self.first_hit.as_ref() == Some(id)
    }

    /// The plays `row` stands for, as places in the log, the newest first.
    fn plays_of_row<'a>(&'a self, row: &'a HistoryRow) -> &'a [usize] {
        match row {
            HistoryRow::Day { .. } | HistoryRow::Run { .. } => row
                .holds()
                .and_then(|plays| self.shown.get(plays))
                .unwrap_or_default(),
            HistoryRow::Play(play) | HistoryRow::InRun(play) => std::slice::from_ref(play),
            HistoryRow::More => &[],
        }
    }

    fn oldest_play(&self, row: &HistoryRow) -> Option<&Play> {
        self.laid_out.get(*self.plays_of_row(row).last()?)
    }

    /// The oldest play `row` stands for.
    pub fn oldest_id(&self, row: &HistoryRow) -> Option<&PlayId> {
        self.oldest_play(row).map(|play| &play.id)
    }

    /// The row of the closed run with a play that `is` the one.
    fn run_with(&self, is: impl Fn(&Play) -> bool) -> Option<usize> {
        self.rows.iter().position(|row| {
            matches!(row, HistoryRow::Run { open: false, .. })
                && (self.plays_of_row(row).iter())
                    .any(|play| self.laid_out.get(*play).is_some_and(&is))
        })
    }

    /// The day the row at `index` belongs to.
    pub fn day_at(&self, index: usize) -> Option<Day> {
        match self.rows.get(index)? {
            HistoryRow::Day { day, .. } => Some(*day),
            row => day_of(self.oldest_play(row)?.at),
        }
    }

    /// The row of the run that the row at `index` is, or stands in.
    pub fn run_at(&self, index: usize) -> Option<usize> {
        let inside = |row: &HistoryRow| matches!(row, HistoryRow::InRun(_));
        let run = (0..=index)
            .rev()
            .find(|row| !self.rows.get(*row).is_some_and(inside))?;
        matches!(self.rows.get(run)?, HistoryRow::Run { .. }).then_some(run)
    }

    /// Open the run at row `index`, or close it.
    pub fn toggle_run(&mut self, index: usize) {
        let Some(row @ HistoryRow::Run { open, .. }) = self.rows.get(index).copied() else {
            return;
        };
        if open {
            let shown = row.holds().and_then(|plays| self.shown.get(plays));
            for play in shown.unwrap_or_default() {
                if let Some(play) = self.plays.get(*play) {
                    self.open_runs.remove(&play.id);
                }
            }
        } else if let Some(oldest) = self.oldest_play(&row).map(|play| play.id.clone()) {
            self.open_runs.insert(oldest);
        }
    }

    /// What the run at `row` says of itself.
    pub fn run_said(&self, row: &HistoryRow) -> Option<RunSaid<'_>> {
        let plays = self.plays_of_row(row);
        let (last, first) = (self.plays.get(*plays.first()?)?, self.oldest_play(row)?);
        let song = &self.song_of(*plays.last()?)?.song;
        let songs: HashSet<_> = (plays.iter())
            .filter_map(|play| self.plays.get(*play)?.track.song_id())
            .collect();
        // A song that came twice makes them plays.
        let noun = if songs.len() == plays.len() {
            Noun::SONG
        } else {
            Noun::PLAY
        };
        // The library names the album's artist without an id; the song's own is
        // theirs where the two are one.
        let (artist, artist_id) = match song.album_artist.as_deref() {
            Some(of_the_album) if !of_the_album.is_empty() && of_the_album != song.artist => {
                (of_the_album, None)
            }
            _ => (song.artist.as_str(), song.artist_id.as_deref()),
        };
        Some(RunSaid {
            song,
            artist,
            artist_id,
            from: first.at,
            until: last.at,
            count: format!("{} in a row", noun.count(plays.len())),
        })
    }

    /// The days on show with their plays, the newest first: those of the
    /// search, a folded day like an open one.
    pub fn days(&self) -> impl DoubleEndedIterator<Item = (Day, usize)> + '_ {
        self.rows.iter().filter_map(|row| match row {
            HistoryRow::Day { day, plays, .. } => Some((*day, *plays)),
            HistoryRow::Run { .. }
            | HistoryRow::Play(_)
            | HistoryRow::InRun(_)
            | HistoryRow::More => None,
        })
    }

    /// The first and the last day the calendar reaches. ListenBrainz has more
    /// days than are held; a search only finds among those.
    pub fn days_to_pick(&self) -> Option<(Day, Day)> {
        (self.listens.whole_days())
            .filter(|_| self.is_listens() && !self.narrowed)
            .or_else(|| {
                let mut days = self.days().map(|(day, _)| day);
                let last = days.next()?;
                Some((days.next_back().unwrap_or(last), last))
            })
    }

    /// The plays of each day of `month`, of those on show.
    pub fn month_plays(&self, month: Month) -> MonthPlays {
        let mut counted = MonthPlays::default();
        for (day, plays) in self.days().filter(|(day, _)| Month::of(*day) == month) {
            counted.add(day.day, u32::try_from(plays).unwrap_or(u32::MAX));
        }
        counted
    }

    /// The row of the heading of `day`.
    pub fn row_of_day(&self, wanted: Day) -> Option<usize> {
        self.rows
            .iter()
            .position(|row| matches!(row, HistoryRow::Day { day, .. } if *day == wanted))
    }

    /// The song or artist whose plays alone are shown.
    pub fn one_song(&self) -> Option<&PlaysOf> {
        self.one_song.as_ref()
    }

    /// Show the plays of one song alone, all unfolded, or everything again.
    pub fn show_plays_of(&mut self, song: Option<PlaysOf>) {
        if song.is_none() {
            self.search_left = None;
            self.before_one_song = None;
        }
        self.one_song = song;
        self.search_changed();
    }

    /// Another search, or none: its days are all unfolded.
    pub fn search_changed(&mut self) {
        self.folded_in_search.clear();
    }

    fn folds(&mut self) -> &mut HashSet<Day> {
        if self.narrowed {
            &mut self.folded_in_search
        } else {
            &mut self.folded
        }
    }

    pub fn toggle_day(&mut self, day: Day) {
        let folds = self.folds();
        if !folds.remove(&day) {
            folds.insert(day);
        }
    }

    /// Whether `day` was folded; it is not after this.
    pub fn unfold(&mut self, day: Day) -> bool {
        self.folds().remove(&day)
    }

    /// Whether the row at `index` can be ticked. A day's heading can't: its
    /// plays are, one by one, or an unticked one would come back in with it.
    pub fn takes_tick(&self, index: usize) -> bool {
        self.rows.get(index).is_some_and(HistoryRow::takes_tick)
    }

    /// The song played, unless the library lacks it.
    pub fn song_of(&self, play: usize) -> Option<&HistorySong> {
        match &self.plays.get(play)?.track {
            PlayTrack::Library(id) => self.songs.get(id).map(Arc::as_ref),
            PlayTrack::Unmatched(_) => None,
        }
    }

    /// How often the log shown has the song `id`.
    pub fn plays_of(&self, id: &str) -> u32 {
        self.counts.get(id).map_or(0, |count| count.plays)
    }

    /// The song of the play at row `index`; `None` for a day's heading and a
    /// run.
    pub fn song_at(&self, index: usize) -> Option<&HistorySong> {
        self.song_of(self.rows.get(index)?.play()?)
    }

    /// The listen at row `index` in its own words, where the library lacks the
    /// song.
    pub fn words_at(&self, index: usize) -> Option<&ListenText> {
        match &self.plays.get(self.rows.get(index)?.play()?)?.track {
            PlayTrack::Unmatched(text) => Some(text),
            PlayTrack::Library(_) => None,
        }
    }

    /// The song whose cover stands for row `index`: the play's, that of a run's
    /// first, or for a day the newest of its plays that has one.
    pub fn cover_song_at(&self, index: usize) -> Option<&Song> {
        match self.rows.get(index)? {
            row @ (HistoryRow::Run { .. } | HistoryRow::Play(_) | HistoryRow::InRun(_)) => {
                let play = self.plays_of_row(row).last()?;
                self.song_of(*play).map(|song| &song.song)
            }
            row @ HistoryRow::Day { .. } => (self.plays_of_row(row).iter())
                .filter_map(|play| self.song_of(*play))
                .map(|song| &song.song)
                .find(|song| song_cover_key(*song).is_some()),
            // The last one read stays on show under it.
            HistoryRow::More => self.cover_song_at(index.checked_sub(1)?),
        }
    }

    /// The song whose cover stands beside the rows while the cursor is on `row`.
    /// Where Show Plays found no play it is the song it was asked for.
    pub fn cover_song(&self, row: Option<usize>) -> Option<&Song> {
        (row.and_then(|row| self.cover_song_at(row))).or_else(|| self.never_played())
    }

    /// The song of Show Plays while the log has no play of it.
    fn never_played(&self) -> Option<&Song> {
        let of = self.one_song.as_ref().filter(|_| self.known == 0)?;
        self.songs.get(of.whose.song()?).map(|kept| &kept.song)
    }

    /// Work out what the cover pane says for the row at the cursor, unless it
    /// is known. The whole log is gone through for it, so never in a draw.
    pub fn settle_panel(&mut self, row: Option<usize>, today: Day) {
        let wanted = (self.rows.revision(), row, today);
        if self.panel.as_ref().is_some_and(|(held, _)| *held == wanted) {
            return;
        }
        let text = (row.and_then(|row| self.panel_text(row, today)))
            .or_else(|| self.never_played().map(song_text));
        self.panel = Some((wanted, text));
    }

    /// What the cover pane says, as [`Self::settle_panel`] last left it.
    pub fn panel(&self) -> Option<&PanelText> {
        self.panel.as_ref()?.1.as_ref()
    }

    fn panel_text(&self, row: usize, today: Day) -> Option<PanelText> {
        let place = match self.rows.get(row)? {
            HistoryRow::Day { day, plays, .. } => {
                let (title, date) = day_label(*day, today);
                return Some(PanelText {
                    title,
                    subtitle: date,
                    facts: (self.has_whole_day(*day))
                        .then(|| count_with_commas(*plays, Noun::PLAY))
                        .into_iter()
                        .collect(),
                    before: None,
                });
            }
            row @ HistoryRow::Run { .. } => return self.run_panel_text(row, today),
            HistoryRow::Play(place) | HistoryRow::InRun(place) => *place,
            HistoryRow::More => return self.panel_text(row.checked_sub(1)?, today),
        };
        let play = self.plays.get(place)?;
        let mut text = match &play.track {
            PlayTrack::Library(id) => song_text(&self.songs.get(id)?.song),
            PlayTrack::Unmatched(text) => PanelText {
                title: text.title.clone(),
                subtitle: text.artist.clone(),
                facts: (text.album.iter())
                    .filter(|album| !album.is_empty())
                    .cloned()
                    .collect(),
                before: None,
            },
        };
        if !self.has_whole_log() {
            // Counted among some of the plays, every figure would be too low.
            return Some(text);
        }

        let known = play_facts(&self.plays, place)?;
        let mut count = count_with_commas(known.plays, Noun::PLAY);
        // An only play is its own first.
        if known.plays > 1 {
            count = format!("{count} • First: {}", date_text(known.first));
        }
        let before: Vec<String> = known
            .before
            .iter()
            .map(|at| moment_text(*at, today))
            .collect();
        text.facts.push(count);
        text.before = (!before.is_empty()).then(|| format!("Before this: {}", before.join(" • ")));
        Some(text)
    }

    /// A run: its album, and from when to when it played.
    fn run_panel_text(&self, row: &HistoryRow, today: Day) -> Option<PanelText> {
        let said = self.run_said(row)?;
        let (day, _) = day_label(day_of(said.from)?, today);
        let year = said.song.year.map(|year| format!("{year} • "));
        let (from, until) = (clock_text(said.from), clock_text(said.until));
        Some(PanelText {
            title: said.song.album.clone(),
            subtitle: said.artist.to_owned(),
            facts: vec![
                format!("{}{}", year.unwrap_or_default(), said.count),
                format!("{day}, {from} to {until}"),
            ],
            before: None,
        })
    }

    /// The songs the rows at `indices` stand for, each once: a day's heading
    /// or a run for its plays, on show or not, in the order they were played. A song
    /// whose file is gone is left out.
    pub fn songs_for(&self, indices: impl IntoIterator<Item = usize>) -> Vec<&Song> {
        let mut seen = HashSet::new();
        self.plays_for(indices)
            .filter_map(|play| self.song_of(play))
            .filter(|song| !song.file_missing && seen.insert(song.song.id.as_str()))
            .map(|song| &song.song)
            .collect()
    }

    /// The plays the rows at `indices` stand for, as places in the log, those
    /// of a day or a run in the order they were played.
    pub(crate) fn plays_for(
        &self,
        indices: impl IntoIterator<Item = usize>,
    ) -> impl Iterator<Item = usize> {
        indices
            .into_iter()
            .filter_map(|index| self.rows.get(index))
            .flat_map(|row| self.plays_of_row(row).iter().rev().copied())
    }

    /// How many songs the rows at `indices` have that the library doesn't.
    pub fn lacked(&self, indices: impl IntoIterator<Item = usize>) -> usize {
        let words: HashSet<_> = (self.plays_for(indices))
            .filter_map(|play| match &self.plays.get(play)?.track {
                PlayTrack::Unmatched(text) => Some((&text.artist, &text.title)),
                PlayTrack::Library(_) => None,
            })
            .collect();
        words.len()
    }

    /// Why the rows at `indices` have no song to play: the files of theirs are
    /// gone, or ListenBrainz has them and the library doesn't. `None` where
    /// they have no plays at all.
    pub fn files_gone(&self, indices: impl IntoIterator<Item = usize>) -> Option<String> {
        let (mut gone, mut lacked) = (Vec::new(), Vec::new());
        for play in self.plays_for(indices) {
            if let Some(song) = self.song_of(play) {
                gone.push((&song.song.id, &song.song.title));
            } else if let Some(PlayTrack::Unmatched(text)) =
                self.plays.get(play).map(|play| &play.track)
            {
                lacked.push((&text.artist, &text.title));
            }
        }
        for songs in [&mut gone, &mut lacked] {
            songs.sort_unstable();
            songs.dedup();
        }
        let these = Noun::SONG.count(gone.len() + lacked.len());
        Some(match (&gone[..], &lacked[..]) {
            ([], []) => return None,
            ([(_, title)], []) => format!("The file of \"{title}\" is gone from the server"),
            (_, []) => format!("The files of these {these} are gone from the server"),
            ([], [(_, title)]) => format!("\"{title}\" isn't in your library"),
            ([], _) => format!("None of these {these} is in your library"),
            _ => format!("None of these {these} can be played from your library"),
        })
    }

    /// The songs of the plays on show from row `index` down, those of a closed
    /// run too, a repeat as often as it was played, `most` at the most. A song
    /// whose file is gone is left out. Under Show Plays every row is the one
    /// song, which plays once.
    pub fn plays_from(&self, index: usize, most: usize) -> Vec<Song> {
        let one = self.one_song.as_ref();
        let most = if one.is_some_and(|of| of.whose.song().is_some()) {
            1
        } else {
            most
        };
        (self.rows.iter().skip(index))
            .filter(|row| row.takes_tick())
            .flat_map(|row| self.plays_of_row(row))
            .filter_map(|play| self.song_of(*play))
            .filter(|song| !song.file_missing)
            .take(most)
            .map(|song| song.song.clone())
            .collect()
    }

    /// The songs of the run at row `index` in the order they were played, a
    /// repeat as often as it was. A song whose file is gone is left out.
    pub fn run_songs(&self, index: usize) -> Vec<Song> {
        self.plays_for([index])
            .filter_map(|play| self.song_of(play))
            .filter(|song| !song.file_missing)
            .map(|song| song.song.clone())
            .collect()
    }

    /// Open the closed run that holds the newest play of `song_id`: true where
    /// there was one.
    pub fn open_run_of(&mut self, song_id: &str) -> bool {
        let is = |play: &Play| play.track.song_id() == Some(song_id);
        let run = self.run_with(is).filter(|run| {
            // A play that shows above it is the newer one.
            self.row_of_song(song_id).is_none_or(|row| row > *run)
        });
        if let Some(run) = run {
            self.toggle_run(run);
        }
        run.is_some()
    }

    /// The row of the newest play on show or folded away of `song_id`, and its
    /// day.
    pub fn newest_play_of(&self, song_id: &str) -> Option<Day> {
        let play = self
            .shown
            .iter()
            .filter_map(|play| self.plays.get(*play))
            .find(|play| play.track.song_id() == Some(song_id))?;
        day_of(play.at)
    }

    /// The first row on show of `song_id`.
    pub fn row_of_song(&self, song_id: &str) -> Option<usize> {
        self.rows.iter().position(|row| {
            (row.play().and_then(|play| self.plays.get(play)))
                .is_some_and(|play| play.track.song_id() == Some(song_id))
        })
    }

    /// Change the song `id` where it is held, in both logs.
    pub fn update_song(&mut self, id: &str, change: impl Fn(&mut Song)) {
        if let Some(aside) = &mut self.aside {
            aside.update_own_song(id, &change);
        }
        self.update_own_song(id, change);
    }

    /// A play of the song `id` was counted here. That says nothing of its hearts
    /// and stars, so it stays to be checked, and nothing a file is written for.
    pub fn count_play(&mut self, id: &str) {
        let aside = self.aside.as_mut().map(|aside| &mut aside.songs);
        for songs in std::iter::once(&mut self.songs).chain(aside) {
            if let Some(song) = songs.get_mut(id) {
                let count = &mut Arc::make_mut(song).song.play_count;
                *count = Some(count.unwrap_or(0) + 1);
            }
        }
    }

    fn update_own_song(&mut self, id: &str, change: impl Fn(&mut Song)) {
        if let Some(song) = self.songs.get_mut(id) {
            change(&mut Arc::make_mut(song).song);
            self.unsaved = true;
            // An answer on its way was read before this; the server says when
            // it has it (`songs_changed`).
            self.checking.remove(id);
            self.checked.insert(id.to_owned());
        }
    }
}

/// What the cover pane says of a song by itself: its names, and its album, year
/// and length.
fn song_text(song: &Song) -> PanelText {
    let mut of_the_album = vec![song.album.clone()];
    of_the_album.extend(song.year.map(|year| year.to_string()));
    of_the_album.push(format_time(song.duration));
    of_the_album.retain(|part| !part.is_empty());
    PanelText {
        title: song.title.clone(),
        subtitle: song.artist.clone(),
        facts: vec![of_the_album.join(" • ")],
        before: None,
    }
}

/// Whether two states of a song make the same rows and the same words beside
/// the cover: hearts, stars and counts are drawn from the song itself.
fn lists_alike(a: &HistorySong, b: &HistorySong) -> bool {
    let shape = |kept: &HistorySong| {
        let song = &kept.song;
        (kept.file_missing, song.duration, song.year)
    };
    shape(a) == shape(b)
        && a.song.title == b.song.title
        && a.song.artist == b.song.artist
        && a.song.album == b.song.album
        && a.song.album_artist == b.song.album_artist
        && a.song.album_id == b.song.album_id
}

/// Whether two states of a song come to the same numbers in Stats.
fn counts_alike(a: &HistorySong, b: &HistorySong) -> bool {
    lists_alike(a, b)
        && a.artists == b.artists
        && a.genres == b.genres
        && a.before_log == b.before_log
}
