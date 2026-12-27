//! Artists view — `impl ArtistsPage { fn update }`.
//!
//! Handler for `ArtistsMessage`. View rendering lives in `view.rs`;
//! types live in `mod.rs`.

use std::collections::HashSet;

use iced::Task;
use nokkvi_data::{
    backend::artists::ArtistUIViewData,
    types::{
        ItemKind,
        batch::{BatchItem, BatchPayload},
        discography::DiscographyGroup,
    },
};

use super::{
    super::{
        CommonViewAction,
        expansion::SlotListEntry,
        row_menu::{MenuRow, row_action},
    },
    ArtistsAction, ArtistsMessage, ArtistsPage, DiscographyRow, discography,
};
use crate::widgets::context_menu::LibraryContextEntry;

type ArtistsRow<'a> = SlotListEntry<&'a ArtistUIViewData, &'a DiscographyRow>;

/// What folded or unfolded a section: Shift+Enter on the focused header, or
/// a click on a header's chevron.
#[derive(Clone, Copy)]
enum FoldBy {
    Key,
    Click,
}

impl ArtistsPage {
    /// What a row is, for its menu.
    fn menu_row(row: ArtistsRow<'_>) -> MenuRow<'_> {
        match row {
            SlotListEntry::Parent(artist) => MenuRow::Artist(artist),
            SlotListEntry::Child(DiscographyRow::Album(album), _) => MenuRow::Album {
                album,
                track_path: None,
            },
            SlotListEntry::Child(DiscographyRow::Section(_), _) => MenuRow::Section,
        }
    }

    /// What `rows` stand for in a play / queue / playlist / mix batch, in
    /// display order. A section header stands for the albums of its section
    /// (folded or not), and an album reached twice, as its own row and under
    /// its header, counts once.
    fn batch_rows<'a>(&'a self, rows: impl Iterator<Item = ArtistsRow<'a>>) -> Vec<MenuRow<'a>> {
        let mut seen_albums: HashSet<&str> = HashSet::new();
        let mut targets = Vec::new();
        let album_row = |album| MenuRow::Album {
            album,
            track_path: None,
        };
        for row in rows {
            match row {
                SlotListEntry::Parent(artist) => targets.push(MenuRow::Artist(artist)),
                SlotListEntry::Child(DiscographyRow::Album(album), _) => {
                    if seen_albums.insert(&album.id) {
                        targets.push(album_row(album));
                    }
                }
                SlotListEntry::Child(DiscographyRow::Section(header), _) => {
                    let rows = &self.expansion.children;
                    for album in discography::albums_of_group(rows, header.group) {
                        if seen_albums.insert(&album.id) {
                            targets.push(album_row(album));
                        }
                    }
                }
            }
        }
        targets
    }

    /// The batch `rows` stand for (see [`Self::batch_rows`]).
    fn batch_payload<'a>(&'a self, rows: impl Iterator<Item = ArtistsRow<'a>>) -> BatchPayload {
        self.batch_rows(rows)
            .into_iter()
            .filter_map(MenuRow::batch_item)
            .collect()
    }

    /// The albums of section `group` as a batch, in list order.
    fn section_payload(&self, group: DiscographyGroup) -> BatchPayload {
        discography::albums_of_group(&self.expansion.children, group)
            .map(|album| BatchItem::Album(album.id.clone()))
            .collect()
    }

