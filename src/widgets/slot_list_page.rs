//! Generic Slot List Page Trait
//!
//! Provides common functionality for slot-list-based views (Albums, Artists, Songs, Genres, Playlists).
//! Eliminates ~800 lines of duplicated code by abstracting common patterns.

use std::collections::BTreeSet;

use nokkvi_data::utils::noun::Noun;

use crate::widgets::{SlotListView, slot_list_view::HoveredSlot, view_header::SortMode};

/// Common state shared by all slot-list-based views
#[derive(Debug)]
pub struct SlotListPageState {
    pub slot_list: SlotListView,
    pub search_query: String,
    pub current_sort_mode: SortMode,
    pub sort_ascending: bool,
    pub search_input_focused: bool,
    pub active_filter: Option<nokkvi_data::types::filter::LibraryFilter>,
    /// Auto-hide toolbar: cursor is currently over the toolbar's reveal zone.
    pub toolbar_hovered: bool,
    /// Auto-hide toolbar: stays revealed until this instant. Set by
    /// header-interacting hotkeys that alter toolbar content (sort cycle/toggle,
    /// focus search); checked at render time against `Instant::now()`. Cleared
    /// by [`Self::reset_reveal_locks`] on unmount/focus-loss edges so a
    /// mid-reveal toolbar can't strand expanded.
    pub toolbar_reveal_until: Option<std::time::Instant>,
    /// Auto-hide toolbar: the sort dropdown (pick_list) is currently open, so
    /// the toolbar stays revealed even though the cursor has moved off it into
    /// the dropdown menu. Set via the pick_list's on_open / on_close; cleared
    /// on selection (which closes the menu without firing on_close).
    pub toolbar_dropdown_open: bool,
    /// Auto-hide toolbar: whether nokkvi's OS window currently has focus.
    /// Updated on `window::Event::Focused` / `Unfocused`. The transient reveals
    /// (hover, open dropdown, hotkey timer) are gated on this in
    /// [`Self::toolbar_revealed`], so a stranded `toolbar_hovered` — its
    /// `on_exit` can't fire on an unfocused Wayland surface — can't pin the
    /// toolbar expanded behind another app's window. Search-driven reveal is
    /// not gated. Defaults to `true` (a fresh window is focused).
    pub window_focused: bool,
}

impl SlotListPageState {
    /// Create a new slot list page state with default values
    pub fn new(default_sort_mode: SortMode, default_sort_ascending: bool) -> Self {
        Self {
            slot_list: SlotListView::new(),
            search_query: String::new(),
            current_sort_mode: default_sort_mode,
            sort_ascending: default_sort_ascending,
            search_input_focused: false,
            active_filter: None,
            toolbar_hovered: false,
            toolbar_reveal_until: None,
            toolbar_dropdown_open: false,
            window_focused: true,
        }
    }

    /// Create a slot list page state for views that use their own sort enum
    /// (e.g., Queue uses `QueueSortMode`). The `current_sort_mode` field is
    /// set to a sentinel value and should not be read.
    pub fn new_without_sort_mode() -> Self {
        Self::new(SortMode::RecentlyAdded, true)
    }
}

impl Default for SlotListPageState {
    fn default() -> Self {
        Self::new(SortMode::RecentlyAdded, false)
    }
}

/// Unified message enum for slot-list navigation, activation, selection, and
/// sort/search. Non-expansion views (Songs, Queue, Radios, Similar) dispatch
/// this directly through `SlotListPageState::handle()`. Expansion views
/// (Albums, Artists, Genres, Playlists) match sub-variants individually inside
/// their `SlotList(msg)` arm because they route through expansion-aware methods.
#[derive(Debug, Clone)]
pub enum SlotListPageMessage {
    // Navigation (all views)
    NavigateUp,
    NavigateDown,
    SetOffset(usize, iced::keyboard::Modifiers),
    ScrollSeek(usize),
    /// Scroll a list layout by pixels (the wheel), leaving the cursor alone.
    ScrollListBy(f32),
    /// Scroll a list layout to a share of its length (the scrollbar).
    ScrollListTo(f32),
    // Activation
    /// Play the centered item / selection. `true` forces a one-shot Shuffle Play
    /// (Ctrl+Enter); `false` lets the view honor the `enter_shuffle` setting.
    ActivateCenter(bool),
    ClickPlay(usize),
    // Selection
    SelectionToggle(usize),
    SelectAllToggle,
    /// Select a run of rows (an album header's songs).
    SelectRange(std::ops::Range<usize>, iced::keyboard::Modifiers),
    // Queue/refresh/center
    AddCenterToQueue,
    RefreshViewData,
    CenterOnPlaying,
    // Sort/search (emitted by non-expansion views only)
    SearchQueryChanged(String),
    SearchFocused(bool),
    SortModeSelected(crate::widgets::view_header::SortMode),
    ToggleSortOrder,
    /// Cursor entered a slot's bounds in this view. Published by
    /// per-slot `mouse_area::on_enter` in `build_slot_list_slots`. Stored
    /// on `SlotListView.hovered_slot` so cross-pane drag handlers can
    /// resolve "which slot is the cursor over" structurally without any
    /// chrome math. Carries both the visual slot index (for the drop
    /// indicator) and the resolved item index (baked in at render time
    /// with the same `effective_center` math the slots use).
    HoverEnterSlot(HoveredSlot),
    /// Cursor left a slot's bounds. Idempotent: the handler clears
    /// `hovered_slot` only if it still matches this payload, so the
    /// move-between-adjacent-slots sequence (slot N exit + slot M enter,
    /// either order) lands on `Some(M)` regardless of dispatch order.
    HoverExitSlot(HoveredSlot),
    /// Cursor entered the auto-hide toolbar's reveal zone (the view-header
    /// hover strip). Sets `toolbar_hovered` so the toolbar expands.
    ToolbarHoverEnter,
    /// Cursor left the auto-hide toolbar's reveal zone. Clears
    /// `toolbar_hovered`; the toolbar collapses unless another reveal
    /// condition holds (search active, hotkey reveal window still open).
    ToolbarHoverExit,
    /// The toolbar's sort dropdown (pick_list) opened (`true`) or closed via a
    /// click outside / on the trigger (`false`). Keeps the toolbar revealed
    /// while the dropdown menu is open. Published by the pick_list's
    /// on_open / on_close.
    ToolbarDropdownToggled(bool),
}

impl SlotListPageMessage {
    /// Whether this is a slot-hover or toolbar-reveal message. These write only
    /// `hovered_slot` or the reveal flags, never the viewport, the selection or
    /// the rows, and the slot list republishes `HoverEnterSlot` on every cursor
    /// move inside a row. So a handler whose normal path rebuilds its rows
    /// (Harbour) or re-plans the viewport prefetch (the playlist editor) returns
    /// them first. Exhaustive, so a new variant is sorted here.
    pub(crate) const fn is_hover_or_reveal(&self) -> bool {
        match self {
            Self::HoverEnterSlot(_)
            | Self::HoverExitSlot(_)
            | Self::ToolbarHoverEnter
            | Self::ToolbarHoverExit
            | Self::ToolbarDropdownToggled(_) => true,
            Self::NavigateUp
            | Self::NavigateDown
            | Self::SetOffset(..)
            | Self::ScrollSeek(_)
            | Self::ScrollListBy(_)
            | Self::ScrollListTo(_)
            | Self::SelectRange(..)
            | Self::ActivateCenter(_)
            | Self::ClickPlay(_)
            | Self::SelectionToggle(_)
            | Self::SelectAllToggle
            | Self::AddCenterToQueue
            | Self::RefreshViewData
            | Self::CenterOnPlaying
            | Self::SearchQueryChanged(_)
            | Self::SearchFocused(_)
            | Self::SortModeSelected(_)
            | Self::ToggleSortOrder => false,
        }
    }
}

