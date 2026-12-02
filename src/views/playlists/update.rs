//! Playlists view — `impl PlaylistsPage { fn update }`.
//!
//! Handler for `PlaylistsMessage`. View rendering lives in `view.rs`;
//! types live in `mod.rs`.

use iced::Task;
use nokkvi_data::{
    backend::{playlists::PlaylistUIViewData, songs::SongUIViewData},
    types::{ItemKind, batch::BatchItem, info_modal::InfoModalItem, trawl::TrawlSeed},
};

use super::{
    super::expansion::SlotListEntry, PlaylistContextEntry, PlaylistsAction, PlaylistsMessage,
    PlaylistsPage,
};
use crate::widgets::context_menu::LibraryContextEntry;

type PlaylistsRow<'a> = SlotListEntry<&'a PlaylistUIViewData, &'a SongUIViewData>;

impl PlaylistsPage {
    /// What a row stands for in a play / queue / playlist batch.
    fn batch_item(row: PlaylistsRow<'_>) -> BatchItem {
        match row {
            SlotListEntry::Parent(playlist) => BatchItem::Playlist(playlist.id.clone()),
            SlotListEntry::Child(song, _) => BatchItem::Song(Box::new(song.clone().into())),
        }
    }

    /// The Trawl seed a row adds to the crate.
    fn trawl_seed(row: PlaylistsRow<'_>) -> TrawlSeed {
        match row {
            SlotListEntry::Parent(playlist) => TrawlSeed::from_playlist(
                playlist.id.clone(),
                playlist.name.clone(),
                playlist.song_count,
            ),
            SlotListEntry::Child(song, _) => TrawlSeed::from_song(song.clone().into()),
        }
    }

