//! Playlist-editor message handler.
//!
//! The editor operates on its OWN in-memory track buffer
//! (`Nokkvi.playlist_editor`), fully decoupled from the live play queue.
//! `EditorMessage::SongsLoaded` fills the buffer from the async resolve and
//! seeds the dirty snapshot; reorder/remove/add mutate the buffer in place;
//! metadata edits update the edit state; Save persists the buffer and exit
//! tears the session down — none of which touch the live queue.

use std::collections::{BTreeSet, HashSet};

use iced::Task;
use nokkvi_data::{
    backend::queue::QueueSongUIViewData,
    types::{library_lists::LibraryList, song::SongCover},
    utils::{dedupe::duplicate_entry_ids, reorder::move_block_before},
};

use super::{
    components::{ArtworkGate, duplicates_removed_text, queue_row_artwork_tasks},
    list_target::{ListTarget, RowKeys},
};
use crate::{
    Nokkvi, View,
    app_message::{EditorMessage, Message},
    views::queue::QueueContextEntry,
    widgets::{
        SlotListPageMessage, SlotListPageState,
        drag_column::DragEvent,
        list_layout::{ListItem, ListShape},
    },
};

/// The playlist editor's side of the shared list: the songs of a playlist
/// edited by hand. A smart playlist's rules preview is not one.
pub(crate) struct EditorTarget;

impl ListTarget for EditorTarget {
    const VIEW: Option<View> = Some(View::PlaylistEditor);

    fn common(app: &Nokkvi) -> Option<&SlotListPageState> {
        let editor = app.playlist_editor.as_ref()?;
        editor.rules_session().is_none().then_some(&editor.common)
    }

    fn common_mut(app: &mut Nokkvi) -> Option<&mut SlotListPageState> {
        let editor = app.playlist_editor.as_mut()?;
        editor
            .rules_session()
            .is_none()
            .then_some(&mut editor.common)
    }

    /// As the Queue's List: its albums stand under no headers.
    fn shape(app: &Nokkvi) -> Option<ListShape> {
        app.list_shape(LibraryList::PlaylistEditor, false)
    }

    fn revision(app: &Nokkvi) -> (u64, u64) {
        let editor = app.playlist_editor.as_ref();
        (editor.map_or(0, |editor| editor.songs.revision()), 0)
    }

    fn items(app: &Nokkvi) -> Vec<ListItem<'_>> {
        // By the song: a reload gives the rows other `entry_id`s.
        let mut keys = RowKeys::default();
        app.playlist_editor
            .iter()
            .flat_map(|editor| &editor.songs)
            .map(|song| ListItem {
                key: keys.of("", &song.id),
                album_id: &song.album_id,
                disc: song.disc,
                seconds: song.duration_seconds,
                plays: song.play_count.unwrap_or(0),
                ..ListItem::default()
            })
            .collect()
    }

    fn on_show(app: &mut Nokkvi) -> Task<Message> {
        app.editor_artwork_prefetch_tasks()
    }
}

impl Nokkvi {
    /// The `(id, name)` of the editor's playlist when it has a real server row
    /// (a saved edit session, or a create session after its first Save).
    /// `None` for an unsaved deferred-create session (empty id) — there is no
    /// upload target yet, so cover Set/Reset gate on this.
    fn editor_saved_playlist_target(&self) -> Option<(String, String)> {
        self.playlist_editor.as_ref().and_then(|e| {
            let id = &e.edit.playlist_id;
            (!id.is_empty()).then(|| (id.clone(), e.edit.playlist_name.clone()))
        })
    }

