//! Cross-pane drag-and-drop: browsing panel → queue
//!
//! Handles the application-level drag state machine:
//! 1. Press in browser pane → record origin
//! 2. Move past threshold (5px) → activate drag with browsing panel's centered item
//! 3. Release over queue pane → add to queue (single or batch)
//! 4. Release elsewhere / Escape → cancel
//!
//! Multi-selection aware: if the pressed item is within an active multi-selection,
//! the entire selection set is dragged. Otherwise, the selection is cleared and
//! only the pressed item is dragged (matching context menu semantics).
//!
//! Slot resolution is structural: every slot rendered by
//! `build_slot_list_slots` is wrapped in a `mouse_area` whose `on_enter`
//! publishes a `HoverEnterSlot { slot_index, item_index }` for the slot's
//! row, stored on `SlotListView::hovered_slot`. These handlers read that
//! state directly — no chrome reconstruction, no `cursor_y → slot` math,
//! no stored-vs-inline `slot_count` divergence.

use std::collections::HashMap;

use iced::{Task, Widget as _};
use nokkvi_data::{
    backend::queue::QueueSongUIViewData,
    types::{
        history::{Day, day_label},
        history_rows::HistoryRow,
        song::SongCover,
    },
    utils::noun::Noun,
};
use tracing::debug;

use crate::{
    Nokkvi,
    app_message::{CrossPaneDragMessage, Message},
    state::{CrossPaneDragState, DragSource, DropPlace},
    views,
    widgets::{HoveredSlot, SlotListPageState, list_layout::ListLayout},
};

/// Minimum pixel distance before a press becomes a drag
const DRAG_THRESHOLD: f32 = 5.0;

/// A resolved in-progress within-list reorder drag for the currently-active
/// surface — the play queue, or the playlist editor when it is mounted (the
/// editor replaces the left pane, so the two are mutually exclusive). Borrows
/// the live drag fields plus the surface's song buffer so the floating identity
/// ghost and the drop-indicator line can render from data by identity.
pub(crate) struct WithinListDrag<'a> {
    /// Snapshotted `entry_id`s of the grabbed row(s) (1 = single, >1 = batch).
    pub(crate) source_entry_ids: &'a [u64],
    /// Live RAW cursor, `None` until the first cursor move after the pick.
    pub(crate) cursor: Option<iced::Point>,
    /// Live drop-target slot (feeds the drop-indicator line).
    pub(crate) target_slot: Option<usize>,
    /// The active surface's song buffer (queue or editor), for identity lookup.
    songs: &'a [QueueSongUIViewData],
    /// The surface's list, where it is drawn as one and not as slots.
    list: Option<&'a ListLayout>,
}

/// The layout of a page's list, `None` while it shows slots.
fn list_of(page: &SlotListPageState) -> Option<&ListLayout> {
    Some(page.slot_list.list()?.viewport().layout())
}

impl<'a> WithinListDrag<'a> {
    /// The grabbed row, resolved from the live buffer by its snapshotted
    /// `entry_id`, so the ghost stays pinned to the same track even as the list
    /// scrolls under the drag. `None` if that row was removed mid-drag.
    pub(crate) fn ghost_song(&self) -> Option<&'a QueueSongUIViewData> {
        let first = *self.source_entry_ids.first()?;
        self.songs.iter().find(|s| s.entry_id == first)
    }

    /// Row count in the drag (1 = single, >1 = multi-selection batch).
    pub(crate) fn selection_count(&self) -> usize {
        self.source_entry_ids.len()
    }
}

/// Where a within-list drag's label of `size` sits in `window`: beside the
/// pointer, or in a list, where the drop line can be `reach` px from the
/// pointer either way, just past it below (above, at the window's foot), so the
/// line shows.
fn drag_label_place(
    cursor: iced::Point,
    size: iced::Size,
    window: iced::Size,
    reach: Option<f32>,
) -> iced::Point {
    let y = match reach {
        None => cursor.y - size.height / 2.0,
        Some(reach) => {
            let clear = reach + DROP_LINE_CLEARANCE;
            if cursor.y + clear + size.height <= window.height {
                cursor.y + clear
            } else {
                cursor.y - clear - size.height
            }
        }
    };
    // `.max(0.0)` on the upper bounds: f32::clamp panics when min > max, which
    // happens if the window is narrower/shorter than the label.
    iced::Point::new(
        (cursor.x + 12.0).clamp(0.0, (window.width - size.width - 20.0).max(0.0)),
        y.clamp(0.0, (window.height - size.height).max(0.0)),
    )
}

/// Space between the drop line's farthest place and a drag's label: the line's
/// own 2 px and a little air.
const DROP_LINE_CLEARANCE: f32 = 4.0;

/// The dragged row as the cross-pane drag ghost shows it
/// ([`Nokkvi::drag_preview_row`]).
pub(crate) struct DragPreviewRow<'a> {
    pub artwork: Option<&'a iced::widget::image::Handle>,
    pub title: String,
    pub subtitle: String,
    pub meta: String,
}

