//! Queue management hotkey handlers

use iced::Task;
use tracing::{debug, info};

use crate::{
    Nokkvi, View,
    app_message::Message,
    update::{list_target::ListTarget, queue::QueueTarget},
};

/// The name the IPC `add-to-queue` reply gives a Trawl mix added from the
/// modal: a mix has no title of its own.
pub(crate) const TRAWL_MIX_NAME: &str = "Trawl mix";

/// Ctrl+D where the keyboard is on neither list it removes from.
const REMOVE_KEY_ELSEWHERE: &str =
    "Go to the queue or the playlist you are editing to remove songs";

impl Nokkvi {
    /// Shift+P — Trawl-only: save the mix as an ordinary playlist. The
    /// binding exists for the mix builder; with the modal closed (or covered
    /// by another modal) it stays quiet rather than guessing at a target.
    pub(crate) fn handle_trawl_save_as_playlist_hotkey(&mut self) -> Task<Message> {
        if self.modal_is_top(crate::update::modals::ActiveModal::Trawl) {
            return self.handle_trawl_modal(
                crate::widgets::trawl_modal::TrawlModalMessage::SaveAsPlaylist,
            );
        }
        Task::none()
    }

    pub(crate) fn handle_add_to_queue(&mut self) -> Task<Message> {
        debug!(" AddToQueue (Shift+A) hotkey pressed");
        // Trawl-first: with the modal on top the one enqueueable thing is the
        // mix itself — the Shift+A sibling of Ctrl+Enter → PlayMix. Routing
        // here (not just admitting the key) keeps it off the obscured view.
        if self.modal_is_top(crate::update::modals::ActiveModal::Trawl) {
            return self
                .handle_trawl_modal(crate::widgets::trawl_modal::TrawlModalMessage::AddMixToQueue);
        }
        if let Some(msg) = self
            .current_view_page()
            .and_then(|p| p.add_to_queue_message())
        {
            return Task::done(msg);
        }
        self.toast_warn("No item selected");
        Task::none()
    }

    /// What [`Self::handle_add_to_queue`] adds here, by name, for the IPC
    /// `add-to-queue` reply. Follows the handler's routing: under Trawl the
    /// mix ([`TRAWL_MIX_NAME`], `None` while the crate is empty, which only
    /// warns), else the centered row when the page has one to enqueue.
    pub(crate) fn add_to_queue_name(&self) -> Option<String> {
        if self.modal_is_top(crate::update::modals::ActiveModal::Trawl) {
            return (!self.trawl.mix.is_empty()).then(|| TRAWL_MIX_NAME.to_string());
        }
        self.current_view_page()
            .and_then(|p| p.add_to_queue_message())?;
        self.center_item().map(|item| item.into_name())
    }

    /// The queue row Ctrl+D removes, as an index into the rows the Queue shows
    /// (filtered under a search). A selection (ticked rows, a Shift+click
    /// range) is the target, as it is for a library view's Enter and Shift+A:
    /// one of its rows keeps it whole through the menu's batch resolution.
    /// Otherwise the focused row, the one the Queue's own Enter plays. Always
    /// the queue's, whichever pane has the keyboard.
    fn queue_removal_row(&self) -> Option<usize> {
        let common = &self.queue_page.common;
        common
            .activation_batch()
            .and_then(|batch| batch.first().copied())
            .or_else(|| common.get_center_item_index(self.filter_queue_songs().len()))
    }

    /// The title of the row Ctrl+D removes (the first, for a selection): the
    /// `remove-from-queue` verb's reply, read before the removal.
    pub(crate) fn queue_removal_name(&self) -> Option<String> {
        let row = self.queue_removal_row()?;
        self.filter_queue_songs()
            .get(row)
            .map(|song| song.title.clone())
    }

    /// Ctrl+D. The wheel leaves a list's cursor behind, so the row it would
    /// take can be out of sight: that press shows the row, and the next one
    /// removes it. A ticked set and the CLI verb, which name their rows, act
    /// at once. While the playlist editor has the keyboard the key takes its
    /// songs instead; the verb stays the queue's.
    pub(crate) fn handle_remove_from_queue_key(&mut self) -> Task<Message> {
        if self.current_view == View::PlaylistEditor && self.focused_browsing_tab().is_none() {
            return self.handle_editor_remove_focused();
        }
        // The library half of the split view has the keyboard: the key is
        // about a row there, never about the queue's.
        if self.focused_browsing_tab().is_some() {
            self.toast_warn(REMOVE_KEY_ELSEWHERE);
            return Task::none();
        }
        if self.current_view == View::Queue
            && let Some(row) = self.queue_removal_row()
            && self.shows_before_removing::<QueueTarget>(row, self.filter_queue_songs().len())
        {
            return Task::none();
        }
        self.handle_remove_from_queue()
    }