    /// Dispatch a [`EditorMessage`].
    pub(crate) fn handle_editor_message(&mut self, msg: EditorMessage) -> Task<Message> {
        match msg {
            EditorMessage::SongsLoaded(rows) => self.handle_editor_songs_loaded(rows),
            EditorMessage::SongsLoadFailed => {
                // Mark the session Failed so save + track mutations are gated
                // off — the empty buffer is NOT the real playlist. The editor
                // stays mounted (no auto-abort); Discard/Exit remain available.
                // (The detailed error was already logged at the resolve site.)
                if let Some(editor) = self.playlist_editor.as_mut() {
                    editor.load_state = crate::state::EditorLoadState::Failed;
                }
                self.toast_error("Failed to load playlist for editing");
                Task::none()
            }
            EditorMessage::SongsInserted { rows, at } => {
                self.handle_editor_songs_inserted(rows, at)
            }
            EditorMessage::SlotList(m) => self.handle_editor_slot_list(m),
            // Typing in the edit bar, or in the browsing panel's search.
            EditorMessage::StepKey { field: Some(_), .. } => Task::none(),
            EditorMessage::StepKey { down, field: None } => self.handle_editor_slot_list(if down {
                SlotListPageMessage::NavigateDown
            } else {
                SlotListPageMessage::NavigateUp
            }),
            EditorMessage::NameChanged(name) => {
                if let Some(editor) = self.playlist_editor.as_mut() {
                    editor.edit.set_name(name);
                }
                Task::none()
            }
            EditorMessage::CommentChanged(comment) => {
                // Reserved-prefix strip (defense-in-depth for the draft-marker
                // grammar): the comment field is a live write path, so a
                // hand-typed comment must never BEGIN with the marker prefix —
                // strict parsing already protects prose mentions elsewhere in
                // the comment.
                let stripped = comment
                    .strip_prefix(nokkvi_data::types::playlist::DRAFT_MARKER_PREFIX)
                    .map(str::to_string);
                let sanitized = stripped.clone().unwrap_or(comment);
                if let Some(editor) = self.playlist_editor.as_mut() {
                    editor.edit.set_comment(sanitized);
                }
                if stripped.is_some() {
                    self.toast_info("'nokkvi-draft/' is a reserved comment prefix");
                }
                Task::none()
            }
            EditorMessage::PublicToggled(value) => {
                if let Some(editor) = self.playlist_editor.as_mut() {
                    editor.edit.set_public(value);
                }
                Task::none()
            }
            // Cover Set/Reset reuse the shared playlist-artwork handlers (the
            // same ones the list context menu and the smart editor call). Gated
            // on a real id: an unsaved create session has no upload target yet.
            EditorMessage::SetCover => match self.editor_saved_playlist_target() {
                Some((id, name)) => self.handle_set_playlist_artwork(id, name),
                None => {
                    self.toast_info("Save the playlist first to set a custom cover");
                    Task::none()
                }
            },
            EditorMessage::ResetCover => match self.editor_saved_playlist_target() {
                Some((id, name)) => self.handle_reset_playlist_artwork(id, name),
                None => Task::none(),
            },
            // Discard/exit reuses the shared split-view exit handler — the
            // editor view emits this so the discard button can route through
            // the editor's own message space (Phase 6 owns the exit handler).
            EditorMessage::ExitEditMode => Task::done(Message::SplitView(
                crate::app_message::SplitViewMessage::ExitEditMode,
            )),
            // Per-row context-menu open/close — forward to the single overlay
            // stack so editor menus share the same close-on-outside-click path.
            EditorMessage::SetOpenMenu(menu) => self.handle_set_open_menu(menu),
            // Buffer mutations: plain in-memory `Vec` ops on the editor buffer,
            // no queue/engine/redb round-trip. Dirty detection is computed at
            // render time from the buffer, so these need no explicit dirty flag.
            EditorMessage::DragReorder(event) => self.handle_editor_drag_reorder(event),
            EditorMessage::RemoveAt(idx) => self.handle_editor_remove_at(idx),
            EditorMessage::RemoveDuplicates => self.handle_editor_remove_duplicates(),
            EditorMessage::ContextMenuAction(idx, entry) => {
                self.handle_editor_context_menu_action(idx, entry)
            }
            // Forward to the shared save handler (same pattern as ExitEditMode)
            // so the editor reuses the single `handle_save_playlist_edits` path
            // rather than duplicating the playlists-API logic.
            EditorMessage::Save => Task::done(Message::SplitView(
                crate::app_message::SplitViewMessage::SavePlaylistEdits,
            )),
        }
    }

    /// Reorder the editor buffer in response to a drag-and-drop.
    ///
    /// Mirrors the queue's `DragReorder` handler in `views/queue/update.rs`:
    /// single-row drag is **guarded while a search query
    /// is active** (mirror of the queue's search-active drag guard,
    /// `drag_allowed = self.common.search_query.is_empty()`) because filtered slot
    /// indices would otherwise
    /// move the wrong row (invariant #1). With no search, slot indices map to
    /// buffer indices through the editor's own slot-list, then a plain
    /// `remove`+`insert` reorders the buffer. Unlike the queue, there is no
    /// backend `MoveItem`/`MoveBatch` round-trip — the buffer is the source of
    /// truth until Save (Phase 6).
    /// Whether the editor buffer reflects the server playlist and may be
    /// mutated/saved. A still-loading or failed resolve leaves an empty/partial
    /// buffer, so track mutations are blocked until `Loaded` (the save gate in
    /// `handle_save_playlist_edits` is the matching guard).
    fn editor_is_loaded(&self) -> bool {
        self.playlist_editor
            .as_ref()
            .is_some_and(|e| e.load_state == crate::state::EditorLoadState::Loaded)
    }

