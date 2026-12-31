//! The rows of every library view's list (Songs, Albums, Artists, Genres,
//! Playlists, Similar): which columns they have, how wide each is, and the
//! three forms a row takes.
//!
//! A view builds one [`LibraryRows`] per view build, and in its row closure:
//!
//! 1. [`RowTicks::of`] turns its list columns and its sort into what shows;
//! 2. [`LibraryRows::columns`] (or [`LibraryRows::child_columns`] for a row
//!    under an open parent) lets [`LineColumns::fit`] decide what the row's
//!    width has room for;
//! 3. [`LibraryRows::row`] draws a [`LibraryRow`] from them, asking the view
//!    what each column says.
//!
//! The result is the row's ground with its cells; the view wraps it in the
//! button it wants (`primary_slot_button`, `highlight_only_slot_button`).
//! `library_cells` answers for a song and an album wherever they stand, and has
//! the rows under an open parent whole.

use iced::{Element, Length, Widget as _, widget::container};
use nokkvi_data::{
    types::{
        list_columns::{
            AlbumsListColumn, ArtistsListColumn, GenresListColumn, HistoryListColumn,
            LibraryListColumn, PlaylistsListColumn, SimilarListColumn, SongsListColumn,
        },
        name_set::NameSet,
        sort_mode::SortMode,
    },
    utils::{
        formatters::{format_duration_hms, format_duration_short},
        noun::Noun,
    },
};

use super::{
    header_row::{HeaderRow, HeaderSizes, header_row},
    line_columns::{LineColumn, LineColumns, LineLead},
    one_line_row::{
        LineCell, NameLink, NameShare, RowLead, RowSizes, cells_in_a_row, clock_cell, column_cells,
        index_cell, lead_cell, place_cell,
    },
    song_list_pane::{SONG_ROW_COLUMN_SPACING, two_line_cover},
};
use crate::widgets::{
    list_layout::{ListLayout, ListMetrics},
    slot_list::{
        self, NAME_PARTS, RowChrome, SecondName, SlotListName, SlotListRowContext, SubtitleMark,
        TitleTag,
    },
};

/// The columns after the name, in the order they stand.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LibraryCell {
    Year,
    Album,
    Genre,
    Updated,
    AlbumCount,
    SongCount,
    /// The value the list is sorted by, where it has no column of its own.
    Sorted,
    Plays,
    Stars,
    Time,
    Heart,
}

/// Each with its turn to step aside for the name; the time and the heart stay.
const CELLS: [(LibraryCell, Option<u8>); 11] = [
    (LibraryCell::Year, Some(4)),
    (LibraryCell::Album, Some(6)),
    (LibraryCell::Genre, Some(5)),
    (LibraryCell::Updated, Some(3)),
    (LibraryCell::AlbumCount, Some(2)),
    (LibraryCell::SongCount, Some(1)),
    // Shown only in its own sort, whose column goes last.
    (LibraryCell::Sorted, Some(0)),
    (LibraryCell::Plays, Some(0)),
    (LibraryCell::Stars, Some(7)),
    (LibraryCell::Time, None),
    (LibraryCell::Heart, None),
];

/// What a tick of a view's list columns stands for in its rows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RowPart {
    Select,
    Index,
    Cover,
    /// The dimmer name after the first.
    Artist,
    Cell(LibraryCell),
    /// Songs' Album Headers: how the rows are grouped, and nothing in one.
    Headers,
}

/// A view's list columns, each with its part in a row.
pub(crate) trait ListRowColumn: LibraryListColumn {
    /// The second name in these rows is the album's artist, so a sort by the
    /// album artist is about that one.
    const NAMES_ALBUM_ARTIST: bool = false;

    fn part(self) -> RowPart;
}

impl ListRowColumn for SongsListColumn {
    fn part(self) -> RowPart {
        match self {
            Self::Select => RowPart::Select,
            Self::Index => RowPart::Index,
            Self::Thumbnail => RowPart::Cover,
            Self::Stars => RowPart::Cell(LibraryCell::Stars),
            Self::Artist => RowPart::Artist,
            Self::Album => RowPart::Cell(LibraryCell::Album),
            Self::Genre => RowPart::Cell(LibraryCell::Genre),
            Self::Duration => RowPart::Cell(LibraryCell::Time),
            Self::Plays => RowPart::Cell(LibraryCell::Plays),
            Self::Love => RowPart::Cell(LibraryCell::Heart),
            Self::AlbumHeaders => RowPart::Headers,
        }
    }
}

impl ListRowColumn for HistoryListColumn {
    fn part(self) -> RowPart {
        match self {
            Self::Select => RowPart::Select,
            // A play's place is its time.
            Self::Time => RowPart::Index,
            Self::Thumbnail => RowPart::Cover,
            Self::Stars => RowPart::Cell(LibraryCell::Stars),
            Self::Artist => RowPart::Artist,
            Self::Album => RowPart::Cell(LibraryCell::Album),
            Self::Genre => RowPart::Cell(LibraryCell::Genre),
            Self::Duration => RowPart::Cell(LibraryCell::Time),
            Self::Plays => RowPart::Cell(LibraryCell::Plays),
            Self::Love => RowPart::Cell(LibraryCell::Heart),
        }
    }
}

impl ListRowColumn for AlbumsListColumn {
    const NAMES_ALBUM_ARTIST: bool = true;

