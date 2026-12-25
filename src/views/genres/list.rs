//! Genres as a list: a genre's row, closed and open, and its albums' under it.

use iced::Element;
use nokkvi_data::{
    backend::{albums::AlbumUIViewData, genres::GenreUIViewData},
    utils::noun::Noun,
};

use super::{
    super::{
        RowCovers,
        expansion::SlotListEntry,
        library_cells::{
            AlbumCells, BesideAlbum, ListChildAlbum, list_child_album_row, tiled_cover,
        },
        library_list::{ChildRows, LibraryListView, ListLines},
        library_row::{FactsUnder, LibraryCell, LibraryRow, Longest, RowForm, RowNames, RowTicks},
        one_line_row::{LineCell, NameLink, RowCover, RowLead},
    },
    GenresMessage, GenresPage, GenresViewData,
};
use crate::{
    View,
    services::collage_artwork::resolve_quad_handles,
    widgets::{
        context_menu::{LibraryContextEntry, RowHolds, with_unfold, wrap_library_row},
        list_layout::ListViewport,
        slot_list::{SlotListConfig, SlotListRowContext},
    },
};

impl GenresPage {
    /// The menu of a genre's row in the list: the slots', and what shows or
    /// hides its albums.
    pub(crate) fn list_menu(open: bool) -> Vec<LibraryContextEntry> {
        with_unfold(&Self::parent_menu(), RowHolds::Albums, open)
    }

    /// The view's rows as a list with the columns `ticks`.
    pub(super) fn list<'a>(
        &'a self,
        data: &GenresViewData<'a>,
        viewport: &'a ListViewport,
        config: SlotListConfig,
        mut ticks: RowTicks,
    ) -> Element<'a, GenresMessage> {
        let genres = data.genres;
        let (minis, open_menu) = (data.genre_artwork, data.open_menu);
        let covers = RowCovers {
            minis: data.album_art,
            placeholders: data.placeholders,
        };
        let layout = viewport.layout();
        let facts = [LibraryCell::AlbumCount, LibraryCell::SongCount];
        let under = ticks.facts_under_names(&facts, &layout.metrics());
        // A genre's albums count from one too, and can be more than the genres.
        // Room for the most, so opening one moves nothing.
        let counted = genres.len().max(layout.most_albums() as usize);
        let list = LibraryListView {
            slot_list: &self.common.slot_list,
            viewport,
            config,
            longest: Longest::of(layout, counted),
            ticks,
            child: ChildRows::Covered(data.album_columns),
            stable_viewport: data.stable_viewport,
            on_list: GenresMessage::SlotList,
        };
        list.view(
            self.expansion.build_flattened_list(genres, |g| &g.id),
            move |entry, lines, ctx| match entry {
                SlotListEntry::Parent(genre) => {
                    let tiles = resolve_quad_handles(&genre.artwork_album_ids, covers.minis);
                    let cover = tiled_cover(tiles, minis.get(&genre.id));
                    let number = layout.own_row(ctx.item_index) + 1;
                    self.list_genre_row(genre, number, cover, under, lines, ctx)
                }
                SlotListEntry::Child(album, _) => {
                    let before =
                        self.expansion
                            .count_children_before(ctx.item_index, genres, |g| &g.id);
                    list_album_row(album, before + 1, covers, lines, ctx)
                }
            },
            move |entry, button, ctx| {
                let menu = match entry {
                    SlotListEntry::Parent(genre) => {
                        Self::list_menu(self.expansion.is_expanded_parent(&genre.id))
                    }
                    SlotListEntry::Child(..) => Self::child_menu(),
                };
                wrap_library_row(
                    View::Genres,
                    ctx.item_index,
                    button,
                    menu,
                    open_menu,
                    GenresMessage::ContextMenuAction,
                    GenresMessage::SetOpenMenu,
                )
            },
        )
    }

    /// A genre's row, the `number`th of the view. Its counts are its second
    /// line, open or in Two Lines, and a click on them opens and closes it.
    fn list_genre_row<'a>(
        &self,
        genre: &GenreUIViewData,
        number: usize,
        cover: RowCover<'a>,
        under: FactsUnder,
        lines: &ListLines,
        ctx: &SlotListRowContext,
    ) -> Element<'a, GenresMessage> {
        let open = self.expansion.is_expanded_parent(&genre.id);
        let albums = Noun::ALBUM.count(genre.album_count);
        let songs = Noun::SONG.count(genre.song_count);
        let unfold = GenresMessage::FocusAndExpand(ctx.item_index);
        let counts = [
            (LibraryCell::AlbumCount, albums.as_str()),
            (LibraryCell::SongCount, songs.as_str()),
        ];
        let counts = (under.line(open, counts)).map(|it| NameLink::to(it, Some(unfold.clone())));
        let row = LibraryRow {
            form: if open { RowForm::Open } else { RowForm::Closed },
            index: number.to_string(),
            lead: RowLead::Cover(cover),
            names: RowNames::new(NameLink::plain(genre.name.clone()), counts),
            note: None,
        };
        let cell = |cell| {
            Some(match cell {
                LibraryCell::AlbumCount if !open => {
                    LineCell::Count(NameLink::to(albums.clone(), Some(unfold.clone())))
                }
                LibraryCell::SongCount if !open => {
                    let page = GenresMessage::NavigateAndFilter(View::Songs, genre.songs_filter());
                    LineCell::Count(NameLink::to(songs.clone(), Some(page)))
                }
                // The counts of an open row stand under its name, and no genre
                // has the rest.
                LibraryCell::AlbumCount
                | LibraryCell::SongCount
                | LibraryCell::Year
                | LibraryCell::Album
                | LibraryCell::Genre
                | LibraryCell::Updated
                | LibraryCell::Sorted
                | LibraryCell::Plays
                | LibraryCell::Stars
                | LibraryCell::Time
                | LibraryCell::Heart => return None,
            })
        };
        (lines.rows).row(row, &lines.columns, cell, ctx)
    }
}

/// An album under its open genre, the `number`th there.
fn list_album_row<'a>(
    album: &AlbumUIViewData,
    number: usize,
    covers: RowCovers<'a>,
    lines: &ListLines,
    ctx: &SlotListRowContext,
) -> Element<'a, GenresMessage> {
    let item = ctx.item_index;
    let page = GenresMessage::NavigateAndExpandAlbum(album.id.clone());
    let artist = GenresMessage::NavigateAndExpandArtist(album.artist_id.clone());
    let child = ListChildAlbum {
        index: number.to_string(),
        cover: covers.get(&album.id),
        beside: BesideAlbum::Artist(Some(artist)),
        on_name_click: Some(page.clone()),
        tags: Vec::new(),
        cells: AlbumCells {
            album,
            sort: None,
            songs: Some(page),
            genre: None,
            rate: move |star| GenresMessage::ClickSetRating(item, star),
            love: GenresMessage::ClickToggleStar(item),
        },
    };
    list_child_album_row(
        &lines.rows,
        &lines.child_columns,
        lines.child.ticks(),
        child,
        ctx,
    )
}