    fn handle_editor_drag_reorder(&mut self, event: DragEvent) -> Task<Message> {
        // Block buffer mutations until the resolve has loaded the real tracks.
        if !self.editor_is_loaded() {
            return Task::none();
        }
        let Some(editor) = self.playlist_editor.as_mut() else {
            return Task::none();
        };
        // Guard while a search query is active — same as the queue. A filtered
        // view changes the slot→item mapping, so a raw reorder is unsafe. Clear
        // any half-captured source (mirrors the queue's search-blocked Pick/Drop
        // arms) so a later search-cleared drop can't replay stale pick state.
        if !editor.common.search_query.is_empty() {
            editor.clear_drag();
            return Task::none();
        }

        let total = editor.songs.len();
        match event {
            DragEvent::Picked { index } => {
                // Snapshot the dragged source row(s) by per-row `entry_id` NOW so
                // the source survives a mid-drag viewport shift (auto-follow
                // re-center or a wheel scroll); the frozen pick SLOT is unusable
                // at drop time once the window scrolls. Mirrors the queue's
                // `DragReorder` Picked handler.
                if let Some(item_index) = editor.common.slot_list.slot_to_item_index(index, total) {
                    let is_batch = editor.common.slot_list.selected_indices.len() > 1
                        && editor
                            .common
                            .slot_list
                            .selected_indices
                            .contains(&item_index);
                    if is_batch {
                        // Batch drag moves the whole selection; capture every
                        // selected row's `entry_id` and keep the highlight.
                        let ids: Vec<u64> = editor
                            .common
                            .slot_list
                            .selected_indices
                            .iter()
                            .filter_map(|&i| editor.songs.get(i).map(|s| s.entry_id))
                            .collect();
                        editor.drag_source = (!ids.is_empty()).then_some(ids);
                    } else {
                        // Single drag: highlight only this row and capture its
                        // identity. Ticks elsewhere go, or the drop would
                        // leave them on other songs.
                        editor.common.clear_multi_selection();
                        editor.common.slot_list.set_selected(item_index, total);
                        editor.drag_source = editor.songs.get(item_index).map(|s| vec![s.entry_id]);
                    }
                } else {
                    // Picked an empty/padding slot — nothing to drag.
                    editor.drag_source = None;
                }
                Task::none()
            }
            DragEvent::Dragged {
                cursor,
                edge,
                target_slot,
            } => {
                // Track live drag state for the floating ghost + tick auto-scroll,
                // only once a pick was accepted. The search-active guard above
                // already blocks (and clears) this while a filter is applied.
                if editor.drag_source.is_some() {
                    editor.drag_cursor = Some(cursor);
                    editor.drag_edge = edge;
                    editor.drag_target_slot = Some(target_slot);
                }
                Task::none()
            }
            DragEvent::Dropped {
                index,
                target_index,
            } => {
                // SOURCE: snapshotted by per-row `entry_id` at PICK time, so it
                // survives a mid-drag viewport shift. The frozen pick SLOT
                // (`index`) is intentionally unused.
                let _ = index;
                let source = editor.drag_source.take();
                // Gesture ended — clear the live ghost/scroll state.
                editor.clear_drag();

                // DESTINATION: follows the live cursor against the CURRENT
                // viewport. A drop released in the empty area past the last row
                // maps to None → append at the end (`total`), mirroring the
                // queue — otherwise that gesture is a silent snap-back.
                let to = editor
                    .common
                    .slot_list
                    .slot_to_item_index_for_drop(target_index, total)
                    .unwrap_or(total);

                match source {
                    // Multi-selection batch drag: resolve the batch rows by
                    // identity (same as the single-row path), so the move
                    // survives a mid-drag viewport shift AND a clean reload that
                    // would clear `selected_indices`. One pass resolves them to
                    // their live positions; the shared `move_block_before` (the
                    // same reorder as the queue's `MoveBatch`) then moves the
                    // block in one more.
                    Some(ids) if ids.len() > 1 => {
                        let picked: HashSet<u64> = ids.into_iter().collect();
                        let indices: Vec<usize> = editor
                            .songs
                            .iter()
                            .enumerate()
                            .filter(|(_, s)| picked.contains(&s.entry_id))
                            .map(|(i, _)| i)
                            .collect();
                        move_block_before(&mut editor.songs, &indices, to);
                        // They stay ticked where they land, as the queue's do.
                        let start = nokkvi_data::utils::reorder::block_start(&indices, to);
                        let block = start..start + indices.len();
                        editor.common.select_dropped_rows(block.collect(), total);
                    }
                    // Single-row drag: resolve the source by identity.
                    Some(ids) => {
                        if let Some(&eid) = ids.first()
                            && let Some(f) = editor.songs.iter().position(|s| s.entry_id == eid)
                        {
                            let item = editor.songs.remove(f);
                            // In its own place for a drop there (`f == to`).
                            let insert_at = if f < to { to - 1 } else { to };
                            editor.songs.insert(insert_at, item);
                            // Keep the highlight on the moved row at its new
                            // position, and show it (as the queue's).
                            let new_total = editor.songs.len();
                            let slot_list = &mut editor.common.slot_list;
                            slot_list.set_selected(insert_at, new_total);
                            slot_list.show_dropped(insert_at..insert_at + 1);
                        }
                    }
                    None => {}
                }
                // A batch can bring rows from past the prefetch window into
                // view, and the centred row may now be a different song.
                self.editor_artwork_prefetch_tasks()
            }
        }
    }