    fn part(self) -> RowPart {
        match self {
            Self::Select => RowPart::Select,
            Self::Index => RowPart::Index,
            Self::Thumbnail => RowPart::Cover,
            Self::Stars => RowPart::Cell(LibraryCell::Stars),
            Self::Artist => RowPart::Artist,
            Self::Year => RowPart::Cell(LibraryCell::Year),
            Self::SongCount => RowPart::Cell(LibraryCell::SongCount),
            Self::Duration => RowPart::Cell(LibraryCell::Time),
            Self::Plays => RowPart::Cell(LibraryCell::Plays),
            Self::Love => RowPart::Cell(LibraryCell::Heart),
        }
    }
}

impl ListRowColumn for ArtistsListColumn {
    fn part(self) -> RowPart {
        match self {
            Self::Select => RowPart::Select,
            Self::Index => RowPart::Index,
            Self::Thumbnail => RowPart::Cover,
            Self::Stars => RowPart::Cell(LibraryCell::Stars),
            Self::AlbumCount => RowPart::Cell(LibraryCell::AlbumCount),
            Self::SongCount => RowPart::Cell(LibraryCell::SongCount),
            Self::Plays => RowPart::Cell(LibraryCell::Plays),
            Self::Love => RowPart::Cell(LibraryCell::Heart),
        }
    }
}

impl ListRowColumn for GenresListColumn {
    fn part(self) -> RowPart {
        match self {
            Self::Select => RowPart::Select,
            Self::Index => RowPart::Index,
            Self::Thumbnail => RowPart::Cover,
            Self::AlbumCount => RowPart::Cell(LibraryCell::AlbumCount),
            Self::SongCount => RowPart::Cell(LibraryCell::SongCount),
        }
    }
}

impl ListRowColumn for PlaylistsListColumn {
    fn part(self) -> RowPart {
        match self {
            Self::Select => RowPart::Select,
            Self::Index => RowPart::Index,
            Self::Thumbnail => RowPart::Cover,
            Self::Stars => RowPart::Cell(LibraryCell::Stars),
            Self::SongCount => RowPart::Cell(LibraryCell::SongCount),
            Self::Duration => RowPart::Cell(LibraryCell::Time),
            Self::UpdatedAt => RowPart::Cell(LibraryCell::Updated),
            Self::Love => RowPart::Cell(LibraryCell::Heart),
        }
    }
}

impl ListRowColumn for SimilarListColumn {
    fn part(self) -> RowPart {
        match self {
            Self::Select => RowPart::Select,
            Self::Index => RowPart::Index,
            Self::Thumbnail => RowPart::Cover,
            Self::Artist => RowPart::Artist,
            Self::Album => RowPart::Cell(LibraryCell::Album),
            Self::Duration => RowPart::Cell(LibraryCell::Time),
            Self::Love => RowPart::Cell(LibraryCell::Heart),
        }
    }
}

/// What a sort is about: a column, the artist, or nothing beside the name.
fn sorted_part<C: ListRowColumn>(sort: SortMode) -> Option<RowPart> {
    let cell = match sort {
        SortMode::MostPlayed => LibraryCell::Plays,
        SortMode::Favorited => LibraryCell::Heart,
        SortMode::ReleaseYear => LibraryCell::Year,
        SortMode::SongCount => LibraryCell::SongCount,
        SortMode::AlbumCount => LibraryCell::AlbumCount,
        SortMode::Duration => LibraryCell::Time,
        SortMode::Rating => LibraryCell::Stars,
        SortMode::Genre => LibraryCell::Genre,
        SortMode::Album => LibraryCell::Album,
        SortMode::UpdatedAt => LibraryCell::Updated,
        SortMode::Artist => return Some(RowPart::Artist),
        SortMode::AlbumArtist if C::NAMES_ALBUM_ARTIST => return Some(RowPart::Artist),
        SortMode::RecentlyAdded
        | SortMode::RecentlyPlayed
        | SortMode::Bpm
        | SortMode::Channels
        | SortMode::Comment
        // Told apart from a song's own artist, which stands after the title.
        | SortMode::AlbumArtist => LibraryCell::Sorted,
        SortMode::Name | SortMode::Title | SortMode::Random => return None,
    };
    Some(RowPart::Cell(cell))
}

/// What a view's rows would show, before their width has a say.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct RowTicks {
    pub select: bool,
    pub index: bool,
    pub cover: bool,
    /// The dimmer name after the first.
    pub artist: bool,
    /// One bit for each [`LibraryCell`].
    cells: u16,
    /// The column of the value the list is sorted by, and the sort.
    sorted: Option<(LibraryCell, SortMode)>,
}

impl RowTicks {
    /// A cover and both names, and nothing after them: Radios, whose columns
    /// are fixed.
    pub(crate) fn names_alone() -> Self {
        Self {
            cover: true,
            artist: true,
            ..Self::default()
        }
    }

    /// The ticks of a view's list, and what its `sort` brings in: a value the
    /// list is sorted by shows whether its column is ticked or not, and
    /// without a column in this view it gets [`LibraryCell::Sorted`]. `None`
    /// for rows in no order of their own (under a parent, Similar).
    pub(crate) fn of<C: ListRowColumn>(ticked: &NameSet, sort: Option<SortMode>) -> Self {
        let mut ticks = Self::default();
        for column in C::ALL.iter().copied().filter(|each| ticked.has(*each)) {
            ticks.show(column.part());
        }
        let has = |part: RowPart| C::ALL.iter().any(|column| column.part() == part);
        match sort.and_then(|sort| Some((sorted_part::<C>(sort)?, sort))) {
            Some((part @ RowPart::Cell(cell), sort)) => {
                let cell = if has(part) { cell } else { LibraryCell::Sorted };
                ticks.show(RowPart::Cell(cell));
                ticks.sorted = Some((cell, sort));
            }
            Some((part, _)) => ticks.show(part),
            None => {}
        }
        ticks
    }