impl Nokkvi {
    /// Dispatch `CrossPaneDragMessage` sub-enum variants to their per-variant
    /// handlers. Mirrors the per-handler routing pattern other sub-enums
    /// use (e.g. `handle_find_message` in `similar.rs`).
    pub(crate) fn handle_cross_pane_drag_message(
        &mut self,
        msg: CrossPaneDragMessage,
    ) -> Task<Message> {
        match msg {
            CrossPaneDragMessage::Pressed => {
                // Nothing in the window got this press, and nothing here does.
                if crate::widgets::press_shield::take_held_back() {
                    return Task::none();
                }
                // Any left click ends keyboard focus on the nav bar (a click on
                // a tab switches the view, which clears it too).
                self.nav_focus = None;
                // A press on the Now Playing card holds it up to the release.
                self.lifted_bar_pressed();
                self.card_hold.pressed = self.card_hold.over;
                // A press can move the keyboard into or out of a search field
                // with no message of ours: ask where it went.
                let settle = crate::widgets::focused_widget_id().map(Message::SearchFocusSettled);
                self.settings_page.note_press();
                Task::batch([self.handle_cross_pane_drag_pressed(), settle])
            }
            CrossPaneDragMessage::Moved(pos) => self.handle_cross_pane_drag_moved(pos),
            CrossPaneDragMessage::Released => {
                self.lifted_bar_released();
                self.docked_card_released();
                let dropped = self.handle_cross_pane_drag_released();
                // Not on the press: a saved Interface Scale moves the button
                // from under the pointer, and the click was lost.
                if self.settings_page.number_box_left_by_click() {
                    let left = crate::widgets::focused_widget_id().map(Message::NumberBoxLeft);
                    return Task::batch([dropped, left]);
                }
                dropped
            }
            CrossPaneDragMessage::Cancel => {
                self.cancel_cross_pane_drag();
                Task::none()
            }
        }
    }
    /// The slot-list state of a list rows are dragged from.
    fn drag_source_common(&self, source: DragSource) -> &crate::widgets::SlotListPageState {
        match source {
            DragSource::Browsing(views::BrowsingView::Albums) => &self.albums_page.common,
            DragSource::Browsing(views::BrowsingView::Songs) => &self.songs_page.common,
            DragSource::Browsing(views::BrowsingView::Artists) => &self.artists_page.common,
            DragSource::Browsing(views::BrowsingView::Genres) => &self.genres_page.common,
            DragSource::Browsing(views::BrowsingView::Similar) => &self.similar_page.common,
            DragSource::History => &self.history_page.common,
        }
    }

    /// The rows a drag can take from `source`: its loaded ones, an open row's
    /// own included.
    fn drag_source_len(&self, source: DragSource) -> usize {
        let library = &self.library;
        match source {
            DragSource::Browsing(views::BrowsingView::Albums) => {
                self.albums_page.expansion.flattened_len(&library.albums)
            }
            DragSource::Browsing(views::BrowsingView::Songs) => library.songs.len(),
            DragSource::Browsing(views::BrowsingView::Artists) => {
                self.artists_page.expansion.flattened_len(&library.artists)
            }
            DragSource::Browsing(views::BrowsingView::Genres) => {
                self.genres_page.expansion.flattened_len(&library.genres)
            }
            DragSource::Browsing(views::BrowsingView::Similar) => {
                self.similar_songs.as_ref().map_or(0, |s| s.songs.len())
            }
            DragSource::History => self.history.rows.len(),
        }
    }

    /// Mutable twin of [`Self::drag_source_common`].
    fn drag_source_common_mut(
        &mut self,
        source: DragSource,
    ) -> &mut crate::widgets::SlotListPageState {
        match source {
            DragSource::Browsing(views::BrowsingView::Albums) => &mut self.albums_page.common,
            DragSource::Browsing(views::BrowsingView::Songs) => &mut self.songs_page.common,
            DragSource::Browsing(views::BrowsingView::Artists) => &mut self.artists_page.common,
            DragSource::Browsing(views::BrowsingView::Genres) => &mut self.genres_page.common,
            DragSource::Browsing(views::BrowsingView::Similar) => &mut self.similar_page.common,
            DragSource::History => &mut self.history_page.common,
        }
    }

    /// The library panes of the pane layout a row can be dragged out of into
    /// the queue: Songs, Albums, Artists, Genres and History, wherever one is on
    /// screen beside the queue. Empty without panes, or with the queue
    /// nowhere on screen to drop on.
    fn library_pane_drag_sources(&self) -> Vec<DragSource> {
        if !self.layout_active() || !self.view_on_screen(crate::View::Queue) {
            return Vec::new();
        }
        views::BrowsingView::ALL
            .iter()
            .copied()
            .filter(|tab| tab.view().is_some_and(|view| self.view_on_screen(view)))
            .map(DragSource::Browsing)
            .chain((self.view_on_screen(crate::View::History)).then_some(DragSource::History))
            .collect()
    }

    /// The list under the cursor that a press would drag a row out of, and
    /// the slot hovered there: the browsing panel's active tab, or a library
    /// pane of the layout. `None` over chrome, gaps, an empty area or the
    /// queue itself.
    fn hovered_drag_source(&self) -> Option<(DragSource, HoveredSlot)> {
        self.browsing_tab_drawn()
            .map(DragSource::Browsing)
            .into_iter()
            .chain(self.library_pane_drag_sources())
            .find_map(|source| {
                self.drag_source_common(source)
                    .slot_list
                    .hovered_slot
                    .map(|slot| (source, slot))
            })
    }

    /// The list the drag in progress picks its rows from: the one its press
    /// recorded, else the browsing panel's active tab.
    fn drag_source(&self) -> Option<DragSource> {
        self.cross_pane_drag.source.or_else(|| {
            Some(DragSource::Browsing(
                self.browsing_panel.as_ref()?.active_view,
            ))
        })
    }