    /// Ctrl+D in the editor: its ticked songs, else the highlighted one, as
    /// the queue's (`queue_removal_row`). Staged like every other edit. A list
    /// scrolled away from the highlighted song shows it first, and the next
    /// press removes it. The songs of a rules session are a preview, with none
    /// to take.
    pub(crate) fn handle_editor_remove_focused(&mut self) -> Task<Message> {
        let shown = self.filter_editor_songs().len();
        let Some(editor) = self.playlist_editor.as_ref() else {
            return Task::none();
        };
        if editor.rules_session().is_some() {
            self.toast_info("This playlist's songs come from its rules");
            return Task::none();
        }
        let row = editor
            .common
            .activation_batch()
            .and_then(|batch| batch.first().copied())
            .or_else(|| editor.common.get_center_item_index(shown));
        let Some(row) = row else {
            self.toast_warn("No song selected");
            return Task::none();
        };
        if self.shows_before_removing::<EditorTarget>(row, shown) {
            return Task::none();
        }
        self.handle_editor_remove_at(row)
    }

    /// Remove from the editor buffer at a slot index (multi-selection aware).
    ///
    /// Mirrors the queue's context-menu remove (the `QueueContextEntry::RemoveFromQueue`
    /// arm in `views/queue/update.rs` + the `QueueAction::RemoveFromQueue` handler in
    /// `update/queue.rs`): `evaluate_context_menu` expands the clicked row
    /// to the full multi-selection when the clicked row is selected, otherwise
    /// targets just that row. Targets are resolved to per-row `entry_id`s at the
    /// boundary so removal is duplicate-aware (two rows of the same song_id only
    /// lose the targeted one) and drift-immune. Filtered indices are mapped
    /// through the filtered view first (invariant #1).
    fn handle_editor_remove_at(&mut self, idx: usize) -> Task<Message> {
        // Block buffer mutations until the resolve has loaded the real tracks.
        if !self.editor_is_loaded() {
            return Task::none();
        }
        // Resolve the (possibly filtered) slot index to per-row entry_id(s)
        // BEFORE the mutable borrow — under an active search the index is
        // relative to the filtered view, so map through it (invariant #1).
        // `entry_id` lookup makes removal duplicate-aware and drift-immune.
        let (gone, shown, target_entry_ids): (BTreeSet<usize>, usize, Vec<u64>) = {
            let filtered = self.filter_editor_songs();
            let Some(editor) = self.playlist_editor.as_ref() else {
                return Task::none();
            };
            // Expand the clicked index to the multi-selection when the clicked
            // row is selected, else just that row — same as the queue's
            // `evaluate_context_menu`. Read-only resolution here; the selection
            // mutation happens below under the mutable borrow.
            let target_indices: Vec<usize> =
                if editor.common.slot_list.selected_indices.contains(&idx) {
                    editor
                        .common
                        .slot_list
                        .selected_indices
                        .iter()
                        .copied()
                        .collect()
                } else {
                    vec![idx]
                };
            let gone: BTreeSet<usize> = target_indices
                .into_iter()
                .filter(|&row| row < filtered.len())
                .collect();
            let entries = gone.iter().map(|&row| filtered[row].entry_id).collect();
            (gone, filtered.len(), entries)
        };

        let Some(editor) = self.playlist_editor.as_mut() else {
            return Task::none();
        };
        editor.common.clear_multi_selection();
        if target_entry_ids.is_empty() {
            return Task::none();
        }

        let id_set: HashSet<u64> = target_entry_ids.into_iter().collect();
        editor.songs.retain(|s| !id_set.contains(&s.entry_id));
        // Nothing may dangle past the rows still shown.
        editor.common.settle_after_removal(&gone, shown);
        // Rows below slide into view and a new row may sit at the centre.
        self.editor_artwork_prefetch_tasks()
    }