    /// Fold or unfold the release-type section whose header is the flattened
    /// row `flat_idx` (anything else is left alone), and remember the choice
    /// for the session by section kind.
    ///
    /// The viewport offset stays put, so the header keeps its place on
    /// screen while the rows under it come or go. Those rows changed
    /// position, so the selection is dropped, and the focus is left on the
    /// header: as a click's marker after a chevron click, and still as the
    /// find-and-expand pin when the key folded a pinned header, so the keys
    /// go on walking the list a row at a time.
    fn toggle_section(&mut self, flat_idx: usize, artists: &[ArtistUIViewData], by: FoldBy) {
        let keep_pin = match by {
            FoldBy::Key => self.common.slot_list.selected_offset_pinned,
            // A click ends a pin, as everywhere else.
            FoldBy::Click => false,
        };
        let Some(child_idx) = self
            .expansion
            .child_ordinal_at(flat_idx, artists, |a| &a.id)
        else {
            return;
        };
        let Some((group, collapsed)) =
            discography::toggle_section(&mut self.expansion.children, child_idx)
        else {
            return;
        };
        if collapsed {
            self.collapsed_sections.insert(group);
        } else {
            self.collapsed_sections.remove(&group);
        }
        let total = self.expansion.flattened_len(artists);
        self.common.settle_after_shrink(total);
        if keep_pin {
            self.common.slot_list.pin_selected(flat_idx, total);
        } else if self.common.get_center_item_index(total) != Some(flat_idx) {
            // The header sits away from the viewport's centre: mark it the
            // way a plain click does.
            self.common
                .handle_slot_click(flat_idx, total, iced::keyboard::Modifiers::default());
        }
    }

    /// Resolve a row-menu click on flattened row `clicked_idx`
    /// (`views::row_menu`). A section header's batch is its albums.
    fn context_menu_action(
        &mut self,
        clicked_idx: usize,
        entry: LibraryContextEntry,
        artists: &[ArtistUIViewData],
    ) -> ArtistsAction {
        let targets = self.common.menu_targets(clicked_idx, entry);
        let Some(row) = self.expansion.get_entry_at(clicked_idx, artists, |a| &a.id) else {
            return ArtistsAction::None;
        };
        let targets = self.batch_rows(self.expansion.rows_at(targets, artists, |a| &a.id));
        row_action(entry, Self::menu_row(row), &targets)
            .map_or(ArtistsAction::None, ArtistsAction::Row)
    }

