//! Your Year: the recap on show.

use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

use iced::widget::image;
use nokkvi_data::{
    backend::year_in_music::ListenedYear,
    types::{
        history::Day,
        stats::{MONTH_NAMES, Ranked, Recap, YearSquares, long_date},
    },
};

use super::StaleDropGen;

/// How many artists and songs are shown.
pub(crate) const RECAP_LISTED: usize = 10;

/// The size a recap's large covers are asked for, whatever Artwork Resolution
/// says: twelve of them are held at once.
pub(crate) const RECAP_LARGE: u32 = 1000;
/// The size of a row's cover: 72 px on a screen at scale 2, drawn larger in a
/// large window.
pub(crate) const RECAP_SMALL: u32 = 300;

/// A screen of Your Year.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Plate {
    /// The year, its numbers and a square per day.
    Opening,
    /// The album of each month.
    Months,
    Artists,
    Songs,
    /// Plays by month, weekday and hour.
    When,
    /// The picture that can be saved.
    Picture,
}

/// The most played album of a month.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MonthAlbum {
    /// Three letters.
    pub month: &'static str,
    /// `None` for a month without plays.
    pub album: Option<Ranked>,
}

/// All that Your Year draws but the covers: made once as it opens.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RecapData {
    pub recap: Recap,
    pub squares: YearSquares,
    /// From the first month with plays to the last.
    pub months: Vec<MonthAlbum>,
    /// The plays of each month of the year.
    pub month_plays: Vec<u32>,
    /// "So far, since December 11, 2025"; `None` for a whole year.
    pub note: Option<String>,
    /// By song, what its cover is asked for by: those the artists and songs
    /// stand under. An album's is asked for by the album itself.
    pub cover_ids: HashMap<String, String>,
}

impl RecapData {
    /// `cover_id` gives what the cover of a song is asked for by.
    pub fn new(recap: Recap, today: Day, cover_id: impl Fn(&str) -> Option<String>) -> Self {
        let months: Vec<MonthAlbum> = (MONTH_NAMES.into_iter())
            .zip(recap.months.iter().cloned())
            .map(|(month, album)| MonthAlbum { month, album })
            .collect();
        let has_album = |month: &MonthAlbum| month.album.is_some();
        let months = match (
            months.iter().position(has_album),
            months.iter().rposition(has_album),
        ) {
            (Some(first), Some(last)) => months[first..=last].to_vec(),
            _ => Vec::new(),
        };
        let note = match (recap.so_far, recap.since) {
            (true, Some(since)) => Some(format!("So far, since {}", long_date(since))),
            (true, None) => Some("So far".to_owned()),
            (false, Some(since)) => Some(format!("Since {}", long_date(since))),
            (false, None) => None,
        };
        let listed = first_of(&recap.stats.artists)
            .iter()
            .chain(first_of(&recap.stats.songs));
        let cover_ids = listed
            .filter_map(|ranked| ranked.cover_song.as_deref())
            .filter_map(|song| Some((song.to_owned(), cover_id(song)?)))
            .collect();
        Self {
            month_plays: recap.stats.bars.iter().map(|bar| bar.plays).collect(),
            squares: YearSquares::of(&recap, today),
            months,
            note,
            cover_ids,
            recap,
        }
    }

    pub fn artists(&self) -> &[Ranked] {
        first_of(&self.recap.stats.artists)
    }

    pub fn songs(&self) -> &[Ranked] {
        first_of(&self.recap.stats.songs)
    }

    /// The screens that have something to show, in order.
    pub fn plates(&self) -> Vec<Plate> {
        [
            (Plate::Opening, true),
            (Plate::Months, !self.months.is_empty()),
            (Plate::Artists, !self.artists().is_empty()),
            (Plate::Songs, !self.songs().is_empty()),
            (Plate::When, self.month_plays.iter().any(|plays| *plays > 0)),
            (Plate::Picture, true),
        ]
        .into_iter()
        .filter_map(|(plate, shown)| shown.then_some(plate))
        .collect()
    }

    /// What the cover of an artist or a song is asked for by.
    pub fn cover_id(&self, ranked: &Ranked) -> Option<&str> {
        let song = ranked.cover_song.as_deref()?;
        self.cover_ids.get(song).map(String::as_str)
    }