///
/// Views should wrap these in their own action enum, e.g.:
/// ```
/// pub enum AlbumsAction {
///     SlotList(SlotListPageAction),
///     // ... view-specific actions
/// }
/// ```
#[derive(Debug, Clone)]
pub enum SlotListPageAction {
    None,
    /// Centered item / selection should play. `true` forces a one-shot Shuffle Play.
    ActivateCenter(bool),
    AddCenterToQueue,
    RefreshViewData,
    CenterOnPlaying,
    SearchChanged(String),
    SortModeChanged(SortMode),
    SortOrderChanged(bool),
}

/// Tri-state for the column-header "select all" checkbox.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelectAllState {
    /// No rows in the current visible set are selected.
    None,
    /// At least one — but not every — visible row is selected.
    Some,
    /// Every visible row is selected.
    All,
}

impl SelectAllState {
    /// Whether the tri-state header checkbox renders as "checked" (filled).
    /// Both `Some` and `All` show as checked; the icon distinguishes them.
    pub fn is_checked_visual(self) -> bool {
        matches!(self, SelectAllState::All | SelectAllState::Some)
    }
}

/// Helper functions for common slot list page update logic
impl SlotListPageState {
    /// What a view with no rows says: that the search or the filter left none,
    /// or that the library has none.
    pub fn empty_message(&self, noun: Noun) -> String {
        let what = noun.word(0);
        if self.search_query.is_empty() && self.active_filter.is_none() {
            format!("No {what} yet.")
        } else {
            format!("No {what} match your search.")
        }
    }

    /// Handle slot list navigation up
    pub fn handle_navigate_up(&mut self, total_items: usize) {
        self.slot_list.move_up(total_items);
        self.slot_list.record_scroll();
    }

    /// Handle slot list navigation down
    pub fn handle_navigate_down(&mut self, total_items: usize) {
        self.slot_list.move_down(total_items);
        self.slot_list.record_scroll();
    }

    /// Handle slot list offset change (moves viewport, clears selected_offset)
    pub fn handle_set_offset(&mut self, offset: usize, total_items: usize) {
        self.slot_list.set_offset(offset, total_items);
        self.slot_list.record_scroll();
    }

    /// [`Self::handle_set_offset`] that centres the row in a list layout too
    /// ([`SlotListView::centre_offset`]).
    pub fn handle_centre_offset(&mut self, offset: usize, total_items: usize) {
        self.slot_list.centre_offset(offset, total_items);
        self.slot_list.record_scroll();
    }

    /// Handle click-to-focus: highlight the item without moving the viewport.
    /// Sets `selected_offset` so the item gets center styling in-place.
    /// Handles Shift and Ctrl modifiers to manage the multi-selection set.
    pub fn handle_slot_click(
        &mut self,
        offset: usize,
        total_items: usize,
        modifiers: iced::keyboard::Modifiers,
    ) {
        if offset >= self.slot_list.reach(total_items) {
            return;
        }

        // Any click ends a top-pin from find-and-expand: subsequent
        // scrolls should resume click-to-focus snap semantics.
        self.slot_list.selected_offset_pinned = false;

        if modifiers.control() {
            self.drop_missing_marker(total_items);
            // Toggle selection for clicked item
            if self.slot_list.selected_indices.contains(&offset) {
                self.slot_list.selected_indices.remove(&offset);
                if self.slot_list.anchor_index == Some(offset) {
                    self.slot_list.anchor_index = None;
                }
                // The focus cursor leaves the deselected row for the nearest
                // row still selected (none once the set empties), otherwise
                // the keys that act on the focused row (Ctrl+D, star, Get
                // Info) take a row nothing marks as selected.
                if self.slot_list.selected_offset == Some(offset) {
                    self.slot_list.selected_offset = self
                        .slot_list
                        .selected_indices
                        .iter()
                        .copied()
                        .min_by_key(|&row| row.abs_diff(offset));
                }
            } else {
                self.slot_list.selected_indices.insert(offset);
                self.slot_list.anchor_index = Some(offset);
                self.slot_list.selected_offset = Some(offset);
            }
        } else if modifiers.shift() {
            // Range selection
            if let Some(anchor) = self.slot_list.anchor_index {
                let start = anchor.min(offset);
                let end = anchor.max(offset);

                // Clear existing selection except anchor, then add range
                self.slot_list.selected_indices.clear();
                for i in start..=end {
                    self.slot_list.selected_indices.insert(i);
                }
            } else {
                // No anchor yet, behave like a normal click
                self.slot_list.selected_indices.clear();
                self.slot_list.selected_indices.insert(offset);
                self.slot_list.anchor_index = Some(offset);
            }
            self.slot_list.selected_offset = Some(offset);
        } else {
            // Normal click: clear multi-selection, select only this
            self.clear_multi_selection();
            self.slot_list.selected_indices.insert(offset);
            self.slot_list.anchor_index = Some(offset);
            self.slot_list.selected_offset = Some(offset);
        }
    }

    /// A click on a header: its rows select together. Ctrl adds them, or takes
    /// them out when all are in already; Shift stretches the selection from
    /// the anchor over them.
    pub fn handle_range_click(
        &mut self,
        items: std::ops::Range<usize>,
        total_items: usize,
        modifiers: iced::keyboard::Modifiers,
    ) {
        if items.is_empty() || items.end > total_items {
            return;
        }
        let list = &mut self.slot_list;
        if modifiers.control() {
            if items.clone().all(|i| list.selected_indices.contains(&i)) {
                list.selected_indices.retain(|i| !items.contains(i));
                if list.anchor_index.is_some_and(|i| items.contains(&i)) {
                    list.anchor_index = None;
                }
                if list.selected_offset.is_some_and(|i| items.contains(&i)) {
                    list.selected_offset = list
                        .selected_indices
                        .iter()
                        .copied()
                        .min_by_key(|&row| row.abs_diff(items.start));
                }
                return;
            }
        } else {
            list.selected_indices.clear();
        }
        let (range, anchor) = match list.anchor_index {
            Some(anchor) if modifiers.shift() => (
                anchor.min(items.start)..items.end.max(anchor + 1).min(total_items),
                anchor,
            ),
            _ => (items.clone(), items.start),
        };
        list.selected_indices.extend(range);
        list.anchor_index = Some(anchor);
        list.selected_offset = Some(items.start);
        list.selected_offset_pinned = false;
    }

    /// Clear current multi-selection and return true if anything was cleared.
    ///
    /// Drops `selected_indices` + `anchor_index` but KEEPS the focus-cursor
    /// marker (`selected_offset`). For the other selection-clear shapes use the
    /// named intent methods below.
    pub fn clear_multi_selection(&mut self) -> bool {
        let has_selection =
            !self.slot_list.selected_indices.is_empty() || self.slot_list.anchor_index.is_some();
        self.slot_list.selected_indices.clear();
        self.slot_list.anchor_index = None;
        has_selection
    }

    /// Wholesale-buffer-replace reset: clear indices + anchor + focus marker.
    /// Delegates to [`SlotListView::clear_selection_for_refresh`].
    pub fn clear_selection_for_refresh(&mut self) {
        self.slot_list.clear_selection_for_refresh();
    }

