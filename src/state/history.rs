//! The History view's plays, their songs and the rows they make.
//!
//! The rows are a flat vector with the day headings among them
//! ([`nokkvi_data::types::history_rows`]), worked out here whenever the plays,
//! the songs, the search or the folded days change. They are not a
//! `PagedBuffer`: the whole log is read at once, so there is no next page. Nor
//! are they an `ExpansionState`: that opens one parent at a time, and here
//! every day is open until it is folded.

use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
    time::Instant,
};

use nokkvi_data::{
    types::{
        day_picker::{Month, MonthPlays},
        history::{Day, EARLIEST_PLAY, HistorySong, Play, PlayId, PlayTrack, day_label, day_of},
        history_facts::{date_text, moment_text, play_facts},
        history_rows::{HistoryFilter, HistoryRow, build_rows},
        song::Song,
    },
    utils::{formatters::format_time, noun::Noun},
};
use tracing::debug;

use crate::{
    state::{RevisedRows, StaleDropGen},
    views::song_cover_key,
    widgets::count_with_commas,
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

/// A row by what it is, to find it again among other rows.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum RowId {
    Day(Day),
    Play(PlayId),
}

#[derive(Debug, Default)]
pub struct HistoryState {
    /// The whole log, newest first.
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
    /// The rows are those of a search.
    searched: bool,
    pub load: HistoryLoad,
    pub generation: StaleDropGen,
    /// The first load of a log nothing was kept of: the rows are not all here,
    /// and neither is their count.
    pub filling: bool,
    /// How often the log has each song: its count here, where the server's own
    /// also has the plays from before there was a log.
    counts: HashMap<String, u32>,
    /// Songs still to ask for, those of the newest plays first.
    wanted: Vec<String>,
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
    panel: Option<(PanelFor, Option<PanelText>)>,
}

impl HistoryState {
    /// The end of a session: the log is one account's.
    pub fn reset_for_session(&mut self) {
        *self = Self {
            generation: self.generation.carried_forward(),
            ..Self::default()
        };
    }

    /// Whether the view has nothing to show but that it is loading.
    pub fn shows_loading(&self) -> bool {
        self.known == 0 && matches!(self.load, HistoryLoad::Idle | HistoryLoad::Loading)
    }

    /// Take `plays` as the log and note the songs it names that are not held.
    pub fn take_log(&mut self, plays: Arc<Vec<Play>>) {
        if *self.plays != *plays {
            self.plays = plays;
            self.unsaved = true;
            self.counts.clear();
            for play in self.plays.iter().filter(|play| play.at >= EARLIEST_PLAY) {
                if let Some(id) = play.track.song_id() {
                    if let Some(count) = self.counts.get_mut(id) {
                        *count += 1;
                    } else {
                        self.counts.insert(id.to_owned(), 1);
                    }
                }
            }
        }
        let mut seen = HashSet::new();
        self.wanted = self
            .plays
            .iter()
            .filter_map(|play| play.track.song_id())
            .filter(|id| !self.songs.contains_key(*id) && seen.insert(*id))
            .map(str::to_owned)
            .collect();
    }

    /// The next songs to ask for; empty once all have been.
    pub fn next_songs(&mut self) -> Vec<String> {
        let chunk = if self.known == 0 {
            FIRST_SONGS
        } else {
            MORE_SONGS
        };
        let rest = self.wanted.split_off(chunk.min(self.wanted.len()));
        std::mem::replace(&mut self.wanted, rest)
    }

    pub fn take_songs(&mut self, songs: HashMap<String, Arc<HistorySong>>) {
        self.unsaved |= !songs.is_empty();
        self.checked.extend(songs.keys().cloned());
        self.songs.extend(songs);
    }

    /// A load starts, which reads what the smaller reads were for.
    pub fn start_load(&mut self) -> u64 {
        self.load = HistoryLoad::Loading;
        self.filling = self.plays.is_empty();
        self.news_due = false;
        self.news_running = false;
        self.checking.clear();
        self.generation.bump()
    }