    /// The covers that are drawn large: the most played album's, the months'
    /// and the first of each list. Each once.
    pub fn large_covers(&self) -> Vec<&str> {
        let albums = (self.recap.stats.albums.first().into_iter())
            .chain(self.months.iter().filter_map(|month| month.album.as_ref()));
        let firsts = self
            .artists()
            .first()
            .into_iter()
            .chain(self.songs().first());
        each_once(
            albums
                .filter_map(|album| album.id.as_deref())
                .chain(firsts.filter_map(|first| self.cover_id(first))),
        )
    }

    /// The covers of the lists' rows. Each once.
    pub fn small_covers(&self) -> Vec<&str> {
        let listed = self.artists().iter().chain(self.songs());
        each_once(listed.filter_map(|ranked| self.cover_id(ranked)))
    }

    /// The cover that fills a side of `plate`.
    pub fn side_cover(&self, plate: Plate) -> Option<&str> {
        match plate {
            Plate::Opening => self.recap.stats.albums.first()?.id.as_deref(),
            Plate::Artists => self.cover_id(self.artists().first()?),
            Plate::Songs => self.cover_id(self.songs().first()?),
            Plate::Months | Plate::When | Plate::Picture => None,
        }
    }
}

fn each_once<'a>(ids: impl Iterator<Item = &'a str>) -> Vec<&'a str> {
    let mut once = Vec::new();
    for id in ids {
        if !once.contains(&id) {
            once.push(id);
        }
    }
    once
}

fn first_of(list: &[Ranked]) -> &[Ranked] {
    &list[..list.len().min(RECAP_LISTED)]
}

/// Pictures by what they were asked for by.
#[derive(Debug, Clone, Default)]
pub struct RecapCovers {
    pub large: HashMap<String, image::Handle>,
    pub small: HashMap<String, image::Handle>,
}

/// Your Year while it is open.
#[derive(Debug, Clone)]
pub struct OpenRecap {
    pub data: Arc<RecapData>,
    pub plates: Vec<Plate>,
    /// Which of `plates` is on show.
    pub at: usize,
    pub covers: RecapCovers,
    /// The large covers still on their way: a picture without them is not
    /// saved.
    pub waits_for: HashSet<String>,
    /// The month and the hour under the pointer, on [`Plate::When`].
    pub month: Option<usize>,
    pub hour: Option<usize>,
}

impl OpenRecap {
    pub fn new(data: RecapData) -> Self {
        Self {
            plates: data.plates(),
            data: Arc::new(data),
            at: 0,
            covers: RecapCovers::default(),
            waits_for: HashSet::new(),
            month: None,
            hour: None,
        }
    }

    pub fn plate(&self) -> Plate {
        self.plates.get(self.at).copied().unwrap_or(Plate::Opening)
    }

    /// Puts the plate `at` on show; past either end nothing moves.
    pub fn go_to(&mut self, at: usize) {
        if at < self.plates.len() {
            self.at = at;
        }
    }
}

/// What working a year out came to.
#[derive(Debug, Clone)]
pub struct RecapWork {
    /// Which opening asked for it.
    pub opened: u64,
    pub year: i32,
    pub made: RecapMade,
}

#[derive(Debug, Clone)]
pub enum RecapMade {
    Recap(Arc<Recap>),
    /// From ListenBrainz, with the library's songs of it.
    Listened(Arc<ListenedYear>),
    /// Fewer plays than a recap takes.
    TooFewPlays,
    /// Why there is none, in the user's words.
    Failed(String),
}

#[derive(Debug, Default)]
pub struct RecapState {
    /// `None` while it is closed.
    pub open: Option<OpenRecap>,
    /// Which opening an answer is for.
    pub opened: StaleDropGen,
    /// A save dialog is up, or its picture is drawn and written. It outlives
    /// the opening it was started from: there is one save at a time.
    pub saving: bool,
}

impl RecapState {
    pub fn can_save(&self) -> bool {
        !self.saving && (self.open.as_ref()).is_some_and(|open| open.waits_for.is_empty())
    }

    /// Drops the recap with its covers, and what is still on its way to it.
    pub fn close(&mut self) {
        self.open = None;
        self.opened.bump();
    }
}
