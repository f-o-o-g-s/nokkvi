//! What a song and an album say in the columns of a library list
//! ([`super::library_row`]), wherever they stand: in Songs, in Albums, and
//! under an open album, playlist, artist or genre, whose rows are whole here
//! ([`list_child_song_row`], [`list_child_album_row`]).

use iced::{Element, widget::image::Handle};
use nokkvi_data::{
    backend::{
        albums::AlbumUIViewData,
        songs::{SongUIViewData, SongsService},
    },
    types::sort_mode::SortMode,
    utils::noun::Noun,
};

use super::{
    library_row::{
        LibraryCell, LibraryRow, LibraryRows, RowForm, RowNames, RowTicks, clock_time, sorted_value,
    },
    line_columns::LineColumns,
    one_line_row::{LineCell, NameLink, RowCover, RowLead},
};
use crate::widgets::slot_list::{SlotListRowContext, TitleTag};

/// A playlist's or a genre's picture: its four covers once they are all here,
/// `one` until then and for one album or none.
pub(crate) fn tiled_cover<'a>(
    tiles: Option<Vec<&'a Handle>>,
    one: Option<&'a Handle>,
) -> RowCover<'a> {
    tiles.map_or(RowCover::One(one, None), RowCover::Tiles)
}

/// What a song's row says in each column, in Songs and under an open parent.
pub(crate) struct SongCells<'s, M, F> {
    pub song: &'s SongUIViewData,
    /// What the list is sorted by, for a value without a column.
    pub sort: Option<SortMode>,
    /// The pages of its album and its genre.
    pub album: Option<M>,
    pub genre: Option<M>,
    /// The message a click on a star sends.
    pub rate: F,
    pub love: M,
}

impl<M: Clone, F> SongCells<'_, M, F> {
    pub(crate) fn say<'a>(&self, cell: LibraryCell) -> Option<LineCell<'a, M>>
    where
        F: Fn(usize) -> M + Clone + 'a,
    {
        let song = self.song;
        Some(match cell {
            LibraryCell::Album => {
                LineCell::Name(NameLink::to(song.album.clone(), self.album.clone()))
            }
            LibraryCell::Genre => {
                let genre = song.genre.clone().filter(|genre| !genre.is_empty());
                let name = genre.unwrap_or_else(|| "Unknown".to_string());
                LineCell::Name(NameLink::to(name, self.genre.clone()))
            }
            LibraryCell::Sorted => {
                let sort = self.sort?;
                let key = super::sort_api::sort_mode_to_api_string(crate::View::Songs, sort);
                let value = SongsService::get_extra_column_data(song, key);
                sorted_value(sort, value, None)
            }
            LibraryCell::Year => {
                LineCell::Figures(song.year.map(|year| year.to_string()).unwrap_or_default())
            }
            LibraryCell::Plays => LineCell::Figures(Noun::PLAY.count(song.play_count.unwrap_or(0))),
            LibraryCell::Stars => LineCell::Stars {
                rating: song.rating.unwrap_or(0).min(5) as usize,
                rate: Box::new(self.rate.clone()),
            },
            LibraryCell::Time => LineCell::Figures(clock_time(song.duration)),
            LibraryCell::Heart => LineCell::Heart {
                loved: song.is_starred,
                toggle: self.love.clone(),
            },
            // No song has them.
            LibraryCell::Updated | LibraryCell::AlbumCount | LibraryCell::SongCount => return None,
        })
    }
}

/// What an album's row says in each column, in Albums and under an open parent.
pub(crate) struct AlbumCells<'s, M, F> {
    pub album: &'s AlbumUIViewData,
    /// What the list is sorted by, for a value without a column.
    pub sort: Option<SortMode>,
    /// What a click on its song count does.
    pub songs: Option<M>,
    /// The page of its genre.
    pub genre: Option<M>,
    /// The message a click on a star sends.
    pub rate: F,
    pub love: M,
}