    /// Whether `row`, of the `total` shown, was out of sight in `T`'s list,
    /// where Ctrl+D would remove it unseen: then it is shown instead, for the
    /// next press. Several ticked rows name themselves, and go at once.
    pub(crate) fn shows_before_removing<T: ListTarget>(
        &mut self,
        row: usize,
        total: usize,
    ) -> bool {
        let Some(common) = T::common_mut(self) else {
            return false;
        };
        let list = &mut common.slot_list;
        if list.list().is_none() || list.selected_indices.len() > 1 || list.shows_item(row, total) {
            return false;
        }
        list.show_item(row);
        self.toast_info("The selected song was out of sight. Press again to remove it.");
        true
    }

    pub(crate) fn handle_remove_from_queue(&mut self) -> Task<Message> {
        debug!("  RemoveFromQueue (Ctrl+D) hotkey pressed");

        // Only the queue's rows from here on.
        if self.current_view != View::Queue {
            self.toast_warn(REMOVE_KEY_ELSEWHERE);
            return Task::none();
        }

        let center_idx = match self.queue_removal_row() {
            Some(idx) => idx,
            None => {
                debug!("No center item to remove");
                self.toast_warn("No song selected");
                return Task::none();
            }
        };

        // Run the Queue view's context menu handler, which implements all the
        // multi-selection batch resolution logic, in this same update: a
        // queue reload landing in between would re-point `center_idx`.
        self.handle_queue(crate::views::QueueMessage::ContextMenuAction(
            center_idx,
            crate::views::queue::QueueContextEntry::RemoveFromQueue,
        ))
    }

    pub(crate) fn handle_clear_queue(&mut self) -> Task<Message> {
        debug!("  ClearQueue (Shift+D) hotkey pressed");

        // Only works in Queue view — keypress gate. IPC bypasses this by
        // calling clear_queue_action directly.
        if self.current_view != View::Queue {
            self.toast_warn("Not in queue view");
            return Task::none();
        }

        self.clear_queue_action()
    }

    /// The actual clear-queue work without the in-Queue-view gate: drop the
    /// active playlist context, success toast, async shell call, and a
    /// `QueueLoaderMessage::Cleared` follow-up that reloads the queue.
    ///
    /// A playing station survives the clear (only the queue empties, as when
    /// every row is removed by hand). The backend decides whether the engine
    /// stops, from the station URL passed here and the engine's live source,
    /// and the visualizer reset waits for that verdict
    /// (`handle_queue_cleared`), so the two can't disagree.
    ///
    /// Shared by `handle_clear_queue` (in-app `Shift+D` hotkey, gated to the
    /// Queue view) and the `nokkvi clear-queue` IPC verb (ungated — external
    /// commands run from any view).
    pub(crate) fn clear_queue_action(&mut self) -> Task<Message> {
        // Clear playlist context bar: the playlist's queue is gone, and so is
        // whatever a running Songs progressive load was filling.
        self.clear_active_playlist();
        self.cancel_progressive_queue_load();

        self.toast_success("Queue cleared");
        let radio_stream_url = self
            .active_playback
            .radio_station()
            .map(|s| s.stream_url.clone());
        self.shell_task(
            move |shell| async move {
                // `AppService::clear_queue` bundles the engine stop + source
                // clear (skipped while the station owns the engine) + queue
                // set_queue empty + engine gapless prep reset.
                shell.clear_queue(radio_stream_url.as_deref()).await
            },
            |outcome| {
                info!(" Queue cleared successfully ({outcome:?})");
                Message::QueueLoader(crate::app_message::QueueLoaderMessage::Cleared(outcome))
            },
        )
    }

    /// Clear Queue's backend half finished: clear the bars if it stopped the
    /// engine (same as Stop; a playing station keeps them), then reload the
    /// now-empty queue.
    pub(crate) fn handle_queue_cleared(
        &self,
        outcome: nokkvi_data::services::playback::ClearQueueOutcome,
    ) -> Task<Message> {
        use nokkvi_data::services::playback::ClearQueueOutcome;
        match outcome {
            ClearQueueOutcome::EngineStopped => {
                if let Some(ref viz) = self.visualizer {
                    viz.reset();
                }
            }
            ClearQueueOutcome::StationKept => {}
        }
        self.handle_load_queue()
    }

