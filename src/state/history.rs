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
        history::{Day, HistorySong, Play, PlayId, PlayTrack, day_of},
        history_rows::{HistoryFilter, HistoryRow, build_rows},
        song::Song,
    },
    utils::noun::Noun,
};
use tracing::debug;

use crate::state::{RevisedRows, StaleDropGen};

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

/// A row by what it is, to find it again among other rows.
#[derive(Debug, Clone, PartialEq, Eq)]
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
    /// Songs still to ask for, those of the newest plays first.
    wanted: Vec<String>,
    /// The kept copy on disk is behind what is held here.
    pub unsaved: bool,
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
        self.songs.extend(songs);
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

    /// [`Self::rebuild`], with the new number of the row `cursor` was on: the
    /// same play or day, else the heading its play went under.
    pub fn rebuild_keeping(&mut self, query: &str, cursor: usize) -> usize {
        let held = self.rows.get(cursor).and_then(|row| self.row_id(row));
        let day = held.as_ref().and_then(|held| match held {
            RowId::Day(day) => Some(*day),
            RowId::Play(_) => self.day_at(cursor),
        });
        self.rebuild(query);
        let place = |wanted: &RowId| {
            self.rows
                .iter()
                .position(|row| self.row_id(row).as_ref() == Some(wanted))
        };
        held.as_ref()
            .and_then(place)
            .or_else(|| day.and_then(|day| place(&RowId::Day(day))))
            .unwrap_or_else(|| cursor.min(self.rows.len().saturating_sub(1)))
    }

    fn row_id(&self, row: &HistoryRow) -> Option<RowId> {
        Some(match row {
            HistoryRow::Day { day, .. } => RowId::Day(*day),
            HistoryRow::Play(play) => RowId::Play(self.plays.get(*play)?.id.clone()),
        })
    }

    /// The day the row at `index` belongs to.
    pub fn day_at(&self, index: usize) -> Option<Day> {
        match self.rows.get(index)? {
            HistoryRow::Day { day, .. } => Some(*day),
            HistoryRow::Play(play) => day_of(self.plays.get(*play)?.at),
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

    /// The song of the play at row `index`; `None` for a day's heading.
    pub fn song_at(&self, index: usize) -> Option<&HistorySong> {
        match self.rows.get(index)? {
            HistoryRow::Day { .. } => None,
            HistoryRow::Play(play) => self.song_of(*play),
        }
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
        }
    }
}