    /// Update internal state and return actions for root
    pub fn update(
        &mut self,
        message: ArtistsMessage,
        total_items: usize,
        artists: &[ArtistUIViewData],
    ) -> (Task<ArtistsMessage>, ArtistsAction) {
        // Shift+Enter on a centered child album row: route to the
        // cross-view "navigate to Albums + expand there" path instead of
        // doing an inline 3rd-tier expansion. Parent rows keep the
        // toggle-collapse behaviour the macro provides; child rows would
        // otherwise just collapse the outer expansion (the 2-tier
        // `handle_expand_center` semantics), which is the wrong choice
        // here — we want drill-down, not collapse.
        if matches!(message, ArtistsMessage::ExpandCenter) && self.expansion.is_expanded() {
            let total = self.expansion.flattened_len(artists);
            let center = self
                .common
                .get_center_item_index(total)
                .and_then(|idx| self.expansion.get_entry_at(idx, artists, |a| &a.id));
            let center_idx = self.common.get_center_item_index(total);
            match center {
                Some(SlotListEntry::Child(DiscographyRow::Album(album), _)) => {
                    return (
                        Task::none(),
                        ArtistsAction::Common(CommonViewAction::NavigateAndExpandAlbum(
                            album.id.clone(),
                        )),
                    );
                }
                // On a section header Shift+Enter folds or unfolds the section.
                Some(SlotListEntry::Child(DiscographyRow::Section(_), _)) => {
                    if let Some(flat_idx) = center_idx {
                        self.toggle_section(flat_idx, artists, FoldBy::Key);
                    }
                    return (Task::none(), ArtistsAction::None);
                }
                Some(SlotListEntry::Parent(_)) | None => {}
            }
        }

        match super::super::impl_expansion_update!(
            self, message, artists, total_items,
            id_fn: |a| &a.id,
            expand_center: ArtistsMessage::ExpandCenter => ArtistsAction::ExpandArtist,
            collapse: ArtistsMessage::CollapseExpansion,
            children_loaded: ArtistsMessage::AlbumsLoaded => |id, albums| self.rows_for_loaded(&id, albums),
            sort_selected: ArtistsMessage::SortModeSelected,
            toggle_sort: ArtistsMessage::ToggleSortOrder,
            search_changed: ArtistsMessage::SearchQueryChanged,
            search_focused: ArtistsMessage::SearchFocused,
            slot_list: ArtistsMessage::SlotList,
            on_center: |_center| ArtistsAction::LoadLargeArtwork,
            activate: |row, row_idx, force| match row {
                // The root resolves the artist by its index in the parent buffer.
                SlotListEntry::Parent(_) => ArtistsAction::PlayArtist(
                    self.expansion.parent_index_at(row_idx, artists, |a| &a.id).to_string(),
                    force,
                ),
                SlotListEntry::Child(DiscographyRow::Album(album), _) => {
                    ArtistsAction::PlayAlbum(album.id.clone(), force)
                }
                // A header plays its section like a multi-selection: in list
                // order, added instead from the split view's library pane.
                SlotListEntry::Child(DiscographyRow::Section(header), _) => {
                    ArtistsAction::PlaySelection(self.section_payload(header.group), force)
                }
            },
            batch: |rows| self.batch_payload(rows),
            play_selection: ArtistsAction::PlaySelection,
            row: ArtistsAction::Row,
            common: ArtistsAction::Common,
            center_on_playing: ArtistsAction::Common(CommonViewAction::CenterOnPlaying),
            none: ArtistsAction::None,
        ) {
            Ok(handled) => handled,
            Err(message) => match message {
                ArtistsMessage::FocusAndExpand(offset) => {
                    let len = self.expansion.flattened_len(artists);
                    self.common
                        .handle_slot_click(offset, len, Default::default());
                    if let Some(parent_id) =
                        self.expansion
                            .handle_expand_center(artists, |a| &a.id, &mut self.common)
                    {
                        (Task::none(), ArtistsAction::ExpandArtist(parent_id))
                    } else {
                        (Task::none(), ArtistsAction::None)
                    }
                }
                ArtistsMessage::NavigateAndExpandAlbum(album_id) => (
                    Task::none(),
                    ArtistsAction::Common(CommonViewAction::NavigateAndExpandAlbum(album_id)),
                ),
                ArtistsMessage::NavigateAndExpandArtist(artist_id) => (
                    Task::none(),
                    ArtistsAction::Common(CommonViewAction::NavigateAndExpandArtist(artist_id)),
                ),

                ArtistsMessage::NavigateAndFilter(view, filter) => {
                    (Task::none(), ArtistsAction::Common(CommonViewAction::NavigateAndFilter(view, filter)))
                }
                ArtistsMessage::ToggleColumnVisible(col) => {
                    let new_value = self.column_visibility.toggle(col);
                    (
                        Task::none(),
                        ArtistsAction::ColumnVisibilityChanged(col, new_value),
                    )
                }
                ArtistsMessage::ClickSetRating(item_index, rating) => {
                    use nokkvi_data::utils::formatters::compute_rating_toggle;
                    match self.expansion.get_entry_at(item_index, artists, |a| &a.id) {
                        Some(SlotListEntry::Child(DiscographyRow::Album(album), _)) => {
                            let current = album.rating.unwrap_or(0) as usize;
                            let new_rating = compute_rating_toggle(current, rating);
                            (
                                Task::none(),
                                ArtistsAction::SetRating(
                                    album.id.clone(),
                                    ItemKind::Album,
                                    new_rating,
                                ),
                            )
                        }
                        Some(SlotListEntry::Parent(artist)) => {
                            let current = artist.rating.unwrap_or(0) as usize;
                            let new_rating = compute_rating_toggle(current, rating);
                            (
                                Task::none(),
                                ArtistsAction::SetRating(
                                    artist.id.clone(),
                                    ItemKind::Artist,
                                    new_rating,
                                ),
                            )
                        }
                        // A section header carries no rating.
                        Some(SlotListEntry::Child(DiscographyRow::Section(_), _)) | None => {
                            (Task::none(), ArtistsAction::None)
                        }
                    }
                }
                ArtistsMessage::ClickToggleStar(item_index) => {
                    match self.expansion.get_entry_at(item_index, artists, |a| &a.id) {
                        Some(SlotListEntry::Child(DiscographyRow::Album(album), _)) => (
                            Task::none(),
                            ArtistsAction::ToggleStar(
                                album.id.clone(),
                                ItemKind::Album,
                                !album.is_starred,
                            ),
                        ),
                        Some(SlotListEntry::Parent(artist)) => (
                            Task::none(),
                            ArtistsAction::ToggleStar(
                                artist.id.clone(),
                                ItemKind::Artist,
                                !artist.is_starred,
                            ),
                        ),
                        // A section header carries no heart.
                        Some(SlotListEntry::Child(DiscographyRow::Section(_), _)) | None => {
                            (Task::none(), ArtistsAction::None)
                        }
                    }
                }
                ArtistsMessage::ContextMenuAction(row, LibraryContextEntry::Unfold { .. }) => {
                    self.update(ArtistsMessage::FocusAndExpand(row), total_items, artists)
                }
                ArtistsMessage::ContextMenuAction(clicked_idx, entry) => (
                    Task::none(),
                    self.context_menu_action(clicked_idx, entry, artists),
                ),
                ArtistsMessage::ToggleSection(flat_idx) => {
                    self.toggle_section(flat_idx, artists, FoldBy::Click);
                    (Task::none(), ArtistsAction::None)
                }
                // Routed up to root in `handle_artists` before this match runs.
                ArtistsMessage::SetOpenMenu(_)
 | ArtistsMessage::List(_)
                | ArtistsMessage::Roulette
                | ArtistsMessage::OpenExternalUrl(_)
                | ArtistsMessage::ArtworkColumnDrag(_)
                | ArtistsMessage::ArtworkColumnVerticalDrag(_)
                // Handled by `impl_expansion_update!` above.
                | ArtistsMessage::SlotList(_)
                | ArtistsMessage::ExpandCenter
                | ArtistsMessage::CollapseExpansion
                | ArtistsMessage::AlbumsLoaded(..)
                | ArtistsMessage::SortModeSelected(_)
                | ArtistsMessage::ToggleSortOrder
                | ArtistsMessage::SearchQueryChanged(_)
                | ArtistsMessage::SearchFocused(_) => (Task::none(), ArtistsAction::None),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        test_helpers::{albums_indexed, artists_indexed},
        views::artists::ArtistsColumn,
    };

    /// With an artist open, its own row's heart and stars are the artist's and
    /// the rows under it are albums.
    #[test]
    fn a_click_on_a_heart_or_stars_says_whether_the_row_is_an_artist_or_an_album() {
        let mut artists = artists_indexed(2);
        artists[0].is_starred = true;
        artists[0].rating = Some(4);
        let mut albums = albums_indexed(2);
        albums[1].is_starred = true;
        albums[1].rating = Some(4);
        let (artist, album) = (artists[0].id.clone(), albums[1].id.clone());
        let mut page = ArtistsPage::default();
        let rows = albums.into_iter().map(DiscographyRow::Album).collect();
        page.expansion
            .set_children(artist.clone(), rows, &artists, &mut page.common);
        let mut sent = |message| format!("{:?}", page.update(message, 2, &artists).1);
        let heart = ArtistsMessage::ClickToggleStar;
        let stars = ArtistsMessage::ClickSetRating;
        // Rows: the artist, its two albums, the second artist.
        for (row, id, kind) in [(0, &artist, "Artist"), (2, &album, "Album")] {
            let loved = format!("ToggleStar({id:?}, {kind}, false)");
            assert_eq!(sent(heart(row)), loved);
            let rated = format!("SetRating({id:?}, {kind}, 3)");
            assert_eq!(sent(stars(row, 4)), rated);
        }
    }

    #[test]
    fn toggle_column_visible_flips_state_and_emits_action() {
        let mut page = ArtistsPage::default();
        let artists: Vec<ArtistUIViewData> = Vec::new();

        let (_t, action) = page.update(
            ArtistsMessage::ToggleColumnVisible(ArtistsColumn::Plays),
            0,
            &artists,
        );
        assert!(page.column_visibility.plays);
        assert!(matches!(
            action,
            ArtistsAction::ColumnVisibilityChanged(ArtistsColumn::Plays, true)
        ));
    }
}