    /// Remove Duplicates: drop every later copy of a song from the WHOLE
    /// buffer. An active search does not narrow it (Save ignores the search
    /// too), and neither does the clicked row or the multi-selection. Staged
    /// like every other edit: the buffer diverges from the snapshot, the
    /// eyebrow flips to UNSAVED, and Save overwrites the tracks.
    fn handle_editor_remove_duplicates(&mut self) -> Task<Message> {
        if !self.editor_is_loaded() {
            return Task::none();
        }
        let removed = {
            let Some(editor) = self.playlist_editor.as_mut() else {
                return Task::none();
            };
            // Rules kind: the results pane is a preview, not a track list.
            if editor.rules_session().is_some() {
                return Task::none();
            }
            let dropped: HashSet<u64> = duplicate_entry_ids(
                editor.songs.iter().map(|s| (s.id.as_str(), s.entry_id)),
                None,
            )
            .into_iter()
            .collect();
            if !dropped.is_empty() {
                let rows = editor.songs.iter().enumerate();
                let gone = rows
                    .filter(|(_, song)| dropped.contains(&song.entry_id))
                    .map(|(row, _)| row)
                    .collect();
                editor.songs.retain(|s| !dropped.contains(&s.entry_id));
                // A picked row may be gone; a later drop must not replay it.
                editor.clear_drag();
                editor.settle_slot_list_after_shrink(&gone);
            }
            dropped.len()
        };
        if removed == 0 {
            self.toast_info("No duplicates found");
            return Task::none();
        }
        self.toast_info(duplicates_removed_text(removed));
        // A large shrink scrolls rows into view that have no thumbnail yet.
        self.editor_artwork_prefetch_tasks()
    }

    /// Handle an editor row's context-menu entry.
    ///
    /// "Remove from Playlist" routes through the buffer remove path;
    /// "Get Info" stays a no-op for now (the editor surfaces removal + metadata
    /// edits, not the queue's full navigation menu). The remaining queue menu
    /// entries are not offered by the editor view and fall through to no-op.
    fn handle_editor_context_menu_action(
        &mut self,
        idx: usize,
        entry: QueueContextEntry,
    ) -> Task<Message> {
        match entry {
            QueueContextEntry::RemoveFromQueue => self.handle_editor_remove_at(idx),
            QueueContextEntry::Library(
                crate::widgets::context_menu::LibraryContextEntry::GetInfo,
            ) => {
                // Resolve through the filtered view (slot indices are
                // relative to the active search filter), then fresh-fetch by
                // id — the shared queue-ShowInfo pattern: the staged buffer's
                // thin projection can't fill the full info table.
                let Some(song_id) = self.filter_editor_songs().get(idx).map(|s| s.id.clone())
                else {
                    return Task::none();
                };
                self.song_info_fetch_task(song_id)
            }
            // Everything else: no-op in the editor.
            _ => Task::none(),
        }
    }

