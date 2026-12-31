//! Songs as a list: a song's row, and under the Album and Artist sorts the
//! headers of the albums they stand in.

use std::{collections::HashMap, rc::Rc};

use iced::Element;
use nokkvi_data::backend::songs::SongUIViewData;

use super::{
    super::{
        RowCovers,
        library_cells::SongCells,
        library_list::{ChildRows, LibraryListView, ListLines, RowPress},
        library_row::{LibraryCell, LibraryRow, Longest, RowForm, RowNames, RowTicks},
        one_line_row::{NameLink, RowCover, RowLead},
        song_cover_key,
        song_list_pane::{AlbumHeading, album_header},
    },
    SongsMessage, SongsPage, SongsViewData,
};
use crate::{
    View,
    app_message::ContextMenuId,
    widgets::{
        SlotListPageMessage,
        context_menu::{
            LibraryContextEntry, batch_entries, song_entries_with_folder, wrap_library_row,
            wrap_with_library_menu,
        },
        list_layout::{ListGroup, ListViewport},
        slot_list::{RowChrome, SlotListConfig, SlotListRowContext},
    },
};

/// The headings of the albums on show, by group: their headers and their songs
/// read them.
type Headings = Rc<HashMap<usize, AlbumHeading>>;

impl SongsPage {
    /// The view's rows as a list with the columns `ticks`.
    pub(super) fn list<'a>(
        &'a self,
        data: &SongsViewData<'a>,
        viewport: &'a ListViewport,
        config: SlotListConfig,
        ticks: RowTicks,
    ) -> Element<'a, SongsMessage> {
        let songs = data.songs;
        let covers = RowCovers {
            minis: data.album_art,
            placeholders: data.placeholders,
        };
        let menus = data.menus;
        let layout = viewport.layout();
        let headings: Headings = Rc::new(AlbumHeading::on_show(viewport, songs));
        let modifiers = config.modifiers;
        let list = LibraryListView {
            slot_list: &self.common.slot_list,
            viewport,
            config,
            longest: Longest::of(layout, layout.item_count()),
            ticks,
            // No row of this view opens.
            child: ChildRows::Covered(ticks),
            stable_viewport: data.stable_viewport,
            on_list: SongsMessage::SlotList,
        };
        let header = {
            let headings = Rc::clone(&headings);
            move |group: usize, album: &ListGroup, chrome: RowChrome| {
                let (Some(heading), Some(first)) =
                    (headings.get(&group), songs.get(album.items.start))
                else {
                    return iced::Widget::boxed(iced::widget::Space::new());
                };
                let cover =
                    (ticks.cover).then(|| song_cover_key(first).and_then(|key| covers.get(key)));
                let ticked = &self.common.slot_list.selected_indices;
                let header = album_header(
                    heading,
                    album,
                    cover,
                    album.items.clone().all(|item| ticked.contains(&item)),
                    header_links(heading, first),
                    SongsMessage::SlotList(SlotListPageMessage::SelectRange(
                        album.items.clone(),
                        modifiers,
                    )),
                    // A search or the end of the loaded rows cuts an album
                    // short, and its count and time with it.
                    false,
                    chrome,
                );
                let items = album.items.clone();
                wrap_with_library_menu(
                    ContextMenuId::SongsAlbum(items.start),
                    header,
                    batch_entries(),
                    menus,
                    move |entry| SongsMessage::AlbumMenuAction(items.clone(), entry),
                    SongsMessage::SetOpenMenu,
                )
            }
        };
        list.view_with(
            songs,
            |_| RowPress::Plays,
            Some(Box::new(header)),
            move |song, lines, ctx| {
                let heading = ctx.group.and_then(|group| headings.get(&group));
                self.list_row(song, heading, covers, lines, ctx)
            },
            move |_, button, ctx| {
                wrap_library_row(
                    View::Songs,
                    ctx.item_index,
                    button,
                    song_entries_with_folder(),
                    menus,
                    SongsMessage::ContextMenuAction,
                    SongsMessage::SetOpenMenu,
                )
            },
            |_| true,
        )
    }

    /// A song's row, under its album's `heading` or on its own.
    fn list_row<'a>(
        &self,
        song: &SongUIViewData,
        heading: Option<&AlbumHeading>,
        covers: RowCovers<'a>,
        lines: &ListLines,
        ctx: &SlotListRowContext,
    ) -> Element<'a, SongsMessage> {
        let item = ctx.item_index;
        let grouped = heading.is_some();
        let genre = song.genre.clone().filter(|genre| !genre.is_empty());
        let cells = SongCells {
            song,
            sort: Some(self.common.current_sort_mode),
            album: (song.album_id.clone()).map(SongsMessage::NavigateAndExpandAlbum),
            genre: genre.map(SongsMessage::NavigateAndExpandGenre),
            rate: move |star| SongsMessage::ClickSetRating(item, star),
            love: SongsMessage::ClickToggleStar(item),
        };
        // The header names the artist its songs share.
        let own_artist = heading.is_none_or(|heading| heading.artist != song.artist);
        let artist = (lines.ticks.artist && own_artist).then(|| {
            NameLink::to(
                song.artist.clone(),
                (song.artist_id.clone()).map(SongsMessage::NavigateAndExpandArtist),
            )
        });
        let lead = match heading {
            Some(heading) => RowLead::Number(heading.numbered.then(|| {
                song.track
                    .map(|track| track.to_string())
                    .unwrap_or_default()
            })),
            None => RowLead::Cover(RowCover::One(
                song_cover_key(song).and_then(|key| covers.get(key)),
                None,
            )),
        };
        let info = SongsMessage::ContextMenuAction(item, LibraryContextEntry::GetInfo);
        let row = LibraryRow {
            form: if grouped {
                RowForm::Grouped
            } else {
                RowForm::Closed
            },
            index: (item + 1).to_string(),
            lead,
            names: RowNames::by(NameLink::to(song.title.clone(), Some(info)), artist),
            note: None,
        };
        let cell = |cell| match cell {
            // The header's to say, and the title takes its room.
            LibraryCell::Album if grouped => None,
            cell => cells.say(cell),
        };
        (lines.rows).row(row, &lines.columns, cell, ctx)
    }
}

/// The pages a header's names open: its album's, and its artist's where that is
/// the songs' own (`artist_id` is the track's).
fn header_links(
    heading: &AlbumHeading,
    first: &SongUIViewData,
) -> Option<(SongsMessage, Option<SongsMessage>)> {
    let album = first.album_id.clone()?;
    let artist = first
        .artist_id
        .clone()
        .filter(|_| heading.artist == first.artist);
    Some((
        SongsMessage::NavigateAndExpandAlbum(album),
        artist.map(SongsMessage::NavigateAndExpandArtist),
    ))
}
