//! Songs view — `impl SongsPage { fn update, fn sort_mode_to_api_string }`.
//!
//! Handler for `SongsMessage`. Songs is the only non-expansion slot-list
//! view, so this update fn does not use `impl_expansion_update!`.
//! View rendering lives in `view.rs`; types live in `mod.rs`.

use iced::Task;
use nokkvi_data::{
    backend::songs::SongUIViewData,
    types::{batch::BatchItem, info_modal::InfoModalItem, song::Song, trawl::TrawlSeed},
};

use super::{SongsAction, SongsMessage, SongsPage};
use crate::widgets::{
    SlotListPageAction, context_menu::LibraryContextEntry, view_header::SortMode,
};

impl SongsPage {
    /// Update internal state and return actions for root
    pub fn update(
        &mut self,
        message: SongsMessage,
        songs: &[SongUIViewData],
    ) -> (Task<SongsMessage>, SongsAction) {
        let total_items = songs.len();

        match message {
            SongsMessage::SlotList(msg) => {
                use crate::widgets::SlotListPageMessage;

                // For navigate up/down and set-offset, we need to trigger artwork loading
                // after the state mutation. Detect these cases before delegating.
                let needs_artwork_load = matches!(
                    msg,
                    SlotListPageMessage::NavigateUp
                        | SlotListPageMessage::NavigateDown
                        | SlotListPageMessage::SetOffset(_, _)
                );
                match self.common.handle(msg, total_items) {
                    SlotListPageAction::ActivateCenter(force) => {
                        if let Some(selected) = self.common.activation_batch() {
                            let payload = selected
                                .into_iter()
                                .filter_map(|index| songs.get(index))
                                .map(|s| BatchItem::Song(Box::new(s.clone().into())))
                                .collect();
                            (Task::none(), SongsAction::PlaySelection(payload, force))
                        } else if let Some(center_idx) =
                            self.common.get_center_item_index(total_items)
                        {
                            self.common.slot_list.flash_center();
                            (
                                Task::none(),
                                SongsAction::PlaySongFromIndex(center_idx, force),
                            )
                        } else {
                            (Task::none(), SongsAction::None)
                        }
                    }
                    SlotListPageAction::AddCenterToQueue => {
                        let target_indices = self.common.get_queue_target_indices(total_items);

                        if target_indices.is_empty() {
                            return (Task::none(), SongsAction::None);
                        }

                        let payload =
                            super::super::expansion::build_batch_payload(target_indices, |i| {
                                songs.get(i).map(|s| {
                                    let item: nokkvi_data::types::song::Song = s.clone().into();
                                    BatchItem::Song(Box::new(item))
                                })
                            });

                        (Task::none(), SongsAction::AddBatchToQueue(payload))
                    }
                    SlotListPageAction::SearchChanged(q) => {
                        (Task::none(), SongsAction::SearchChanged(q))
                    }
                    SlotListPageAction::SortModeChanged(m) => {
                        (Task::none(), SongsAction::SortModeChanged(m))
                    }
                    SlotListPageAction::SortOrderChanged(b) => {
                        (Task::none(), SongsAction::SortOrderChanged(b))
                    }
                    SlotListPageAction::RefreshViewData => {
                        (Task::none(), SongsAction::RefreshViewData)
                    }
                    SlotListPageAction::CenterOnPlaying => {
                        (Task::none(), SongsAction::CenterOnPlaying)
                    }
                    SlotListPageAction::None => {
                        // For navigation/set-offset actions, trigger artwork load for the
                        // new center item if one is now in focus.
                        if needs_artwork_load
                            && let Some(center_idx) = self.common.get_center_item_index(total_items)
                            && let Some(song) = songs.get(center_idx)
                            && let Some(key) = crate::views::song_cover_key(song)
                        {
                            return (Task::none(), SongsAction::LoadLargeArtwork(key.to_owned()));
                        }
                        (Task::none(), SongsAction::None)
                    }
                }
            }

            SongsMessage::ClickSetRating(item_index, rating) => {
                if let Some(song) = songs.get(item_index) {
                    use nokkvi_data::utils::formatters::compute_rating_toggle;
                    let current = song.rating.unwrap_or(0) as usize;
                    let new_rating = compute_rating_toggle(current, rating);
                    (
                        Task::none(),
                        SongsAction::SetRating(song.id.clone(), new_rating),
                    )
                } else {
                    (Task::none(), SongsAction::None)
                }
            }
            SongsMessage::ClickToggleStar(item_index) => {
                if let Some(song) = songs.get(item_index) {
                    return (
                        Task::none(),
                        SongsAction::ToggleStar(song.id.clone(), !song.is_starred),
                    );
                }
                (Task::none(), SongsAction::None)
            }
            SongsMessage::ContextMenuAction(clicked_idx, entry) => (
                Task::none(),
                self.context_menu_action(clicked_idx, entry, songs),
            ),

            // Routed up to root in `handle_songs` before this match runs;
            // arm exists only for exhaustiveness.
            SongsMessage::SetOpenMenu(_)
            | SongsMessage::Roulette
            | SongsMessage::ArtworkColumnDrag(_)
            | SongsMessage::ArtworkColumnVerticalDrag(_) => (Task::none(), SongsAction::None),
            SongsMessage::RefreshArtwork(album_id) => {
                (Task::none(), SongsAction::RefreshArtwork(album_id))
            }
            SongsMessage::NavigateAndFilter(view, filter) => {
                (Task::none(), SongsAction::NavigateAndFilter(view, filter))
            }
            SongsMessage::NavigateAndExpandAlbum(album_id) => {
                (Task::none(), SongsAction::NavigateAndExpandAlbum(album_id))
            }
            SongsMessage::NavigateAndExpandArtist(artist_id) => (
                Task::none(),
                SongsAction::NavigateAndExpandArtist(artist_id),
            ),
            SongsMessage::NavigateAndExpandGenre(genre_name) => (
                Task::none(),
                SongsAction::NavigateAndExpandGenre(genre_name),
            ),
            SongsMessage::ToggleColumnVisible(col) => {
                let new_value = self.column_visibility.toggle(col);
                (
                    Task::none(),
                    SongsAction::ColumnVisibilityChanged(col, new_value),
                )
            }
        }
    }