    /// The songs in `rows` to read again: held ones the server was not asked
    /// about in this session. None while others are being read.
    pub fn songs_to_check(&mut self, rows: impl Iterator<Item = usize>) -> Vec<String> {
        if !self.checking.is_empty() {
            return Vec::new();
        }
        let wanted: HashSet<String> = rows
            .filter_map(|row| self.song_at(row))
            .map(|song| song.song.id.as_str())
            .filter(|id| !self.checked.contains(*id))
            .map(str::to_owned)
            .collect();
        self.checking.clone_from(&wanted);
        wanted.into_iter().collect()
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
            if let Some(song) = songs.remove(&id) {
                other_rows |= (self.songs.get(&id)).is_none_or(|held| !lists_alike(held, &song));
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
        match ids {
            Some(ids) => {
                for id in ids {
                    self.checked.remove(id);
                    self.checking.remove(id);
                }
            }
            None => {
                self.checked.clear();
                self.checking.clear();
            }
        }
        self.songs_due = true;
    }

    /// Work the rows out again for the search `query`.
    pub fn rebuild(&mut self, query: &str) {
        let start = Instant::now();
        self.searched = !query.trim().is_empty();
        let built = build_rows(
            &self.plays,
            &self.songs,
            HistoryFilter {
                query,
                folded: if self.searched {
                    &self.folded_in_search
                } else {
                    &self.folded
                },
            },
        );
        self.rows = built.rows.into();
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

    /// [`Self::rebuild`], and where the rows at `places` went: each by its
    /// play or day. A row that is gone is left out.
    pub fn rebuild_following(
        &mut self,
        query: &str,
        places: impl IntoIterator<Item = usize>,
    ) -> HashMap<usize, usize> {
        let held: Vec<(usize, RowId)> = places
            .into_iter()
            .filter_map(|place| Some((place, self.row_id(self.rows.get(place)?)?)))
            .collect();
        self.rebuild(query);
        let wanted: HashSet<&RowId> = held.iter().map(|(_, id)| id).collect();
        let now: HashMap<RowId, usize> = (self.rows.iter().enumerate())
            .filter_map(|(place, row)| Some((self.row_id(row)?, place)))
            .filter(|(id, _)| wanted.contains(id))
            .collect();
        held.iter()
            .filter_map(|(place, id)| Some((*place, *now.get(id)?)))
            .collect()
    }

    fn row_id(&self, row: &HistoryRow) -> Option<RowId> {
        Some(match row {
            HistoryRow::Day { day, .. } => RowId::Day(*day),
            HistoryRow::Play(play) => RowId::Play(self.laid_out.get(*play)?.id.clone()),
        })
    }

    /// The day the row at `index` belongs to.
    pub fn day_at(&self, index: usize) -> Option<Day> {
        match self.rows.get(index)? {
            HistoryRow::Day { day, .. } => Some(*day),
            HistoryRow::Play(play) => day_of(self.laid_out.get(*play)?.at),
        }
    }

    /// The days on show with their plays, the newest first: those of the
    /// search, a folded day like an open one.
    pub fn days(&self) -> impl DoubleEndedIterator<Item = (Day, usize)> + '_ {
        self.rows.iter().filter_map(|row| match row {
            HistoryRow::Day { day, plays, .. } => Some((*day, *plays)),
            HistoryRow::Play(_) => None,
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

    /// Another search, or none: its days are all unfolded.
    pub fn search_changed(&mut self) {
        self.folded_in_search.clear();
    }

    fn folds(&mut self) -> &mut HashSet<Day> {
        if self.searched {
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
        self.counts.get(id).copied().unwrap_or(0)
    }

    /// The song of the play at row `index`; `None` for a day's heading.
    pub fn song_at(&self, index: usize) -> Option<&HistorySong> {
        match self.rows.get(index)? {
            HistoryRow::Day { .. } => None,
            HistoryRow::Play(play) => self.song_of(*play),
        }
    }

    /// The song whose cover stands for row `index`: the play's, or for a day
    /// the newest of its plays that has one.
    pub fn cover_song_at(&self, index: usize) -> Option<&Song> {
        match self.rows.get(index)? {
            HistoryRow::Play(play) => self.song_of(*play).map(|song| &song.song),
            HistoryRow::Day { first, plays, .. } => self
                .shown
                .get(*first..first + plays)?
                .iter()
                .filter_map(|play| self.song_of(*play))
                .map(|song| &song.song)
                .find(|song| song_cover_key(*song).is_some()),
        }
    }

    /// Work out what the cover pane says for the row at the cursor, unless it
    /// is known. The whole log is gone through for it, so never in a draw.
    pub fn settle_panel(&mut self, row: Option<usize>, today: Day) {
        let wanted = (self.rows.revision(), row, today);
        if self.panel.as_ref().is_some_and(|(held, _)| *held == wanted) {
            return;
        }
        let text = row.and_then(|row| self.panel_text(row, today));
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
                    facts: vec![count_with_commas(*plays, Noun::PLAY)],
                    before: None,
                });
            }
            HistoryRow::Play(place) => *place,
        };
        let play = self.plays.get(place)?;
        let mut of_the_album = Vec::new();
        let (title, subtitle) = match &play.track {
            PlayTrack::Library(id) => {
                let song = &self.songs.get(id)?.song;
                of_the_album.push(song.album.clone());
                of_the_album.extend(song.year.map(|year| year.to_string()));
                of_the_album.push(format_time(song.duration));
                (song.title.clone(), song.artist.clone())
            }
            PlayTrack::Unmatched(text) => {
                of_the_album.extend(text.album.clone());
                (text.title.clone(), text.artist.clone())
            }
        };
        of_the_album.retain(|part| !part.is_empty());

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
        let mut facts = vec![of_the_album.join(" • "), count];
        facts.retain(|line| !line.is_empty());
        Some(PanelText {
            title,
            subtitle,
            facts,
            before: (!before.is_empty()).then(|| format!("Before this: {}", before.join(" • "))),
        })
    }

    /// The songs the rows at `indices` stand for, each once: a day's heading
    /// for its plays, folded or not, in the order they were played. A song
    /// whose file is gone is left out.
    pub fn songs_for(&self, indices: impl IntoIterator<Item = usize>) -> Vec<&Song> {
        let mut seen = HashSet::new();
        self.plays_for(indices)
            .filter_map(|play| self.song_of(play))
            .filter(|song| !song.file_missing && seen.insert(song.song.id.as_str()))
            .map(|song| &song.song)
            .collect()
    }

    /// The plays the rows at `indices` stand for, as places in the log, a
    /// day's in the order they were played.
    fn plays_for(&self, indices: impl IntoIterator<Item = usize>) -> impl Iterator<Item = usize> {
        indices
            .into_iter()
            .filter_map(|index| self.rows.get(index))
            .flat_map(|row| match row {
                HistoryRow::Day { first, plays, .. } => self
                    .shown
                    .get(*first..first + plays)
                    .unwrap_or_default()
                    .iter()
                    .rev()
                    .copied()
                    .collect(),
                HistoryRow::Play(play) => vec![*play],
            })
    }

    /// Why the rows at `indices` have no song to play: the files of theirs are
    /// gone. `None` where they have no songs at all.
    pub fn files_gone(&self, indices: impl IntoIterator<Item = usize>) -> Option<String> {
        let mut gone: Vec<_> = self
            .plays_for(indices)
            .filter_map(|play| self.song_of(play))
            .map(|song| (&song.song.id, &song.song.title))
            .collect();
        gone.sort_unstable();
        gone.dedup();
        Some(match gone[..] {
            [] => return None,
            [(_, title)] => format!("The file of \"{title}\" is gone from the server"),
            _ => format!(
                "The files of these {} are gone from the server",
                Noun::SONG.count(gone.len())
            ),
        })
    }

    /// The songs of the plays on show from row `index` down, a repeat as often
    /// as it was played, `most` at the most. A song whose file is gone is left
    /// out.
    pub fn plays_from(&self, index: usize, most: usize) -> Vec<Song> {
        (index..self.rows.len())
            .filter_map(|row| self.song_at(row))
            .filter(|song| !song.file_missing)
            .take(most)
            .map(|song| song.song.clone())
            .collect()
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
        self.rows.iter().position(|row| match row {
            HistoryRow::Day { .. } => false,
            HistoryRow::Play(play) => {
                (self.plays.get(*play)).is_some_and(|play| play.track.song_id() == Some(song_id))
            }
        })
    }

    /// Change the song `id` where it is held.
    pub fn update_song(&mut self, id: &str, change: impl FnOnce(&mut Song)) {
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
        && a.song.album_id == b.song.album_id
}
