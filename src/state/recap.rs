//! Your Year: the recap on show.

use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
    time::{Duration, Instant},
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

/// A cover, and copies of half its size, a quarter and so on: the graphics
/// card draws one jagged at less than half its size.
#[derive(Debug, Clone)]
pub struct RecapCover {
    pub whole: image::Handle,
    /// By their shorter side in pixels, the largest first.
    smaller: Vec<(u32, image::Handle)>,
}

impl RecapCover {
    /// No copy is smaller than this.
    const LEAST: u32 = 60;

    /// Decodes `bytes`, the picture as the server sent it. Not for the UI
    /// thread.
    pub fn new(bytes: Vec<u8>) -> Self {
        let mut smaller = Vec::new();
        match ::image::load_from_memory(&bytes) {
            Ok(picture) => {
                let mut picture = picture.into_rgba8();
                loop {
                    let (width, height) = (picture.width() / 2, picture.height() / 2);
                    let side = width.min(height);
                    if side < Self::LEAST {
                        break;
                    }
                    let smooth = ::image::imageops::FilterType::Triangle;
                    picture = ::image::imageops::resize(&picture, width, height, smooth);
                    let copy = image::Handle::from_rgba(width, height, picture.as_raw().clone());
                    smaller.push((side, copy));
                }
            }
            Err(e) => tracing::debug!(" [RECAP] A cover has no smaller copies: {e}"),
        }
        Self {
            whole: image::Handle::from_bytes(bytes),
            smaller,
        }
    }

    /// One that is drawn at its own size.
    pub fn alone(whole: image::Handle) -> Self {
        Self {
            whole,
            smaller: Vec::new(),
        }
    }

    /// The smallest copy that is not drawn larger than it is on `pixels` of the
    /// screen.
    pub fn at(&self, pixels: f32) -> &image::Handle {
        (self.smaller.iter().rev())
            .find(|(side, _)| *side as f32 >= pixels)
            .map_or(&self.whole, |(_, copy)| copy)
    }
}

/// Pictures by what they were asked for by.
#[derive(Debug, Clone, Default)]
pub struct RecapCovers {
    pub large: HashMap<String, RecapCover>,
    pub small: HashMap<String, RecapCover>,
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
    /// When it came up.
    pub since: Instant,
}

impl OpenRecap {
    /// How long a click turns no plate: it can be the second one of a double
    /// click on the button that opened the recap.
    pub const CLICKS_REST: Duration = Duration::from_millis(500);

    pub fn new(data: RecapData) -> Self {
        Self {
            plates: data.plates(),
            data: Arc::new(data),
            at: 0,
            covers: RecapCovers::default(),
            waits_for: HashSet::new(),
            month: None,
            hour: None,
            since: Instant::now(),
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
    /// ListenBrainz has no summary of the year.
    NoSummary,
    /// Fewer plays than a recap takes.
    TooFewPlays,
    /// Why there is none, in the user's words.
    Failed(String),
}

/// How far the saving of a picture is.
#[derive(Debug)]
pub enum Saving {
    /// The file dialog is up; this is what the picture is drawn from.
    Choosing(Arc<RecapData>, RecapCovers),
    /// It is drawn and written.
    Writing,
}

#[derive(Debug, Default)]
pub struct RecapState {
    /// `None` while it is closed.
    pub open: Option<OpenRecap>,
    /// Which opening an answer is for.
    pub opened: StaleDropGen,
    /// It outlives the opening it was started from: there is one save at a
    /// time.
    pub saving: Option<Saving>,
}

impl RecapState {
    pub fn can_save(&self) -> bool {
        self.saving.is_none() && (self.open.as_ref()).is_some_and(|open| open.waits_for.is_empty())
    }

    /// Whether a click turns the plate. Beside an open file dialog it is a click
    /// on the wrong window, and what the dialog is for would go out of sight.
    pub fn clicks_turn(&self) -> bool {
        let has_settled = |open: &OpenRecap| open.since.elapsed() >= OpenRecap::CLICKS_REST;
        self.open.as_ref().is_some_and(has_settled)
            && !matches!(self.saving, Some(Saving::Choosing(..)))
    }

    /// Drops the recap with its covers, and what is still on its way to it.
    pub fn close(&mut self) {
        self.open = None;
        self.opened.bump();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Stripes one pixel wide: drawn small from the whole picture they make a
    /// pattern, in a copy they are one even tone.
    #[test]
    fn a_small_cover_is_a_smooth_copy_no_smaller_than_it_is_drawn() {
        let striped = ::image::RgbImage::from_fn(1000, 1000, |x, _| {
            ::image::Rgb(if x % 2 == 0 { [255; 3] } else { [0; 3] })
        });
        let mut bytes = std::io::Cursor::new(Vec::new());
        striped
            .write_to(&mut bytes, ::image::ImageFormat::Png)
            .expect("a picture");
        let cover = RecapCover::new(bytes.into_inner());
        for (pixels, side) in [(68.0, 125), (125.0, 125), (126.0, 250), (330.0, 500)] {
            let image::Handle::Rgba {
                width,
                height,
                pixels: drawn,
                ..
            } = cover.at(pixels)
            else {
                panic!("the whole one for {pixels}");
            };
            assert_eq!((*width, *height), (side, side), "for {pixels}");
            let (tones, _) = drawn.as_chunks::<4>();
            let middle = side as usize * (side as usize / 2) + side as usize / 2;
            assert!(
                (110..150).contains(&tones[middle][0]),
                "{:?}",
                tones[middle]
            );
        }
        for pixels in [501.0, 4000.0] {
            assert!(matches!(cover.at(pixels), image::Handle::Bytes(..)));
        }
        // One that can't be read is left to the renderer.
        let broken = RecapCover::new(vec![1]);
        assert!(matches!(broken.at(10.0), image::Handle::Bytes(..)));
    }
}