impl<M: Clone, F> AlbumCells<'_, M, F> {
    pub(crate) fn say<'a>(&self, cell: LibraryCell) -> Option<LineCell<'a, M>>
    where
        F: Fn(usize) -> M + Clone + 'a,
    {
        let album = self.album;
        Some(match cell {
            LibraryCell::Year => {
                LineCell::Figures(album.year.map(|year| year.to_string()).unwrap_or_default())
            }
            LibraryCell::SongCount => LineCell::Count(NameLink::to(
                Noun::SONG.count(album.song_count),
                self.songs.clone(),
            )),
            LibraryCell::Sorted => {
                let sort = self.sort?;
                let value = super::albums::get_extra_column_value(album, sort);
                sorted_value(sort, value, self.genre.clone())
            }
            LibraryCell::Plays => {
                LineCell::Figures(Noun::PLAY.count(album.play_count.unwrap_or(0)))
            }
            LibraryCell::Stars => LineCell::Stars {
                rating: album.rating.unwrap_or(0).min(5) as usize,
                rate: Box::new(self.rate.clone()),
            },
            LibraryCell::Time => {
                let seconds = album.duration.map(|seconds| clock_time(seconds as u32));
                LineCell::Figures(seconds.unwrap_or_default())
            }
            LibraryCell::Heart => LineCell::Heart {
                loved: album.is_starred,
                toggle: self.love.clone(),
            },
            // The artist and the genre stand elsewhere in its row.
            LibraryCell::Album
            | LibraryCell::Genre
            | LibraryCell::Updated
            | LibraryCell::AlbumCount => return None,
        })
    }
}

/// A song under an open album or playlist, in a list ([`list_child_song_row`]).
pub(crate) struct ListChildSong<'a, 's, M, F> {
    /// What the Index column says.
    pub index: String,
    /// Its track number under an album, its cover under a playlist.
    pub lead: RowLead<'a>,
    /// The artist an open album names already: a song says its own only where
    /// it differs. `None` under a playlist.
    pub album_artist: Option<&'s str>,
    /// What a click on its title and on its artist does.
    pub on_title_click: Option<M>,
    pub on_artist_click: Option<M>,
    pub cells: SongCells<'s, M, F>,
}

/// A song's row under its open parent, in a list: one line, pushed in and
/// tinted, with the columns Songs' own list has (`ticks`). The content of its
/// button, as [`LibraryRows::row`] gives it.
pub(crate) fn list_child_song_row<'a, M: Clone + 'static, F: Fn(usize) -> M + Clone + 'a>(
    rows: &LibraryRows,
    columns: &LineColumns<LibraryCell>,
    ticks: &RowTicks,
    child: ListChildSong<'a, '_, M, F>,
    ctx: &SlotListRowContext,
) -> Element<'a, M> {
    let song = child.cells.song;
    let artist = (ticks.artist && child.album_artist != Some(song.artist.as_str()))
        .then(|| NameLink::to(song.artist.clone(), child.on_artist_click));
    let row = LibraryRow {
        form: RowForm::Child,
        index: child.index,
        lead: child.lead,
        names: RowNames::by(
            NameLink::to(song.title.clone(), child.on_title_click),
            artist,
        ),
        note: None,
    };
    rows.row(row, columns, |cell| child.cells.say(cell), ctx)
}

/// What stands after an album's name under its open parent.
pub(crate) enum BesideAlbum<M> {
    /// Its year: the parent is its artist.
    Year,
    /// Its artist, and what a click there does: under a genre, while Albums'
    /// list has the Artist column.
    Artist(Option<M>),
    /// Its artist whatever the columns: the open one only appears on it, and
    /// nothing else says whose it is.
    Guest(Option<M>),
}

/// An album under an open artist or genre, in a list ([`list_child_album_row`]).
pub(crate) struct ListChildAlbum<'a, 's, M, F> {
    /// What the Index column says.
    pub index: String,
    pub cover: Option<&'a Handle>,
    pub beside: BesideAlbum<M>,
    /// What a click on its name does.
    pub on_name_click: Option<M>,
    /// Small tags after the name: what a section's line doesn't say.
    pub tags: Vec<TitleTag>,
    pub cells: AlbumCells<'s, M, F>,
}

