//! Albums view — `impl AlbumsPage { fn update }`.
//!
//! Handler for `AlbumsMessage`. View rendering lives in `view.rs`;
//! types live in `mod.rs`.

use iced::Task;
use nokkvi_data::{
    backend::{albums::AlbumUIViewData, songs::SongUIViewData},
    types::ItemKind,
};

use super::{
    super::{
        CommonViewAction,
        expansion::SlotListEntry,
        row_menu::{MenuRow, SongRow, row_action},
    },
    AlbumsAction, AlbumsMessage, AlbumsPage,
};
use crate::widgets::context_menu::LibraryContextEntry;

type AlbumsRow<'a> = SlotListEntry<&'a AlbumUIViewData, &'a SongUIViewData>;

impl AlbumsPage {
    /// What a row is, for its menu and its batches. An expanded album
    /// carries one of its tracks' paths, for Get Info's folder.
    fn menu_row<'a>(&'a self, row: AlbumsRow<'a>) -> MenuRow<'a> {
        match row {
            SlotListEntry::Parent(album) => MenuRow::Album {
                album,
                track_path: self
                    .expansion
                    .children_of(&album.id)
                    .first()
                    .map(|song| song.path.as_str()),
            },
            SlotListEntry::Child(song, _) => MenuRow::Song(SongRow::Library(song)),
        }
    }

    /// Resolve a row-menu click on flattened row `clicked_idx`
    /// (`views::row_menu`).
    fn context_menu_action(
        &mut self,
        clicked_idx: usize,
        entry: LibraryContextEntry,
        albums: &[AlbumUIViewData],
    ) -> AlbumsAction {
        let targets = self.common.menu_targets(clicked_idx, entry);
        let Some(row) = self.expansion.get_entry_at(clicked_idx, albums, |a| &a.id) else {
            return AlbumsAction::None;
        };
        let targets: Vec<MenuRow<'_>> = self
            .expansion
            .rows_at(targets, albums, |a| &a.id)
            .map(|row| self.menu_row(row))
            .collect();
        row_action(entry, self.menu_row(row), &targets)
            .map_or(AlbumsAction::None, AlbumsAction::Row)
    }

