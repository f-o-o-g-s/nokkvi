//! Genres view — `impl GenresPage { fn update, fn resolve_artwork_action }`.
//!
//! Handler for `GenresMessage` plus the artwork-resolution helper that
//! drives `LoadArtwork` after navigation. View rendering lives in `view.rs`;
//! types live in `mod.rs`.

use iced::Task;
use nokkvi_data::{
    backend::{albums::AlbumUIViewData, genres::GenreUIViewData},
    types::ItemKind,
    utils::formatters::compute_rating_toggle,
};

use super::{
    super::{
        CommonViewAction,
        expansion::SlotListEntry,
        row_menu::{MenuRow, row_action},
    },
    GenresAction, GenresMessage, GenresPage,
};
use crate::widgets::context_menu::LibraryContextEntry;

type GenresRow<'a> = SlotListEntry<&'a GenreUIViewData, &'a AlbumUIViewData>;

impl GenresPage {
    /// What a row is, for its menu and its batches.
    fn menu_row(row: GenresRow<'_>) -> MenuRow<'_> {
        match row {
            SlotListEntry::Parent(genre) => MenuRow::Genre(genre),
            SlotListEntry::Child(album, _) => MenuRow::Album {
                album,
                track_path: None,
            },
        }
    }

    /// Resolve a row-menu click on flattened row `clicked_idx`
    /// (`views::row_menu`).
    fn context_menu_action(
        &mut self,
        clicked_idx: usize,
        entry: LibraryContextEntry,
        genres: &[GenreUIViewData],
    ) -> GenresAction {
        let targets = self.common.menu_targets(clicked_idx, entry);
        let Some(row) = self.expansion.get_entry_at(clicked_idx, genres, |g| &g.id) else {
            return GenresAction::None;
        };
        let targets: Vec<MenuRow<'_>> = self
            .expansion
            .rows_at(targets, genres, |g| &g.id)
            .map(Self::menu_row)
            .collect();
        row_action(entry, Self::menu_row(row), &targets)
            .map_or(GenresAction::None, GenresAction::Row)
    }

    /// The LoadArtwork action for the centered row: its genre's index in the
    /// genre buffer (a child album resolves to its genre).
    fn resolve_artwork_action(&self, genres: &[GenreUIViewData]) -> GenresAction {
        let total = self.expansion.flattened_len(genres);
        self.common
            .get_center_item_index(total)
            .and_then(|center| {
                self.expansion
                    .owning_parent_index(center, genres, |g| &g.id)
            })
            .map_or(GenresAction::None, |idx| {
                GenresAction::LoadArtwork(idx.to_string())
            })
    }

    /// Update internal state and return actions for root
    pub fn update(
        &mut self,
        message: GenresMessage,
        total_items: usize,
        genres: &[GenreUIViewData],
    ) -> (Task<GenresMessage>, GenresAction) {
        // Shift+Enter on a centered child album row: route to the
        // cross-view "navigate to Albums + expand there" path. Mirrors
        // the equivalent block in artists.rs.
        if matches!(message, GenresMessage::ExpandCenter) && self.expansion.is_expanded() {
            let total = self.expansion.flattened_len(genres);
            let center = self
                .common
                .get_center_item_index(total)
                .and_then(|idx| self.expansion.get_entry_at(idx, genres, |g| &g.id));
            if let Some(SlotListEntry::Child(album, _)) = center {
                return (
                    Task::none(),
                    GenresAction::Common(CommonViewAction::NavigateAndExpandAlbum(
                        album.id.clone(),
                    )),
                );
            }
        }

        match super::super::impl_expansion_update!(
            self, message, genres, total_items,
            id_fn: |g| &g.id,
            expand_center: GenresMessage::ExpandCenter => GenresAction::ExpandGenre,
            collapse: GenresMessage::CollapseExpansion,
            children_loaded: GenresMessage::AlbumsLoaded => |id, albums| albums,
            sort_selected: GenresMessage::SortModeSelected,
            toggle_sort: GenresMessage::ToggleSortOrder,
            search_changed: GenresMessage::SearchQueryChanged,
            search_focused: GenresMessage::SearchFocused,
            slot_list: GenresMessage::SlotList,
            on_center: |_center| self.resolve_artwork_action(genres),
            activate: |row, _row_idx, force| match row {
                SlotListEntry::Parent(genre) => GenresAction::PlayGenre(genre.genre_ref(), force),
                SlotListEntry::Child(album, _) => GenresAction::PlayAlbum(album.id.clone(), force),
            },
            batch: |rows| rows.filter_map(|row| Self::menu_row(row).batch_item()).collect(),
            play_selection: GenresAction::PlaySelection,
            row: GenresAction::Row,
            common: GenresAction::Common,
            center_on_playing: GenresAction::Common(CommonViewAction::CenterOnPlaying),
            none: GenresAction::None,
        ) {
            Ok(handled) => handled,
            Err(message) => match message {
                GenresMessage::FocusAndExpand(offset) => {
                    let len = self.expansion.flattened_len(genres);
                    self.common
                        .handle_slot_click(offset, len, Default::default());
                    if let Some(parent_id) =
                        self.expansion
                            .handle_expand_center(genres, |g| &g.id, &mut self.common)
                    {
                        (Task::none(), GenresAction::ExpandGenre(parent_id))
                    } else {
                        (Task::none(), GenresAction::None)
                    }
                }
                GenresMessage::NavigateAndExpandAlbum(album_id) => {
                    (Task::none(), GenresAction::Common(CommonViewAction::NavigateAndExpandAlbum(album_id)))
                }
                GenresMessage::ClickToggleStar(item_index) => {
                    match self.expansion.get_entry_at(item_index, genres, |g| &g.id) {
                        Some(SlotListEntry::Child(album, _)) => (
                            Task::none(),
                            GenresAction::ToggleStar(
                                album.id.clone(),
                                ItemKind::Album,
                                !album.is_starred,
                            ),
                        ),
                        Some(SlotListEntry::Parent(_genre)) => {
                            // Genres don't have starred state
                            (Task::none(), GenresAction::None)
                        }
                        None => (Task::none(), GenresAction::None),
                    }
                }
                GenresMessage::ClickSetRating(item_index, rating) => {
                    match self.expansion.get_entry_at(item_index, genres, |g| &g.id) {
                        Some(SlotListEntry::Child(album, _)) => {
                            let current = album.rating.unwrap_or(0) as usize;
                            (
                                Task::none(),
                                GenresAction::SetRating(
                                    album.id.clone(),
                                    ItemKind::Album,
                                    compute_rating_toggle(current, rating),
                                ),
                            )
                        }
                        // A genre has no rating.
                        Some(SlotListEntry::Parent(_)) | None => {
                            (Task::none(), GenresAction::None)
                        }
                    }
                }
                GenresMessage::NavigateAndFilter(view, filter) => {
                    (Task::none(), GenresAction::Common(CommonViewAction::NavigateAndFilter(view, filter)))
                }
                GenresMessage::NavigateAndExpandArtist(artist_id) => (
                    Task::none(),
                    GenresAction::Common(CommonViewAction::NavigateAndExpandArtist(artist_id)),
                ),
                GenresMessage::ToggleColumnVisible(col) => {
                    let new_value = self.column_visibility.toggle(col);
                    (
                        Task::none(),
                        GenresAction::ColumnVisibilityChanged(col, new_value),
                    )
                }
                GenresMessage::ContextMenuAction(row, LibraryContextEntry::Unfold { .. }) => {
                    self.update(GenresMessage::FocusAndExpand(row), total_items, genres)
                }
                GenresMessage::ContextMenuAction(clicked_idx, entry) => (
                    Task::none(),
                    self.context_menu_action(clicked_idx, entry, genres),
                ),
                // Routed up to root in `handle_genres` before this match runs.
                GenresMessage::SetOpenMenu(_)
                | GenresMessage::List(_)
                | GenresMessage::Roulette
                | GenresMessage::ArtworkColumnDrag(_)
                | GenresMessage::ArtworkColumnVerticalDrag(_)
                // Handled by `impl_expansion_update!` above.
                | GenresMessage::SlotList(_)
                | GenresMessage::ExpandCenter
                | GenresMessage::CollapseExpansion
                | GenresMessage::AlbumsLoaded(..)
                | GenresMessage::SortModeSelected(_)
                | GenresMessage::ToggleSortOrder
                | GenresMessage::SearchQueryChanged(_)
                | GenresMessage::SearchFocused(_) => (Task::none(), GenresAction::None),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        test_helpers::{albums_indexed, genres_indexed},
        views::genres::GenresColumn,
    };

    /// The heart on an album under an open genre loves or unloves the album; a
    /// genre has none.
    #[test]
    fn a_click_on_an_albums_heart_under_a_genre_loves_or_unloves_it() {
        let genres = genres_indexed(2);
        let mut albums = albums_indexed(2);
        albums[1].is_starred = true;
        let ids: Vec<_> = albums.iter().map(|album| album.id.clone()).collect();
        let mut page = GenresPage::default();
        page.expansion
            .set_children(genres[0].id.clone(), albums, &genres, &mut page.common);
        // Rows: the genre, its two albums, the second genre.
        let mut sent = |row| {
            let heart = GenresMessage::ClickToggleStar(row);
            format!("{:?}", page.update(heart, 2, &genres).1)
        };
        assert_eq!(sent(0), "None");
        assert_eq!(sent(1), format!("ToggleStar({:?}, Album, true)", ids[0]));
        assert_eq!(sent(2), format!("ToggleStar({:?}, Album, false)", ids[1]));
    }

    #[test]
    fn toggle_column_visible_flips_thumbnail_and_emits_action() {
        let mut page = GenresPage::default();
        let genres: Vec<GenreUIViewData> = Vec::new();

        let (_t, action) = page.update(
            GenresMessage::ToggleColumnVisible(GenresColumn::Thumbnail),
            0,
            &genres,
        );
        assert!(!page.column_visibility.thumbnail);
        assert!(matches!(
            action,
            GenresAction::ColumnVisibilityChanged(GenresColumn::Thumbnail, false)
        ));

        let (_t2, action2) = page.update(
            GenresMessage::ToggleColumnVisible(GenresColumn::Thumbnail),
            0,
            &genres,
        );
        assert!(page.column_visibility.thumbnail);
        assert!(matches!(
            action2,
            GenresAction::ColumnVisibilityChanged(GenresColumn::Thumbnail, true)
        ));
    }
}