    /// Mouse pressed — record origin for threshold detection.
    /// Only arms the drag state machine when the cursor is over a populated
    /// slot in the browsing panel's active view; chrome, queue pane, and
    /// empty-trailing-slot presses are no-ops.
    pub(crate) fn handle_cross_pane_drag_pressed(&mut self) -> Task<Message> {
        // Theater Mode hides both panes; a press there is never a drag.
        if self.theater.active {
            return Task::none();
        }
        // When Ctrl or Shift is held the user is multi-selecting, not starting
        // a drag.  Bail out to avoid clearing the selection state — the button's
        // on_press (which fires on mouse-up) will handle the click via
        // handle_slot_click with the correct modifiers.
        let mods = self.window.keyboard_modifiers;
        if mods.control() || mods.shift() {
            return Task::none();
        }

        // Press only counts as drag-start when the cursor is over a real
        // browser-pane slot. The per-slot `mouse_area::on_enter` already
        // wrote that into the active view's `hovered_slot`, so:
        //   - cursor over chrome / queue pane / different view → None,
        //     no drag armed.
        //   - cursor over a trailing empty browser slot → no item to drag,
        //     no drag armed.
        //   - cursor over a populated slot → arm with that item index.
        // Every press names its own list afresh: the last drag's must not
        // outlive it.
        self.cross_pane_drag.source = None;
        let (source, pressed) = match self.hovered_drag_source() {
            // The row a list holds at its top is that row still.
            Some((
                source,
                slot @ (HoveredSlot::Item {
                    item_index,
                    items_len,
                    ..
                }
                | HoveredSlot::Held {
                    item_index,
                    items_len,
                    ..
                }),
            )) => {
                let slots = &self.drag_source_common(source).slot_list;
                let rows = if slots.list().is_some() {
                    // An album's header stands for all its songs.
                    (slots.items_at_slot(slot.slot_index(), items_len))
                        .unwrap_or(item_index..item_index + 1)
                } else {
                    // The slot's row by now: under a pointer at rest the wheel,
                    // or rows that came in, put another one there, and it says
                    // so at the next move only.
                    let len = self.drag_source_len(source);
                    let Some(rows) = slots.items_at_slot(slot.slot_index(), len) else {
                        return Task::none();
                    };
                    rows
                };
                (source, rows)
            }
            Some((_, HoveredSlot::Empty { .. })) | None => return Task::none(),
        };

        self.cross_pane_drag.source = Some(source);
        self.cross_pane_drag.press_origin = Some(self.cross_pane_drag.last_cursor_position);
        self.cross_pane_drag.pressed_item = Some(pressed.start);
        self.cross_pane_drag.pressed_rows = pressed.len();

        // Selection mutation is deferred to `handle_cross_pane_drag_moved`
        // once the drag threshold is exceeded. Mutating on press would
        // race with the per-row checkbox toggle (which also fires on a
        // left-click in the browser pane) — the toggle removes the index,
        // this handler re-inserts it, and the user sees the just-clicked
        // checkbox stay checked while every other selected one disappears.
        //
        // Plain clicks now leave selection untouched here; the row's
        // button (`SlotListPageMessage::SetOffset` on release) and the checkbox's
        // `SlotListPageMessage::SelectionToggle` retain full ownership of the
        // click-to-select behaviour.

        debug!(" [DRAG] Press on browser pane: rows {pressed:?}");

        Task::none()
    }

    /// Cursor moved while tracking — check threshold and update drag position.
    pub(crate) fn handle_cross_pane_drag_moved(&mut self, position: iced::Point) -> Task<Message> {
        self.cross_pane_drag.last_cursor_position = position;
        // The player bar lifted over a cover follows the pointer.
        self.lifted_bar_pointer(position);
        if self.theater.active {
            return Task::none();
        }

        // If we have a press origin but no active drag, check threshold
        if let Some(origin) = self.cross_pane_drag.press_origin {
            if self.cross_pane_drag.active.is_none() {
                let dx = position.x - origin.x;
                let dy = position.y - origin.y;
                let distance = (dx * dx + dy * dy).sqrt();

                if distance >= DRAG_THRESHOLD {
                    // Threshold exceeded — activate drag
                    debug!(
                        " [DRAG] Cross-pane drag started from ({:.0}, {:.0})",
                        origin.x, origin.y
                    );

                    // Determine the drag's selection batch *now* — only
                    // when the gesture is firmly a drag, not on every
                    // press. Press-time mutation conflicted with the
                    // checkbox toggle.
                    //
                    // If the pressed item (every song of a pressed album
                    // header) is already in the multi-selection, the whole
                    // batch is dragged. Otherwise, clear and select only what
                    // was pressed (matching evaluate_context_menu semantics).
                    // A row a list shows but the app has not loaded is never
                    // ticked: the drop puts the cursor on it, and the add
                    // waits for it (`await_missing_row`).
                    let selection_count = if let (Some(source), Some(pressed_index)) =
                        (self.drag_source(), self.cross_pane_drag.pressed_item)
                    {
                        let pressed =
                            pressed_index..pressed_index + self.cross_pane_drag.pressed_rows;
                        let loaded = pressed.end <= self.drag_source_len(source);
                        let common = self.drag_source_common_mut(source);
                        let selected = &common.slot_list.selected_indices;
                        if !pressed.clone().all(|row| selected.contains(&row)) {
                            common.clear_multi_selection();
                            if loaded {
                                common.slot_list.selected_indices.extend(pressed);
                                common.slot_list.anchor_index = Some(pressed_index);
                            }
                        }
                        common.slot_list.selected_indices.len().max(1)
                    } else {
                        1
                    };
                    self.cross_pane_drag.selection_count = selection_count;

                    self.cross_pane_drag.active = Some(CrossPaneDragState {
                        origin,
                        cursor: position,
                        center_index: self.cross_pane_drag.pressed_item,
                        selection_count,
                    });
                }
            } else if let Some(drag) = self.cross_pane_drag.active.as_mut() {
                // Active drag — drop target is read structurally from the
                // queue's hover state at render / release time, so the only
                // mutation here is to track the cursor for the floating
                // preview overlay.
                drag.cursor = position;
            }
        }

        Task::none()
    }