    /// Update internal state and return actions for root
    pub fn update(
        &mut self,
        message: AlbumsMessage,
        total_items: usize,
        albums: &[AlbumUIViewData],
    ) -> (Task<AlbumsMessage>, AlbumsAction) {
        match super::super::impl_expansion_update!(
            self, message, albums, total_items,
            id_fn: |a| &a.id,
            expand_center: AlbumsMessage::ExpandCenter => AlbumsAction::ExpandAlbum,
            collapse: AlbumsMessage::CollapseExpansion,
            children_loaded: AlbumsMessage::TracksLoaded => |id, tracks| tracks,
            sort_selected: AlbumsMessage::SortModeSelected,
            toggle_sort: AlbumsMessage::ToggleSortOrder,
            search_changed: AlbumsMessage::SearchQueryChanged,
            search_focused: AlbumsMessage::SearchFocused,
            slot_list: AlbumsMessage::SlotList,
            on_center: |center| center.map_or(AlbumsAction::None, |idx| {
                AlbumsAction::LoadLargeArtwork(idx.to_string())
            }),
            activate: |row, row_idx, force| match row {
                // The root resolves the album by its index in the parent buffer.
                SlotListEntry::Parent(_) => AlbumsAction::PlayAlbum(
                    self.expansion.parent_index_at(row_idx, albums, |a| &a.id).to_string(),
                    force,
                ),
                SlotListEntry::Child(_, album_id) => AlbumsAction::PlayAlbumFromTrack(
                    album_id,
                    self.expansion.count_children_before(row_idx, albums, |a| &a.id),
                    force,
                ),
            },
            batch: |rows| rows.filter_map(|row| self.menu_row(row).batch_item()).collect(),
            play_selection: AlbumsAction::PlaySelection,
            row: AlbumsAction::Row,
            common: AlbumsAction::Common,
            center_on_playing: AlbumsAction::Common(CommonViewAction::CenterOnPlaying),
            none: AlbumsAction::None,
        ) {
            Ok(handled) => handled,
            Err(message) => match message {
                AlbumsMessage::FocusAndExpand(offset) => {
                    let center = self.expansion.handle_select_offset(
                        offset,
                        Default::default(),
                        albums,
                        &mut self.common,
                    );
                    if let Some(idx) = center {
                        // Now expand it
                        if let Some(parent_id) =
                            self.expansion
                                .handle_expand_center(albums, |a| &a.id, &mut self.common)
                        {
                            (Task::none(), AlbumsAction::ExpandAlbum(parent_id))
                        } else {
                            (
                                Task::none(),
                                AlbumsAction::LoadLargeArtwork(idx.to_string()),
                            )
                        }
                    } else {
                        (Task::none(), AlbumsAction::None)
                    }
                }
                AlbumsMessage::RefreshArtwork(album_id) => {
                    (Task::none(), AlbumsAction::RefreshArtwork(album_id))
                }
                AlbumsMessage::ClickSetRating(item_index, rating) => {
                    if let Some(entry) = self.expansion.get_entry_at(item_index, albums, |a| &a.id)
                    {
                        use nokkvi_data::utils::formatters::compute_rating_toggle;
                        match entry {
                            SlotListEntry::Child(song, _) => {
                                let current = song.rating.unwrap_or(0) as usize;
                                let new_rating = compute_rating_toggle(current, rating);
                                (
                                    Task::none(),
                                    AlbumsAction::SetRating(
                                        song.id.clone(),
                                        ItemKind::Song,
                                        new_rating,
                                    ),
                                )
                            }
                            SlotListEntry::Parent(album) => {
                                let current = album.rating.unwrap_or(0) as usize;
                                let new_rating = compute_rating_toggle(current, rating);
                                (
                                    Task::none(),
                                    AlbumsAction::SetRating(
                                        album.id.clone(),
                                        ItemKind::Album,
                                        new_rating,
                                    ),
                                )
                            }
                        }
                    } else {
                        (Task::none(), AlbumsAction::None)
                    }
                }
                AlbumsMessage::ClickToggleStar(item_index) => {
                    if let Some(entry) = self.expansion.get_entry_at(item_index, albums, |a| &a.id)
                    {
                        match entry {
                            SlotListEntry::Child(song, _) => (
                                Task::none(),
                                AlbumsAction::ToggleStar(
                                    song.id.clone(),
                                    ItemKind::Song,
                                    !song.is_starred,
                                ),
                            ),
                            SlotListEntry::Parent(album) => (
                                Task::none(),
                                AlbumsAction::ToggleStar(
                                    album.id.clone(),
                                    ItemKind::Album,
                                    !album.is_starred,
                                ),
                            ),
                        }
                    } else {
                        (Task::none(), AlbumsAction::None)
                    }
                }
                AlbumsMessage::ContextMenuAction(row, LibraryContextEntry::Unfold { .. }) => {
                    self.update(AlbumsMessage::FocusAndExpand(row), total_items, albums)
                }
                AlbumsMessage::ContextMenuAction(clicked_idx, entry) => (
                    Task::none(),
                    self.context_menu_action(clicked_idx, entry, albums),
                ),
                AlbumsMessage::NavigateAndFilter(view, filter) => {
                    (Task::none(), AlbumsAction::Common(CommonViewAction::NavigateAndFilter(view, filter)))
                }
                AlbumsMessage::NavigateAndExpandArtist(artist_id) => (
                    Task::none(),
                    AlbumsAction::Common(CommonViewAction::NavigateAndExpandArtist(artist_id)),
                ),
                AlbumsMessage::NavigateAndExpandGenre(genre_name) => (
                    Task::none(),
                    AlbumsAction::Common(CommonViewAction::NavigateAndExpandGenre(genre_name)),
                ),
                AlbumsMessage::ToggleColumnVisible(col) => {
                    let new_value = self.column_visibility.toggle(col);
                    (
                        Task::none(),
                        AlbumsAction::ColumnVisibilityChanged(col, new_value),
                    )
                }
                // Data loading messages (handled at root level, no action needed here).
                AlbumsMessage::ArtworkLoaded(_, _)
                | AlbumsMessage::LargeArtworkLoaded(_, _)
                // Routed up to root in `handle_albums` before this match runs.
                | AlbumsMessage::OpenExternalUrl(_)
                | AlbumsMessage::SetOpenMenu(_)
 | AlbumsMessage::List(_)
                | AlbumsMessage::Roulette
                | AlbumsMessage::ArtworkColumnDrag(_)
                | AlbumsMessage::ArtworkColumnVerticalDrag(_)
                // Handled by `impl_expansion_update!` above.
                | AlbumsMessage::SlotList(_)
                | AlbumsMessage::ExpandCenter
                | AlbumsMessage::CollapseExpansion
                | AlbumsMessage::TracksLoaded(..)
                | AlbumsMessage::SortModeSelected(_)
                | AlbumsMessage::ToggleSortOrder
                | AlbumsMessage::SearchQueryChanged(_)
                | AlbumsMessage::SearchFocused(_) => (Task::none(), AlbumsAction::None),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        test_helpers::{albums_indexed, songs_indexed},
        views::albums::AlbumsColumn,
    };

    /// With an album open, its own row's heart and stars are the album's and
    /// the rows under it are songs.
    #[test]
    fn a_click_on_a_heart_or_stars_says_whether_the_row_is_an_album_or_a_song() {
        let mut albums = albums_indexed(2);
        albums[0].is_starred = true;
        albums[0].rating = Some(4);
        let mut songs = songs_indexed(2);
        songs[1].is_starred = true;
        songs[1].rating = Some(4);
        let (album, song) = (albums[0].id.clone(), songs[1].id.clone());
        let mut page = AlbumsPage::default();
        page.expansion
            .set_children(album.clone(), songs, &albums, &mut page.common);
        let mut sent = |message| format!("{:?}", page.update(message, 2, &albums).1);
        let heart = AlbumsMessage::ClickToggleStar;
        let stars = AlbumsMessage::ClickSetRating;
        // Rows: the album, its two songs, the second album.
        for (row, id, kind) in [(0, &album, "Album"), (2, &song, "Song")] {
            let loved = format!("ToggleStar({id:?}, {kind}, false)");
            assert_eq!(sent(heart(row)), loved);
            let rated = format!("SetRating({id:?}, {kind}, 3)");
            assert_eq!(sent(stars(row, 4)), rated);
        }
    }

    #[test]
    fn center_on_playing_translates_to_action() {
        let mut page = AlbumsPage::new();
        let empty_albums: Vec<AlbumUIViewData> = vec![];
        let (_, action) = page.update(
            AlbumsMessage::SlotList(crate::widgets::SlotListPageMessage::CenterOnPlaying),
            0,
            &empty_albums,
        );

        assert!(matches!(
            action,
            AlbumsAction::Common(CommonViewAction::CenterOnPlaying)
        ));
    }

    #[test]
    fn albums_toggle_column_visible_flips_state_and_emits_action() {
        let mut page = AlbumsPage::default();
        let empty: Vec<AlbumUIViewData> = vec![];
        let (_t, action) = page.update(
            AlbumsMessage::ToggleColumnVisible(AlbumsColumn::Stars),
            0,
            &empty,
        );
        assert!(page.column_visibility.stars);
        assert!(matches!(
            action,
            AlbumsAction::ColumnVisibilityChanged(AlbumsColumn::Stars, true)
        ));
    }
}