    /// Settle after rows left the list the view shows (`total` is its new
    /// length): the multi-selection, its anchor and the click-to-focus
    /// marker are positions that now point at shifted rows, so all three
    /// drop, and the viewport offset is clamped into range. A kept marker
    /// would snap the next scroll back to its stale position, past the end,
    /// where every slot renders empty.
    pub fn settle_after_shrink(&mut self, total: usize) {
        self.clear_selection_for_refresh();
        self.slot_list.viewport_offset =
            self.slot_list.viewport_offset.min(total.saturating_sub(1));
    }

    /// [`Self::settle_after_shrink`] for rows the user removed: `gone` of the
    /// `before` rows shown. The cursor stays on its song, or goes to the one
    /// that moved up into its place, so a second press takes the neighbour.
    /// Several rows leave it at the first place they had; a list, whose
    /// cursor always shows as one, keeps it on a song that is still there.
    pub fn settle_after_removal(&mut self, gone: &BTreeSet<usize>, before: usize) {
        let cursor = self.get_center_item_index(before);
        let list = self.slot_list.list().is_some();
        let total = before - gone.len();
        self.settle_after_shrink(total);
        let Some(&first) = gone.first() else {
            return;
        };
        let row = cursor
            .filter(|row| !gone.contains(row) && (list || gone.len() == 1))
            .map_or(first, |row| row - gone.range(..row).count())
            .min(total.saturating_sub(1));
        if list {
            self.slot_list.viewport_offset = row;
        } else if self.slot_list.shows_item(row, total) {
            self.slot_list.set_selected(row, total);
        } else {
            self.slot_list.set_offset(row, total);
        }
    }

    /// Drop only the click-to-focus marker, keeping indices + anchor.
    /// Delegates to [`SlotListView::clear_focus_cursor`].
    pub fn clear_focus_cursor(&mut self) {
        self.slot_list.clear_focus_cursor();
    }

    /// Empty the multi-selection set only (pre-batch-play), keeping anchor +
    /// focus marker. Delegates to [`SlotListView::clear_selection_indices_only`].
    pub fn clear_selection_indices_only(&mut self) {
        self.slot_list.clear_selection_indices_only();
    }

    /// Find-and-expand prime reset: clear indices + focus marker, keep anchor.
    /// Delegates to [`SlotListView::clear_selection_for_expand_prime`].
    pub fn clear_selection_for_expand_prime(&mut self) {
        self.slot_list.clear_selection_for_expand_prime();
    }

    /// Toggle membership of `offset` in the multi-selection set. Used by the
    /// per-row select checkbox column. Mirrors the ctrl+click path in
    /// `handle_slot_click` minus the modifier branch — caller is the checkbox,
    /// which is unconditionally a "toggle this row" affordance.
    ///
    /// Drops `selected_offset` (the click-to-focus marker that
    /// `move_up`/`move_down` clear on scroll) so a leftover focus marker
    /// from an earlier no-modifier click doesn't make `move_up`/`move_down`
    /// treat the new checkbox-driven selection as a transient focus marker
    /// and erase it on the next scroll.
    pub fn handle_selection_toggle(&mut self, offset: usize, total_items: usize) {
        if offset >= total_items {
            return;
        }
        self.slot_list.selected_offset = None;
        self.drop_missing_marker(total_items);
        if self.slot_list.selected_indices.contains(&offset) {
            self.slot_list.selected_indices.remove(&offset);
            if self.slot_list.anchor_index == Some(offset) {
                self.slot_list.anchor_index = None;
            }
        } else {
            self.slot_list.selected_indices.insert(offset);
            self.slot_list.anchor_index = Some(offset);
        }
    }

    /// A tick beside a plain click's marker makes that row a tick too, but not
    /// one a list shows and has not loaded (`total_items` rows are): nothing
    /// could be done with it.
    fn drop_missing_marker(&mut self, total_items: usize) {
        let list = &mut self.slot_list;
        if list.reach(total_items) > total_items {
            list.selected_indices.retain(|&row| row < total_items);
        }
    }

    /// Tri-state derived from `selected_indices` against the visible
    /// (filtered) item count. Drives the column-header checkbox icon. The rows
    /// a list has not loaded are not ticked, so it is never `All` before they
    /// are here.
    pub fn select_all_state(&self, total_items: usize) -> SelectAllState {
        if total_items == 0 || self.slot_list.selected_indices.is_empty() {
            SelectAllState::None
        } else if self.has_all_ticked(total_items)
            && self.slot_list.reach(total_items) == total_items
        {
            SelectAllState::All
        } else {
            SelectAllState::Some
        }
    }

    fn has_all_ticked(&self, total_items: usize) -> bool {
        let ticked = &self.slot_list.selected_indices;
        ticked.len() >= total_items && (0..total_items).all(|row| ticked.contains(&row))
    }

    /// Header checkbox click. If every visible row is already selected, clear
    /// the selection; otherwise fill `selected_indices` with every visible
    /// index, the loaded ones in a list. Anchor lands at index 0 so a subsequent shift+click extends from
    /// the top; viewport offset is intentionally unchanged so toggling
    /// select-all does not jump the view.
    pub fn handle_select_all_toggle(&mut self, total_items: usize) {
        if total_items == 0 {
            return;
        }
        if self.has_all_ticked(total_items) {
            self.clear_multi_selection();
        } else {
            self.slot_list.selected_indices = (0..total_items).collect();
            self.slot_list.anchor_index = Some(0);
        }
    }

    /// Evaluate a context menu click. If the clicked index is not in the selection,
    /// the selection is cleared and the clicked index becomes the solely selected item.
    /// Returns the target indices intended for batch operations.
    pub fn evaluate_context_menu(&mut self, clicked_index: usize) -> Vec<usize> {
        if self.slot_list.selected_indices.contains(&clicked_index) {
            self.slot_list.selected_indices.iter().copied().collect()
        } else {
            self.clear_multi_selection();
            self.slot_list.selected_indices.insert(clicked_index);
            self.slot_list.anchor_index = Some(clicked_index);
            vec![clicked_index]
        }
    }

    /// Handle sort mode selection
    pub fn handle_sort_mode_selected(&mut self, sort_mode: SortMode) -> SlotListPageAction {
        self.current_sort_mode = sort_mode;
        // Selecting an option closes the dropdown (the overlay fires on_select,
        // not on_close), so drop the reveal-lock here.
        self.toolbar_dropdown_open = false;
        SlotListPageAction::SortModeChanged(sort_mode)
    }

    /// Handle sort order toggle
    pub fn handle_toggle_sort_order(&mut self) -> SlotListPageAction {
        self.sort_ascending = !self.sort_ascending;
        SlotListPageAction::SortOrderChanged(self.sort_ascending)
    }

    /// Handle search query change.
    ///
    /// Drops the whole selection: every index is relative to the filtered
    /// list, so a kept one names a different row, and a non-empty set also
    /// suppresses the center-slot ring. Unconditional because `set_offset`
    /// is a no-op when the search matches nothing.
    pub fn handle_search_query_changed(
        &mut self,
        query: String,
        total_items: usize,
    ) -> SlotListPageAction {
        self.active_filter = None;
        self.search_query = query.clone();
        self.slot_list.clear_selection_for_refresh();
        self.slot_list.set_offset(0, total_items); // Reset to top on search
        SlotListPageAction::SearchChanged(query)
    }

    /// Handle search focus change
    pub fn handle_search_focused(&mut self, focused: bool) {
        self.search_input_focused = focused;
    }

    /// How long the auto-hide toolbar stays revealed after a
    /// header-interacting hotkey fires (sort cycle/toggle, focus search).
    pub const TOOLBAR_REVEAL_DURATION: std::time::Duration = std::time::Duration::from_millis(2500);

