//! Playlists view — `impl PlaylistsPage { fn update }`.
//!
//! Handler for `PlaylistsMessage`. View rendering lives in `view.rs`;
//! types live in `mod.rs`.

use iced::Task;
use nokkvi_data::{
    backend::{playlists::PlaylistUIViewData, songs::SongUIViewData},
    types::ItemKind,
};

use super::{
    super::{
        CommonViewAction,
        expansion::SlotListEntry,
        row_menu::{MenuRow, SongRow, row_action},
    },
    PlaylistContextEntry, PlaylistsAction, PlaylistsMessage, PlaylistsPage,
};
use crate::widgets::context_menu::LibraryContextEntry;

type PlaylistsRow<'a> = SlotListEntry<&'a PlaylistUIViewData, &'a SongUIViewData>;

impl PlaylistsPage {
    /// What a row is, for its menu and its batches.
    fn menu_row(row: PlaylistsRow<'_>) -> MenuRow<'_> {
        match row {
            SlotListEntry::Parent(playlist) => MenuRow::Playlist(playlist),
            SlotListEntry::Child(song, _) => MenuRow::Song(SongRow::Playlist(song)),
        }
    }

    /// Resolve a library entry clicked on flattened row `clicked_idx`, in a
    /// track row's menu or a playlist row's (`views::row_menu`).
    fn library_menu_action(
        &mut self,
        clicked_idx: usize,
        entry: LibraryContextEntry,
        playlists: &[PlaylistUIViewData],
    ) -> PlaylistsAction {
        let targets = self.common.menu_targets(clicked_idx, entry);
        let Some(row) = self
            .expansion
            .get_entry_at(clicked_idx, playlists, |p| &p.id)
        else {
            return PlaylistsAction::None;
        };
        let targets: Vec<MenuRow<'_>> = self
            .expansion
            .rows_at(targets, playlists, |p| &p.id)
            .map(Self::menu_row)
            .collect();
        row_action(entry, Self::menu_row(row), &targets)
            .map_or(PlaylistsAction::None, PlaylistsAction::Row)
    }

    /// Resolve a click in an expanded track row's menu: Remove from
    /// Playlist is this view's own, the rest are the shared entries.
    fn track_menu_action(
        &mut self,
        clicked_idx: usize,
        entry: LibraryContextEntry,
        playlists: &[PlaylistUIViewData],
    ) -> PlaylistsAction {
        if !matches!(entry, LibraryContextEntry::RemoveFromPlaylist) {
            return self.library_menu_action(clicked_idx, entry, playlists);
        }
        // Single-row and ordinal-addressed (never id-addressed: a playlist
        // can hold the same song twice). Position is 1-based on the wire.
        // Smart parents never offer the entry.
        let Some(SlotListEntry::Child(song, playlist_id)) =
            self.expansion
                .get_entry_at(clicked_idx, playlists, |p| &p.id)
        else {
            return PlaylistsAction::None;
        };
        match self
            .expansion
            .child_ordinal_at(clicked_idx, playlists, |p| &p.id)
        {
            Some(ordinal) => PlaylistsAction::RemoveTrackFromPlaylist {
                playlist_id,
                song_id: song.id.clone(),
                position: ordinal as u32 + 1,
            },
            None => PlaylistsAction::None,
        }
    }

    /// Resolve a click in a playlist row's menu: the shared library entries,
    /// then this view's own.
    fn playlist_menu_action(
        &mut self,
        clicked_idx: usize,
        entry: PlaylistContextEntry,
        playlists: &[PlaylistUIViewData],
    ) -> PlaylistsAction {
        use PlaylistContextEntry as Pl;
        if let Pl::Library(entry) = entry {
            return self.library_menu_action(clicked_idx, entry, playlists);
        }
        let Some(SlotListEntry::Parent(playlist)) =
            self.expansion
                .get_entry_at(clicked_idx, playlists, |p| &p.id)
        else {
            return PlaylistsAction::None;
        };
        match entry {
            Pl::Delete => PlaylistsAction::DeletePlaylist(playlist.id.clone()),
            Pl::Rename => PlaylistsAction::RenamePlaylist(playlist.id.clone()),
            Pl::EditPlaylist => PlaylistsAction::EditPlaylist(
                playlist.id.clone(),
                playlist.name.clone(),
                playlist.comment.clone(),
                playlist.public,
            ),
            Pl::EditRules => PlaylistsAction::EditRules(playlist.id.clone()),
            Pl::SetAsDefault => {
                PlaylistsAction::SetAsDefaultPlaylist(playlist.id.clone(), playlist.name.clone())
            }
            Pl::SetCustomArtwork => {
                PlaylistsAction::SetCustomArtwork(playlist.id.clone(), playlist.name.clone())
            }
            Pl::ResetArtwork => {
                PlaylistsAction::ResetCustomArtwork(playlist.id.clone(), playlist.name.clone())
            }
            // Handled above; the divider is no button.
            Pl::Library(_) | Pl::Separator => PlaylistsAction::None,
        }
    }

    /// Update internal state and return actions for root
    pub fn update(
        &mut self,
        message: PlaylistsMessage,
        total_items: usize,
        playlists: &[PlaylistUIViewData],
    ) -> (Task<PlaylistsMessage>, PlaylistsAction) {
        match super::super::impl_expansion_update!(
            self, message, playlists, total_items,
            id_fn: |p| &p.id,
            expand_center: PlaylistsMessage::ExpandCenter => PlaylistsAction::ExpandPlaylist,
            collapse: PlaylistsMessage::CollapseExpansion,
            children_loaded: PlaylistsMessage::TracksLoaded => |id, tracks| tracks,
            sort_selected: PlaylistsMessage::SortModeSelected,
            toggle_sort: PlaylistsMessage::ToggleSortOrder,
            search_changed: PlaylistsMessage::SearchQueryChanged,
            search_focused: PlaylistsMessage::SearchFocused,
            slot_list: PlaylistsMessage::SlotList,
            // The root loads the collage by the playlist's buffer index.
            on_center: |center| center
                .and_then(|idx| self.expansion.owning_parent_index(idx, playlists, |p| &p.id))
                .map_or(PlaylistsAction::None, |idx| {
                    PlaylistsAction::LoadArtwork(idx.to_string())
                }),
            activate: |row, row_idx, force| match row {
                SlotListEntry::Parent(playlist) => {
                    PlaylistsAction::PlayPlaylist(playlist.id.clone(), force)
                }
                SlotListEntry::Child(_, playlist_id) => PlaylistsAction::PlayPlaylistFromTrack(
                    playlist_id,
                    self.expansion.count_children_before(row_idx, playlists, |p| &p.id),
                    force,
                ),
            },
            batch: |rows| rows.filter_map(|row| Self::menu_row(row).batch_item()).collect(),
            play_selection: PlaylistsAction::PlaySelection,
            row: PlaylistsAction::Row,
            common: PlaylistsAction::Common,
            // Playlists has no playing row to center on.
            center_on_playing: PlaylistsAction::None,
            none: PlaylistsAction::None,
        ) {
            Ok(handled) => handled,
            Err(message) => match message {
                PlaylistsMessage::FocusAndExpand(idx) => {
                    self.common.slot_list.clear_selection_indices_only();
                    let (t1, _) = self.update(
                        PlaylistsMessage::SlotList(crate::widgets::SlotListPageMessage::SetOffset(
                            idx,
                            iced::keyboard::Modifiers::default(),
                        )),
                        total_items,
                        playlists,
                    );
                    let (t2, action) =
                        self.update(PlaylistsMessage::ExpandCenter, total_items, playlists);
                    (Task::batch(vec![t1, t2]), action)
                }
                PlaylistsMessage::ClickToggleStar(item_index) => {
                    if let Some(entry) = self
                        .expansion
                        .get_entry_at(item_index, playlists, |p| &p.id)
                    {
                        match entry {
                            SlotListEntry::Child(song, _) => (
                                Task::none(),
                                PlaylistsAction::ToggleStar(
                                    song.id.clone(),
                                    ItemKind::Song,
                                    !song.is_starred,
                                ),
                            ),
                            // The heart draws only where the server stars
                            // playlists; a stray click elsewhere does nothing.
                            SlotListEntry::Parent(playlist) if self.annotations => (
                                Task::none(),
                                PlaylistsAction::ToggleStar(
                                    playlist.id.clone(),
                                    ItemKind::Playlist,
                                    !playlist.is_starred,
                                ),
                            ),
                            SlotListEntry::Parent(_) => (Task::none(), PlaylistsAction::None),
                        }
                    } else {
                        (Task::none(), PlaylistsAction::None)
                    }
                }
                PlaylistsMessage::ClickSetRating(item_index, rating) => {
                    use nokkvi_data::utils::formatters::compute_rating_toggle;
                    match self
                        .expansion
                        .get_entry_at(item_index, playlists, |p| &p.id)
                    {
                        Some(SlotListEntry::Parent(playlist)) if self.annotations => {
                            let current = playlist.rating.unwrap_or(0) as usize;
                            (
                                Task::none(),
                                PlaylistsAction::SetRating(
                                    playlist.id.clone(),
                                    ItemKind::Playlist,
                                    compute_rating_toggle(current, rating),
                                ),
                            )
                        }
                        // A song's stars show in a list.
                        Some(SlotListEntry::Child(song, _)) => {
                            let current = song.rating.unwrap_or(0) as usize;
                            (
                                Task::none(),
                                PlaylistsAction::SetRating(
                                    song.id.clone(),
                                    ItemKind::Song,
                                    compute_rating_toggle(current, rating),
                                ),
                            )
                        }
                        // A server that rates no playlist, or no such row.
                        Some(SlotListEntry::Parent(_)) | None => {
                            (Task::none(), PlaylistsAction::None)
                        }
                    }
                }
                PlaylistsMessage::NavigateAndFilter(view, filter) => (
                    Task::none(),
                    PlaylistsAction::Common(CommonViewAction::NavigateAndFilter(view, filter)),
                ),
                PlaylistsMessage::NavigateAndExpandArtist(artist_id) => (
                    Task::none(),
                    PlaylistsAction::Common(CommonViewAction::NavigateAndExpandArtist(artist_id)),
                ),
                PlaylistsMessage::NavigateAndExpandAlbum(album_id) => (
                    Task::none(),
                    PlaylistsAction::Common(CommonViewAction::NavigateAndExpandAlbum(album_id)),
                ),
                PlaylistsMessage::NavigateAndExpandGenre(genre_name) => (
                    Task::none(),
                    PlaylistsAction::Common(CommonViewAction::NavigateAndExpandGenre(genre_name)),
                ),

                PlaylistsMessage::SetCustomArtwork(id, name) => {
                    (Task::none(), PlaylistsAction::SetCustomArtwork(id, name))
                }
                PlaylistsMessage::ResetCustomArtwork(id, name) => {
                    (Task::none(), PlaylistsAction::ResetCustomArtwork(id, name))
                }
                PlaylistsMessage::OpenDefaultPlaylistPicker => {
                    (Task::none(), PlaylistsAction::OpenDefaultPlaylistPicker)
                }
                PlaylistsMessage::NewPlaylistInEditor => {
                    (Task::none(), PlaylistsAction::NewPlaylistInEditor)
                }
                PlaylistsMessage::ToggleColumnVisible(col) => {
                    let new_value = self.column_visibility.toggle(col);
                    (
                        Task::none(),
                        PlaylistsAction::ColumnVisibilityChanged(col, new_value),
                    )
                }

                PlaylistsMessage::TrackRemovalSettled {
                    playlist_id,
                    removed,
                } => (
                    Task::none(),
                    PlaylistsAction::TrackRemovalSettled {
                        playlist_id,
                        removed,
                    },
                ),
                PlaylistsMessage::NewSmartPlaylist => {
                    (Task::none(), PlaylistsAction::NewSmartPlaylist)
                }
                PlaylistsMessage::ImportNsp => (Task::none(), PlaylistsAction::ImportNsp),
                PlaylistsMessage::RetryCapsFetch => (Task::none(), PlaylistsAction::RetryCapsFetch),
                PlaylistsMessage::ContextMenuAction(clicked_idx, entry) => (
                    Task::none(),
                    self.track_menu_action(clicked_idx, entry, playlists),
                ),
                PlaylistsMessage::PlaylistContextAction(
                    row,
                    PlaylistContextEntry::Library(LibraryContextEntry::Unfold { .. }),
                ) => self.update(PlaylistsMessage::FocusAndExpand(row), total_items, playlists),
                PlaylistsMessage::PlaylistContextAction(clicked_idx, entry) => (
                    Task::none(),
                    self.playlist_menu_action(clicked_idx, entry, playlists),
                ),
                // Routed up to root in `handle_playlists` before this match runs.
                PlaylistsMessage::SetOpenMenu(_)
                | PlaylistsMessage::List(_)
                | PlaylistsMessage::Roulette
                | PlaylistsMessage::ArtworkColumnDrag(_)
                | PlaylistsMessage::ArtworkColumnVerticalDrag(_)
                // Handled by `impl_expansion_update!` above.
                | PlaylistsMessage::SlotList(_)
                | PlaylistsMessage::ExpandCenter
                | PlaylistsMessage::CollapseExpansion
                | PlaylistsMessage::TracksLoaded(..)
                | PlaylistsMessage::SortModeSelected(_)
                | PlaylistsMessage::ToggleSortOrder
                | PlaylistsMessage::SearchQueryChanged(_)
                | PlaylistsMessage::SearchFocused(_) => (Task::none(), PlaylistsAction::None),
            },
        }
    }
}