    fn show(&mut self, part: RowPart) {
        match part {
            RowPart::Select => self.select = true,
            RowPart::Index => self.index = true,
            RowPart::Cover => self.cover = true,
            RowPart::Artist => self.artist = true,
            RowPart::Cell(cell) => self.cells |= 1 << cell as u16,
            RowPart::Headers => {}
        }
    }

    pub(crate) fn shows(&self, cell: LibraryCell) -> bool {
        self.cells & (1 << cell as u16) != 0
    }

    /// In a list of Two Lines a row says `facts` under its name, closed as
    /// open, so that opening it moves neither: take their columns out, and
    /// keep which of them were to show.
    pub(crate) fn facts_under_names(
        &mut self,
        facts: &[LibraryCell],
        metrics: &ListMetrics,
    ) -> FactsUnder {
        let shown = *self;
        if metrics.one_line {
            return FactsUnder(Self::default());
        }
        for fact in facts {
            *self = self.without(*fact);
        }
        FactsUnder(shown)
    }

    /// Without `cell`: the stars and the heart of playlists on a server that
    /// has none, the album of songs under its header.
    pub(crate) fn without(mut self, cell: LibraryCell) -> Self {
        self.cells &= !(1 << cell as u16);
        self.sorted = self.sorted.filter(|(sorted, _)| *sorted != cell);
        self
    }
}

/// Which facts a closed row says under its name
/// ([`RowTicks::facts_under_names`]); an open one says them all.
#[derive(Debug, Clone, Copy)]
pub(crate) struct FactsUnder(RowTicks);

impl FactsUnder {
    /// Those of `facts` a row says in its second line, "9 albums · 100 songs".
    pub(crate) fn said<T, const N: usize>(
        self,
        open: bool,
        facts: [(LibraryCell, T); N],
    ) -> Vec<T> {
        let said = facts
            .into_iter()
            .filter(|(cell, _)| open || self.0.shows(*cell));
        said.map(|(_, fact)| fact).collect()
    }
}

/// The longest values among a list's rows and the rows under them, whose room
/// every row's columns get.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct Longest {
    /// How many rows the Index column counts to (the server's count).
    pub rows: usize,
    /// The longest time written as a clock ([`clock_time`]).
    pub clock: u32,
    /// The longest written in words ([`spoken_time`]): a playlist's.
    pub spoken: Option<u32>,
    pub albums: u32,
    pub songs: u32,
    pub plays: u32,
}

impl Longest {
    /// What `layout` counted, in a list of `rows` in all. A list of playlists
    /// has its rows' longest as [`Self::spoken`] and its open one's songs' as
    /// [`Self::clock`].
    pub(crate) fn of(layout: &ListLayout, rows: usize) -> Self {
        Self {
            rows,
            clock: layout.longest(),
            spoken: None,
            albums: layout.most_albums(),
            songs: layout.most_songs(),
            plays: layout.most_plays(),
        }
    }
}

/// An album's and a song's time in a list, written alike: "3:19", "57:06",
/// "1:04:12".
pub(crate) fn clock_time(seconds: u32) -> String {
    format_duration_hms(seconds)
}

/// A playlist's: "7h 5m", "34d 12h".
pub(crate) fn spoken_time(seconds: u32) -> String {
    format_duration_short(f64::from(seconds))
}

/// The room each column of figures gets.
#[derive(Debug, Clone, Copy, PartialEq)]
struct RowFigures {
    index: f32,
    number: f32,
    year: f32,
    updated: f32,
    albums: f32,
    songs: f32,
    plays: f32,
    time: f32,
}

impl RowFigures {
    fn of(longest: &Longest, sizes: &RowSizes) -> Self {
        // Its longest value has the most figures, but "59m" is wider than "1h".
        let spoken = longest.spoken.map_or(0.0, |seconds| {
            let labels: &[&str] = match seconds {
                86_400.. => &["00d 00h", "00h 00m", "00m 00s"],
                3_600.. => &["00h 00m", "00m 00s"],
                _ => &["00m 00s"],
            };
            let days = sizes.figures(&spoken_time(seconds));
            labels
                .iter()
                .map(|label| sizes.figures(label))
                .fold(days, f32::max)
        });
        Self {
            index: sizes.index(longest.rows),
            number: sizes.number(),
            year: sizes.figures("0000"),
            updated: sizes.figures("00/00/00"),
            albums: sizes.figures(&Noun::ALBUM.count(longest.albums.max(10))),
            songs: sizes.figures(&Noun::SONG.count(longest.songs.max(10))),
            plays: sizes.figures(&Noun::PLAY.count(longest.plays.max(10))),
            time: sizes
                .figures(&clock_time(longest.clock.max(600)))
                .max(spoken),
        }
    }
}