    /// Set whether the cursor is over the auto-hide toolbar's reveal zone.
    pub fn set_toolbar_hovered(&mut self, hovered: bool) {
        self.toolbar_hovered = hovered;
    }

    /// Set whether the toolbar's sort dropdown is open (keeps the toolbar
    /// revealed while the cursor is in the open dropdown menu, off the header).
    pub fn set_toolbar_dropdown_open(&mut self, open: bool) {
        self.toolbar_dropdown_open = open;
    }

    /// Set whether nokkvi's OS window has focus. Gates the transient toolbar
    /// reveals in [`Self::toolbar_revealed`] so they collapse when unfocused.
    pub fn set_window_focused(&mut self, focused: bool) {
        self.window_focused = focused;
    }

    /// Clear the transient reveal-locks that hold the auto-hide toolbar open.
    ///
    /// `toolbar_hovered` and `toolbar_dropdown_open` are normally cleared by the
    /// header's `mouse_area` `on_exit` / `pick_list` `on_close` — events that
    /// can only fire while the header is still mounted. When the header unmounts
    /// with a flag set (main-view switch, browsing-panel close, session reset),
    /// that event never fires and the flag strands `true`, leaving the toolbar
    /// stuck revealed. Call this on those unmount edges. Search state is left
    /// intact — an active filter legitimately keeps the toolbar revealed.
    pub fn reset_reveal_locks(&mut self) {
        self.toolbar_hovered = false;
        self.toolbar_dropdown_open = false;
        self.toolbar_reveal_until = None;
    }

    /// Reveal the auto-hide toolbar for [`Self::TOOLBAR_REVEAL_DURATION`].
    /// Called by header-interacting hotkeys so a keyboard-driven sort/search
    /// change surfaces the toolbar even when the cursor isn't on it.
    pub fn reveal_toolbar(&mut self) {
        self.toolbar_reveal_until = Some(std::time::Instant::now() + Self::TOOLBAR_REVEAL_DURATION);
    }

    /// Whether the auto-hide toolbar should currently render expanded.
    ///
    /// Always expanded when `autohide_enabled` is false. When enabled, a live
    /// search query (a non-empty filter) keeps it expanded unconditionally — the
    /// filter must never be hidden, even while nokkvi is unfocused. Every other
    /// reveal — a focused-but-empty search input, the cursor over the header, an
    /// open sort dropdown, or an in-flight hotkey reveal window — is gated on the
    /// window having OS focus, so while nokkvi sits behind another app the
    /// toolbar collapses. This defeats the stuck-expanded cases where a flag
    /// strands true on focus loss: `toolbar_hovered` / `search_input_focused`
    /// whose clearing event (`on_exit` / blur) can't fire on an unfocused
    /// Wayland surface, or a re-published hover over a parked cursor.
    pub fn toolbar_revealed(&self, autohide_enabled: bool) -> bool {
        if !autohide_enabled {
            return true;
        }
        // A non-empty filter is never hidden, even while unfocused.
        if !self.search_query.is_empty() {
            return true;
        }
        // Everything else — a focused-but-empty search input, hover, an open
        // sort dropdown, an in-flight hotkey reveal timer — requires OS focus.
        self.window_focused
            && (self.search_input_focused
                || self.toolbar_hovered
                || self.toolbar_dropdown_open
                || self
                    .toolbar_reveal_until
                    .is_some_and(|until| std::time::Instant::now() < until))
    }

    /// Whether the auto-hide toolbar should render collapsed: enabled, not
    /// revealed, and no header dropdown holding it open. The sort dropdown is
    /// already folded into [`Self::toolbar_revealed`] via `toolbar_dropdown_open`;
    /// `column_dropdown_open` is the view's columns-cog dropdown state (pass
    /// `false` for views without a columns picker, e.g. Radios). Centralizes
    /// the collapse rule so the ~6 slot-list views can't drift.
    ///
    /// The columns dropdown is focus-gated like every other transient reveal:
    /// while the window is unfocused it cannot hold the toolbar open, so an open
    /// columns menu can't strand the toolbar expanded behind another app.
    pub fn toolbar_collapsed(&self, autohide_enabled: bool, column_dropdown_open: bool) -> bool {
        // Collapsed = not revealed AND not held open by a focused columns menu.
        !(self.toolbar_revealed(autohide_enabled) || (column_dropdown_open && self.window_focused))
    }

    /// Unified dispatch for non-expansion views (Songs, Queue, Radios, Similar).
    /// Expansion views (Albums, Artists, Genres, Playlists) do NOT call this —
    /// `impl_expansion_update!` handles their carrier messages through the
    /// expansion-aware methods (`expansion.handle_navigate_up` etc.).
    pub fn handle(&mut self, msg: SlotListPageMessage, total: usize) -> SlotListPageAction {
        match msg {
            SlotListPageMessage::NavigateUp => {
                self.handle_navigate_up(total);
                SlotListPageAction::None
            }
            SlotListPageMessage::NavigateDown => {
                self.handle_navigate_down(total);
                SlotListPageAction::None
            }
            SlotListPageMessage::SetOffset(offset, mods) => {
                self.handle_slot_click(offset, total, mods);
                SlotListPageAction::None
            }
            SlotListPageMessage::ScrollSeek(offset) => {
                self.handle_set_offset(offset, total);
                SlotListPageAction::None
            }
            SlotListPageMessage::ScrollListBy(pixels) => {
                self.slot_list.scroll_list_by(pixels);
                self.slot_list.record_scroll();
                SlotListPageAction::None
            }
            SlotListPageMessage::ScrollListTo(fraction) => {
                self.slot_list.seek_list(fraction);
                self.slot_list.record_scroll();
                SlotListPageAction::None
            }
            SlotListPageMessage::SelectRange(items, mods) => {
                let first = items.start;
                self.handle_range_click(items, total, mods);
                // A Ctrl+click that took the album out leaves the list still.
                if self.slot_list.selected_indices.contains(&first) {
                    self.slot_list.show_album(first);
                }
                SlotListPageAction::None
            }
            SlotListPageMessage::SelectionToggle(offset) => {
                self.handle_selection_toggle(offset, total);
                SlotListPageAction::None
            }
            SlotListPageMessage::SelectAllToggle => {
                self.handle_select_all_toggle(total);
                SlotListPageAction::None
            }
            SlotListPageMessage::ActivateCenter(force) => SlotListPageAction::ActivateCenter(force),
            SlotListPageMessage::ClickPlay(idx) => {
                self.handle_set_offset(idx, total);
                SlotListPageAction::ActivateCenter(false)
            }
            SlotListPageMessage::AddCenterToQueue => SlotListPageAction::AddCenterToQueue,
            SlotListPageMessage::SearchQueryChanged(q) => {
                self.handle_search_query_changed(q, total)
            }
            SlotListPageMessage::SearchFocused(focused) => {
                self.handle_search_focused(focused);
                SlotListPageAction::None
            }
            SlotListPageMessage::SortModeSelected(mode) => self.handle_sort_mode_selected(mode),
            SlotListPageMessage::ToggleSortOrder => self.handle_toggle_sort_order(),
            SlotListPageMessage::RefreshViewData => SlotListPageAction::RefreshViewData,
            SlotListPageMessage::CenterOnPlaying => SlotListPageAction::CenterOnPlaying,
            SlotListPageMessage::HoverEnterSlot(h) => {
                self.slot_list.hovered_slot = Some(h);
                SlotListPageAction::None
            }
            SlotListPageMessage::HoverExitSlot(h) => {
                if self.slot_list.hovered_slot == Some(h) {
                    self.slot_list.hovered_slot = None;
                }
                SlotListPageAction::None
            }
            SlotListPageMessage::ToolbarHoverEnter => {
                self.set_toolbar_hovered(true);
                SlotListPageAction::None
            }
            SlotListPageMessage::ToolbarHoverExit => {
                self.set_toolbar_hovered(false);
                SlotListPageAction::None
            }
            SlotListPageMessage::ToolbarDropdownToggled(open) => {
                self.set_toolbar_dropdown_open(open);
                SlotListPageAction::None
            }
        }
    }