    /// The rows a batch menu entry acts on: the selection when the clicked
    /// row is part of it, else the clicked row alone (clears the selection).
    fn menu_targets<'a>(
        &'a mut self,
        clicked_idx: usize,
        playlists: &'a [PlaylistUIViewData],
    ) -> impl Iterator<Item = PlaylistsRow<'a>> + 'a {
        let targets = self.common.get_batch_target_indices(clicked_idx);
        self.expansion.rows_at(targets, playlists, |p| &p.id)
    }

    /// Resolve a click in an expanded track row's menu (the shared library
    /// entries). Batch entries act on the selection when the clicked row is
    /// part of it; the rest act on the clicked row alone.
    fn track_menu_action(
        &mut self,
        clicked_idx: usize,
        entry: LibraryContextEntry,
        playlists: &[PlaylistUIViewData],
    ) -> PlaylistsAction {
        use LibraryContextEntry as Entry;
        let row = self
            .expansion
            .get_entry_at(clicked_idx, playlists, |p| &p.id);
        match (entry, row) {
            (Entry::ShufflePlay, _) => PlaylistsAction::PlayBatch(
                self.menu_targets(clicked_idx, playlists)
                    .map(Self::batch_item)
                    .collect(),
                true,
            ),
            (Entry::AddToQueue, _) => PlaylistsAction::AddBatchToQueue(
                self.menu_targets(clicked_idx, playlists)
                    .map(Self::batch_item)
                    .collect(),
            ),
            (Entry::AddToPlaylist, _) => PlaylistsAction::AddBatchToPlaylist(
                self.menu_targets(clicked_idx, playlists)
                    .map(Self::batch_item)
                    .collect(),
            ),
            (Entry::AddToMix, _) => PlaylistsAction::AddBatchToMix(
                self.menu_targets(clicked_idx, playlists)
                    .map(Self::trawl_seed)
                    .collect(),
            ),
            (Entry::InstantMix, _) => crate::app_message::MixRequest::from_seeds(
                self.menu_targets(clicked_idx, playlists)
                    .map(Self::trawl_seed)
                    .collect(),
            )
            .map_or(PlaylistsAction::None, PlaylistsAction::InstantMix),
            (Entry::GetInfo, Some(SlotListEntry::Child(song, _))) => {
                PlaylistsAction::ShowInfo(Box::new(InfoModalItem::from_song_view_data(song)))
            }
            // Single-row and ordinal-addressed (never id-addressed: a
            // playlist can hold the same song twice). Position is 1-based on
            // the wire. Smart parents never offer the entry.
            (Entry::RemoveFromPlaylist, Some(SlotListEntry::Child(song, playlist_id))) => {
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
            (Entry::SimilarArtists, Some(SlotListEntry::Child(song, _))) => {
                PlaylistsAction::SimilarArtists(crate::views::ArtistRef::of_song(
                    song.artist_id.as_ref(),
                    &song.artist,
                ))
            }
            // Playlist rows use `playlist_menu_action`; track rows here offer
            // neither a folder nor Find Similar / Top Songs, and the rest are
            // other views' entries.
            (
                Entry::GetInfo | Entry::RemoveFromPlaylist | Entry::SimilarArtists,
                Some(SlotListEntry::Parent(_)) | None,
            )
            | (
                Entry::ShowInFolder
                | Entry::FindSimilar
                | Entry::TopSongs
                | Entry::Separator
                | Entry::ReplaceQueueWithAllFound
                | Entry::AddAllFoundToQueue
                | Entry::AddAllFoundToPlaylist,
                _,
            ) => PlaylistsAction::None,
        }
    }

    /// Resolve a click in a playlist row's menu. Instant Mix / Add to Queue /
    /// Add to Mix act on the selection when the clicked row is part of it;
    /// the rest act on the clicked playlist alone.
    fn playlist_menu_action(
        &mut self,
        clicked_idx: usize,
        entry: PlaylistContextEntry,
        playlists: &[PlaylistUIViewData],
    ) -> PlaylistsAction {
        use LibraryContextEntry as Entry;
        use PlaylistContextEntry as Pl;
        let row = self
            .expansion
            .get_entry_at(clicked_idx, playlists, |p| &p.id);
        match (entry, row) {
            (Pl::Library(Entry::AddToQueue), _) => PlaylistsAction::AddBatchToQueue(
                self.menu_targets(clicked_idx, playlists)
                    .map(Self::batch_item)
                    .collect(),
            ),
            (Pl::Library(Entry::AddToMix), _) => PlaylistsAction::AddBatchToMix(
                self.menu_targets(clicked_idx, playlists)
                    .map(Self::trawl_seed)
                    .collect(),
            ),
            (Pl::Library(Entry::InstantMix), _) => crate::app_message::MixRequest::from_seeds(
                self.menu_targets(clicked_idx, playlists)
                    .map(Self::trawl_seed)
                    .collect(),
            )
            .map_or(PlaylistsAction::None, PlaylistsAction::InstantMix),
            (Pl::Library(Entry::GetInfo), Some(SlotListEntry::Parent(playlist))) => {
                PlaylistsAction::ShowInfo(Box::new(InfoModalItem::from_playlist_view_data(
                    playlist,
                )))
            }
            (Pl::Delete, Some(SlotListEntry::Parent(playlist))) => {
                PlaylistsAction::DeletePlaylist(playlist.id.clone())
            }
            (Pl::Rename, Some(SlotListEntry::Parent(playlist))) => {
                PlaylistsAction::RenamePlaylist(playlist.id.clone())
            }
            (Pl::EditPlaylist, Some(SlotListEntry::Parent(playlist))) => {
                PlaylistsAction::EditPlaylist(
                    playlist.id.clone(),
                    playlist.name.clone(),
                    playlist.comment.clone(),
                    playlist.public,
                )
            }
            (Pl::EditRules, Some(SlotListEntry::Parent(playlist))) => {
                PlaylistsAction::EditRules(playlist.id.clone())
            }
            (Pl::SetAsDefault, Some(SlotListEntry::Parent(playlist))) => {
                PlaylistsAction::SetAsDefaultPlaylist(playlist.id.clone(), playlist.name.clone())
            }
            (Pl::SetCustomArtwork, Some(SlotListEntry::Parent(playlist))) => {
                PlaylistsAction::SetCustomArtwork(playlist.id.clone(), playlist.name.clone())
            }
            (Pl::ResetArtwork, Some(SlotListEntry::Parent(playlist))) => {
                PlaylistsAction::ResetCustomArtwork(playlist.id.clone(), playlist.name.clone())
            }
            // Only playlist rows carry this menu, and it offers no other
            // library entries.
            (
                Pl::Library(Entry::GetInfo)
                | Pl::Delete
                | Pl::Rename
                | Pl::EditPlaylist
                | Pl::EditRules
                | Pl::SetAsDefault
                | Pl::SetCustomArtwork
                | Pl::ResetArtwork,
                Some(SlotListEntry::Child(..)) | None,
            )
            | (
                Pl::Library(
                    Entry::ShufflePlay
                    | Entry::AddToPlaylist
                    | Entry::Separator
                    | Entry::ShowInFolder
                    | Entry::FindSimilar
                    | Entry::TopSongs
                    | Entry::SimilarArtists
                    | Entry::RemoveFromPlaylist
                    | Entry::ReplaceQueueWithAllFound
                    | Entry::AddAllFoundToQueue
                    | Entry::AddAllFoundToPlaylist,
                )
                | Pl::Separator,
                _,
            ) => PlaylistsAction::None,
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
            sort_selected: PlaylistsMessage::SortModeSelected => PlaylistsAction::SortModeChanged,
            toggle_sort: PlaylistsMessage::ToggleSortOrder => PlaylistsAction::SortOrderChanged,
            search_changed: PlaylistsMessage::SearchQueryChanged => PlaylistsAction::SearchChanged,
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
            batch: |rows| rows.map(Self::batch_item).collect(),
            play_selection: PlaylistsAction::PlaySelection,
            add_to_queue: PlaylistsAction::AddBatchToQueue,
            refresh: PlaylistsAction::RefreshViewData,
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
                        // Only playlist rows carry the stars column.
                        Some(SlotListEntry::Parent(_) | SlotListEntry::Child(..)) | None => {
                            (Task::none(), PlaylistsAction::None)
                        }
                    }
                }
                PlaylistsMessage::NavigateAndFilter(view, filter) => (
                    Task::none(),
                    PlaylistsAction::NavigateAndFilter(view, filter),
                ),
                PlaylistsMessage::NavigateAndExpandArtist(artist_id) => (
                    Task::none(),
                    PlaylistsAction::NavigateAndExpandArtist(artist_id),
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
                PlaylistsMessage::PlaylistContextAction(clicked_idx, entry) => (
                    Task::none(),
                    self.playlist_menu_action(clicked_idx, entry, playlists),
                ),
                // Routed up to root in `handle_playlists` before this match runs.
                PlaylistsMessage::SetOpenMenu(_)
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
