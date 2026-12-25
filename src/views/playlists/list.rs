//! Playlists as a list: a playlist's row, closed and open, and its songs'
//! under it.

use iced::Element;
use nokkvi_data::{
    backend::{playlists::PlaylistUIViewData, songs::SongUIViewData},
    utils::{formatters::format_date_concise, noun::Noun},
};

use super::{
    super::{
        expansion::SlotListEntry,
        library_cells::{ListChildSong, SongCells, list_child_song_row, tiled_cover},
        library_list::{ChildRows, LibraryListView, ListLines},
        library_row::{
            FactsUnder, LibraryCell, LibraryRow, Longest, RowForm, RowNames, RowTicks, spoken_time,
        },
        one_line_row::{LineCell, NameLink, RowCover, RowLead},
        song_cover_key,
    },
    PlaylistContextEntry, PlaylistsMessage, PlaylistsPage, PlaylistsViewData,
    view::PlaylistRowArtwork,
};
use crate::{
    View,
    services::collage_artwork::resolve_quad_handles,
    widgets::{
        context_menu::{LibraryContextEntry, playlist_child_entries, wrap_library_row},
        list_layout::ListViewport,
        slot_list::{NAME_PARTS, SlotListConfig, SlotListRowContext, SubtitleMark},
    },
};

const SMART_MARK: SubtitleMark = SubtitleMark {
    icon: "assets/icons/sparkles.svg",
    tooltip: "Smart playlist: updates itself from rules",
};

const PRIVATE_MARK: SubtitleMark = SubtitleMark {
    icon: "assets/icons/lock.svg",
    tooltip: "Private playlist",
};

impl PlaylistsPage {
    /// The view's rows as a list with the columns `ticks`.
    pub(super) fn list<'a>(
        &'a self,
        data: &PlaylistsViewData<'a>,
        viewport: &'a ListViewport,
        config: SlotListConfig,
        ticks: RowTicks,
    ) -> Element<'a, PlaylistsMessage> {
        let playlists = data.playlists;
        let artwork = PlaylistRowArtwork::of(data);
        let (open_menu, session_user_id) = (data.open_menu, data.session_user_id);
        // A server that stars and rates no playlist has nothing to show there.
        let mut ticks = if self.annotations {
            ticks
        } else {
            ticks
                .without(LibraryCell::Stars)
                .without(LibraryCell::Heart)
        };
        let songs = &self.expansion.children;
        let layout = viewport.layout();
        let facts = [LibraryCell::SongCount, LibraryCell::Time];
        let under = ticks.facts_under_names(&facts, &layout.metrics());
        // A playlist's songs count from one too, and can be more than the
        // playlists. Room for the longest, so opening one moves nothing.
        let counted = playlists.len().max(layout.most_songs() as usize);
        let longest = Longest {
            clock: songs.iter().map(|song| song.duration).max().unwrap_or(0),
            spoken: playlists.iter().map(|p| p.duration as u32).max(),
            ..Longest::of(layout, counted)
        };
        let list = LibraryListView {
            slot_list: &self.common.slot_list,
            viewport,
            config,
            longest,
            ticks,
            child: ChildRows::Covered(data.song_columns),
            stable_viewport: data.stable_viewport,
            on_list: PlaylistsMessage::SlotList,
        };
        // Its songs offer no Remove from Playlist.
        let open_is_smart = (self.expansion.expanded_id.as_deref())
            .and_then(|id| playlists.iter().find(|playlist| playlist.id == id))
            .is_some_and(|playlist| playlist.is_smart);
        list.view(
            self.expansion.build_flattened_list(playlists, |p| &p.id),
            move |entry, lines, ctx| match entry {
                SlotListEntry::Parent(playlist) => {
                    let number = layout.own_row(ctx.item_index) + 1;
                    self.list_playlist_row(playlist, number, artwork, under, lines, ctx)
                }
                SlotListEntry::Child(song, _) => {
                    let before =
                        self.expansion
                            .count_children_before(ctx.item_index, playlists, |p| &p.id);
                    list_song_row(song, before + 1, artwork, lines, ctx)
                }
            },
            move |entry, button, ctx| match entry {
                SlotListEntry::Parent(playlist) => {
                    let open = self.expansion.is_expanded_parent(&playlist.id);
                    Self::with_playlist_menu(
                        playlist,
                        ctx.item_index,
                        button,
                        open_menu,
                        session_user_id,
                        Some(open),
                    )
                }
                SlotListEntry::Child(..) => wrap_library_row(
                    View::Playlists,
                    ctx.item_index,
                    button,
                    playlist_child_entries(open_is_smart),
                    open_menu,
                    PlaylistsMessage::ContextMenuAction,
                    PlaylistsMessage::SetOpenMenu,
                ),
            },
        )
    }

    /// A playlist's row, the `number`th of the view. Its count and time are its
    /// second line, open or in Two Lines, and a click on them opens and closes
    /// it.
    fn list_playlist_row<'a>(
        &self,
        playlist: &PlaylistUIViewData,
        number: usize,
        artwork: PlaylistRowArtwork<'a>,
        under: FactsUnder,
        lines: &ListLines,
        ctx: &SlotListRowContext,
    ) -> Element<'a, PlaylistsMessage> {
        let item = ctx.item_index;
        let open = self.expansion.is_expanded_parent(&playlist.id);
        let songs = Noun::SONG.count(playlist.song_count);
        let time = spoken_time(playlist.duration as u32);
        let unfold = PlaylistsMessage::FocusAndExpand(item);
        let facts = [
            (LibraryCell::SongCount, songs.as_str()),
            (LibraryCell::Time, time.as_str()),
        ];
        // One link, as in slots: neither has a page of its own.
        let facts = under.said(open, facts).join(NAME_PARTS);
        let facts = (!facts.is_empty()).then(|| NameLink::to(facts, Some(unfold.clone())));
        let mut names = RowNames::new(
            NameLink::to(
                playlist.name.clone(),
                Some(PlaylistsMessage::PlaylistContextAction(
                    item,
                    PlaylistContextEntry::Library(LibraryContextEntry::GetInfo),
                )),
            ),
            facts,
        );
        names.marks = [
            playlist.is_smart.then_some(SMART_MARK),
            (!playlist.public).then_some(PRIVATE_MARK),
        ]
        .into_iter()
        .flatten()
        .collect();
        let row = LibraryRow {
            form: if open { RowForm::Open } else { RowForm::Closed },
            index: number.to_string(),
            lead: RowLead::Cover(playlist_cover(playlist, artwork)),
            names,
            note: None,
        };
        // What an open row says under its name leaves its column empty where
        // another stands before it, so that none moves.
        let empty = |before: &[LibraryCell]| {
            let held = before.iter().any(|cell| lines.columns.shows(*cell));
            held.then(|| LineCell::Figures(String::new()))
        };
        let cell = |cell| {
            Some(match cell {
                LibraryCell::SongCount if open => return empty(&[LibraryCell::Updated]),
                LibraryCell::SongCount => {
                    LineCell::Count(NameLink::to(songs.clone(), Some(unfold.clone())))
                }
                LibraryCell::Time if open => {
                    return empty(&[LibraryCell::Updated, LibraryCell::Stars]);
                }
                LibraryCell::Time => LineCell::Figures(time.clone()),
                LibraryCell::Updated => {
                    LineCell::Figures(format_date_concise(&playlist.updated_at))
                }
                LibraryCell::Stars => LineCell::Stars {
                    rating: playlist.rating.unwrap_or(0).min(5) as usize,
                    rate: Box::new(move |star| PlaylistsMessage::ClickSetRating(item, star)),
                },
                LibraryCell::Heart => LineCell::Heart {
                    loved: playlist.is_starred,
                    toggle: PlaylistsMessage::ClickToggleStar(item),
                },
                // No playlist has them.
                LibraryCell::Year
                | LibraryCell::Album
                | LibraryCell::Genre
                | LibraryCell::AlbumCount
                | LibraryCell::Sorted
                | LibraryCell::Plays => return None,
            })
        };
        (lines.rows).row(row, &lines.columns, cell, ctx)
    }
}