    /// The focused row: the highlighted one when a click or a find-and-expand
    /// pin left it off the centre, else the viewport's centre
    /// ([`SlotListView::get_effective_center_index`]). Every key, Enter and the
    /// artwork panel act on this row.
    pub fn get_center_item_index(&self, total_items: usize) -> Option<usize> {
        self.slot_list.get_effective_center_index(total_items)
    }

    /// Resolve target indices for queue/batch operations (Shift+Q, etc.).
    ///
    /// If multi-selection is active, returns all selected indices (sorted).
    /// Otherwise, falls back to the effective center index.
    /// Returns an empty vec if there are no items.
    pub fn get_queue_target_indices(&self, total_items: usize) -> Vec<usize> {
        if !self.slot_list.selected_indices.is_empty() {
            self.slot_list.selected_indices.iter().copied().collect()
        } else if let Some(center_idx) = self.get_center_item_index(total_items) {
            vec![center_idx]
        } else {
            vec![]
        }
    }

    /// The rows Enter (and a click on the highlighted row) plays as one batch,
    /// in display order, or `None` when it should activate the centered row
    /// instead. A plain click leaves its row as a one-row selection that is
    /// also the focus marker (`selected_offset`); that is a focused row, not a
    /// selection. A one-row checkbox pick clears the marker, so it stays a
    /// batch.
    pub fn activation_batch(&self) -> Option<Vec<usize>> {
        let selected = &self.slot_list.selected_indices;
        let only_the_focus_marker = selected.len() == 1
            && self
                .slot_list
                .selected_offset
                .is_some_and(|focus| selected.contains(&focus));
        (!selected.is_empty() && !only_the_focus_marker).then(|| selected.iter().copied().collect())
    }

    /// The rows ticked beyond a plain click's focus marker (see
    /// [`Self::activation_batch`]), with their anchor, for a synthesized click
    /// to put back ([`Self::restore_ticked_rows`]).
    pub fn ticked_rows(&self) -> Option<(BTreeSet<usize>, Option<usize>)> {
        self.activation_batch()?;
        Some((
            self.slot_list.selected_indices.clone(),
            self.slot_list.anchor_index,
        ))
    }

    /// Put back rows [`Self::ticked_rows`] read, with no focus marker: a
    /// marker outside a selection is drawn nowhere, so no key may act on it.
    pub fn restore_ticked_rows(&mut self, (rows, anchor): (BTreeSet<usize>, Option<usize>)) {
        self.slot_list.selected_indices = rows;
        self.slot_list.anchor_index = anchor;
        self.slot_list.selected_offset = None;
        self.slot_list.selected_offset_pinned = false;
    }

    /// Tick the rows a key just moved from `rows` to a block at `start`. The
    /// cursor stays on its song (an album's first, after a click on its
    /// header, so Enter plays from there), and a list shows the end of the
    /// block that leads the way.
    pub fn select_moved_block(&mut self, rows: &[usize], start: usize, up: bool, total: usize) {
        let cursor = self.get_center_item_index(total);
        let at = cursor.and_then(|cursor| rows.binary_search(&cursor).ok());
        let block = start..start + rows.len();
        let lead = if up { block.start } else { block.end - 1 };
        self.slot_list
            .step_offset_showing(start + at.unwrap_or(0), lead, total);
        self.slot_list.anchor_index = Some(start);
        self.slot_list.selected_indices = block.collect();
    }

    /// Tick the rows a drag just dropped, with the cursor on the first, and
    /// show them.
    pub fn select_dropped_rows(&mut self, rows: BTreeSet<usize>, total: usize) {
        let (Some(&first), Some(&last)) = (rows.first(), rows.last()) else {
            return;
        };
        self.slot_list.set_selected(first, total);
        self.slot_list.anchor_index = Some(first);
        self.slot_list.selected_indices = rows;
        self.slot_list.show_dropped(first..last + 1);
    }

    /// Resolve target indices for context menu batch operations.
    ///
    /// Evaluates the context menu click (preserving selection if the clicked item
    /// is within it, otherwise resetting to just the clicked item), then clears
    /// multi-selection state. Returns the resolved target indices.
    pub fn get_batch_target_indices(&mut self, clicked_idx: usize) -> Vec<usize> {
        let indices = self.evaluate_context_menu(clicked_idx);
        self.clear_multi_selection();
        indices
    }

