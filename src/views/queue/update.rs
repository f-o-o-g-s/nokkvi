//! Queue view — `impl QueuePage { fn update }`.
//!
//! Handler for `QueueMessage`. Queue does not use `impl_expansion_update!`
//! and carries no `CommonViewAction`: the queue's action enum
//! tracks queue-specific concerns (drag reorder, playlist edit/save, etc.)
//! that are entirely separate from the library views.
//!
//! View rendering lives in `view.rs`; types live in `mod.rs`.

use iced::Task;
use nokkvi_data::backend::queue::QueueSongUIViewData;
use tracing::{debug, trace};

use super::{QueueAction, QueueContextEntry, QueueMessage, QueuePage};
use crate::{
    views::row_menu::{MenuRow, SongRow, row_action},
    widgets::{
        SlotListPageAction, context_menu::LibraryContextEntry, drag_column::DragEvent,
        slot_list::SlotRows,
    },
};

impl QueuePage {
    /// The rows a context-menu action targets (the selection when the
    /// clicked row is in it, else just that row), as per-row `entry_id`s;
    /// clears the selection.
    ///
    /// Filtered indices are resolved to `entry_id`s at this boundary so
    /// downstream code is both index-free *and* duplicate-aware: two rows of
    /// the same song_id carry distinct entry_ids, so a right-click targets a
    /// single row without taking sibling duplicates with it.
    fn take_context_entry_ids(
        &mut self,
        clicked_idx: usize,
        queue_songs: &(impl SlotRows<QueueSongUIViewData> + ?Sized),
    ) -> Vec<u64> {
        let target_indices = self.common.evaluate_context_menu(clicked_idx);
        self.common.clear_multi_selection();
        target_indices
            .iter()
            .filter_map(|&idx| queue_songs.row(idx).map(|s| s.entry_id))
            .collect()
    }

    /// Resolve a shared library entry clicked on row `clicked_idx`
    /// (`views::row_menu`): the rows the queue shows, so `queue_songs` is
    /// the filtered list under a search.
    fn library_menu_action(
        &mut self,
        clicked_idx: usize,
        entry: LibraryContextEntry,
        queue_songs: &(impl SlotRows<QueueSongUIViewData> + ?Sized),
    ) -> QueueAction {
        let targets = self.common.menu_targets(clicked_idx, entry);
        let Some(song) = queue_songs.row(clicked_idx) else {
            return QueueAction::None;
        };
        let targets: Vec<MenuRow<'_>> = targets
            .into_iter()
            .filter_map(|i| queue_songs.row(i))
            .map(|song| MenuRow::Song(SongRow::Queued(song)))
            .collect();
        row_action(entry, MenuRow::Song(SongRow::Queued(song)), &targets)
            .map_or(QueueAction::None, QueueAction::Row)
    }