/// The share of the row a value in [`LibraryCell::Sorted`] gets where it is
/// words; `None` for figures.
fn sorted_words(sort: SortMode) -> Option<NameShare> {
    match sort {
        SortMode::Genre => Some(NameShare::SHORT),
        SortMode::Name
        | SortMode::Title
        | SortMode::Album
        | SortMode::Artist
        | SortMode::AlbumArtist
        | SortMode::Comment => Some(NameShare::LONG),
        SortMode::RecentlyAdded
        | SortMode::RecentlyPlayed
        | SortMode::MostPlayed
        | SortMode::Favorited
        | SortMode::Random
        | SortMode::ReleaseYear
        | SortMode::SongCount
        | SortMode::AlbumCount
        | SortMode::Duration
        | SortMode::Rating
        | SortMode::Bpm
        | SortMode::Channels
        | SortMode::UpdatedAt => None,
    }
}

/// A value the list is sorted by, in [`LibraryCell::Sorted`].
pub(crate) fn sorted_value<'a, M>(
    sort: SortMode,
    value: String,
    page: Option<M>,
) -> LineCell<'a, M> {
    match sorted_words(sort) {
        Some(_) => LineCell::Name(NameLink::to(value, page)),
        None => LineCell::Figures(value),
    }
}

/// The column of a value that has none in its view, by the sort that shows it.
fn sorted_column(sort: SortMode, width: f32, sizes: &RowSizes) -> LineColumn<LibraryCell> {
    let id = LibraryCell::Sorted;
    if let Some(share) = sorted_words(sort) {
        return sizes.name_column(id, width, share);
    }
    let widest = match sort {
        SortMode::Bpm => "000 BPM",
        SortMode::Channels => "Stereo",
        SortMode::ReleaseYear => "0000",
        // A date, and "never".
        _ => "0000-00-00",
    };
    RowSizes::figures_column(id, sizes.figures(widest))
}

/// Which of a row's three forms it takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RowForm {
    /// One line, or two by List Row Height.
    Closed,
    /// A song under its album's header ([`LibraryRows::under_headers`]): always
    /// one line, on a lone row's ground, its track number where that has its
    /// cover.
    Grouped,
    /// A parent whose rows show under it: an album's header in One Line, its
    /// own two lines on a header's ground in Two Lines.
    Open,
    /// A row under an open parent: always one line, pushed in and tinted.
    Child,
}

/// A row's names.
pub(crate) struct RowNames<M> {
    pub name: NameLink<M>,
    /// The dimmer one: beside the name on one line, under it on two. In parts,
    /// a link each: a genre's albums and its songs. Empty for none.
    pub second: Vec<NameLink<M>>,
    /// Glyphs after the name that always show (a playlist's smart mark, lock).
    pub marks: Vec<SubtitleMark>,
    /// Small tags after it that show where they fit (a release type).
    pub tags: Vec<TitleTag>,
    /// The tags leave a narrow row before the second name, which nothing else
    /// in the list says.
    pub second_first: bool,
    /// The second name is the artist ([`Self::by`]): a long name ends early
    /// for it.
    pub by_artist: bool,
}

impl<M> RowNames<M> {
    /// `name`, and `second` after it: one name, some or none.
    pub(crate) fn new(name: NameLink<M>, second: impl IntoIterator<Item = NameLink<M>>) -> Self {
        Self {
            name,
            second: second.into_iter().collect(),
            marks: Vec::new(),
            tags: Vec::new(),
            second_first: false,
            by_artist: false,
        }
    }

    /// A song or an album, and its `artist` after it where the list shows one.
    pub(crate) fn by(name: NameLink<M>, artist: Option<NameLink<M>>) -> Self {
        Self {
            by_artist: true,
            ..Self::new(name, artist)
        }
    }

    /// The second name as it reads.
    pub(crate) fn second_text(&self) -> String {
        let parts: Vec<_> = (self.second.iter()).map(|it| it.name.as_str()).collect();
        parts.join(NAME_PARTS)
    }

    /// As the row's text is drawn.
    pub(crate) fn into_text(self, sizes: &RowSizes, is_bold: bool) -> SlotListName<M> {
        let second = self.second.into_iter().map(|it| (it.name, it.open));
        SlotListName {
            title: self.name.name,
            title_on_press: self.name.open,
            title_size: sizes.title,
            second: second.collect(),
            second_size: sizes.artist,
            second_first: self.second_first,
            is_bold,
            marks: self.marks,
            tags: self.tags,
        }
    }
}

/// What a library row says before its columns.
pub(crate) struct LibraryRow<'a, M> {
    pub form: RowForm,
    /// What the Index column says.
    pub index: String,
    pub lead: RowLead<'a>,
    pub names: RowNames<M>,
    /// An open row's further facts ("2003 · 14 songs"), against its columns.
    /// The first thing to leave a narrow row.
    pub note: Option<NameLink<M>>,
}

/// What the Index column says, which sets its ink.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum IndexSays {
    /// Where the row is in the list, the faintest.
    Row,
    /// A clock time ([`LibraryRows::on_the_clock`]).
    Time,
    /// A place ([`LibraryRows::by_place`]).
    Place,
}

/// The rows of one library list: the sizes of its closed, open and child rows
/// and the room their figures need. Built once per view build.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct LibraryRows {
    row: RowSizes,
    child: RowSizes,
    open: HeaderSizes,
    two_lines: bool,
    /// Some of them stand under album headers, and lead with a track number.
    numbered: bool,
    index: IndexSays,
    figures: RowFigures,
}