/// An album's row under its open parent, in a list, with the columns Albums'
/// own list has (`ticks`); otherwise as [`list_child_song_row`].
pub(crate) fn list_child_album_row<'a, M: Clone + 'static, F: Fn(usize) -> M + Clone + 'a>(
    rows: &LibraryRows,
    columns: &LineColumns<LibraryCell>,
    ticks: &RowTicks,
    child: ListChildAlbum<'a, '_, M, F>,
    ctx: &SlotListRowContext,
) -> Element<'a, M> {
    let album = child.cells.album;
    let guest = matches!(child.beside, BesideAlbum::Guest(_));
    let by_artist = guest || matches!(child.beside, BesideAlbum::Artist(_));
    let beside = match child.beside {
        BesideAlbum::Artist(page) => ticks
            .artist
            .then(|| NameLink::to(album.artist.clone(), page)),
        BesideAlbum::Guest(page) => Some(NameLink::to(album.artist.clone(), page)),
        // Once in a row is enough.
        BesideAlbum::Year if columns.shows(LibraryCell::Year) => None,
        BesideAlbum::Year => album.year.map(|year| NameLink::plain(year.to_string())),
    };
    let mut names = RowNames::new(
        NameLink::to(album.name.clone(), child.on_name_click),
        beside,
    );
    names.tags = child.tags;
    names.second_first = guest;
    names.by_artist = by_artist;
    let row = LibraryRow {
        form: RowForm::Child,
        index: child.index,
        lead: RowLead::Cover(RowCover::One(child.cover, album.image.loading_fill())),
        names,
        note: None,
    };
    rows.row(row, columns, |cell| child.cells.say(cell), ctx)
}

#[cfg(test)]
mod tests {
    use iced::Rectangle;
    use nokkvi_data::types::{
        list_columns::{AlbumsListColumn, LibraryListColumn, SongsListColumn},
        player_settings::{ListRowHeight, ListSpacing},
    };

    use super::*;
    use crate::{
        test_helpers::{make_album, make_song, software_renderer},
        views::{
            header_row::shown::texts,
            library_row::{ListRowColumn, Longest},
            one_line_row::RowSizes,
        },
        widgets::{
            SlotListView,
            list_view::list_metrics,
            slot_list::{RowChrome, SlotListConfig, SlotListRowMetrics},
        },
    };

    fn started<C: ListRowColumn>() -> RowTicks {
        RowTicks::of::<C>(&<C as LibraryListColumn>::starting(), None)
    }

    struct List {
        rows: LibraryRows,
        height: f32,
        header: f32,
        child: f32,
        ctx: SlotListRowContext,
    }

    fn list(height: ListRowHeight) -> List {
        let metrics = list_metrics(1.0, height, ListSpacing::Tight);
        let config = SlotListConfig::default();
        let chrome = RowChrome::new(&config, metrics.letters);
        let longest = Longest {
            rows: 40,
            clock: 3_426,
            songs: 14,
            ..Longest::default()
        };
        List {
            rows: LibraryRows::new(&metrics, &chrome, &longest),
            height: metrics.song,
            header: metrics.header,
            child: metrics.grouped_song,
            ctx: chrome.context(&SlotListView::new(), &config, 3, |_| false),
        }
    }

    fn thief() -> AlbumUIViewData {
        AlbumUIViewData {
            year: Some(2003),
            song_count: 14,
            duration: Some(3_426.0),
            rating: Some(5),
            ..make_album("t", "Hail To The Thief", "Radiohead")
        }
    }