    /// Mouse released — check if drop is over queue pane, trigger add-to-queue at drop position.
    pub(crate) fn handle_cross_pane_drag_released(&mut self) -> Task<Message> {
        // A bar carried by its handle in the layout editor lands here too:
        // this is the one window-level release the app listens to.
        if let Some(task) = self.release_carried_chrome(self.cross_pane_drag.last_cursor_position) {
            self.cross_pane_drag.clear_press_tracking();
            self.cross_pane_drag.active = None;
            return task;
        }
        // Clear press state regardless
        self.cross_pane_drag.clear_press_tracking();

        let drag = match self.cross_pane_drag.active.take() {
            Some(d) => d,
            None => return Task::none(), // No active drag
        };

        // Drop is over the left pane iff one of its slots is currently
        // hovered. No cursor-X check needed — the per-slot `mouse_area` only
        // fires `on_enter` when the cursor is inside a slot's rendered bounds.
        //
        // While editing, the LEFT pane is the playlist editor, so the drop
        // target comes from the editor's own hovered slot and the staleness
        // gate compares against the editor buffer (plan §5.6). The resolved
        // batch is then routed into the editor buffer by
        // `add_or_insert_batch_to_queue_task` (which reads `playlist_editor`)
        // — the live queue/engine/redb are never touched.
        let is_editor_drop = self.playlist_editor.is_some();
        let drop_index = if is_editor_drop {
            self.compute_editor_drop_slot()
        } else {
            self.compute_queue_drop_slot()
        };
        let insert_index = match drop_index {
            Some(idx) => idx,
            None => {
                // On the queue path, `compute_queue_drop_slot` only returns
                // `None` when the cursor is over no queue slot OR the hovered
                // row no longer resolves to a live `entry_id` (e.g. it was
                // removed mid-drag). Both are genuinely-unplaceable drops, so
                // surface feedback instead of silently cancelling — matching
                // the intra-pane reorder / keyboard-move paths that toast
                // when an action can't be applied. The editor path keeps its
                // silent cancel (no filtered-vs-full split exercised there).
                if !is_editor_drop && self.queue_page.common.slot_list.hovered_slot.is_some() {
                    self.toast_warn("Could not place item in the filtered queue");
                }
                debug!(" [DRAG] Cross-pane drag cancelled: released outside drop-target slots");
                self.untick_dragged_heading();
                return Task::none();
            }
        };

        // Store the target position for the update handler to consume
        self.cross_pane_drag.pending_queue_insert_position = Some(insert_index);

        debug!(" [DRAG] Drop target index: {insert_index}");

        // For single-item drags: set selected_offset so AddCenterToQueue picks up
        // the correct item. This is necessary because the button's SlotListSetOffset
        // never fired (Iced buttons fire on release, not press).
        //
        // For multi-selection drags (selection_count > 1): skip this — the
        // selected_indices are already populated from handle_cross_pane_drag_pressed
        // and AddCenterToQueue will resolve the batch from them.
        if drag.selection_count <= 1
            && let (Some(center_idx), Some(source)) = (drag.center_index, self.drag_source())
        {
            let total = self.drag_source_len(source);
            self.drag_source_common_mut(source)
                .slot_list
                .set_selected(center_idx, total);
        }

        // Dispatch the existing AddCenterToQueue message for the browsing panel's active view.
        // This reuses all existing add-to-queue logic (song resolution, backend calls, etc.)
        // The update handler will check `cross_pane_drag.pending_queue_insert_position`
        // to decide whether to insert at position or append.
        self.dispatch_browser_add_to_queue()
    }

    /// Cancel active drag (Escape key, etc.)
    ///
    /// Intentionally NOT a full `CrossPaneDragUi::default()` reset:
    /// `pending_queue_insert_position` is left alone so a drop that already
    /// dispatched `AddCenterToQueue` can still consume its position.
    pub(crate) fn cancel_cross_pane_drag(&mut self) {
        if self.cross_pane_drag.active.is_some() {
            debug!(" [DRAG] Cross-pane drag cancelled by user");
            self.untick_dragged_heading();
        }
        self.cross_pane_drag.active = None;
        self.cross_pane_drag.clear_press_tracking();
    }

    /// A drag ended with nothing added. It ticked the row it picked up, and a
    /// heading of the History shows no tick: Enter on another row further on
    /// would play that heading's day.
    pub(crate) fn untick_dragged_heading(&mut self) {
        if self.cross_pane_drag.source == Some(DragSource::History) {
            self.history_page.untick_headings(&self.history);
        }
    }

    /// Dispatch the drag source's AddCenterToQueue message (the browsing
    /// panel's active tab, or the library pane the row came from).
    /// This reuses the exact same code path as the Shift+A hotkey.
    fn dispatch_browser_add_to_queue(&self) -> Task<Message> {
        let Some(source) = self.drag_source() else {
            return Task::none();
        };

        let msg = match source {
            DragSource::Browsing(views::BrowsingView::Albums) => {
                Message::Albums(views::AlbumsMessage::SlotList(
                    crate::widgets::SlotListPageMessage::AddCenterToQueue,
                ))
            }
            DragSource::Browsing(views::BrowsingView::Songs) => {
                Message::Songs(views::SongsMessage::SlotList(
                    crate::widgets::SlotListPageMessage::AddCenterToQueue,
                ))
            }
            DragSource::Browsing(views::BrowsingView::Artists) => {
                Message::Artists(views::ArtistsMessage::SlotList(
                    crate::widgets::SlotListPageMessage::AddCenterToQueue,
                ))
            }
            DragSource::Browsing(views::BrowsingView::Genres) => {
                Message::Genres(views::GenresMessage::SlotList(
                    crate::widgets::SlotListPageMessage::AddCenterToQueue,
                ))
            }
            DragSource::Browsing(views::BrowsingView::Similar) => {
                Message::Similar(views::SimilarMessage::SlotList(
                    crate::widgets::SlotListPageMessage::AddCenterToQueue,
                ))
            }
            DragSource::History => Message::History(views::HistoryMessage::SlotList(
                crate::widgets::SlotListPageMessage::AddCenterToQueue,
            )),
        };

        Task::done(msg)
    }