    /// The rows a batch menu entry acts on: the selection when the clicked
    /// row is part of it, else the clicked row alone. Clears the selection,
    /// so it runs once, and only for an entry that takes the batch.
    fn menu_targets<'a>(
        &mut self,
        clicked_idx: usize,
        songs: &'a [SongUIViewData],
    ) -> impl Iterator<Item = Song> + 'a {
        self.common
            .get_batch_target_indices(clicked_idx)
            .into_iter()
            .filter_map(|i| songs.get(i))
            .map(|song| song.clone().into())
    }

    /// Resolve a row-menu click on row `clicked_idx`. Batch entries act on
    /// the selection when the clicked row is part of it; the rest act on the
    /// clicked row alone and leave the selection as it is.
    fn context_menu_action(
        &mut self,
        clicked_idx: usize,
        entry: LibraryContextEntry,
        songs: &[SongUIViewData],
    ) -> SongsAction {
        use LibraryContextEntry as Entry;
        let Some(song) = songs.get(clicked_idx) else {
            return SongsAction::None;
        };
        let batch_item = |song| BatchItem::Song(Box::new(song));
        match entry {
            Entry::ShufflePlay => SongsAction::PlayBatch(
                self.menu_targets(clicked_idx, songs)
                    .map(batch_item)
                    .collect(),
                true,
            ),
            Entry::AddToQueue => SongsAction::AddBatchToQueue(
                self.menu_targets(clicked_idx, songs)
                    .map(batch_item)
                    .collect(),
            ),
            Entry::AddToPlaylist => SongsAction::AddBatchToPlaylist(
                self.menu_targets(clicked_idx, songs)
                    .map(batch_item)
                    .collect(),
            ),
            Entry::AddToMix => SongsAction::AddBatchToMix(
                self.menu_targets(clicked_idx, songs)
                    .map(TrawlSeed::from_song)
                    .collect(),
            ),
            Entry::InstantMix => crate::app_message::MixRequest::from_seeds(
                self.menu_targets(clicked_idx, songs)
                    .map(TrawlSeed::from_song)
                    .collect(),
            )
            .map_or(SongsAction::None, SongsAction::InstantMix),
            Entry::GetInfo => {
                SongsAction::ShowInfo(Box::new(InfoModalItem::from_song_view_data(song)))
            }
            Entry::ShowInFolder => SongsAction::ShowInFolder(song.path.clone()),
            Entry::FindSimilar => SongsAction::FindSimilar(song.id.clone(), song.title.clone()),
            // A track without an artist has no top songs.
            Entry::TopSongs if song.artist.is_empty() => SongsAction::None,
            Entry::TopSongs => SongsAction::TopSongs(song.artist.clone(), song.artist_id.clone()),
            Entry::SimilarArtists => SongsAction::SimilarArtists(
                crate::views::ArtistRef::of_song(song.artist_id.as_ref(), &song.artist),
            ),
            Entry::Separator
            | Entry::ReplaceQueueWithAllFound
            | Entry::AddAllFoundToQueue
            | Entry::AddAllFoundToPlaylist
            // Playlist-child-only entry — never emitted here.
            | Entry::RemoveFromPlaylist => SongsAction::None,
        }
    }

    /// Convert SortMode to API string for ViewModel.
    /// Thin shim — the unified mapping lives in `views/sort_api.rs`.
    pub fn sort_mode_to_api_string(sort_mode: SortMode) -> &'static str {
        super::super::sort_api::sort_mode_to_api_string(crate::View::Songs, sort_mode)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::views::songs::SongsColumn;

    #[test]
    fn songs_toggle_column_visible_flips_state_and_emits_action() {
        let mut page = SongsPage::default();
        let empty: Vec<SongUIViewData> = vec![];
        let (_t, action) = page.update(
            SongsMessage::ToggleColumnVisible(SongsColumn::Plays),
            &empty,
        );
        assert!(page.column_visibility.plays);
        assert!(matches!(
            action,
            SongsAction::ColumnVisibilityChanged(SongsColumn::Plays, true)
        ));

        // Genre default is off → toggle ON, message carries Genre+true.
        let (_t, action) = page.update(
            SongsMessage::ToggleColumnVisible(SongsColumn::Genre),
            &empty,
        );
        assert!(page.column_visibility.genre);
        assert!(matches!(
            action,
            SongsAction::ColumnVisibilityChanged(SongsColumn::Genre, true)
        ));
    }

    #[test]
    fn songs_slot_list_sort_mode_selected_updates_state_and_emits_action() {
        use crate::widgets::{SlotListPageMessage, view_header::SortMode};
        let mut page = SongsPage::default();
        let empty: Vec<SongUIViewData> = vec![];
        let (_t, action) = page.update(
            SongsMessage::SlotList(SlotListPageMessage::SortModeSelected(SortMode::MostPlayed)),
            &empty,
        );
        assert_eq!(page.common.current_sort_mode, SortMode::MostPlayed);
        assert!(matches!(
            action,
            SongsAction::SortModeChanged(SortMode::MostPlayed)
        ));
    }

    /// Five songs with rows 1 and 3 ticked.
    fn page_with_ticks() -> (SongsPage, Vec<SongUIViewData>) {
        let mut page = SongsPage::default();
        let songs: Vec<SongUIViewData> = (0..5)
            .map(|i| crate::test_helpers::make_song(&format!("s{i}"), &format!("Song {i}"), "A"))
            .collect();
        page.common.handle_selection_toggle(1, songs.len());
        page.common.handle_selection_toggle(3, songs.len());
        (page, songs)
    }

    /// Get Info and its like act on the clicked row alone, so they have no
    /// use for the ticks and leave them, on a ticked row or beside them.
    #[test]
    fn a_single_row_menu_entry_keeps_the_ticked_rows() {
        use crate::widgets::context_menu::LibraryContextEntry as Entry;
        for clicked in [1, 2] {
            for entry in [
                Entry::GetInfo,
                Entry::ShowInFolder,
                Entry::FindSimilar,
                Entry::TopSongs,
                Entry::SimilarArtists,
            ] {
                let (mut page, songs) = page_with_ticks();

                let (_t, action) =
                    page.update(SongsMessage::ContextMenuAction(clicked, entry), &songs);

                assert!(!matches!(action, SongsAction::None), "{entry:?}");
                assert_eq!(
                    page.common.activation_batch(),
                    Some(vec![1, 3]),
                    "{entry:?} on row {clicked}"
                );
            }
        }
    }

    /// A batch entry on a ticked row takes every ticked row, and the
    /// selection is spent.
    #[test]
    fn a_batch_menu_entry_acts_on_the_ticked_rows() {
        use crate::widgets::context_menu::LibraryContextEntry as Entry;
        let (mut page, songs) = page_with_ticks();
        let (_t, action) = page.update(
            SongsMessage::ContextMenuAction(3, Entry::AddToQueue),
            &songs,
        );
        let SongsAction::AddBatchToQueue(payload) = action else {
            panic!("Add to Queue adds");
        };
        assert_eq!(payload.items.len(), 2);
        assert_eq!(page.common.activation_batch(), None);

        let (mut page, songs) = page_with_ticks();
        let (_t, action) = page.update(SongsMessage::ContextMenuAction(3, Entry::AddToMix), &songs);
        let SongsAction::AddBatchToMix(seeds) = action else {
            panic!("Add to Mix adds");
        };
        assert_eq!(seeds.len(), 2);
    }
}
