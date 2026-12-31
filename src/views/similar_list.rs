//! The Similar tab as a list: songs in the order the server found them.

use iced::Element;
use nokkvi_data::types::song::Song;

use super::{
    RowCovers,
    library_list::{ChildRows, LibraryListView, ListLines, RowPress},
    library_row::{LibraryCell, LibraryRow, Longest, RowForm, RowNames, RowTicks, clock_time},
    one_line_row::{LineCell, NameLink, RowCover, RowLead},
    similar::{SimilarMessage, SimilarPage, SimilarViewData},
    song_cover_key,
};
use crate::widgets::{
    context_menu::{similar_entries, wrap_similar_row},
    list_layout::ListViewport,
    slot_list::{SlotListConfig, SlotListRowContext},
};

impl SimilarPage {
    /// The tab's rows as a list with the columns `ticks`.
    pub(super) fn list<'a>(
        &'a self,
        data: &SimilarViewData<'a>,
        viewport: &'a ListViewport,
        config: SlotListConfig,
        ticks: RowTicks,
    ) -> Element<'a, SimilarMessage> {
        let covers = RowCovers {
            minis: data.album_art,
            placeholders: data.placeholders,
        };
        let menus = data.menus;
        let layout = viewport.layout();
        let list = LibraryListView {
            slot_list: &self.common.slot_list,
            viewport,
            config,
            longest: Longest::of(layout, layout.item_count()),
            ticks,
            // No row of this view opens.
            child: ChildRows::Covered(ticks),
            stable_viewport: true,
            on_list: SimilarMessage::SlotList,
        };
        list.view_with(
            data.songs,
            |_| RowPress::Marks,
            None,
            move |song, lines, ctx| list_row(song, covers, lines, ctx),
            move |_, button, ctx| {
                wrap_similar_row(
                    ctx.item_index,
                    button,
                    similar_entries(),
                    menus,
                    SimilarMessage::ContextMenuAction,
                    SimilarMessage::SetOpenMenu,
                )
            },
            |_| true,
        )
    }
}

/// A found song's row. Nothing in it is a link, as in the slots.
fn list_row<'a>(
    song: &Song,
    covers: RowCovers<'a>,
    lines: &ListLines,
    ctx: &SlotListRowContext,
) -> Element<'a, SimilarMessage> {
    let artist = lines.ticks.artist;
    let row = LibraryRow {
        form: RowForm::Closed,
        index: (ctx.item_index + 1).to_string(),
        lead: RowLead::Cover(RowCover::One(
            song_cover_key(song).and_then(|key| covers.get(key)),
            None,
        )),
        names: RowNames::by(
            NameLink::plain(song.title.clone()),
            artist.then(|| NameLink::plain(song.artist.clone())),
        ),
        note: None,
    };
    let cell = |cell| match cell {
        LibraryCell::Album => Some(LineCell::Name(NameLink::plain(song.album.clone()))),
        LibraryCell::Time => Some(LineCell::Figures(clock_time(song.duration))),
        LibraryCell::Heart => Some(LineCell::Heart {
            loved: song.starred,
            toggle: SimilarMessage::ClickToggleStar(ctx.item_index),
        }),
        // Not among this list's columns, and it has no sort to bring one in.
        LibraryCell::Year
        | LibraryCell::Genre
        | LibraryCell::Updated
        | LibraryCell::AlbumCount
        | LibraryCell::SongCount
        | LibraryCell::Sorted
        | LibraryCell::Plays
        | LibraryCell::Stars => None,
    };
    (lines.rows).row(row, &lines.columns, cell, ctx)
}