    /// The drag ghost's text-only fallback, used wherever the centered row cannot
    /// be resolved into a slot replica. One builder for all four fallback sites so
    /// the copy and the font stay in lockstep — the explicit `.font()` is required
    /// because the daemon's default font is a launch-time snapshot that an
    /// in-session font change does not reach (see `main.rs`).
    fn drag_fallback_label() -> iced::Element<'static, Message> {
        // The ghost's own forced ink: the label sits on its loud accent fill.
        iced::widget::text("Drag to queue")
            .font(crate::theme::ui_font())
            .color(crate::widgets::slot_list::SlotListSlotStyle::drag_preview().text_color)
            .boxed()
    }

    /// What the drag ghost shows for the dragged row: its thumbnail and three
    /// lines of text. `None` when no drag is active or the row is gone.
    ///
    /// The dragged index is a FLATTENED slot index: under an expanded parent
    /// it counts the child rows too, so the expansion views resolve it
    /// through their `ExpansionState` and never index the parent list with it
    /// (gotchas/expansion.md).
    pub(crate) fn drag_preview_row(&self) -> Option<DragPreviewRow<'_>> {
        use crate::views::{artists::discography::DiscographyRow, expansion::SlotListEntry};

        let source = self.drag_source()?;
        let idx = self.cross_pane_drag.active.as_ref()?.center_index?;
        let mode = self.settings.track_artwork;
        let minis = &self.artwork.album_art.snapshot;

        let album_row = |a: &'_ nokkvi_data::backend::albums::AlbumUIViewData| DragPreviewRow {
            artwork: minis.get(&a.id),
            title: a.name.clone(),
            subtitle: a.artist.clone(),
            meta: Noun::SONG.count(a.song_count),
        };
        let song_row = |s: &'_ nokkvi_data::backend::songs::SongUIViewData| DragPreviewRow {
            artwork: s.cover_key(mode).and_then(|key| minis.get(key)),
            title: s.title.clone(),
            subtitle: s.artist.clone(),
            meta: s.album.clone(),
        };

        match source {
            DragSource::Browsing(views::BrowsingView::Albums) => {
                let albums = &self.library.albums;
                let entry = self
                    .albums_page
                    .expansion
                    .get_entry_at(idx, albums, |a| &a.id)?;
                Some(match entry {
                    SlotListEntry::Parent(album) => album_row(album),
                    SlotListEntry::Child(song, _) => song_row(song),
                })
            }
            DragSource::Browsing(views::BrowsingView::Songs) => {
                self.library.songs.get(idx).map(song_row)
            }
            DragSource::Browsing(views::BrowsingView::Artists) => {
                let artists = &self.library.artists;
                let entry = self
                    .artists_page
                    .expansion
                    .get_entry_at(idx, artists, |a| &a.id)?;
                Some(match entry {
                    SlotListEntry::Parent(artist) => DragPreviewRow {
                        artwork: minis.get(&artist.id),
                        title: artist.name.clone(),
                        subtitle: Noun::ALBUM.count(artist.album_count),
                        meta: Noun::SONG.count(artist.song_count),
                    },
                    SlotListEntry::Child(DiscographyRow::Album(album), _) => album_row(album),
                    // A header stands for its section's albums, as in every
                    // other batch (`ArtistsPage::batch_targets`).
                    SlotListEntry::Child(DiscographyRow::Section(header), artist_id) => {
                        DragPreviewRow {
                            artwork: minis.get(&artist_id),
                            title: header.group.label().to_string(),
                            subtitle: artists
                                .iter()
                                .find(|a| a.id == artist_id)
                                .map(|a| a.name.clone())
                                .unwrap_or_default(),
                            meta: Noun::ALBUM.count(header.count),
                        }
                    }
                })
            }
            DragSource::Browsing(views::BrowsingView::Genres) => {
                let genres = &self.library.genres;
                let entry = self
                    .genres_page
                    .expansion
                    .get_entry_at(idx, genres, |g| &g.id)?;
                Some(match entry {
                    SlotListEntry::Parent(genre) => DragPreviewRow {
                        artwork: self.artwork.genre.mini.snapshot.get(&genre.id),
                        title: genre.name.clone(),
                        subtitle: Noun::ALBUM.count(genre.album_count),
                        meta: Noun::SONG.count(genre.song_count),
                    },
                    SlotListEntry::Child(album, _) => album_row(album),
                })
            }
            DragSource::Browsing(views::BrowsingView::Similar) => self
                .similar_songs
                .as_ref()
                .and_then(|state| state.songs.get(idx))
                .map(|s| DragPreviewRow {
                    artwork: s.cover_key(mode).and_then(|key| minis.get(key)),
                    title: s.title.clone(),
                    subtitle: s.artist.clone(),
                    meta: s.album.clone(),
                }),
            DragSource::History => {
                let song = self.history.cover_song_at(idx)?;
                let artwork = song.cover_key(mode).and_then(|key| minis.get(key));
                Some(match self.history.rows.get(idx)? {
                    HistoryRow::Day { day, plays, .. } => {
                        let (title, subtitle) = day_label(*day, Day::today());
                        DragPreviewRow {
                            artwork,
                            title,
                            subtitle,
                            meta: Noun::PLAY.count(*plays),
                        }
                    }
                    row @ HistoryRow::Run { .. } => DragPreviewRow {
                        artwork,
                        title: song.album.clone(),
                        subtitle: song.artist.clone(),
                        meta: self.history.run_said(row)?.count,
                    },
                    HistoryRow::More => return None,
                    HistoryRow::Play(_) | HistoryRow::InRun(_) => DragPreviewRow {
                        artwork,
                        title: song.title.clone(),
                        subtitle: song.artist.clone(),
                        meta: song.album.clone(),
                    },
                })
            }
        }
    }

    /// Render a full slot list slot replica for the centered browsing panel item.
    /// Uses the same shared helpers (`slot_list_artwork_column`, `slot_list_text_column`,
    /// `slot_list_metadata_column`) as the actual views for pixel-perfect fidelity.
    pub(crate) fn render_drag_slot(&self) -> iced::Element<'_, Message> {
        use iced::Element;

        let Some(drag) = self.cross_pane_drag.active.as_ref() else {
            return Self::drag_fallback_label();
        };
        let selection_count = drag.selection_count;

        let slot_content: Element<'_, Message> = match self.drag_preview_row() {
            Some(row) => {
                Self::build_drag_preview_row(row.artwork, row.title, row.subtitle, row.meta)
            }
            None => Self::drag_fallback_label(),
        };

        Self::wrap_drag_preview_slot(
            slot_content,
            selection_count,
            iced::alignment::Vertical::Top,
        )
    }

    /// Wrap a drag-preview row in the bold ghost style (loud accent fill, legible
    /// text, accent ring — not the quiet border-only in-list selection look),
    /// overlaying a `×N` count badge for multi-selection drags, at the top of
    /// a slot-sized ghost or centred on a one-line one. Shared by the
    /// cross-pane ghost ([`Self::render_drag_slot`]) and the within-list reorder ghost
    /// ([`Self::render_within_list_drag_slot`]).
    pub(crate) fn wrap_drag_preview_slot(
        slot_content: iced::Element<'_, Message>,
        selection_count: usize,
        badge_at: iced::alignment::Vertical,
    ) -> iced::Element<'_, Message> {
        use iced::Length;

        use crate::widgets::slot_list::SlotListSlotStyle;
        let style = SlotListSlotStyle::drag_preview();

        if selection_count > 1 {
            let badge = iced::widget::container(
                iced::widget::text(format!("×{selection_count}"))
                    .size(13)
                    .font(crate::theme::ui_font())
                    .color(crate::theme::legible_text_on(
                        crate::theme::accent_fill_calm(),
                    )),
            )
            .padding(iced::Padding {
                left: 6.0,
                right: 6.0,
                top: 2.0,
                bottom: 2.0,
            })
            .style(|_theme: &iced::Theme| iced::widget::container::Style {
                background: Some(crate::theme::accent_fill_calm().into()),
                border: iced::Border {
                    radius: crate::theme::ui_border_radius(),
                    ..Default::default()
                },
                ..Default::default()
            });

            let stack = iced::widget::Stack::new()
                .push(
                    iced::widget::container(slot_content)
                        .style(move |_theme| style.to_container_style())
                        .width(Length::Fill)
                        .height(Length::Fill)
                        .boxed(),
                )
                .push(
                    iced::widget::container(badge)
                        .width(Length::Fill)
                        .height(Length::Fill)
                        .align_x(iced::alignment::Horizontal::Right)
                        .align_y(badge_at)
                        .padding(iced::Padding {
                            top: if badge_at == iced::alignment::Vertical::Top {
                                4.0
                            } else {
                                0.0
                            },
                            right: 8.0,
                            ..Default::default()
                        })
                        .boxed(),
                );

            stack.boxed()
        } else {
            iced::widget::container(slot_content)
                .style(move |_theme| style.to_container_style())
                .width(Length::Fill)
                .height(Length::Fill)
                .boxed()
        }
    }

    /// Build a drag preview row with artwork, text columns, and metadata.
    /// Shared by all view types in `render_drag_slot`.
    fn build_drag_preview_row<'a>(
        artwork: Option<&'a iced::widget::image::Handle>,
        title: String,
        subtitle: String,
        meta: String,
    ) -> iced::Element<'a, Message> {
        use iced::{Alignment, Length, widget::row};
        use nokkvi_data::utils::scale::calculate_font_size;

        use crate::widgets::slot_list::{
            SlotListSlotStyle, SlotTextColumn, slot_list_artwork_column, slot_list_metadata_column,
            slot_list_text_column,
        };

        let style = SlotListSlotStyle::drag_preview();
        let row_height = 64.0_f32;
        let artwork_size = (row_height - 16.0).max(32.0);
        let title_size = calculate_font_size(16.0, row_height);
        let subtitle_size = calculate_font_size(13.0, row_height);
        let meta_size = calculate_font_size(12.0, row_height);

        row![
            slot_list_artwork_column(artwork, artwork_size, true, false, 1.0),
            slot_list_text_column(
                SlotTextColumn {
                    title,
                    title_on_press: None,
                    title_size,
                    subtitle,
                    subtitle_on_press: None,
                    subtitle_size,
                    is_bold: true,
                },
                style,
                50,
            ),
            slot_list_metadata_column(meta, None, meta_size, style, 22),
        ]
        .spacing(6.0)
        .padding(iced::Padding {
            left: 8.0,
            right: 4.0,
            top: 4.0,
            bottom: 4.0,
        })
        .align_y(Alignment::Center)
        .height(Length::Fill)
        .boxed()
    }

    /// The drag preview of a one-line song, as its row reads: a small cover, the
    /// title and the artist after it. `letters` is the row height whose type it
    /// takes, `height` its own.
    fn build_one_line_drag_preview<'a>(
        artwork: Option<&'a iced::widget::image::Handle>,
        title: String,
        artist: String,
        letters: f32,
        height: f32,
        selection_count: usize,
    ) -> iced::Element<'a, Message> {
        use iced::{Alignment, Length, widget::row};

        use crate::{
            views::one_line_row::RowSizes,
            widgets::slot_list::{
                SLOT_LIST_SLOT_PADDING, SlotListRowMetrics, SlotListSlotStyle, SlotTextColumn,
                slot_list_artwork_column, slot_list_text_beside,
            },
        };

        let metrics = SlotListRowMetrics::from_row(letters);
        row![
            slot_list_artwork_column(artwork, RowSizes::cover(height, false), true, false, 1.0),
            slot_list_text_beside(
                SlotTextColumn {
                    title,
                    title_on_press: None,
                    title_size: metrics.title_size_lg,
                    subtitle: artist,
                    subtitle_on_press: None,
                    subtitle_size: metrics.subtitle_size,
                    is_bold: true,
                },
                None,
                SlotListSlotStyle::drag_preview(),
                RowSizes::shares(metrics.title_size_lg, metrics.subtitle_size),
            ),
        ]
        .spacing(6.0)
        .padding(iced::Padding {
            left: SLOT_LIST_SLOT_PADDING,
            // Clear of the count badge.
            right: if selection_count > 1 {
                48.0
            } else {
                SLOT_LIST_SLOT_PADDING
            },
            ..iced::Padding::ZERO
        })
        .align_y(Alignment::Center)
        .height(Length::Fill)
        .boxed()
    }

    /// The active within-list reorder drag for the current surface (the playlist
    /// editor if mounted, else the play queue), gated on an accepted pick and no
    /// active search. `None` when nothing is being dragged in the current
    /// surface. Consumed by the floating ghost and the drop-indicator line.
    pub(crate) fn active_within_list_drag(&self) -> Option<WithinListDrag<'_>> {
        // A cross-pane drag owns the floating ghost + drop indicator; the two
        // drag systems are mutually exclusive, so never surface both at once.
        if self.cross_pane_drag.active.is_some() {
            return None;
        }
        // The editor replaces the left pane while mounted, so it takes
        // precedence; a mounted editor with no active drag never falls through
        // to the (hidden) queue.
        if let Some(editor) = self.playlist_editor.as_ref() {
            if editor.drag_source.is_some() && editor.common.search_query.is_empty() {
                return Some(WithinListDrag {
                    source_entry_ids: editor.drag_source.as_deref().unwrap_or(&[]),
                    cursor: editor.drag_cursor,
                    target_slot: editor.drag_target_slot,
                    songs: editor.songs.as_slice(),
                    list: list_of(&editor.common),
                });
            }
            return None;
        }
        if self.queue_page.drag_source.is_some() && self.queue_page.common.search_query.is_empty() {
            return Some(WithinListDrag {
                source_entry_ids: self.queue_page.drag_source.as_deref().unwrap_or(&[]),
                cursor: self.queue_page.drag_cursor,
                target_slot: self.queue_page.drag_target_slot,
                songs: self.library.queue_songs.as_slice(),
                list: list_of(&self.queue_page.common),
            });
        }
        None
    }

    /// The floating identity ghost for an in-progress within-list reorder drag,
    /// positioned at the live cursor. Pushed into the top-level `Stack` (outside
    /// the slot list's clip). Rendered from the grabbed row's data BY IDENTITY,
    /// so it stays pinned to the same track even as the list scrolls under the
    /// drag. `None` when no within-list drag is active, before the first cursor
    /// move, or if the grabbed row was removed mid-drag.
    pub(crate) fn render_within_list_drag_slot(&self) -> Option<iced::Element<'_, Message>> {
        use iced::{Length, widget::container};

        let drag = self.active_within_list_drag()?;
        let cursor = drag.cursor?;
        let song = drag.ghost_song()?;
        let selection_count = drag.selection_count();

        let art = song
            .cover_key(self.settings.track_artwork)
            .and_then(|key| self.artwork.album_art.snapshot.get(key));
        let one_line = drag
            .list
            .map(|layout| layout.metrics())
            .filter(|metrics| metrics.one_line);
        let (row, slot_height, badge_at) = match one_line {
            Some(metrics) => (
                Self::build_one_line_drag_preview(
                    art,
                    song.title.clone(),
                    song.artist.clone(),
                    metrics.letters,
                    metrics.song,
                    selection_count,
                ),
                metrics.song,
                iced::alignment::Vertical::Center,
            ),
            None => (
                Self::build_drag_preview_row(
                    art,
                    song.title.clone(),
                    song.artist.clone(),
                    song.album.clone(),
                ),
                64.0,
                iced::alignment::Vertical::Top,
            ),
        };
        let slot_element = Self::wrap_drag_preview_slot(row, selection_count, badge_at);

        let slot_width = (self.window.width * 0.42).min(600.0);
        let place = drag_label_place(
            cursor,
            iced::Size::new(slot_width, slot_height),
            iced::Size::new(self.window.width, self.window.height),
            drag.list.map(ListLayout::drop_reach),
        );
        let (pad_left, pad_top) = (place.x, place.y);

        let overlay = container(
            container(slot_element)
                .width(Length::Fixed(slot_width))
                .height(Length::Fixed(slot_height)),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .padding(iced::Padding {
            top: pad_top,
            left: pad_left,
            right: 0.0,
            bottom: 0.0,
        });

        Some(overlay.boxed())
    }

    /// Translate a *filtered* queue row index (slot-list space when a queue
    /// search is active) into the corresponding *full* `queue_songs` index.
    ///
    /// When a search filters the queue to a strict subset, slot-list indices
    /// (and the `item_index` baked into a `HoveredSlot`) are relative to the
    /// filtered view, not the live `queue_songs` buffer. Downstream insert
    /// paths (`insert_batch_at_position`) operate on the FULL queue, so the
    /// filtered index must be mapped back through the canonical per-row
    /// identifier rather than used verbatim.
    ///
    /// Queue rows are addressed by `entry_id` (gotchas/queue.md), which is
    /// duplicate-safe — `track_number` and bare positions drift the moment an
    /// optimistic mutation lands. Resolve the filtered row's `entry_id`, then
    /// find its live position in `queue_songs`. Returns `None` when the
    /// filtered index is out of range or the row no longer exists in the live
    /// queue (e.g. it was removed mid-drag), which is inherently
    /// staleness-safe: a vanished row yields `None` instead of a stale index.
    ///
    /// When no search is active `filter_queue_songs()` returns
    /// `Cow::Borrowed` (zero-cost) and the lookup resolves to the identical
    /// position, so this is safe to call unconditionally.
    fn filtered_queue_index_to_full(&self, filtered_index: usize) -> Option<usize> {
        let entry_id = self.filter_queue_songs().get(filtered_index)?.entry_id;
        self.library
            .queue_songs
            .iter()
            .position(|s| s.entry_id == entry_id)
    }

    /// The rows a drop goes among: the playlist's being edited, else the
    /// queue's.
    fn drop_rows(&self) -> &[QueueSongUIViewData] {
        match &self.playlist_editor {
            Some(editor) => &editor.songs,
            None => &self.library.queue_songs,
        }
    }

    /// Keep a drop above `row` for rows that are still to come.
    pub(super) fn drop_place(&self, row: usize) -> DropPlace {
        let under = self.drop_rows().iter().skip(row);
        DropPlace {
            under: under.map(|song| song.entry_id).collect(),
            in_editor: self.playlist_editor.is_some(),
        }
    }

    /// The row `place` is above now: the first one from under its line that is
    /// still there. With none left it is the end.
    pub(super) fn drop_row(&self, place: &DropPlace) -> usize {
        let rows = self.drop_rows();
        let at: HashMap<u64, usize> = (rows.iter().enumerate())
            .map(|(row, song)| (song.entry_id, row))
            .collect();
        (place.under.iter())
            .find_map(|entry| at.get(entry).copied())
            .unwrap_or(rows.len())
    }

    /// Resolve the queue insertion index for the current cross-pane drag.
    ///
    /// Reads `queue_page.common.slot_list.hovered_slot`, which the per-slot
    /// `mouse_area::on_enter` / `on_move` writes whenever the cursor is
    /// over a queue slot's rendered bounds. `HoveredSlot::Item { item_index }`
    /// maps to insert-before-that-item; `HoveredSlot::Empty` (cursor on a
    /// trailing empty slot — top-packing tail or queue end) maps to
    /// insert-at-end. `None` means the cursor is not over any queue slot
    /// at all — either it is on chrome, a different pane, or completely
    /// outside the slot list.
    ///
    /// The hovered `item_index` is in filtered slot-list space, so it is
    /// translated to a full-queue index via [`Self::filtered_queue_index_to_full`]
    /// (resolving through the row's `entry_id`). This keeps cross-pane drops
    /// working while a queue search filters the queue to a strict subset, and
    /// is inherently staleness-safe: a row that no longer exists yields `None`
    /// (the released drag then surfaces feedback rather than mis-dropping at a
    /// position that no longer matches what the user sees). The `Empty`
    /// (append) case uses the FULL `queue_songs.len()` so the drop still lands
    /// at the true queue end regardless of the active filter.
    pub(crate) fn compute_queue_drop_slot(&self) -> Option<usize> {
        let hovered = self.queue_page.common.slot_list.hovered_slot?;
        match hovered {
            HoveredSlot::Item { item_index, .. } | HoveredSlot::Held { item_index, .. } => {
                self.filtered_queue_index_to_full(item_index)
            }
            HoveredSlot::Empty { .. } => Some(self.library.queue_songs.len()),
        }
    }

    /// Editor-mode sibling of [`Self::compute_queue_drop_slot`].
    ///
    /// While a playlist edit session is active, the LEFT split-view pane is the
    /// editor (not the live queue), so the drop target is read from the
    /// editor's own `hovered_slot` and the staleness length-gate compares
    /// against the editor buffer length (plan §5.6) — never the queue length.
    /// Returns `None` (cancel the drop) when no edit session is active, no
    /// editor slot is hovered, or the hover payload is stale relative to the
    /// editor buffer.
    pub(crate) fn compute_editor_drop_slot(&self) -> Option<usize> {
        let editor = self.playlist_editor.as_ref()?;
        let hovered = editor.common.slot_list.hovered_slot?;
        let current_len = editor.songs.len();
        let baked_len = match hovered {
            HoveredSlot::Item { items_len, .. }
            | HoveredSlot::Empty { items_len, .. }
            | HoveredSlot::Held { items_len, .. } => items_len,
        };
        if baked_len != current_len {
            return None;
        }
        match hovered {
            HoveredSlot::Item { item_index, .. } | HoveredSlot::Held { item_index, .. } => {
                Some(item_index)
            }
            HoveredSlot::Empty { .. } => Some(current_len),
        }
    }
}