    pub(crate) fn handle_save_queue_as_playlist(&mut self) -> Task<Message> {
        debug!(" SaveQueueAsPlaylist (Ctrl+S) hotkey pressed");

        if self.library.queue_songs.is_empty() {
            self.toast_warn("Queue is empty");
            return Task::none();
        }

        // Fetch all playlists from server before opening the dialog. Smart
        // rows are filtered by the shared helper — an overwrite target must
        // be track-editable (the server rejects with error 50/403).
        self.shell_task(
            |shell| async move {
                let service = shell.playlists_api().await?;
                let library_ids = shell.active_library_ids_vec();
                let (playlists, _) = service
                    .load_playlists_with_libraries("name", "ASC", None, &library_ids)
                    .await?;
                Ok(nokkvi_data::services::api::playlists::non_smart_name_pairs(
                    &playlists,
                ))
            },
            |result: Result<Vec<(String, String)>, anyhow::Error>| match result {
                Ok(playlists) => Message::PlaylistsFetchedForDialog(playlists),
                Err(e) => crate::update::components::playlists_fetch_failed_message(
                    &e,
                    "for the save dialog",
                ),
            },
        )
    }

    /// Handle Shift+↑ / Shift+↓: move the centered queue track up or down.
    /// Shares the same preconditions as drag reorder: Queue view,
    /// no active search. Reuses the `QueueAction::MoveItem` backend persist path.
    /// `EditCenteredPlaylist` (default `e`): on the centered Playlists row,
    /// kind-dispatched — the same routing the queue-banner pencil uses.
    pub(crate) fn handle_edit_centered_playlist(&mut self) -> Task<Message> {
        if self.current_view != View::Playlists {
            return Task::none();
        }
        let playlists = &self.library.playlists;
        let total = self.playlists_page.expansion.flattened_len(playlists);
        let Some(center_idx) = self.playlists_page.common.get_center_item_index(total) else {
            return Task::none();
        };
        use crate::views::expansion::SlotListEntry;
        let Some(SlotListEntry::Parent(playlist)) =
            self.playlists_page
                .expansion
                .get_entry_at(center_idx, playlists, |p| &p.id)
        else {
            return Task::none(); // a child track row — nothing to edit
        };
        let (id, name, comment, public, is_smart, owner_id) = (
            playlist.id.clone(),
            playlist.name.clone(),
            playlist.comment.clone(),
            playlist.public,
            playlist.is_smart,
            playlist.owner_id.clone(),
        );
        if is_smart {
            if crate::views::playlists::view::playlist_is_owned(&owner_id, &self.session_user_id) {
                return self.handle_enter_rules_mode(crate::app_message::RulesEntryTarget::Edit {
                    playlist_id: id,
                });
            }
            self.toast_warn("Only the playlist's owner can edit its rules");
            return Task::none();
        }
        Task::done(Message::SplitView(
            crate::app_message::SplitViewMessage::EnterEditMode {
                playlist_id: id,
                playlist_name: name,
                playlist_comment: comment,
                playlist_public: public,
            },
        ))
    }

