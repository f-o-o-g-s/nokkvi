//! Albums as a list: an album's row, closed and open, and its songs' under it.

use iced::Element;
use nokkvi_data::{
    backend::{albums::AlbumUIViewData, songs::SongUIViewData},
    utils::noun::Noun,
};

use super::{
    super::{
        RowCovers,
        expansion::SlotListEntry,
        library_cells::{AlbumCells, ListChildSong, SongCells, list_child_song_row},
        library_list::{ChildRows, LibraryListView, ListLines},
        library_row::{LibraryCell, LibraryRow, Longest, RowForm, RowNames, RowTicks},
        one_line_row::{NameLink, RowCover, RowLead},
    },
    AlbumsMessage, AlbumsPage, AlbumsViewData,
};
use crate::{
    View,
    widgets::{
        context_menu::{LibraryContextEntry, RowHolds, with_unfold, wrap_library_row},
        list_layout::ListViewport,
        slot_list::{SlotListConfig, SlotListRowContext},
    },
};

impl AlbumsPage {
    /// The menu of an album's row in the list: the slots', and what shows or
    /// hides its songs.
    pub(crate) fn list_menu(open: bool) -> Vec<LibraryContextEntry> {
        with_unfold(&Self::parent_menu(), RowHolds::Songs, open)
    }

    /// The view's rows as a list with the columns `ticks`.
    pub(super) fn list<'a>(
        &'a self,
        data: &AlbumsViewData<'a>,
        viewport: &'a ListViewport,
        config: SlotListConfig,
        ticks: RowTicks,
    ) -> Element<'a, AlbumsMessage> {
        let albums = data.albums;
        let covers = RowCovers {
            minis: data.album_art,
            placeholders: data.placeholders,
        };
        let open_menu = data.open_menu;
        let open_album = (self.expansion.expanded_id.as_deref())
            .and_then(|id| albums.iter().find(|album| album.id == id));
        let layout = viewport.layout();
        let list = LibraryListView {
            slot_list: &self.common.slot_list,
            viewport,
            config,
            longest: Longest::of(layout, albums.len() + layout.missing()),
            ticks,
            // The open row has the album.
            child: ChildRows::Numbered(data.song_columns.without(LibraryCell::Album)),
            stable_viewport: data.stable_viewport,
            on_list: AlbumsMessage::SlotList,
        };
        list.view(
            self.expansion.build_flattened_list(albums, |a| &a.id),
            move |entry, lines, ctx| match entry {
                SlotListEntry::Parent(album) => {
                    let number = layout.own_row(ctx.item_index) + 1;
                    self.list_album_row(album, number, covers, lines, ctx)
                }
                SlotListEntry::Child(song, _) => list_song_row(song, open_album, lines, ctx),
            },
            move |entry, button, ctx| {
                let menu = match entry {
                    SlotListEntry::Parent(album) => {
                        Self::list_menu(self.expansion.is_expanded_parent(&album.id))
                    }
                    SlotListEntry::Child(..) => Self::child_menu(),
                };
                wrap_library_row(
                    View::Albums,
                    ctx.item_index,
                    button,
                    menu,
                    open_menu,
                    AlbumsMessage::ContextMenuAction,
                    AlbumsMessage::SetOpenMenu,
                )
            },
        )
    }

    /// An album's row, the `number`th of the view.
    fn list_album_row<'a>(
        &self,
        album: &AlbumUIViewData,
        number: usize,
        covers: RowCovers<'a>,
        lines: &ListLines,
        ctx: &SlotListRowContext,
    ) -> Element<'a, AlbumsMessage> {
        let item = ctx.item_index;
        let open = self.expansion.is_expanded_parent(&album.id);
        let cells = AlbumCells {
            album,
            sort: Some(self.common.current_sort_mode),
            songs: Some(AlbumsMessage::FocusAndExpand(item)),
            genre: album
                .genre
                .clone()
                .map(AlbumsMessage::NavigateAndExpandGenre),
            rate: move |star| AlbumsMessage::ClickSetRating(item, star),
            love: AlbumsMessage::ClickToggleStar(item),
        };
        let artist = lines.ticks.artist.then(|| {
            NameLink::to(
                album.artist.clone(),
                Some(AlbumsMessage::NavigateAndExpandArtist(
                    album.artist_id.clone(),
                )),
            )
        });
        let row = LibraryRow {
            form: if open { RowForm::Open } else { RowForm::Closed },
            index: number.to_string(),
            lead: RowLead::Cover(RowCover::One(
                covers.get(&album.id),
                album.image.loading_fill(),
            )),
            names: RowNames::new(
                NameLink::to(
                    album.name.clone(),
                    Some(AlbumsMessage::ContextMenuAction(
                        item,
                        LibraryContextEntry::GetInfo,
                    )),
                ),
                artist,
            ),
            note: open
                .then(|| open_note(album, |cell| lines.columns.shows(cell)))
                .flatten()
                .map(|note| NameLink::to(note, Some(AlbumsMessage::FocusAndExpand(item)))),
        };
        (lines.rows).row(row, &lines.columns, |cell| cells.say(cell), ctx)
    }
}

/// What an open album says further, "2003 · 14 songs", less what a column of
/// its row says already.
fn open_note(album: &AlbumUIViewData, shows: impl Fn(LibraryCell) -> bool) -> Option<String> {
    let year = album.year.filter(|_| !shows(LibraryCell::Year));
    let songs = !shows(LibraryCell::SongCount);
    let facts: Vec<String> = [
        year.map(|year| year.to_string()),
        songs.then(|| Noun::SONG.count(album.song_count)),
    ]
    .into_iter()
    .flatten()
    .collect();
    (!facts.is_empty()).then(|| facts.join(" · "))
}

/// A song under its open album.
fn list_song_row<'a>(
    song: &SongUIViewData,
    album: Option<&AlbumUIViewData>,
    lines: &ListLines,
    ctx: &SlotListRowContext,
) -> Element<'a, AlbumsMessage> {
    let item = ctx.item_index;
    let child = ListChildSong {
        // Its track number stands there already.
        index: String::new(),
        // Without one it keeps the room, and its title under the album's name.
        lead: RowLead::Number(Some(
            song.track
                .map(|track| track.to_string())
                .unwrap_or_default(),
        )),
        album_artist: album.map(|album| album.artist.as_str()),
        on_title_click: None,
        on_artist_click: (song.artist_id.clone()).map(AlbumsMessage::NavigateAndExpandArtist),
        cells: SongCells {
            song,
            sort: None,
            album: None,
            genre: (song.genre.clone()).map(AlbumsMessage::NavigateAndExpandGenre),
            rate: move |star| AlbumsMessage::ClickSetRating(item, star),
            love: AlbumsMessage::ClickToggleStar(item),
        },
    };
    list_child_song_row(
        &lines.rows,
        &lines.child_columns,
        lines.child.ticks(),
        child,
        ctx,
    )
}