    fn album_cells(album: &AlbumUIViewData) -> AlbumCells<'_, (), fn(usize)> {
        AlbumCells {
            album,
            sort: None,
            songs: None,
            genre: None,
            rate: |_| (),
            love: (),
        }
    }

    /// The album's own row, closed or open.
    fn album_row<'a>(
        list: &List,
        form: RowForm,
        album: &AlbumUIViewData,
        width: f32,
    ) -> Element<'a, ()> {
        let row = LibraryRow {
            form,
            index: "4".to_string(),
            lead: RowLead::Cover(RowCover::One(None, None)),
            names: RowNames::by(
                NameLink::plain(album.name.clone()),
                Some(NameLink::plain(album.artist.clone())),
            ),
            note: (form == RowForm::Open).then(|| NameLink::plain("2003 · 14 songs".to_string())),
        };
        let columns = list.rows.columns(width, &started::<AlbumsListColumn>());
        let cells = album_cells(album);
        (list.rows).row(row, &columns, |cell| cells.say(cell), &list.ctx)
    }

    fn at<'t>(shown: &'t [(String, Rectangle)], text: &str) -> Option<&'t Rectangle> {
        let found = shown.iter().find(|(said, _)| said == text);
        found.map(|(_, bounds)| bounds)
    }

    /// An album with a very long name still says who it is by, cut to the least
    /// an artist has, down to the row where the name has no room to give.
    #[tokio::test]
    async fn a_long_name_ends_early_for_its_artist() {
        let renderer = software_renderer().await;
        let _sizes = crate::theme::THEME_MODE_LOCK.lock();
        let list = list(ListRowHeight::OneLine);
        let letters = list_metrics(1.0, ListRowHeight::OneLine, ListSpacing::Tight).letters;
        let sizes = SlotListRowMetrics::from_row(letters);
        let shares = RowSizes::shares(sizes.title_size_lg, sizes.subtitle_size);
        let name = "Get at the Wave ".repeat(12);
        let mut album = thief();
        album.name.clone_from(&name);
        // Longer than its least room in any font.
        album.artist = "Radiohead and a great many of their friends".to_string();
        for width in (260..1200).step_by(20) {
            let width = width as f32;
            let columns = list.rows.columns(width, &started::<AlbumsListColumn>());
            let row = album_row(&list, RowForm::Closed, &album, width);
            let shown = texts(row, width, list.height, &renderer);
            let artist = at(&shown, &album.artist).map(|bounds| bounds.width);
            // The gap between them is three quarters of a title's letter.
            let gap = (sizes.title_size_lg * 0.75).round();
            let both = shares.second + shares.name.unwrap_or_default() + gap;
            assert_eq!(
                artist.is_some(),
                columns.title_room(width) >= both,
                "{width}"
            );
            assert!(
                artist.is_none_or(|artist| artist > 40.0),
                "{width}: {artist:?}"
            );
        }
    }

    /// Opening a row leaves its time where it was, in either row height, and
    /// what it says further is the first to leave a narrow one.
    #[tokio::test]
    async fn an_open_row_keeps_its_columns_and_drops_its_note_first() {
        let renderer = software_renderer().await;
        let _sizes = crate::theme::THEME_MODE_LOCK.lock();
        let album = thief();
        for height in [ListRowHeight::OneLine, ListRowHeight::TwoLines] {
            let list = list(height);
            let open_height = match height {
                ListRowHeight::OneLine => list.header,
                ListRowHeight::TwoLines => list.height,
            };
            let shown = |form: RowForm, tall: f32, width: f32| {
                texts(
                    album_row(&list, form, &album, width),
                    width,
                    tall,
                    &renderer,
                )
            };
            let mut dropped = Vec::new();
            for width in (260..900).rev().step_by(4) {
                let width = width as f32;
                let closed = shown(RowForm::Closed, list.height, width);
                let open = shown(RowForm::Open, open_height, width);
                let time = |shown: &[(String, Rectangle)]| {
                    let bounds = at(shown, "57:06").expect("the time stays");
                    (bounds.x, bounds.width)
                };
                assert_eq!(time(&closed), time(&open), "{height:?} {width}");
                assert!(at(&open, "Hail To The Thief").is_some());
                assert!(at(&open, "Radiohead").is_some());
                dropped.push(at(&open, "2003 · 14 songs").is_some());
            }
            dropped.dedup();
            assert_eq!(dropped, [true, false], "{height:?}");
        }
    }

    /// A song under its album says its number, its own artist only where it
    /// differs, and its time where the album's is; its name starts where the
    /// album's does.
    #[tokio::test]
    async fn a_song_lines_up_under_its_open_album() {
        let renderer = software_renderer().await;
        let _sizes = crate::theme::THEME_MODE_LOCK.lock();
        let (album, list) = (thief(), list(ListRowHeight::OneLine));
        let ticks = started::<SongsListColumn>();
        let width = 640.0;
        let parent = list.rows.columns(width, &started::<AlbumsListColumn>());
        let columns = list.rows.child_columns(width, &parent, &ticks, true);
        let says = |artist: &str| {
            let song = SongUIViewData {
                duration: 199,
                track: Some(1),
                ..make_song("s", "2 + 2 = 5", artist)
            };
            let child = ListChildSong {
                index: String::new(),
                lead: RowLead::Number(Some("1".to_string())),
                album_artist: Some("Radiohead"),
                on_title_click: None,
                on_artist_click: None,
                cells: SongCells {
                    song: &song,
                    sort: None,
                    album: None,
                    genre: None,
                    rate: |_| (),
                    love: (),
                },
            };
            let row = list_child_song_row(&list.rows, &columns, &ticks, child, &list.ctx);
            texts(row, width, list.child, &renderer)
        };
        let open = texts(
            album_row(&list, RowForm::Open, &album, width),
            width,
            list.header,
            &renderer,
        );
        let song = says("Radiohead");
        let left =
            |shown: &[(String, Rectangle)], text: &str| at(shown, text).map(|bounds| bounds.x);
        let right = |shown: &[(String, Rectangle)], text: &str| {
            at(shown, text).map(|bounds| bounds.x + bounds.width)
        };
        assert_eq!(left(&song, "2 + 2 = 5"), left(&open, "Hail To The Thief"));
        assert_eq!(right(&song, "3:19"), right(&open, "57:06"));
        assert!(at(&song, "1").is_some() && at(&song, "Radiohead").is_none());
        assert!(at(&says("Thom Yorke"), "Thom Yorke").is_some());
    }

    /// Under its artist an album says its year beside its name, once.
    #[tokio::test]
    async fn an_album_says_its_year_under_its_artist() {
        let renderer = software_renderer().await;
        let _sizes = crate::theme::THEME_MODE_LOCK.lock();
        let (album, list) = (thief(), list(ListRowHeight::OneLine));
        let width = 640.0;
        let says = |year_column: bool, beside: BesideAlbum<()>| {
            let mut set = AlbumsListColumn::starting();
            set.set(AlbumsListColumn::Year, year_column);
            let ticks = RowTicks::of::<AlbumsListColumn>(&set, None);
            let parent = list.rows.columns(width, &RowTicks::default());
            let columns = list.rows.child_columns(width, &parent, &ticks, false);
            let child = ListChildAlbum {
                index: String::new(),
                cover: None,
                beside,
                on_name_click: None,
                tags: Vec::new(),
                cells: album_cells(&album),
            };
            let row = list_child_album_row(&list.rows, &columns, &ticks, child, &list.ctx);
            let shown = texts(row, width, list.child, &renderer);
            let years = shown.iter().filter(|(text, _)| text == "2003").count();
            (years, at(&shown, "Radiohead").is_some())
        };
        assert_eq!(says(false, BesideAlbum::Year), (1, false));
        assert_eq!(says(true, BesideAlbum::Year), (1, false));
        assert_eq!(says(false, BesideAlbum::Artist(None)), (0, true));
    }

    /// In a row that gets narrower a tag leaves before the artist of an album
    /// on Appears On, whom nothing else names, and after the year of an
    /// artist's own.
    #[tokio::test]
    async fn a_tag_leaves_before_the_artist_of_a_guest_album() {
        let renderer = software_renderer().await;
        let _sizes = crate::theme::THEME_MODE_LOCK.lock();
        let (album, list) = (thief(), list(ListRowHeight::OneLine));
        let ticks = started::<AlbumsListColumn>();
        let left_first = |beside: fn() -> BesideAlbum<()>, said: &str| {
            let mut left = Vec::new();
            for width in (220..900).rev().step_by(4) {
                let width = width as f32;
                let parent = list.rows.columns(width, &RowTicks::default());
                let columns = list.rows.child_columns(width, &parent, &ticks, false);
                let tag = |text: &str| TitleTag {
                    text: text.to_string(),
                    accent: false,
                };
                let child = ListChildAlbum {
                    index: String::new(),
                    cover: None,
                    beside: beside(),
                    on_name_click: None,
                    tags: vec![tag("Compilation"), tag("DJ Mix")],
                    cells: album_cells(&album),
                };
                let row = list_child_album_row(&list.rows, &columns, &ticks, child, &list.ctx);
                let shown = texts(row, width, list.child, &renderer);
                assert!(at(&shown, "Hail To The Thief").is_some(), "{width}");
                for text in ["DJ Mix", "Compilation", said] {
                    if at(&shown, text).is_none() && !left.contains(&text.to_string()) {
                        left.push(text.to_string());
                    }
                }
            }
            left
        };
        let guest = left_first(|| BesideAlbum::Guest(None), "Radiohead");
        assert_eq!(guest, ["DJ Mix", "Compilation", "Radiohead"]);
        let own = left_first(|| BesideAlbum::Year, "2003");
        assert_eq!(own[0], "2003");
    }
}