    pub(crate) fn handle_move_track(&mut self, up: bool) -> Task<Message> {
        let direction = if up { "up" } else { "down" };
        debug!("📦 MoveTrack {} hotkey pressed", direction);

        // The library half of the split view has the keyboard: the list beside
        // it stays as it is, as for Ctrl+D.
        if self.focused_browsing_tab().is_some() {
            return Task::none();
        }

        // Editor lane: reorder the STAGED buffer (persistence stays the
        // audited Save flow) — same gesture family, different store.
        if self.current_view == View::PlaylistEditor {
            return self.handle_editor_move_track(up);
        }

        // Guard: queue view only
        if self.current_view != View::Queue {
            return Task::none();
        }

        // Guard: no active search
        if !self.queue_page.common.search_query.is_empty() {
            self.toast_info("Clear search to reorder queue");
            return Task::none();
        }

        // Ticked rows (an album selected by its header) move together, as
        // Ctrl+D and a drag take them.
        if let Some(rows) = self.queue_page.common.activation_batch() {
            return self.move_ticked_queue_rows(&rows, up);
        }

        let queue_len = self.library.queue_songs.len();
        let center_idx = match self.queue_page.common.get_center_item_index(queue_len) {
            Some(idx) => idx,
            None => return Task::none(),
        };

        // Boundary check
        if up && center_idx == 0 {
            return Task::none();
        }
        if !up && center_idx >= queue_len.saturating_sub(1) {
            return Task::none();
        }

        // Compute from/to using the same insert-before semantics as drag MoveItem.
        // MoveItem { from, to } removes `from` then inserts at `to`
        // (with the adjustment `insert_at = if from < to { to - 1 } else { to }`).
        let (from, to) = if up {
            (center_idx, center_idx - 1)
        } else {
            (center_idx, center_idx + 2)
        };

        debug!(
            "📦 [QUEUE] Hotkey reorder: {} item {} → {} (queue_len={})",
            direction, from, to, queue_len
        );

        // The backend is told which song and above which one: its rows can be
        // ahead of the ones shown (a page of a large play, a consumed song).
        let entry = |row: usize| self.library.queue_songs.get(row).map(|song| song.entry_id);
        let (Some(moved), Some(target)) = (entry(from), self.queue_move_target(to)) else {
            return Task::none();
        };

        // Optimistic local reorder (same logic as QueueAction::MoveItem in update/queue.rs)
        let item = self.library.queue_songs.remove(from);
        let insert_at = if from < to { to - 1 } else { to };
        self.library.queue_songs.insert(insert_at, item);

        // Move the slot list cursor to follow the item. The one-row selection
        // a click left (and any multi-selection) names other rows after the
        // reorder, so it goes, as on the queue's other reorders.
        let list = &mut self.queue_page.common.slot_list;
        list.clear_multi_selection();
        list.step_offset(insert_at, queue_len);

        // Play tab SFX for feedback
        self.sfx_engine.play(nokkvi_data::audio::SfxType::Tab);

        self.shell_spawn("queue_move_item", move |shell| async move {
            shell
                .move_queue_batch_by_entry_ids(vec![moved], target)
                .await;
            Ok(())
        });

        // Same-length in-place reorder without a reload (like drag MoveItem) —
        // re-check whether it still matches the applied sort.
        self.revalidate_queue_sorted();

        Task::none()
    }

    /// Shift+Up/Down on ticked rows: the block moves one row, or past the whole
    /// next album when it is made of whole albums itself, which would
    /// otherwise split that one in two. The ticks go along.
    fn move_ticked_queue_rows(&mut self, rows: &[usize], up: bool) -> Task<Message> {
        use nokkvi_data::utils::reorder::{block_start, move_block_before, step_block_target};

        let len = self.library.queue_songs.len();
        let layout = self
            .queue_page
            .common
            .slot_list
            .list()
            .map(|list| list.viewport().layout().clone());
        let album = |row: usize| {
            let layout = layout.as_ref()?;
            Some(layout.groups()[layout.group_of(row)?].items.clone())
        };
        // Whole when every album that has a ticked row has as many ticked rows
        // as songs.
        let mut in_albums = 0;
        let mut album_songs = 0;
        let mut last_album = None;
        for songs in rows.iter().filter_map(|&row| album(row)) {
            in_albums += 1;
            if last_album != Some(songs.start) {
                last_album = Some(songs.start);
                album_songs += songs.len();
            }
        }
        let whole_albums = in_albums > 0 && in_albums == album_songs;
        let target = step_block_target(len, rows, up, |row| {
            album(row).filter(|_| whole_albums).unwrap_or(row..row + 1)
        });
        let Some(target) = target else {
            return Task::none();
        };

        let entry = |row: usize| self.library.queue_songs.get(row).map(|song| song.entry_id);
        let entry_ids: Vec<u64> = rows.iter().filter_map(|&row| entry(row)).collect();
        let Some(backend_target) = self.queue_move_target(target) else {
            return Task::none();
        };
        move_block_before(&mut self.library.queue_songs, rows, target);

        let start = block_start(rows, target);
        self.queue_page
            .common
            .select_moved_block(rows, start, up, len);
        self.sfx_engine.play(nokkvi_data::audio::SfxType::Tab);
        self.shell_spawn("queue_move_batch", move |shell| async move {
            shell
                .move_queue_batch_by_entry_ids(entry_ids, backend_target)
                .await;
            Ok(())
        });
        self.revalidate_queue_sorted();
        Task::none()
    }
}