impl LibraryRows {
    /// `metrics` are the list's row heights, `chrome` its rows' letters and
    /// card (`RowChrome::new(config, metrics.letters)`).
    pub(crate) fn new(metrics: &ListMetrics, chrome: &RowChrome, longest: &Longest) -> Self {
        let cards = chrome.card_padding != iced::Padding::ZERO;
        let letters = &chrome.metrics;
        let mut row = RowSizes::new(metrics.song, letters, cards);
        let open = if metrics.one_line {
            HeaderSizes {
                gap: SONG_ROW_COLUMN_SPACING,
                ..HeaderSizes::of(metrics.header - chrome.card_padding.y())
            }
        } else {
            row.cover = two_line_cover(metrics, letters);
            HeaderSizes {
                cover: row.cover,
                gap: SONG_ROW_COLUMN_SPACING,
            }
        };
        Self {
            row,
            child: RowSizes::new(metrics.grouped_song, letters, cards),
            open,
            two_lines: !metrics.one_line,
            numbered: false,
            index: IndexSays::Row,
            figures: RowFigures::of(longest, &row),
        }
    }

    /// The same for a list with album headers: without the covers a song under
    /// one keeps room for its track number.
    pub(crate) fn under_headers(self) -> Self {
        Self {
            numbered: true,
            ..self
        }
    }

    /// The same for rows whose Index column says a time, which is read: a
    /// place in the list is not, and stands fainter.
    pub(crate) fn on_the_clock(self) -> Self {
        Self {
            index: IndexSays::Time,
            ..self
        }
    }

    /// The same where that place is what the list is about.
    pub(crate) fn by_place(self) -> Self {
        Self {
            index: IndexSays::Place,
            ..self
        }
    }

    /// What a row `width` px wide (its cell less a card's inset and the Select
    /// column) shows of `ticks`. An open row takes the same: it is the closed
    /// one grown, so nothing in it moves.
    pub(crate) fn columns(&self, width: f32, ticks: &RowTicks) -> LineColumns<LibraryCell> {
        let lead = LineLead {
            indent: 0.0,
            index: ticks.index.then_some(self.figures.index),
            cover: ticks.cover.then_some(self.row.cover),
            number: self.numbered.then_some(self.figures.number),
        };
        self.fit(width, &self.row, lead, ticks)
    }

    /// What a row under the open one with the columns `parent` shows of its own
    /// kind's `ticks`: Songs' for a song, Albums' for an album. `numbered`: it
    /// leads with its track number, and its name starts where its parent's
    /// does; any other's cover starts there, or one cover in where the parent
    /// has none: without it nobody sees where the open one ends. The index is
    /// the open view's.
    pub(crate) fn child_columns(
        &self,
        width: f32,
        parent: &LineColumns<LibraryCell>,
        ticks: &RowTicks,
        numbered: bool,
    ) -> LineColumns<LibraryCell> {
        let name = if parent.cover {
            self.open.cover + self.open.gap
        } else if numbered {
            0.0
        } else {
            self.child.cover + self.open.gap
        };
        let number = numbered.then_some(self.figures.number);
        let indent = number.map_or(name, |number| {
            (name - number - SONG_ROW_COLUMN_SPACING).max(0.0)
        });
        let lead = LineLead {
            indent,
            index: parent.index,
            cover: (ticks.cover && !numbered).then_some(self.child.cover),
            number,
        };
        self.fit(width, &self.child, lead, ticks)
    }

    fn fit(
        &self,
        width: f32,
        sizes: &RowSizes,
        lead: LineLead,
        ticks: &RowTicks,
    ) -> LineColumns<LibraryCell> {
        let figures = &self.figures;
        let after = CELLS
            .into_iter()
            .filter(|(cell, _)| ticks.shows(*cell))
            .map(|(cell, leaves)| {
                let of = |widest: f32| RowSizes::figures_column(cell, widest);
                let column = match cell {
                    LibraryCell::Year => of(figures.year),
                    LibraryCell::Album => sizes.name_column(cell, width, NameShare::LONG),
                    LibraryCell::Genre => sizes.name_column(cell, width, NameShare::SHORT),
                    LibraryCell::Updated => of(figures.updated),
                    LibraryCell::AlbumCount => of(figures.albums),
                    LibraryCell::SongCount => of(figures.songs),
                    LibraryCell::Sorted => {
                        let sort = ticks.sorted.map_or(SortMode::Comment, |(_, sort)| sort);
                        sorted_column(sort, width, sizes)
                    }
                    LibraryCell::Plays => of(figures.plays),
                    LibraryCell::Stars => sizes.stars_column(cell),
                    LibraryCell::Time => of(figures.time),
                    LibraryCell::Heart => sizes.heart_column(cell),
                };
                LineColumn { leaves, ..column }
            });
        LineColumns::fit(
            width,
            sizes,
            lead,
            after,
            ticks.sorted.map(|(cell, _)| cell),
        )
    }