#[cfg(test)]
mod tests {
    use iced::{Point, Size};

    use super::drag_label_place;

    /// In a list the label never lies over the gap a release would use, at any
    /// height of the pointer; beside slots it is centred on the pointer.
    #[test]
    fn a_drag_label_in_a_list_leaves_the_drop_line_in_sight() {
        let window = Size::new(1000.0, 700.0);
        for (height, reach) in [(28.0, 14.0), (28.0, 28.0), (56.0, 42.0), (64.0, 25.0)] {
            let size = Size::new(420.0, height);
            for y in 0..700 {
                let cursor = Point::new(100.0, y as f32);
                let place = drag_label_place(cursor, size, window, Some(reach));
                assert_eq!(place.x, 112.0);
                assert!(place.y >= 0.0 && place.y + height <= window.height);
                let line = cursor.y - reach..=cursor.y + reach + 2.0;
                assert!(
                    place.y > *line.end() || place.y + height < *line.start(),
                    "{y}: the label covers the line"
                );
            }
        }
        let size = Size::new(420.0, 64.0);
        let place = drag_label_place(Point::new(100.0, 300.0), size, window, None);
        assert_eq!(place, Point::new(112.0, 268.0));
        // A window smaller than the label.
        let place = drag_label_place(Point::new(9.0, 9.0), size, Size::new(80.0, 40.0), None);
        assert_eq!(place, Point::ORIGIN);
    }
}