    /// The rows a row-menu click on `clicked_idx` acts on. An entry that
    /// takes the selection (`LibraryContextEntry::takes_selection`) gets
    /// [`Self::get_batch_target_indices`], which clears the selection; any
    /// other entry acts on the clicked row alone, gets nothing here, and the
    /// ticks stay.
    pub(crate) fn menu_targets(
        &mut self,
        clicked_idx: usize,
        entry: crate::widgets::context_menu::LibraryContextEntry,
    ) -> Vec<usize> {
        if entry.takes_selection() {
            self.get_batch_target_indices(clicked_idx)
        } else {
            Vec::new()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A library with nothing in it was told that nothing matched a search
    /// nobody had made.
    #[test]
    fn an_empty_library_does_not_speak_of_a_search() {
        use nokkvi_data::types::filter::LibraryFilter;

        let mut state = SlotListPageState::default();
        assert_eq!(state.empty_message(Noun::PLAYLIST), "No playlists yet.");
        state.search_query = "wa".to_string();
        assert_eq!(
            state.empty_message(Noun::PLAYLIST),
            "No playlists match your search."
        );
        state.search_query.clear();
        state.active_filter = Some(LibraryFilter::GenreId {
            id: "g".to_string(),
            name: "Ambient".to_string(),
        });
        assert_eq!(
            state.empty_message(Noun::ALBUM),
            "No albums match your search."
        );
    }

    #[test]
    fn test_slot_list_page_state_default() {
        let state = SlotListPageState::default();
        assert_eq!(state.search_query, "");
        assert_eq!(state.current_sort_mode, SortMode::RecentlyAdded);
        assert!(!state.sort_ascending);
        assert!(!state.search_input_focused);
    }

    #[test]
    fn activation_batch_ignores_a_plain_clicks_focus_marker() {
        use iced::keyboard::Modifiers;

        let mut state = SlotListPageState::default();
        assert_eq!(state.activation_batch(), None, "nothing selected");

        state.handle_slot_click(3, 10, Modifiers::default());
        assert_eq!(
            state.activation_batch(),
            None,
            "a plain click is a focused row, not a selection"
        );

        state.handle_slot_click(7, 10, Modifiers::CTRL);
        assert_eq!(state.activation_batch(), Some(vec![3, 7]));

        let mut checkbox = SlotListPageState::default();
        checkbox.handle_selection_toggle(5, 10);
        assert_eq!(
            checkbox.activation_batch(),
            Some(vec![5]),
            "a one-row checkbox pick is a selection"
        );
    }

    #[test]
    fn test_slot_list_page_state_custom() {
        let state = SlotListPageState::new(SortMode::Random, true);
        assert_eq!(state.current_sort_mode, SortMode::Random);
        assert!(state.sort_ascending);
    }

    #[test]
    fn test_handle_sort_mode_selected() {
        let mut state = SlotListPageState::default();
        let action = state.handle_sort_mode_selected(SortMode::MostPlayed);

        assert_eq!(state.current_sort_mode, SortMode::MostPlayed);
        assert!(matches!(
            action,
            SlotListPageAction::SortModeChanged(SortMode::MostPlayed)
        ));
    }

    #[test]
    fn test_handle_toggle_sort_order() {
        let mut state = SlotListPageState::default();
        assert!(!state.sort_ascending);

        let action = state.handle_toggle_sort_order();
        assert!(state.sort_ascending);
        assert!(matches!(action, SlotListPageAction::SortOrderChanged(true)));

        let action = state.handle_toggle_sort_order();
        assert!(!state.sort_ascending);
        assert!(matches!(
            action,
            SlotListPageAction::SortOrderChanged(false)
        ));
    }

    #[test]
    fn test_handle_search_query_changed() {
        let mut state = SlotListPageState::default();
        state.slot_list.set_offset(10, 100); // Start at offset 10

        let action = state.handle_search_query_changed("test".to_string(), 50);

        assert_eq!(state.search_query, "test");
        assert_eq!(state.slot_list.viewport_offset, 0); // Should reset to top
        assert!(matches!(action, SlotListPageAction::SearchChanged(_)));
    }

    #[test]
    fn search_clears_click_selection() {
        // A click leaves `selected_indices = {3}`. The search re-bases every
        // index on the filtered list, so row 3 now names a different item
        // (or none), and a non-empty set suppresses the center ring: the one
        // remaining result drew no highlight at all.
        let mut state = SlotListPageState::default();
        state.handle_slot_click(3, 10, iced::keyboard::Modifiers::empty());

        let _ = state.handle_search_query_changed("soma".to_string(), 1);

        assert!(state.slot_list.selected_indices.is_empty());
        assert_eq!(state.slot_list.anchor_index, None);
        assert_eq!(state.slot_list.selected_offset, None);
        assert_eq!(state.slot_list.get_effective_center_index(1), Some(0));
    }

    #[test]
    fn search_with_no_results_clears_multi_selection() {
        // `set_offset` is a no-op on an empty list, so the clear can't ride it.
        let mut state = SlotListPageState::default();
        state.handle_slot_click(2, 10, ctrl());
        state.handle_slot_click(6, 10, ctrl());

        let _ = state.handle_search_query_changed("zzz".to_string(), 0);

        assert!(state.slot_list.selected_indices.is_empty());
        assert_eq!(state.slot_list.anchor_index, None);
        assert_eq!(state.slot_list.selected_offset, None);
    }

    #[test]
    fn test_handle_search_focused() {
        let mut state = SlotListPageState::default();
        assert!(!state.search_input_focused);

        state.handle_search_focused(true);
        assert!(state.search_input_focused);

        state.handle_search_focused(false);
        assert!(!state.search_input_focused);
    }

    #[test]
    fn test_slot_list_navigation() {
        let mut state = SlotListPageState::default();
        let total_items = 20;

        // Start at offset 0
        assert_eq!(state.slot_list.viewport_offset, 0);

        // Navigate down
        state.handle_navigate_down(total_items);
        assert_eq!(state.slot_list.viewport_offset, 1);

        // Navigate up
        state.handle_navigate_up(total_items);
        assert_eq!(state.slot_list.viewport_offset, 0);

        // Set specific offset
        state.handle_set_offset(5, total_items);
        assert_eq!(state.slot_list.viewport_offset, 5);
    }

    // ══════════════════════════════════════════════════════════════════════
    //  Multi-Selection State Machine
    // ══════════════════════════════════════════════════════════════════════

    fn no_modifiers() -> iced::keyboard::Modifiers {
        iced::keyboard::Modifiers::empty()
    }

    fn ctrl() -> iced::keyboard::Modifiers {
        iced::keyboard::Modifiers::CTRL
    }

    fn shift() -> iced::keyboard::Modifiers {
        iced::keyboard::Modifiers::SHIFT
    }

    #[test]
    fn ctrl_click_adds_to_selection() {
        let mut state = SlotListPageState::default();
        state.handle_slot_click(3, 10, ctrl());

        assert!(state.slot_list.selected_indices.contains(&3));
        assert_eq!(state.slot_list.anchor_index, Some(3));
        assert_eq!(state.slot_list.selected_offset, Some(3));
    }

    #[test]
    fn ctrl_click_toggles_off() {
        let mut state = SlotListPageState::default();
        state.handle_slot_click(3, 10, ctrl()); // select
        state.handle_slot_click(3, 10, ctrl()); // deselect

        assert!(state.slot_list.selected_indices.is_empty());
        assert_eq!(state.slot_list.anchor_index, None);
    }

    #[test]
    fn ctrl_deselect_last_clears_selected_offset() {
        // Regression: bug ebd98d1 — selected_offset was not cleared when
        // the last item was ctrl-deselected, leaving a stale center highlight.
        let mut state = SlotListPageState::default();
        state.handle_slot_click(5, 10, ctrl()); // select
        state.handle_slot_click(5, 10, ctrl()); // deselect last

        assert!(state.slot_list.selected_indices.is_empty());
        assert_eq!(
            state.slot_list.selected_offset, None,
            "selected_offset must be None when selection set empties"
        );
    }

    #[test]
    fn ctrl_click_accumulates_non_contiguous() {
        let mut state = SlotListPageState::default();
        state.handle_slot_click(1, 10, ctrl());
        state.handle_slot_click(3, 10, ctrl());
        state.handle_slot_click(5, 10, ctrl());

        assert_eq!(state.slot_list.selected_indices.len(), 3);
        assert!(state.slot_list.selected_indices.contains(&1));
        assert!(state.slot_list.selected_indices.contains(&3));
        assert!(state.slot_list.selected_indices.contains(&5));
    }

    #[test]
    fn shift_click_selects_range_from_anchor() {
        let mut state = SlotListPageState::default();
        // Normal click sets anchor at 2
        state.handle_slot_click(2, 10, no_modifiers());
        // Shift+click extends range to 5
        state.handle_slot_click(5, 10, shift());

        assert_eq!(state.slot_list.selected_indices.len(), 4);
        for i in 2..=5 {
            assert!(
                state.slot_list.selected_indices.contains(&i),
                "index {i} should be in selection"
            );
        }
    }

    #[test]
    fn shift_click_without_anchor_behaves_as_normal() {
        let mut state = SlotListPageState::default();
        state.handle_slot_click(4, 10, shift());

        assert_eq!(state.slot_list.selected_indices.len(), 1);
        assert!(state.slot_list.selected_indices.contains(&4));
        assert_eq!(state.slot_list.anchor_index, Some(4));
    }

    #[test]
    fn normal_click_clears_multi_selection() {
        let mut state = SlotListPageState::default();
        // Build up a multi-selection
        state.handle_slot_click(1, 10, ctrl());
        state.handle_slot_click(3, 10, ctrl());
        state.handle_slot_click(5, 10, ctrl());
        assert_eq!(state.slot_list.selected_indices.len(), 3);

        // Normal click should clear and select only the clicked item
        state.handle_slot_click(2, 10, no_modifiers());
        assert_eq!(state.slot_list.selected_indices.len(), 1);
        assert!(state.slot_list.selected_indices.contains(&2));
        assert_eq!(state.slot_list.anchor_index, Some(2));
    }

    #[test]
    fn context_menu_outside_selection_resets_to_clicked() {
        let mut state = SlotListPageState::default();
        state.handle_slot_click(1, 10, ctrl());
        state.handle_slot_click(3, 10, ctrl());
        state.handle_slot_click(5, 10, ctrl());

        // Right-click on 7 (not in selection) → resets to just 7
        let targets = state.evaluate_context_menu(7);
        assert_eq!(targets, vec![7]);
        assert_eq!(state.slot_list.selected_indices.len(), 1);
        assert!(state.slot_list.selected_indices.contains(&7));
    }

    #[test]
    fn context_menu_inside_selection_returns_all() {
        let mut state = SlotListPageState::default();
        state.handle_slot_click(1, 10, ctrl());
        state.handle_slot_click(3, 10, ctrl());
        state.handle_slot_click(5, 10, ctrl());

        // Right-click on 3 (in selection) → returns all selected
        let mut targets = state.evaluate_context_menu(3);
        targets.sort();
        assert_eq!(targets, vec![1, 3, 5]);
        // Selection should be unchanged
        assert_eq!(state.slot_list.selected_indices.len(), 3);
    }

    #[test]
    fn out_of_bounds_click_is_noop() {
        let mut state = SlotListPageState::default();
        state.handle_slot_click(15, 10, no_modifiers()); // >= total_items

        assert!(state.slot_list.selected_indices.is_empty());
        assert_eq!(state.slot_list.selected_offset, None);
    }

    // ══════════════════════════════════════════════════════════════════════
    //  get_queue_target_indices
    // ══════════════════════════════════════════════════════════════════════

    #[test]
    fn queue_target_uses_selection_when_present() {
        let mut state = SlotListPageState::default();
        state.handle_slot_click(2, 10, ctrl());
        state.handle_slot_click(5, 10, ctrl());
        state.handle_slot_click(8, 10, ctrl());

        let targets = state.get_queue_target_indices(10);
        assert_eq!(targets, vec![2, 5, 8]);
    }

    #[test]
    fn queue_target_falls_back_to_center() {
        let mut state = SlotListPageState::default();
        state.slot_list.set_offset(5, 20);

        let targets = state.get_queue_target_indices(20);
        assert_eq!(targets, vec![5]);
    }

    #[test]
    fn queue_target_returns_empty_when_no_items() {
        let state = SlotListPageState::default();
        let targets = state.get_queue_target_indices(0);
        assert!(targets.is_empty());
    }

    #[test]
    fn queue_target_uses_selected_offset_when_no_multi() {
        let mut state = SlotListPageState::default();
        state.slot_list.set_offset(3, 20);
        state.slot_list.set_selected(7, 20);

        let targets = state.get_queue_target_indices(20);
        // selected_offset=7 is used as effective center
        assert_eq!(targets, vec![7]);
    }

    // ══════════════════════════════════════════════════════════════════════
    //  get_batch_target_indices
    // ══════════════════════════════════════════════════════════════════════

    #[test]
    fn batch_target_within_selection_returns_all_and_clears() {
        let mut state = SlotListPageState::default();
        state.handle_slot_click(1, 10, ctrl());
        state.handle_slot_click(3, 10, ctrl());
        state.handle_slot_click(5, 10, ctrl());

        let mut targets = state.get_batch_target_indices(3);
        targets.sort();
        assert_eq!(targets, vec![1, 3, 5]);
        // Multi-selection should be cleared
        assert!(state.slot_list.selected_indices.is_empty());
        assert_eq!(state.slot_list.anchor_index, None);
    }

    #[test]
    fn batch_target_outside_selection_returns_clicked_and_clears() {
        let mut state = SlotListPageState::default();
        state.handle_slot_click(1, 10, ctrl());
        state.handle_slot_click(3, 10, ctrl());
        state.handle_slot_click(5, 10, ctrl());

        // Right-click on 7 (not in selection)
        let targets = state.get_batch_target_indices(7);
        assert_eq!(targets, vec![7]);
        // Multi-selection should be cleared
        assert!(state.slot_list.selected_indices.is_empty());
    }

    // ══════════════════════════════════════════════════════════════════════
    //  handle_selection_toggle (per-row checkbox column)
    // ══════════════════════════════════════════════════════════════════════

    #[test]
    fn selection_toggle_adds_index() {
        let mut state = SlotListPageState::default();
        state.handle_selection_toggle(3, 10);

        assert!(state.slot_list.selected_indices.contains(&3));
        assert_eq!(state.slot_list.anchor_index, Some(3));
        // The checkbox path stays out of the focus-marker channel so
        // `move_up`/`move_down` won't drop it on scroll.
        assert_eq!(state.slot_list.selected_offset, None);
    }

    #[test]
    fn selection_toggle_removes_existing() {
        let mut state = SlotListPageState::default();
        state.handle_selection_toggle(3, 10); // add
        state.handle_selection_toggle(3, 10); // remove

        assert!(state.slot_list.selected_indices.is_empty());
        assert_eq!(state.slot_list.anchor_index, None);
    }

    #[test]
    fn selection_toggle_clears_stale_focus_marker() {
        // A leftover focus marker from a prior no-modifier click would, if
        // preserved, make the next scroll think the new checkbox-driven
        // selection is a transient focus marker. The toggle drops the
        // marker so subsequent navigation behaves predictably.
        let mut state = SlotListPageState::default();
        state.slot_list.selected_offset = Some(7);

        state.handle_selection_toggle(5, 10);
        assert_eq!(state.slot_list.selected_offset, None);
        assert!(state.slot_list.selected_indices.contains(&5));

        // Pretend a focus marker reappeared (e.g., another component set it),
        // then remove via the same toggle — still cleared.
        state.slot_list.selected_offset = Some(7);
        state.handle_selection_toggle(5, 10); // remove
        assert_eq!(state.slot_list.selected_offset, None);
        assert!(state.slot_list.selected_indices.is_empty());
    }

    #[test]
    fn selection_toggle_does_not_set_focus_marker() {
        let mut state = SlotListPageState::default();
        state.handle_selection_toggle(3, 10);
        state.handle_selection_toggle(5, 10);
        state.handle_selection_toggle(3, 10); // remove 3, 5 still selected

        assert!(state.slot_list.selected_indices.contains(&5));
        assert!(!state.slot_list.selected_indices.contains(&3));
        assert!(state.slot_list.selected_offset.is_none());
    }

    #[test]
    fn selection_toggle_out_of_bounds_is_noop() {
        let mut state = SlotListPageState::default();
        state.handle_selection_toggle(15, 10);

        assert!(state.slot_list.selected_indices.is_empty());
        assert_eq!(state.slot_list.selected_offset, None);
    }

    #[test]
    fn checkbox_selection_survives_scroll() {
        // Regression: scroll-clearing of single-item focus markers must
        // not eat checkbox-driven selections.
        let mut state = SlotListPageState::default();
        state.slot_list.set_offset(5, 20);
        state.handle_selection_toggle(5, 20);

        state.handle_navigate_down(20);
        assert!(
            state.slot_list.selected_indices.contains(&5),
            "checkbox-toggle selection must survive scroll"
        );

        state.handle_navigate_up(20);
        assert!(
            state.slot_list.selected_indices.contains(&5),
            "checkbox-toggle selection must survive reverse scroll"
        );
    }

    #[test]
    fn click_to_focus_selection_clears_on_scroll() {
        // Counterpart: a no-modifier click (focus marker) is still cleared
        // on scroll, the way it always was.
        let mut state = SlotListPageState::default();
        state.handle_slot_click(5, 20, iced::keyboard::Modifiers::empty());
        assert_eq!(state.slot_list.selected_offset, Some(5));
        assert!(state.slot_list.selected_indices.contains(&5));

        state.handle_navigate_down(20);
        assert!(
            state.slot_list.selected_indices.is_empty(),
            "no-modifier click should be cleared on scroll"
        );
        assert_eq!(state.slot_list.selected_offset, None);
    }

    // ══════════════════════════════════════════════════════════════════════
    //  select_all_state (tri-state derivation)
    // ══════════════════════════════════════════════════════════════════════

    #[test]
    fn select_all_state_empty_set_is_none() {
        let state = SlotListPageState::default();
        assert_eq!(state.select_all_state(10), SelectAllState::None);
    }

    #[test]
    fn select_all_state_zero_total_is_none() {
        let state = SlotListPageState::default();
        assert_eq!(state.select_all_state(0), SelectAllState::None);
    }

    /// Rows ticked before a search that finds nothing are still ticked.
    #[test]
    fn select_all_is_not_ticked_over_an_empty_list() {
        let mut state = SlotListPageState::default();
        state.handle_selection_toggle(2, 10);
        assert_eq!(state.select_all_state(0), SelectAllState::None);
    }

    #[test]
    fn select_all_state_partial_is_some() {
        let mut state = SlotListPageState::default();
        state.handle_selection_toggle(2, 10);
        state.handle_selection_toggle(5, 10);
        assert_eq!(state.select_all_state(10), SelectAllState::Some);
    }

    #[test]
    fn select_all_state_all_visible_is_all() {
        let mut state = SlotListPageState::default();
        for i in 0..5 {
            state.handle_selection_toggle(i, 5);
        }
        assert_eq!(state.select_all_state(5), SelectAllState::All);
    }

    #[test]
    fn select_all_state_includes_extra_indices_still_all() {
        // A search narrows ten rows to three while row 7 is still ticked:
        // every row in sight is ticked, so the box is too.
        let mut state = SlotListPageState::default();
        for i in [0, 1, 2, 7] {
            state.handle_selection_toggle(i, 10);
        }
        assert_eq!(state.select_all_state(3), SelectAllState::All);
    }

    // ══════════════════════════════════════════════════════════════════════
    //  handle_select_all_toggle (header tri-state)
    // ══════════════════════════════════════════════════════════════════════

    #[test]
    fn select_all_promotes_empty_to_all() {
        let mut state = SlotListPageState::default();
        state.handle_select_all_toggle(5);

        assert_eq!(state.slot_list.selected_indices.len(), 5);
        for i in 0..5 {
            assert!(state.slot_list.selected_indices.contains(&i));
        }
        assert_eq!(state.slot_list.anchor_index, Some(0));
    }

    #[test]
    fn select_all_promotes_partial_to_all() {
        let mut state = SlotListPageState::default();
        state.handle_selection_toggle(2, 10);
        state.handle_selection_toggle(7, 10);
        state.handle_select_all_toggle(10);

        assert_eq!(state.slot_list.selected_indices.len(), 10);
        for i in 0..10 {
            assert!(state.slot_list.selected_indices.contains(&i));
        }
    }

    #[test]
    fn select_all_clears_when_already_all() {
        let mut state = SlotListPageState::default();
        for i in 0..5 {
            state.handle_selection_toggle(i, 5);
        }
        state.handle_select_all_toggle(5);

        assert!(state.slot_list.selected_indices.is_empty());
        assert_eq!(state.slot_list.anchor_index, None);
    }

    #[test]
    fn select_all_is_noop_for_zero_total() {
        let mut state = SlotListPageState::default();
        state.handle_select_all_toggle(0);
        assert!(state.slot_list.selected_indices.is_empty());
    }

    #[test]
    fn select_all_then_partial_toggle_preserves_remainder() {
        let mut state = SlotListPageState::default();
        state.handle_select_all_toggle(5);
        state.handle_selection_toggle(2, 5); // remove index 2

        assert_eq!(state.slot_list.selected_indices.len(), 4);
        assert!(!state.slot_list.selected_indices.contains(&2));
        // Tri-state should be Some (not All, not None)
        assert_eq!(state.select_all_state(5), SelectAllState::Some);
    }

    // ══════════════════════════════════════════════════════════════════════
    //  Named selection-clear intent methods
    // ══════════════════════════════════════════════════════════════════════

    #[test]
    fn clear_selection_for_refresh_clears_all_three() {
        // Wholesale buffer-replace subset: indices + anchor + focus marker all
        // drop, because retained absolute indices would point at different
        // items after the buffer is replaced.
        let mut state = SlotListPageState::default();
        state.slot_list.selected_indices.insert(1);
        state.slot_list.selected_indices.insert(3);
        state.slot_list.anchor_index = Some(1);
        state.slot_list.selected_offset = Some(2);

        state.clear_selection_for_refresh();

        assert!(state.slot_list.selected_indices.is_empty());
        assert_eq!(state.slot_list.anchor_index, None);
        assert_eq!(state.slot_list.selected_offset, None);
    }

    #[test]
    fn clear_focus_cursor_drops_offset_keeps_selection() {
        // Mirrors editor.rs context-menu cleanup: only the click-to-focus
        // marker is dropped; the multi-selection set and anchor stay intact.
        let mut state = SlotListPageState::default();
        state.slot_list.selected_indices.insert(4);
        state.slot_list.anchor_index = Some(4);
        state.slot_list.selected_offset = Some(4);

        state.clear_focus_cursor();

        assert_eq!(state.slot_list.selected_offset, None);
        assert!(state.slot_list.selected_indices.contains(&4));
        assert_eq!(state.slot_list.anchor_index, Some(4));
    }

    #[test]
    fn clear_selection_indices_only_keeps_offset_and_anchor() {
        // Pre-play_batch_task clear (songs/albums/playlists): empties the
        // selection set but leaves anchor and focus marker untouched.
        let mut state = SlotListPageState::default();
        state.slot_list.selected_indices.insert(0);
        state.slot_list.selected_indices.insert(1);
        state.slot_list.anchor_index = Some(0);
        state.slot_list.selected_offset = Some(5);

        state.clear_selection_indices_only();

        assert!(state.slot_list.selected_indices.is_empty());
        assert_eq!(state.slot_list.anchor_index, Some(0));
        assert_eq!(state.slot_list.selected_offset, Some(5));
    }

    #[test]
    fn clear_selection_for_expand_prime_clears_indices_and_offset_keeps_anchor() {
        // Navigation find-and-expand prime: indices + focus marker drop, but
        // the anchor is deliberately left set (proves the prime path does NOT
        // clear the anchor, matching the inline reset it replaces).
        let mut state = SlotListPageState::default();
        state.slot_list.selected_indices.insert(2);
        state.slot_list.anchor_index = Some(2);
        state.slot_list.selected_offset = Some(2);

        state.clear_selection_for_expand_prime();

        assert!(state.slot_list.selected_indices.is_empty());
        assert_eq!(state.slot_list.selected_offset, None);
        assert_eq!(state.slot_list.anchor_index, Some(2));
    }

    #[test]
    fn clear_multi_selection_still_keeps_focus_marker() {
        // Regression-pin: clear_multi_selection drops indices + anchor but
        // leaves the focus marker, and returns true when something was
        // selected (the bool contract callers rely on).
        let mut state = SlotListPageState::default();
        state.slot_list.selected_indices.insert(3);
        state.slot_list.anchor_index = Some(3);
        state.slot_list.selected_offset = Some(3);

        let had_selection = state.clear_multi_selection();

        assert!(had_selection);
        assert!(state.slot_list.selected_indices.is_empty());
        assert_eq!(state.slot_list.anchor_index, None);
        assert_eq!(state.slot_list.selected_offset, Some(3));
    }
}