    /// Apply a shared slot-list message to the editor's OWN slot-list state.
    ///
    /// Mirrors how the queue page routes `SlotListPageMessage` through
    /// `SlotListPageState::handle`, but against `playlist_editor.common` — the
    /// editor keeps an independent cursor/selection from the live queue. The
    /// total item count is the editor buffer's current length so navigation and
    /// selection clamp correctly.
    /// Shift+↑/↓ in the editor: move the centered row within the STAGED
    /// buffer (`editor.songs`) — a pure remove+insert with insert-before
    /// semantics matching the queue's `handle_move_track`. No backend call:
    /// persistence stays the audited Save flow (`handle_save_playlist_edits`),
    /// and the dirty check picks the reorder up from the snapshot diff.
    /// Gated off under an active search (slot indices are relative to the
    /// filtered list — the filtered-indices bug class).
    //
    // M4 forward-guard: when `EditorSessionKind` lands, the Rules kind gates
    // this off entirely (its results pane is a preview, not a track list).
    pub(crate) fn handle_editor_move_track(&mut self, up: bool) -> Task<Message> {
        // Rules kind: the results pane is a preview, not a track list — the
        // grammar's Shift+arrows reorder SORT KEYS through the rules
        // intercept instead; this track-buffer path must stay inert.
        if self
            .playlist_editor
            .as_ref()
            .is_some_and(|e| e.rules_session().is_some())
        {
            return Task::none();
        }
        let search_active = self
            .playlist_editor
            .as_ref()
            .is_some_and(|e| !e.common.search_query.is_empty());
        if search_active {
            self.toast_info("Clear search to reorder");
            return Task::none();
        }
        let Some(editor) = self.playlist_editor.as_mut() else {
            return Task::none();
        };
        let total = editor.songs.len();
        // Ticked rows move together, as the queue's do.
        if let Some(rows) = editor.common.activation_batch() {
            use nokkvi_data::utils::reorder::{block_start, step_block_target};

            if let Some(target) = step_block_target(total, &rows, up, |row| row..row + 1) {
                move_block_before(&mut editor.songs, &rows, target);
                let start = block_start(&rows, target);
                editor.common.select_moved_block(&rows, start, up, total);
                self.sfx_engine.play(nokkvi_data::audio::SfxType::Tab);
            }
            return Task::none();
        }
        let Some(center_idx) = editor.common.get_center_item_index(total) else {
            return Task::none();
        };

        // Boundary check.
        if up && center_idx == 0 {
            return Task::none();
        }
        if !up && center_idx >= total.saturating_sub(1) {
            return Task::none();
        }

        // Insert-before semantics, exactly like the queue's hotkey reorder.
        let (from, to) = if up {
            (center_idx, center_idx - 1)
        } else {
            (center_idx, center_idx + 2)
        };
        let item = editor.songs.remove(from);
        let insert_at = if from < to { to - 1 } else { to };
        editor.songs.insert(insert_at, item);

        // The highlight follows the moved row. The one-row selection a click
        // left names another row after the reorder, so it goes.
        editor.common.slot_list.clear_multi_selection();
        editor.common.slot_list.step_offset(insert_at, total);

        self.sfx_engine.play(nokkvi_data::audio::SfxType::Tab);
        Task::none()
    }

    fn handle_editor_slot_list(
        &mut self,
        msg: crate::widgets::SlotListPageMessage,
    ) -> Task<Message> {
        // Slot hover arrives on every cursor move inside a row and leaves the
        // viewport where it was, as do the toolbar locks: neither needs the
        // prefetch below, which plans the whole viewport and sends a LoadLarge
        // for the centered row. ScrollSeek keeps it: the editor arms no
        // seek-settled timer, so this pass loads a dragged-to viewport's art.
        let hover_or_reveal = msg.is_hover_or_reveal();
        if let Some(task) = self.scroll_list::<EditorTarget>(&msg) {
            return task;
        }
        // The rows are the matches while a search is on.
        let total = self.filter_editor_songs().len();
        if let Some(editor) = self.playlist_editor.as_mut() {
            // The editor has no sort/play side effects to act on — the returned
            // action is intentionally discarded (search/sort/activate variants
            // are not surfaced by the editor's row vocabulary).
            let _ = editor.common.handle(msg, total);
        }
        if hover_or_reveal {
            return Task::none();
        }
        // Prefetch mini artwork for rows scrolled into view (mirrors the
        // queue's slot-list-change prefetch).
        self.editor_artwork_prefetch_tasks()
    }

    /// Dispatch mini-artwork prefetch for the editor buffer's visible rows.
    ///
    /// The editor reads thumbnails from the shared `artwork.album_art` cache
    /// (the same snapshot the queue and library panes pass), so without this
    /// the rows render blank gray placeholders for any album not already
    /// fetched by another view. Mirrors `handle_queue_loaded`: the canonical
    /// 80 px album-id prefetch plus a large-artwork load for the centered row.
    /// A no-op when there is no backend or the buffer is empty.
    pub(crate) fn editor_artwork_prefetch_tasks(&mut self) -> Task<Message> {
        let (Some(editor), Some(shell)) =
            (self.playlist_editor.as_ref(), self.app_service.as_ref())
        else {
            return Task::none();
        };
        // A rules session's rows are its preview's, not this buffer's (which
        // it leaves empty), with their own planner.
        if editor.rules_session().is_some() {
            return self.rules_preview_artwork_tasks();
        }
        if editor.songs.is_empty() {
            return Task::none();
        }

        let mode = self.settings.track_artwork;
        let gate = ArtworkGate::new(&self.artwork);
        let (queued, mut tasks) = queue_row_artwork_tasks(
            &editor.common.slot_list,
            editor.songs.as_slice(),
            &gate,
            shell.albums().clone(),
            mode,
        );
        drop(gate);
        // Large artwork for the centered row, so the artwork panel fills too.
        let center_album = editor
            .common
            .get_center_item_index(editor.songs.len())
            .and_then(|center_idx| editor.songs.get(center_idx))
            .and_then(|song| song.cover_key(mode))
            .map(str::to_owned);
        self.claim_minis(queued);
        if let Some(album_id) = center_album {
            tasks.push(self.panel_art_step(
                Some(crate::View::PlaylistEditor),
                crate::state::PanelArt::Album(album_id),
            ));
        }

        Task::batch(tasks)
    }