    /// Update internal state and return actions for root
    pub fn update(
        &mut self,
        message: QueueMessage,
        queue_songs: &(impl SlotRows<QueueSongUIViewData> + ?Sized),
    ) -> (Task<QueueMessage>, QueueAction) {
        let total_items = queue_songs.row_count();
        match message {
            QueueMessage::SlotList(msg) => {
                match self.common.handle(msg, total_items) {
                    SlotListPageAction::ActivateCenter(_) => {
                        // Play the centered song (the queue is already the play order,
                        // so a one-shot Shuffle Play directive does not apply here)
                        if let Some(center_idx) = self.common.get_center_item_index(total_items) {
                            self.common.slot_list.flash_center();
                            (Task::none(), QueueAction::PlaySong(center_idx))
                        } else {
                            (Task::none(), QueueAction::None)
                        }
                    }
                    SlotListPageAction::SearchChanged(q) => {
                        (Task::none(), QueueAction::SearchChanged(q))
                    }
                    SlotListPageAction::SortOrderChanged(b) => {
                        (Task::none(), QueueAction::SortOrderChanged(b))
                    }
                    // Queue has no AddCenterToQueue / RefreshViewData / CenterOnPlaying / SortModeChanged
                    // via SlotList arm (SortModeSelected stays per-view with QueueSortMode).
                    SlotListPageAction::None
                    | SlotListPageAction::AddCenterToQueue
                    | SlotListPageAction::RefreshViewData
                    | SlotListPageAction::CenterOnPlaying
                    | SlotListPageAction::SortModeChanged(_) => (Task::none(), QueueAction::None),
                }
            }
            QueueMessage::FocusCurrentPlaying(entry_id, flash) => {
                // Auto-scroll slot list to center the currently playing row by
                // its per-row entry_id (drift-immune across optimistic mutations).
                trace!(
                    " [QUEUE PAGE] FocusCurrentPlaying(entry_id={}) called, current_offset={}",
                    entry_id, self.common.slot_list.viewport_offset
                );
                (Task::none(), QueueAction::FocusOnSong(entry_id, flash))
            }
            QueueMessage::NavigateAndFilter(view, filter) => {
                (Task::none(), QueueAction::NavigateAndFilter(view, filter))
            }
            QueueMessage::NavigateAndExpandAlbum(album_id) => {
                (Task::none(), QueueAction::NavigateAndExpandAlbum(album_id))
            }
            QueueMessage::NavigateAndExpandArtist(artist_id) => (
                Task::none(),
                QueueAction::NavigateAndExpandArtist(artist_id),
            ),
            QueueMessage::NavigateAndExpandGenre(genre_name) => (
                Task::none(),
                QueueAction::NavigateAndExpandGenre(genre_name),
            ),
            QueueMessage::SortModeSelected(sort_mode) => {
                self.queue_sort_mode = sort_mode;
                (Task::none(), QueueAction::SortModeChanged(sort_mode))
            }
            QueueMessage::GroupAlbums => (Task::none(), QueueAction::GroupAlbums),
            QueueMessage::RestoreOrder => (Task::none(), QueueAction::RestoreOrder),
            QueueMessage::ToggleColumnVisible(col) => {
                let new_value = self.column_visibility.toggle(col);
                (
                    Task::none(),
                    QueueAction::ColumnVisibilityChanged(col, new_value),
                )
            }
            QueueMessage::ToggleListColumn(column) => {
                let shown = self.toggle_list_column(column);
                (Task::none(), QueueAction::ListColumnChanged(column, shown))
            }

            // Routed up to root in `handle_queue` before this match runs;
            // arm exists only for exhaustiveness.
            QueueMessage::SetOpenMenu(_)
            | QueueMessage::Roulette
            | QueueMessage::ArtworkColumnDrag(_)
            | QueueMessage::ArtworkColumnVerticalDrag(_)
            // Intercepted by `handle_queue`'s pointer-motion fast path, which
            // returns before the page's `update` runs — the wheel touches only
            // the lyrics overlay, never the queue's selection or viewport.
            | QueueMessage::LyricsWheel(_) => (Task::none(), QueueAction::None),
            QueueMessage::OpenDefaultPlaylistPicker => {
                (Task::none(), QueueAction::OpenDefaultPlaylistPicker)
            }
            QueueMessage::OpenTrawl => (Task::none(), QueueAction::OpenTrawl),
            QueueMessage::PushQueue => (Task::none(), QueueAction::PushQueue),
            QueueMessage::PullQueue => (Task::none(), QueueAction::PullQueue),
            QueueMessage::ClickSetRating(item_index, rating) => {
                if let Some(song) = queue_songs.row(item_index) {
                    use nokkvi_data::utils::formatters::compute_rating_toggle;
                    let current = song.rating.unwrap_or(0) as usize;
                    let new_rating = compute_rating_toggle(current, rating);
                    (
                        Task::none(),
                        QueueAction::SetRating(song.id.clone(), new_rating),
                    )
                } else {
                    (Task::none(), QueueAction::None)
                }
            }
            QueueMessage::ClickToggleStar(item_index) => {
                if let Some(song) = queue_songs.row(item_index) {
                    (
                        Task::none(),
                        QueueAction::ToggleStar(song.id.clone(), !song.starred),
                    )
                } else {
                    (Task::none(), QueueAction::None)
                }
            }
            QueueMessage::DragReorder(drag_event) => {
                // Drag is allowed in any sort mode, but blocked during active search
                let drag_allowed = self.common.search_query.is_empty();

                match drag_event {
                    DragEvent::Picked { .. } if !drag_allowed => {
                        // A search activated since the drag began; drop any
                        // half-captured source (and live ghost/scroll state) so a
                        // later (search-cleared) drop can't consume stale state.
                        self.clear_drag();
                        (
                            Task::none(),
                            QueueAction::ShowToast("Clear search to reorder queue".to_string()),
                        )
                    }
                    DragEvent::Dropped {
                        index,
                        target_index,
                    } if drag_allowed => {
                        // SOURCE: snapshotted by per-row entry_id at PICK time, so
                        // it survives a mid-drag viewport shift (playback
                        // auto-follow re-centering) or a queue reload. The frozen
                        // pick SLOT (`index`) is intentionally unused.
                        let _ = index;
                        let source = self.drag_source.take();
                        // Gesture ended — clear the live ghost/scroll state
                        // (`source` already taken above).
                        self.clear_drag();

                        // DESTINATION: follows the live cursor against the CURRENT
                        // viewport. `slot_to_item` reads the stored slot_count,
                        // which `handle_queue` resyncs immediately before this
                        // update from `queue_effective_chrome`, the helper and
                        // inputs the view renders with — so it equals the
                        // rendered count (detail block, select bar, split pane,
                        // collapsed toolbar) and the boundary `effective_center`
                        // matches the rows on screen. A past-end /
                        // empty-area drop maps to `None`; treat it as "append at
                        // end", mirroring the cross-pane `HoveredSlot::Empty` drop.
                        let to = self
                            .common
                            .slot_list
                            .slot_to_item_index_for_drop(target_index, total_items)
                            .unwrap_or(total_items);

                        debug!(
                            "\u{1f4e6} [QUEUE] Drag drop: target slot {} \u{2192} item {} \
                             (source rows {:?}, viewport_offset={}, slot_count={}, total={})",
                            target_index,
                            to,
                            source.as_deref().map(<[u64]>::len),
                            self.common.slot_list.viewport_offset,
                            self.common.slot_list.slot_count,
                            total_items,
                        );

                        match source {
                            // Multi-selection batch drag.
                            Some(ids) if ids.len() > 1 => (
                                Task::none(),
                                QueueAction::MoveBatch {
                                    entry_ids: ids,
                                    target: to,
                                },
                            ),
                            // Single-row drag.
                            Some(ids) => match ids.first() {
                                Some(&source_entry_id) => (
                                    Task::none(),
                                    QueueAction::MoveItem {
                                        source_entry_id,
                                        to,
                                    },
                                ),
                                None => (Task::none(), QueueAction::None),
                            },
                            None => {
                                debug!(
                                    "\u{1f4e6} [QUEUE] Drag drop with no captured source, ignoring"
                                );
                                (Task::none(), QueueAction::None)
                            }
                        }
                    }
                    DragEvent::Picked { index } if drag_allowed => {
                        // Snapshot the dragged source row(s) by per-row entry_id
                        // NOW. `slot_to_item_index` reads the stored slot_count,
                        // which `handle_queue` resyncs immediately before this
                        // update from the same chrome helper and inputs the view
                        // renders with, so it maps to the row under the cursor.
                        // The entry_id snapshot then survives any later viewport
                        // shift.
                        if let Some(items) =
                            self.common.slot_list.items_at_slot(index, total_items)
                        {
                            let item_index = items.start;
                            // A header drags its whole album.
                            let selected = &self.common.slot_list.selected_indices;
                            if items.len() > 1 && !items.clone().all(|i| selected.contains(&i)) {
                                self.common.handle_range_click(
                                    items,
                                    total_items,
                                    iced::keyboard::Modifiers::empty(),
                                );
                            }
                            // A multi-selection drag moves the whole batch only
                            // when the picked row is one of the selected rows.
                            let is_batch = self.common.slot_list.selected_indices.len() > 1
                                && self.common.slot_list.selected_indices.contains(&item_index);
                            if is_batch {
                                let ids: Vec<u64> = self
                                    .common
                                    .slot_list
                                    .selected_indices
                                    .iter()
                                    .filter_map(|&i| queue_songs.row(i).map(|s| s.entry_id))
                                    .collect();
                                self.drag_source = (!ids.is_empty()).then_some(ids);
                            } else {
                                // Single drag: highlight only this row and
                                // capture its identity. Ticks elsewhere go,
                                // or the drop would leave them on other songs.
                                self.common.clear_multi_selection();
                                self.common.slot_list.set_selected(item_index, total_items);
                                self.drag_source =
                                    queue_songs.row(item_index).map(|s| vec![s.entry_id]);
                            }
                        } else {
                            // Picked an empty/padding slot — nothing to drag.
                            self.drag_source = None;
                        }
                        (Task::none(), QueueAction::None)
                    }
                    // Cursor moved during an active drag: track the live cursor,
                    // edge band, and drop-target slot for the floating ghost +
                    // tick auto-scroll (`track_drag_motion`). The root handler
                    // calls the same method from its pointer-motion fast path, so
                    // this arm serves page-level callers. This explicit arm MUST
                    // precede the `_` catch-all, which would otherwise clear the
                    // captured source on every cursor move.
                    DragEvent::Dragged {
                        cursor,
                        edge,
                        target_slot,
                    } => {
                        self.track_drag_motion(cursor, edge, target_slot);
                        (Task::none(), QueueAction::None)
                    }
                    // Dropped while a search is active: swallow it and clear all
                    // stale drag state so a later drop can't replay it.
                    _ => {
                        self.clear_drag();
                        (Task::none(), QueueAction::None)
                    }
                }
            }
            QueueMessage::ContextMenuAction(clicked_idx, entry) => match entry {
                QueueContextEntry::Play => {
                    self.common.handle_set_offset(clicked_idx, total_items);
                    (Task::none(), QueueAction::PlaySong(clicked_idx))
                }
                QueueContextEntry::RemoveFromQueue => (
                    Task::none(),
                    QueueAction::RemoveFromQueue(
                        self.take_context_entry_ids(clicked_idx, queue_songs),
                    ),
                ),
                QueueContextEntry::PlayNext => (
                    Task::none(),
                    QueueAction::PlayNext(self.take_context_entry_ids(clicked_idx, queue_songs)),
                ),
                QueueContextEntry::Separator => (Task::none(), QueueAction::None),
                // A whole-queue action: neither the clicked row nor the
                // selection narrows it, and the selection's indices shift.
                QueueContextEntry::RemoveDuplicates => {
                    self.common.clear_multi_selection();
                    (Task::none(), QueueAction::RemoveDuplicates)
                }
                QueueContextEntry::SaveAsPlaylist => (Task::none(), QueueAction::SaveAsPlaylist),
                QueueContextEntry::OpenBrowsingPanel => {
                    (Task::none(), QueueAction::OpenBrowsingPanel)
                }
                QueueContextEntry::Library(entry) => (
                    Task::none(),
                    self.library_menu_action(clicked_idx, entry, queue_songs),
                ),
            },
            QueueMessage::AlbumMenuAction(items, entry) => {
                // The row menu acts on the selection when the clicked row is in
                // it, so the album is selected and the entry runs on its first
                // row. Play starts that row and leaves the selection alone.
                let selected = &self.common.slot_list.selected_indices;
                if !matches!(entry, QueueContextEntry::Play)
                    && !items.clone().all(|i| selected.contains(&i))
                {
                    self.common.handle_range_click(
                        items.clone(),
                        total_items,
                        iced::keyboard::Modifiers::empty(),
                    );
                }
                self.update(
                    QueueMessage::ContextMenuAction(items.start, entry),
                    queue_songs,
                )
            }
            QueueMessage::SetLayout(layout) => (Task::none(), QueueAction::SetLayout(layout)),
            QueueMessage::SetRowHeight(height) => {
                (Task::none(), QueueAction::SetRowHeight(height))
            }
            QueueMessage::SetSpacing(spacing) => (Task::none(), QueueAction::SetSpacing(spacing)),
            QueueMessage::EditPlaylist => (Task::none(), QueueAction::EditPlaylist),
            QueueMessage::QuickSavePlaylist => (Task::none(), QueueAction::SaveAsPlaylist),
            QueueMessage::EnterTheater => (Task::none(), QueueAction::EnterTheater),
            QueueMessage::SetBarOverCover(on) => (Task::none(), QueueAction::SetBarOverCover(on)),
            QueueMessage::SetBarOverCoverStyle(style) => {
                (Task::none(), QueueAction::SetBarOverCoverStyle(style))
            }
            QueueMessage::SetBarOverCoverAutoHide(on) => {
                (Task::none(), QueueAction::SetBarOverCoverAutoHide(on))
            }
            QueueMessage::Milkdrop(control) => (Task::none(), QueueAction::Milkdrop(control)),
            QueueMessage::RefreshArtwork(album_id) => {
                (Task::none(), QueueAction::RefreshArtwork(album_id))
            }
            QueueMessage::PlaylistStripHoverEnter(zone) => (
                self.playlist_strip_hover_edge(zone, true),
                QueueAction::None,
            ),
            QueueMessage::PlaylistStripHoverExit(zone) => (
                self.playlist_strip_hover_edge(zone, false),
                QueueAction::None,
            ),
            QueueMessage::PlaylistStripHoverSettled(generation) => {
                if generation == self.playlist_strip_hover_gen {
                    self.playlist_strip_expanded = self.playlist_strip_hovered();
                }
                (Task::none(), QueueAction::None)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::views::queue::QueueColumn;

    #[test]
    fn toggle_column_visible_flips_state() {
        let mut page = QueuePage::default();
        let songs: Vec<QueueSongUIViewData> = Vec::new();

        // Stars: true → false → true.
        let (_t, action) = page.update(
            QueueMessage::ToggleColumnVisible(QueueColumn::Stars),
            &songs,
        );
        assert!(!page.column_visibility.stars);
        assert!(matches!(
            action,
            QueueAction::ColumnVisibilityChanged(QueueColumn::Stars, false)
        ));

        let (_t, action) = page.update(
            QueueMessage::ToggleColumnVisible(QueueColumn::Stars),
            &songs,
        );
        assert!(page.column_visibility.stars);
        assert!(matches!(
            action,
            QueueAction::ColumnVisibilityChanged(QueueColumn::Stars, true)
        ));

        // Album and Duration use the same path, just spot-check Album.
        let (_t, _action) = page.update(
            QueueMessage::ToggleColumnVisible(QueueColumn::Album),
            &songs,
        );
        assert!(page.column_visibility.album);

        // Genre default is off → toggle ON, message carries Genre+true.
        let (_t, action) = page.update(
            QueueMessage::ToggleColumnVisible(QueueColumn::Genre),
            &songs,
        );
        assert!(page.column_visibility.genre);
        assert!(matches!(
            action,
            QueueAction::ColumnVisibilityChanged(QueueColumn::Genre, true)
        ));
        // Other columns unaffected.
        assert!(page.column_visibility.stars);
        assert!(page.column_visibility.duration);
        assert!(page.column_visibility.love);

        // Love toggles independently and emits its own action.
        let (_t, action) =
            page.update(QueueMessage::ToggleColumnVisible(QueueColumn::Love), &songs);
        assert!(!page.column_visibility.love);
        assert!(matches!(
            action,
            QueueAction::ColumnVisibilityChanged(QueueColumn::Love, false)
        ));
    }

    /// Build a queue row with a known rating so we can exercise the
    /// rating-toggle handler without dragging in the full UI fixture.
    fn make_song(id: &str, rating: Option<u32>) -> QueueSongUIViewData {
        QueueSongUIViewData {
            id: id.to_string(),
            entry_id: 0,
            track_number: 1,
            title: "t".into(),
            artist: "a".into(),
            artist_id: "ai".into(),
            album: "al".into(),
            album_id: "alid".into(),
            album_artist: None,
            disc: None,
            track: None,
            own_cover: None,
            artwork_url: String::new(),
            updated_at: None,
            duration: "0:00".into(),
            duration_seconds: 0,
            genre: String::new(),
            starred: false,
            rating,
            play_count: None,
            searchable_lower: "t".into(),
            autoplay: false,
        }
    }

    /// Queue's `ClickSetRating` was the lone outlier that inlined the
    /// `if rating == current { rating - 1 } else { rating }` table — now
    /// routed through `compute_rating_toggle` to match Albums / Artists /
    /// Songs. This test pins parity by computing each row's expected new
    /// rating with `compute_rating_toggle` and asserting the handler
    /// produces the same `QueueAction::SetRating(id, new)`.
    #[test]
    fn queue_click_set_rating_matches_compute_rating_toggle() {
        use nokkvi_data::utils::formatters::compute_rating_toggle;

        let songs = vec![
            make_song("s0", Some(3)), // current 3
            make_song("s1", Some(1)), // current 1 — same-click goes to 0
            make_song("s2", None),    // current 0 — new rating
            make_song("s3", Some(5)), // current 5 — same-click decrements
        ];
        let mut page = QueuePage::default();

        // (item_index, clicked) tuples that probe each compute_rating_toggle branch.
        let cases = [(0, 5), (0, 3), (1, 1), (2, 4), (3, 5)];
        for (idx, clicked) in cases {
            let current = songs[idx].rating.unwrap_or(0) as usize;
            let expected = compute_rating_toggle(current, clicked);

            let (_t, action) = page.update(QueueMessage::ClickSetRating(idx, clicked), &songs);
            match action {
                QueueAction::SetRating(id, new) => {
                    assert_eq!(id, songs[idx].id);
                    assert_eq!(
                        new, expected,
                        "compute_rating_toggle parity broke for idx={idx} clicked={clicked}"
                    );
                }
                other => panic!("expected QueueAction::SetRating, got {other:?}"),
            }
        }
    }

    #[test]
    fn queue_click_set_rating_out_of_bounds_returns_none_action() {
        let songs = vec![make_song("s0", Some(2))];
        let mut page = QueuePage::default();
        let (_t, action) = page.update(QueueMessage::ClickSetRating(42, 4), &songs);
        assert!(matches!(action, QueueAction::None));
    }

    const IDENTITY: super::super::PlaylistStripZone = super::super::PlaylistStripZone::Identity;
    const DETAIL: super::super::PlaylistStripZone = super::super::PlaylistStripZone::Detail;

    /// Fire the hover timer the last edge started.
    fn settle(page: &mut QueuePage, songs: &[QueueSongUIViewData]) {
        let generation = page.playlist_strip_hover_gen;
        let (_t, action) = page.update(QueueMessage::PlaylistStripHoverSettled(generation), songs);
        assert!(matches!(action, QueueAction::None), "no root action");
    }

    #[test]
    fn playlist_strip_opens_after_the_dwell_and_closes_after_the_grace() {
        let mut page = QueuePage::default();
        let songs: Vec<QueueSongUIViewData> = Vec::new();
        assert!(!page.playlist_strip_expanded, "default is collapsed");

        let (_t, action) = page.update(QueueMessage::PlaylistStripHoverEnter(IDENTITY), &songs);
        assert!(matches!(action, QueueAction::None), "no root action");
        assert!(
            !page.playlist_strip_expanded,
            "passing over the identity opens nothing before the dwell"
        );
        settle(&mut page, &songs);
        assert!(page.playlist_strip_expanded, "the dwell opens the block");

        let (_t, action) = page.update(QueueMessage::PlaylistStripHoverExit(IDENTITY), &songs);
        assert!(matches!(action, QueueAction::None), "no root action");
        assert!(
            page.playlist_strip_expanded,
            "the block outlives the exit's grace"
        );
        settle(&mut page, &songs);
        assert!(!page.playlist_strip_expanded, "the grace closes the block");
    }

    #[test]
    fn playlist_strip_stays_open_moving_from_the_identity_into_the_block() {
        let mut page = QueuePage::default();
        let songs: Vec<QueueSongUIViewData> = Vec::new();
        let _ = page.update(QueueMessage::PlaylistStripHoverEnter(IDENTITY), &songs);
        settle(&mut page, &songs);

        // The identity's exit and the block's enter land together; the exit's
        // timer is stale by the time it fires.
        let _ = page.update(QueueMessage::PlaylistStripHoverExit(IDENTITY), &songs);
        let exit_timer = page.playlist_strip_hover_gen;
        let _ = page.update(QueueMessage::PlaylistStripHoverEnter(DETAIL), &songs);
        let _ = page.update(QueueMessage::PlaylistStripHoverSettled(exit_timer), &songs);
        assert!(
            page.playlist_strip_expanded,
            "a stale exit timer keeps it open"
        );
        settle(&mut page, &songs);
        assert!(page.playlist_strip_expanded, "still hovered → still open");
    }

    #[test]
    fn playlist_strip_stays_open_moving_from_the_block_back_onto_the_identity() {
        let mut page = QueuePage::default();
        let songs: Vec<QueueSongUIViewData> = Vec::new();
        let _ = page.update(QueueMessage::PlaylistStripHoverEnter(IDENTITY), &songs);
        settle(&mut page, &songs);
        let _ = page.update(QueueMessage::PlaylistStripHoverExit(IDENTITY), &songs);
        let _ = page.update(QueueMessage::PlaylistStripHoverEnter(DETAIL), &songs);
        settle(&mut page, &songs);

        // Moving up, the identity (earlier in the tree) publishes its enter
        // before the block publishes its exit.
        let _ = page.update(QueueMessage::PlaylistStripHoverEnter(IDENTITY), &songs);
        let _ = page.update(QueueMessage::PlaylistStripHoverExit(DETAIL), &songs);
        settle(&mut page, &songs);
        assert!(
            page.playlist_strip_expanded,
            "the identity still holds it open"
        );
    }

    #[test]
    fn playlist_strip_passing_over_never_opens() {
        let mut page = QueuePage::default();
        let songs: Vec<QueueSongUIViewData> = Vec::new();
        let _ = page.update(QueueMessage::PlaylistStripHoverEnter(IDENTITY), &songs);
        let dwell = page.playlist_strip_hover_gen;
        let _ = page.update(QueueMessage::PlaylistStripHoverExit(IDENTITY), &songs);
        let _ = page.update(QueueMessage::PlaylistStripHoverSettled(dwell), &songs);
        assert!(
            !page.playlist_strip_expanded,
            "the dwell went stale on exit"
        );
        settle(&mut page, &songs);
        assert!(
            !page.playlist_strip_expanded,
            "nothing hovered → stays closed"
        );
    }

    /// In, out and in again: the first visit's dwell ends while the pointer is
    /// back over the strip, and opens nothing before the second one's does.
    #[test]
    fn playlist_strip_coming_back_starts_a_new_dwell() {
        let mut page = QueuePage::default();
        let songs: Vec<QueueSongUIViewData> = Vec::new();
        let _ = page.update(QueueMessage::PlaylistStripHoverEnter(IDENTITY), &songs);
        let first = page.playlist_strip_hover_gen;
        let _ = page.update(QueueMessage::PlaylistStripHoverExit(IDENTITY), &songs);
        let _ = page.update(QueueMessage::PlaylistStripHoverEnter(IDENTITY), &songs);
        let _ = page.update(QueueMessage::PlaylistStripHoverSettled(first), &songs);
        assert!(!page.playlist_strip_expanded, "opened by the old dwell");
        settle(&mut page, &songs);
        assert!(page.playlist_strip_expanded, "its own dwell opens it");
    }

    #[test]
    fn collapse_playlist_strip_drops_pending_timers() {
        let mut page = QueuePage::default();
        let songs: Vec<QueueSongUIViewData> = Vec::new();
        let _ = page.update(QueueMessage::PlaylistStripHoverEnter(IDENTITY), &songs);
        let dwell = page.playlist_strip_hover_gen;
        page.collapse_playlist_strip();
        let _ = page.update(QueueMessage::PlaylistStripHoverSettled(dwell), &songs);
        assert!(!page.playlist_strip_expanded);
        assert!(!page.playlist_strip_hovered());
    }
}