    /// `row` with what `cell` says for each of `columns`, on its ground: the
    /// content of the row's button. A column `cell` has nothing for is left out
    /// and the name takes its room (an open artist, whose second line has the
    /// counts).
    pub(crate) fn row<'a, M: Clone + 'static>(
        &self,
        row: LibraryRow<'a, M>,
        columns: &LineColumns<LibraryCell>,
        cell: impl FnMut(LibraryCell) -> Option<LineCell<'a, M>>,
        ctx: &SlotListRowContext,
    ) -> Element<'a, M> {
        self.lit_row(row, columns, cell, ctx, false, None)
    }

    /// [`Self::row`] of what is playing now, filled like the Queue's playing
    /// row. The view lays the glow over its button (`glow_overlay`).
    pub(crate) fn playing_row<'a, M: Clone + 'static>(
        &self,
        row: LibraryRow<'a, M>,
        columns: &LineColumns<LibraryCell>,
        cell: impl FnMut(LibraryCell) -> Option<LineCell<'a, M>>,
        ctx: &SlotListRowContext,
    ) -> Element<'a, M> {
        self.lit_row(row, columns, cell, ctx, true, None)
    }

    /// [`Self::row`] with `tail` in the place of its columns.
    pub(crate) fn row_ending_in<'a, M: Clone + 'static>(
        &self,
        row: LibraryRow<'a, M>,
        columns: &LineColumns<LibraryCell>,
        tail: Element<'a, M>,
        ctx: &SlotListRowContext,
    ) -> Element<'a, M> {
        self.lit_row(row, columns, |_| None, ctx, false, Some(tail))
    }

    fn lit_row<'a, M: Clone + 'static>(
        &self,
        row: LibraryRow<'a, M>,
        columns: &LineColumns<LibraryCell>,
        cell: impl FnMut(LibraryCell) -> Option<LineCell<'a, M>>,
        ctx: &SlotListRowContext,
        playing: bool,
        tail: Option<Element<'a, M>>,
    ) -> Element<'a, M> {
        let LibraryRow {
            form,
            index,
            lead,
            names,
            note,
        } = row;
        let (sizes, depth, two_lines) = match form {
            RowForm::Closed => (&self.row, 0, self.two_lines),
            RowForm::Grouped => (&self.child, 0, false),
            RowForm::Open => {
                let header = HeaderRow {
                    index,
                    cover: match lead {
                        RowLead::Cover(cover) => Some(cover),
                        RowLead::Number(_) => None,
                    },
                    names,
                    // Gone before the first column is, it stays gone: the room
                    // a column leaves is the name's.
                    note: note.filter(|_| columns.whole),
                    short_note: None,
                };
                let style = ctx.slot_style(playing, playing, 1);
                return header_row(header, columns, cell, &self.row, self.open, style);
            }
            RowForm::Child => (&self.child, 1, false),
        };
        let style = ctx.slot_style(playing, playing, depth);
        // On one line the figures stand on the name's baseline.
        let (beside, second) = if two_lines {
            (sizes.small, SecondName::Under)
        } else {
            let mut shares = RowSizes::shares(sizes.title, sizes.artist);
            // Only for an artist: a count or an address leaves the name whole.
            shares.name = shares.name.filter(|_| names.by_artist);
            (sizes.title, SecondName::Beside(shares))
        };
        let index = columns.index.map(|width| {
            let cell = match self.index {
                IndexSays::Row => index_cell,
                IndexSays::Time => clock_cell,
                IndexSays::Place => place_cell,
            };
            cell(index, width, sizes, beside, style)
        });
        let lead = lead_cell(lead, columns, sizes, style);
        let indent = if lead.is_some() { 0.0 } else { columns.indent };
        let names = names.into_text(sizes, ctx.is_center);
        let name = container(slot_list::slot_list_name(names, second, style))
            .padding(iced::Padding {
                left: indent,
                ..iced::Padding::ZERO
            })
            .width(Length::Fill)
            .boxed();
        let after = column_cells(columns, cell, sizes, beside, style);
        let cells = index
            .into_iter()
            .chain(lead)
            .chain([name])
            .chain(after)
            .chain(tail);
        container(cells_in_a_row(columns, cells))
            .style(move |_theme| style.to_container_style())
            .width(Length::Fill)
            .boxed()
    }
}

#[cfg(test)]
mod tests {
    use nokkvi_data::types::player_settings::{ListRowHeight, ListSpacing};

    use super::*;
    use crate::{
        View,
        widgets::{
            list_view::list_metrics,
            slot_list::{SLOT_LIST_SLOT_PADDING, SlotListConfig},
        },
    };

    const ALL_CELLS: [LibraryCell; 11] = [
        LibraryCell::Year,
        LibraryCell::Album,
        LibraryCell::Genre,
        LibraryCell::Updated,
        LibraryCell::AlbumCount,
        LibraryCell::SongCount,
        LibraryCell::Sorted,
        LibraryCell::Plays,
        LibraryCell::Stars,
        LibraryCell::Time,
        LibraryCell::Heart,
    ];

    const LONGEST: Longest = Longest {
        rows: 12_000,
        clock: 3_852,
        spoken: None,
        albums: 690,
        songs: 6_831,
        plays: 1_234,
    };

    /// Every row height and spacing, flat and as cards.
    fn every_list() -> Vec<LibraryRows> {
        let mut all = Vec::new();
        for height in [ListRowHeight::OneLine, ListRowHeight::TwoLines] {
            for spacing in [ListSpacing::Tight, ListSpacing::Medium, ListSpacing::Roomy] {
                for cards in [false, true] {
                    let metrics = list_metrics(1.0, height, spacing);
                    let config = SlotListConfig {
                        cards,
                        ..SlotListConfig::default()
                    };
                    let chrome = RowChrome::new(&config, metrics.letters);
                    all.push(LibraryRows::new(&metrics, &chrome, &LONGEST));
                }
            }
        }
        all
    }

    fn ids(columns: &LineColumns<LibraryCell>) -> Vec<LibraryCell> {
        columns.after.iter().map(|column| column.id).collect()
    }