    /// Re-resolve the open editor's buffer when a backend append targeted the
    /// playlist currently being edited, so the new tracks appear.
    ///
    /// Returns `Task::none()` unless ALL hold: an edit session is active, its
    /// `playlist_id` matches `playlist_id`, the session is `Loaded`, and the
    /// buffer/metadata are clean. Re-resolving a *dirty* buffer would discard
    /// staged edits, so the refresh is skipped in that case — Save's track-dirty
    /// gate (`PlaylistEditState::is_dirty`) then leaves the backend append
    /// intact since a clean buffer is never full-overwritten. On a transient
    /// resolve failure the session is left untouched (`Loaded`, pre-append
    /// buffer) rather than marked Failed — the append already persisted, so the
    /// stale view is harmless and the next Save is a no-op on tracks.
    pub(crate) fn editor_reload_task_if_clean_match(&self, playlist_id: &str) -> Task<Message> {
        if !self.editor_matches_clean_for_reload(playlist_id) {
            return Task::none();
        }
        let id = playlist_id.to_string();
        self.shell_task(
            move |shell| async move { shell.resolve_playlist_for_editor(&id).await },
            editor_reload_result_message,
        )
    }

    /// Whether a backend append to `playlist_id` should trigger an editor
    /// re-resolve. True only when an edit session is active on that exact
    /// playlist, the session is `Loaded`, and neither the tracks nor the
    /// metadata are dirty. Pulled out as a pure predicate so the reload
    /// decision is unit-testable (the returned `Task` is not introspectable).
    pub(crate) fn editor_matches_clean_for_reload(&self, playlist_id: &str) -> bool {
        self.playlist_editor.as_ref().is_some_and(|e| {
            e.edit.playlist_id == *playlist_id
                && e.load_state == crate::state::EditorLoadState::Loaded
                && !e.edit.has_metadata_changes()
                && !e
                    .edit
                    .is_dirty(&e.songs.iter().map(|s| s.id.clone()).collect::<Vec<_>>())
        })
    }

    /// Fill the editor buffer with the async-resolved playlist rows.
    ///
    /// Seeds the dirty snapshot from the loaded rows so a freshly-loaded
    /// session is clean (fixes bug 10: `PlaylistEditState::new` seeds an empty
    /// snapshot, leaving the session always-dirty until re-seeded), and clears
    /// any stale slot-list selection (mirrors `handle_queue_loaded`).
    pub(crate) fn handle_editor_songs_loaded(
        &mut self,
        rows: Vec<QueueSongUIViewData>,
    ) -> Task<Message> {
        if let Some(editor) = self.playlist_editor.as_mut() {
            let cursor = editor.cursor_after_reload(&rows);
            editor.songs = rows.into();
            // The resolve succeeded — mark Loaded so save + track mutations are
            // allowed (the buffer now reflects the server playlist). The
            // create-and-edit-empty flow resolves to an empty Ok(vec) → Loaded,
            // so saving an intentionally-empty playlist is correctly allowed.
            editor.load_state = crate::state::EditorLoadState::Loaded;
            // Seed the dirty snapshot from the rows just stored so the session
            // starts pristine.
            let loaded_ids: Vec<String> = editor.songs.iter().map(|s| s.id.clone()).collect();
            editor.edit.update_snapshot(loaded_ids);
            // Drop any stale multi-selection — the loaded rows may not line up
            // with whatever was selected in a prior session.
            let slot_list = &mut editor.common.slot_list;
            slot_list.clear_multi_selection();
            if let Some(row) = cursor {
                slot_list.renumber_cursor(row);
            }
        }
        // Prefetch mini artwork for the freshly-loaded buffer so the rows show
        // their covers instead of blank gray placeholders. The editor never
        // otherwise populates the shared `artwork.album_art` cache for its own
        // songs (mirrors `handle_queue_loaded`).
        self.editor_artwork_prefetch_tasks()
    }