/// A playlist's picture: the cover it was given, else its first four albums'.
fn playlist_cover<'a>(
    playlist: &PlaylistUIViewData,
    artwork: PlaylistRowArtwork<'a>,
) -> RowCover<'a> {
    let own = (playlist.uploaded_image.as_ref())
        .and_then(|_| artwork.playlist_custom_art.get(&playlist.id));
    if own.is_some() {
        return RowCover::One(own, None);
    }
    tiled_cover(
        resolve_quad_handles(&playlist.artwork_album_ids, artwork.album_art),
        artwork.playlist_artwork.get(&playlist.id),
    )
}

/// A song under its open playlist, the `number`th there.
fn list_song_row<'a>(
    song: &SongUIViewData,
    number: usize,
    artwork: PlaylistRowArtwork<'a>,
    lines: &ListLines,
    ctx: &SlotListRowContext,
) -> Element<'a, PlaylistsMessage> {
    let item = ctx.item_index;
    let cover = song_cover_key(song).and_then(|key| artwork.album_art.get(key));
    let child = ListChildSong {
        index: number.to_string(),
        lead: RowLead::Cover(RowCover::One(cover, None)),
        album_artist: None,
        on_title_click: None,
        on_artist_click: (song.artist_id.clone()).map(PlaylistsMessage::NavigateAndExpandArtist),
        cells: SongCells {
            song,
            sort: None,
            album: (song.album_id.clone()).map(PlaylistsMessage::NavigateAndExpandAlbum),
            genre: (song.genre.clone()).map(PlaylistsMessage::NavigateAndExpandGenre),
            rate: move |star| PlaylistsMessage::ClickSetRating(item, star),
            love: PlaylistsMessage::ClickToggleStar(item),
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