    fn started<C: ListRowColumn>(sort: Option<SortMode>) -> RowTicks {
        RowTicks::of::<C>(&C::starting(), sort)
    }

    fn every_tick() -> RowTicks {
        let mut ticks = RowTicks {
            index: true,
            cover: true,
            artist: true,
            ..RowTicks::default()
        };
        for cell in ALL_CELLS
            .into_iter()
            .filter(|cell| *cell != LibraryCell::Sorted)
        {
            ticks.show(RowPart::Cell(cell));
        }
        ticks
    }

    /// Where a row's name starts, from its left edge.
    fn name_starts(columns: &LineColumns<LibraryCell>) -> f32 {
        let cells = [columns.index, columns.lead].into_iter().flatten();
        let before: f32 = cells.map(|width| width + SONG_ROW_COLUMN_SPACING).sum();
        SLOT_LIST_SLOT_PADDING + columns.indent + before
    }

    /// Where an open row's does.
    fn open_name_starts(rows: &LibraryRows, columns: &LineColumns<LibraryCell>) -> f32 {
        let index = columns
            .index
            .map_or(0.0, |width| width + SONG_ROW_COLUMN_SPACING);
        let cover = f32::from(columns.cover) * (rows.open.cover + rows.open.gap);
        SLOT_LIST_SLOT_PADDING + index + cover
    }

    /// A song under a header leads with its number in a lone row's cover's
    /// place, so the names line up. Without covers the number has room of its
    /// own, and a list without headers keeps none.
    #[test]
    fn a_song_under_a_header_keeps_room_for_its_number() {
        for rows in every_list() {
            let mut ticks = every_tick();
            let grouped = rows.under_headers();
            assert_eq!(grouped.columns(900.0, &ticks), rows.columns(900.0, &ticks));
            ticks.cover = false;
            assert_eq!(rows.columns(900.0, &ticks).lead, None);
            let columns = grouped.columns(900.0, &ticks);
            assert_eq!(columns.lead, Some(rows.figures.number));
            assert!(!columns.cover);
        }
    }

    /// One order in every row, whatever the ticks were set in.
    #[test]
    fn columns_stand_in_one_order_in_every_view() {
        for rows in every_list() {
            let wide = ids(&rows.columns(3000.0, &every_tick()));
            let all: Vec<_> = ALL_CELLS
                .into_iter()
                .filter(|cell| *cell != LibraryCell::Sorted)
                .collect();
            assert_eq!(wide, all);
        }
    }

    /// They leave as the row narrows: plays, counts, updated, year, genre,
    /// album, stars. The time and the heart stay.
    #[test]
    fn columns_leave_in_one_order_in_every_view() {
        for rows in every_list() {
            let mut left: Vec<LibraryCell> = Vec::new();
            let mut before = ids(&rows.columns(3000.0, &every_tick()));
            for width in (200..3000).rev() {
                let now = ids(&rows.columns(width as f32, &every_tick()));
                left.extend(before.iter().filter(|cell| !now.contains(cell)));
                before = now;
            }
            assert_eq!(
                left,
                [
                    LibraryCell::Plays,
                    LibraryCell::SongCount,
                    LibraryCell::AlbumCount,
                    LibraryCell::Updated,
                    LibraryCell::Year,
                    LibraryCell::Genre,
                    LibraryCell::Album,
                    LibraryCell::Stars,
                ]
            );
            assert_eq!(before, [LibraryCell::Time, LibraryCell::Heart]);
        }
    }

    /// Under an open album its songs' names start where its own does, and
    /// under an open artist its albums' covers do; with the index and without.
    #[test]
    fn a_rows_children_line_up_with_its_name() {
        for rows in every_list() {
            for index in [false, true] {
                let ticks = RowTicks {
                    index,
                    ..started::<AlbumsListColumn>(None)
                };
                let songs = started::<SongsListColumn>(None);
                let parent = rows.columns(700.0, &ticks);
                let name = open_name_starts(&rows, &parent);
                let numbered = rows.child_columns(700.0, &parent, &songs, true);
                assert_eq!(name_starts(&numbered), name);
                assert!(!numbered.cover);
                let covered = rows.child_columns(700.0, &parent, &songs, false);
                let cover = rows.child.cover + SONG_ROW_COLUMN_SPACING;
                assert_eq!(name_starts(&covered), name + cover);
                // Its stars, time and heart are where the parent's are.
                let from_stars = |columns: &LineColumns<LibraryCell>| {
                    let stars = columns
                        .after
                        .iter()
                        .skip_while(|c| c.id != LibraryCell::Stars);
                    stars
                        .map(|column| (column.id, column.width))
                        .collect::<Vec<_>>()
                };
                assert_eq!(from_stars(&parent).len(), 3);
                assert_eq!(from_stars(&parent), from_stars(&numbered));
                assert_eq!(from_stars(&parent), from_stars(&covered));
            }
            // Without the parent's cover the number starts at the row's edge.
            let bare = RowTicks {
                cover: false,
                ..started::<AlbumsListColumn>(None)
            };
            let parent = rows.columns(700.0, &bare);
            let songs = started::<SongsListColumn>(None);
            assert_eq!(rows.child_columns(700.0, &parent, &songs, true).indent, 0.0);
        }
    }