    /// Splice cross-pane-dragged rows into the editor buffer at a drop slot.
    ///
    /// The async resolve result of a browser→editor drop
    /// (`EditorMessage::SongsInserted`). The rows arrive with placeholder
    /// `entry_id`s from the resolve projection, so this assigns FRESH
    /// sequential ids (`max(existing) + 1 ..`) that cannot collide with any
    /// existing buffer row — the editor addresses rows by `entry_id` for
    /// duplicate-aware removal (Phase 4), so collisions would let one remove
    /// take out an unrelated row.
    ///
    /// `at` is the drop slot relative to the editor's current (possibly
    /// filtered) view, so it is mapped through `filter_editor_songs()` to a
    /// full-buffer insert position before splicing (invariant #1). With no
    /// search active this is the identity case. The position is clamped to the
    /// buffer length so a stale / out-of-range slot appends rather than
    /// panicking.
    fn handle_editor_songs_inserted(
        &mut self,
        rows: Vec<QueueSongUIViewData>,
        at: usize,
    ) -> Task<Message> {
        if rows.is_empty() {
            return Task::none();
        }
        // Block buffer mutations until the resolve has loaded the real tracks —
        // a cross-pane drop into a still-loading/failed session must not splice
        // into an empty/partial buffer that would then full-overwrite on save.
        if !self.editor_is_loaded() {
            return Task::none();
        }

        // Map the (possibly filtered) drop slot to a full-buffer index BEFORE
        // taking the mutable borrow. Under an active search the slot is
        // relative to the filtered view: insert AFTER the row at the matching
        // full-buffer position (or at the end when dropping past the filtered
        // tail), so the dragged rows land where the indicator showed them.
        let insert_at = {
            let filtered = self.filter_editor_songs();
            let Some(editor) = self.playlist_editor.as_ref() else {
                return Task::none();
            };
            if editor.common.search_query.is_empty() {
                at.min(editor.songs.len())
            } else {
                match filtered.get(at) {
                    // Insert before the matching full-buffer row.
                    Some(target) => editor
                        .songs
                        .iter()
                        .position(|s| s.entry_id == target.entry_id)
                        .unwrap_or(editor.songs.len()),
                    // Dropped past the filtered tail → append.
                    None => editor.songs.len(),
                }
            }
        };

        let Some(editor) = self.playlist_editor.as_mut() else {
            return Task::none();
        };

        // Fresh sequential entry_ids starting past the current max so the new
        // rows never collide with existing buffer ids.
        let base_id = editor
            .songs
            .iter()
            .map(|s| s.entry_id)
            .max()
            .map_or(0, |m| m + 1);
        let insert_at = insert_at.min(editor.songs.len());
        let cursor = editor.common.get_center_item_index(editor.songs.len());
        let added = rows.len();
        for (offset, mut row) in rows.into_iter().enumerate() {
            row.entry_id = base_id + offset as u64;
            editor.songs.insert(insert_at + offset, row);
        }

        // Drop any stale selection so it does not point at shifted rows.
        editor.common.clear_selection_for_refresh();
        // A list's cursor stays on its song, and the songs that landed show.
        let slot_list = &mut editor.common.slot_list;
        if slot_list.list().is_some()
            && let Some(row) = cursor
        {
            slot_list.renumber_cursor(if row < insert_at { row } else { row + added });
        }
        slot_list.show_dropped(insert_at..insert_at + added);
        // Fetch art for the newly dropped rows.
        self.editor_artwork_prefetch_tasks()
    }
}

/// Map the post-append editor re-resolve's result. A rejected credential
/// goes to the session-expired teardown; any other failure leaves the
/// session as it is (see [`Nokkvi::editor_reload_task_if_clean_match`]).
pub(crate) fn editor_reload_result_message(
    result: anyhow::Result<Vec<nokkvi_data::backend::queue::QueueSongUIViewData>>,
) -> Message {
    match result {
        Ok(rows) => Message::Editor(EditorMessage::SongsLoaded(rows)),
        Err(e) => {
            if let Some(msg) = crate::update::components::session_expired_message(&e) {
                return msg;
            }
            tracing::error!(" Failed to re-resolve editor buffer after append: {}", e);
            Message::NoOp
        }
    }
}