    /// A row of two lines keeps its cover and its name in place when it opens.
    #[test]
    fn opening_a_row_of_two_lines_moves_nothing() {
        for rows in every_list().into_iter().filter(|rows| rows.two_lines) {
            let columns = rows.columns(700.0, &started::<AlbumsListColumn>(None));
            assert_eq!(rows.open.cover, rows.row.cover);
            assert_eq!(open_name_starts(&rows, &columns), name_starts(&columns));
        }
    }

    /// Every sort a view offers shows its value there, in the value's own
    /// column where the view has one and beside the plays' place where not;
    /// only a sort by the name, or by chance, has nothing to show.
    #[test]
    fn a_sort_shows_what_it_sorts_by_in_every_view() {
        fn check<C: ListRowColumn>(view: View) {
            for &sort in crate::views::sort_api::sort_modes_for_view(view) {
                let ticks = RowTicks::of::<C>(&NameSet::default(), Some(sort));
                let nothing = matches!(sort, SortMode::Name | SortMode::Title | SortMode::Random);
                let artist = matches!(sort, SortMode::Artist)
                    || sort == SortMode::AlbumArtist && view == View::Albums;
                assert_eq!(ticks.artist, artist, "{view:?} {sort:?}");
                let shown: Vec<_> = ALL_CELLS.into_iter().filter(|c| ticks.shows(*c)).collect();
                assert_eq!(
                    shown.len(),
                    usize::from(!nothing && !artist),
                    "{view:?} {sort:?}"
                );
                assert_eq!(ticks.sorted.map(|(cell, _)| cell), shown.first().copied());
                let has_one = C::ALL.iter().any(|column| {
                    shown
                        .first()
                        .is_some_and(|cell| column.part() == RowPart::Cell(*cell))
                });
                assert_eq!(
                    has_one,
                    shown
                        .first()
                        .is_some_and(|cell| *cell != LibraryCell::Sorted),
                    "{view:?} {sort:?}"
                );
            }
        }
        check::<SongsListColumn>(View::Songs);
        check::<AlbumsListColumn>(View::Albums);
        check::<ArtistsListColumn>(View::Artists);
        check::<GenresListColumn>(View::Genres);
        check::<PlaylistsListColumn>(View::Playlists);
        // The value of a sort without a column of its own.
        let sorted = |ticks: RowTicks| ticks.sorted.map(|(cell, _)| cell);
        let year = Some(SortMode::ReleaseYear);
        assert_eq!(
            sorted(started::<SongsListColumn>(year)),
            Some(LibraryCell::Sorted)
        );
        assert_eq!(
            sorted(started::<AlbumsListColumn>(year)),
            Some(LibraryCell::Year)
        );
        // Songs under an album's header leave the album to it.
        let by_album =
            started::<SongsListColumn>(Some(SortMode::Album)).without(LibraryCell::Album);
        assert_eq!(sorted(by_album), None);
        assert!(!by_album.shows(LibraryCell::Album));
    }

    /// The value the list is sorted by is the last to leave.
    #[test]
    fn the_sorted_value_outlasts_the_ticked_columns() {
        for rows in every_list() {
            for sort in [
                SortMode::MostPlayed,
                SortMode::ReleaseYear,
                SortMode::RecentlyAdded,
            ] {
                let ticks = started::<AlbumsListColumn>(Some(sort));
                let sorted = ticks.sorted.map(|(cell, _)| cell);
                let narrowest = (200..3000).map(|width| rows.columns(width as f32, &ticks));
                let last = narrowest
                    .map(|columns| ids(&columns))
                    .find(|cells| cells.len() > 2)
                    .and_then(|cells| cells.first().copied());
                assert_eq!(last, sorted, "{sort:?}");
            }
        }
    }

    /// A playlist's time and its songs' share one column, which has room for
    /// either way of writing it.
    #[test]
    fn a_time_column_fits_clocks_and_words() {
        let metrics = list_metrics(1.0, ListRowHeight::OneLine, ListSpacing::Tight);
        let chrome = RowChrome::new(&SlotListConfig::default(), metrics.letters);
        for spoken in [59, 3_599, 7_300, 86_399, 2_980_000] {
            let longest = Longest {
                spoken: Some(spoken),
                ..LONGEST
            };
            let rows = LibraryRows::new(&metrics, &chrome, &longest);
            for seconds in (0..=spoken).step_by((spoken as usize / 97).max(1)) {
                let needs = rows.row.figures(&spoken_time(seconds));
                assert!(needs <= rows.figures.time, "{seconds} of {spoken}");
            }
            assert!(rows.figures.time >= rows.row.figures(&clock_time(LONGEST.clock)));
        }
        assert_eq!(clock_time(3_426), "57:06");
        assert_eq!(clock_time(3_852), "1:04:12");
        assert_eq!(spoken_time(2_980_000), "34d 11h");
    }

    /// Nothing before a name but what its columns say: the lead a child has.
    #[test]
    fn a_childs_index_is_its_views() {
        let rows = every_list()[0];
        let with = RowTicks {
            index: true,
            ..started::<AlbumsListColumn>(None)
        };
        let songs = RowTicks {
            index: true,
            ..started::<SongsListColumn>(None)
        };
        let parent = rows.columns(700.0, &with);
        assert!(
            rows.child_columns(700.0, &parent, &songs, true)
                .index
                .is_some()
        );
        let parent = rows.columns(700.0, &with.without_index());
        assert!(
            rows.child_columns(700.0, &parent, &songs, true)
                .index
                .is_none()
        );
    }

    impl RowTicks {
        fn without_index(self) -> Self {
            Self {
                index: false,
                ..self
            }
        }
    }
}
