use std::{ops::Range, sync::Arc, time::Instant};

use super::{
    drag_column::HELD_SLOT,
    list_layout::{ListLayout, ListMetrics, ListRow, ListViewport},
};

/// Identifies the slot under the cursor in a slot list.
///
/// Published by `mouse_area::on_enter` / `on_move` / `on_exit` for each slot
/// in `build_slot_list_slots` so the cross-pane drag handlers can resolve
/// "what is the cursor over" by asking the rendered widget tree instead of
/// reconstructing slot positions from chrome constants. Carries the visual
/// slot index (for positioning the drop indicator), the resolved item index
/// baked in at render time using the same `effective_center` math as the
/// slots themselves, and the buffer length at bake time so consumers can
/// detect stale payloads after a queue / library mutation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HoveredSlot {
    /// Cursor is over a slot whose row maps to `item_index` in the
    /// underlying buffer. `items_len` is the buffer length when this
    /// payload was baked — cross-pane drag consumers compare it to the
    /// current length to reject stale payloads (the only scenario where a
    /// fresh `mouse_area::on_enter` / `on_move` event does NOT refresh
    /// state is items mutating beneath a stationary cursor).
    Item {
        slot_index: usize,
        item_index: usize,
        items_len: usize,
    },
    /// Cursor is over a slot whose row is empty (top-packing, end of list,
    /// or zero items). Drop targets treat this as "insert at end".
    /// `items_len` carries the same staleness-detection role as on `Item`.
    Empty { slot_index: usize, items_len: usize },
    /// Cursor is over the header held at a list's top ([`HELD_SLOT`]),
    /// which drops above its album, as that header does in its own place.
    Held {
        slot_index: usize,
        item_index: usize,
        items_len: usize,
    },
}

impl HoveredSlot {
    /// The visual slot index inside the slot list (0..slot_count).
    pub fn slot_index(self) -> usize {
        match self {
            HoveredSlot::Item { slot_index, .. }
            | HoveredSlot::Empty { slot_index, .. }
            | HoveredSlot::Held { slot_index, .. } => slot_index,
        }
    }
}

/// What a list layout was built from: it is current while these are.
#[derive(Debug, Clone, PartialEq)]
pub struct ListSource {
    /// The rows' revision and the open parent's rows' (`ListTarget::revision`).
    pub revision: (u64, u64),
    /// `ListTarget::look`.
    pub look: u64,
    /// The search that picked the rows shown.
    pub search: String,
    pub metrics: ListMetrics,
    pub grouped: bool,
    /// Rows past the loaded ones (`ListTarget::missing`).
    pub missing: usize,
}

/// A scroll owed to a row. Handlers name the row while the layout may still
/// be the one from before their change, so it is paid once the layout is
/// current ([`SlotListView::show_list`]).
#[derive(Debug, Clone, PartialEq)]
enum ListReveal {
    /// The cursor stepped here: scroll just enough to show it.
    Step(usize),
    /// Jumped here (the playing song, a found row): see `ListViewport::follow`.
    Jump(usize),
    /// Asked to be centred, wherever it shows.
    Centre(usize),
    /// Asked for at the top, wherever it shows.
    Top(usize),
    /// Its album's header was clicked: see `ListViewport::reveal_group`.
    Album(usize),
    /// Dropped here: scroll just enough to show them, the first ones where
    /// they don't all fit.
    Dropped(Range<usize>),
    /// A parent whose rows just landed: see `ListViewport::reveal_opened`.
    Opened(usize),
    /// Stays where it is in the window while the rows above it change: a
    /// parent that closed, or one opened under another that closes.
    Hold { item: usize, y: f32 },
    /// A parent that closed, nothing having scrolled since it opened: back to
    /// where the list was then.
    Back { item: usize, scroll: f64 },
}

/// Where the list was before a parent opened, and where bringing in its rows
/// left it: closing it goes back while the list is still there.
#[derive(Debug, Clone, Copy)]
struct Opened {
    before: f64,
    after: f64,
}

/// A slot list shown as a list instead: rows of their own heights, scrolled
/// by the pixel (the Queue's List and Albums layouts).
#[derive(Debug, Clone)]
pub struct ListMode {
    viewport: ListViewport,
    source: ListSource,
    reveal: Option<ListReveal>,
    /// The rows, search and items [`SlotListView::list_rows_changed`] last saw.
    covered: Option<((u64, u64), String, Range<usize>)>,
    /// The `scroll_generation_id` of a scrollbar drag whose covers wait for it
    /// to come to rest ([`SlotListView::covers_wait_for_the_seek`]).
    seeking: Option<u64>,
    opened: Option<Opened>,
}

impl ListMode {
    pub fn viewport(&self) -> &ListViewport {
        &self.viewport
    }

    fn pay_reveal(&mut self) {
        match self.reveal.take() {
            Some(ListReveal::Step(item)) => {
                self.viewport.reveal(item);
            }
            Some(ListReveal::Jump(item)) => {
                self.viewport.follow(item);
            }
            Some(ListReveal::Centre(item)) => {
                self.viewport.center_on(item);
            }
            Some(ListReveal::Top(item)) => self.viewport.lead_with(item),
            Some(ListReveal::Album(item)) => {
                self.viewport.reveal_group(item);
            }
            Some(ListReveal::Dropped(items)) => {
                self.viewport.reveal(items.end.saturating_sub(1));
                self.viewport.reveal(items.start);
            }
            Some(ListReveal::Opened(parent)) => {
                let before = self.viewport.scroll();
                self.viewport.reveal_opened(parent);
                let after = self.viewport.scroll();
                self.opened = Some(Opened { before, after });
            }
            Some(ListReveal::Hold { item, y }) => self.viewport.hold_at(item, y),
            Some(ListReveal::Back { item, scroll }) => self.viewport.go_back(scroll, item),
            None => {}
        }
    }
}

/// Slot list view component for displaying items in a 9-slot circular navigation interface.
/// This is the signature UI pattern from the original QML/Slint implementations.
///
/// Slot list view state and configuration
#[derive(Debug, Clone)]
pub struct SlotListView {
    /// Current viewport offset (which item is centered at slot 4)
    pub viewport_offset: usize,
    /// When set, overrides which item gets "center" styling without moving the viewport.
    /// Used by click-to-focus to highlight a clicked item in-place.
    /// Cleared automatically by keyboard navigation (`move_up`/`move_down`).
    pub selected_offset: Option<usize>,
    /// When true, `selected_offset` is a "top-pin" from find-and-expand (the
    /// viewport was positioned to place the pinned item near the top of the
    /// visible list). Mouse-wheel and keyboard scrolls advance both the
    /// viewport AND `selected_offset` by 1 in lockstep — the cursor walks
    /// through subsequent rows row-by-row instead of being frozen on the
    /// pinned target, which would otherwise leave no visible cursor between
    /// the auto-pin and the user's first click. The non-snap behavior also
    /// prevents the first scroll from jumping the viewport backward by
    /// `center_slot - 1` rows. Set by `pin_selected`; cleared by
    /// `set_selected`, `set_offset`, and click-to-focus paths.
    pub selected_offset_pinned: bool,
    /// Stored slot count, written only by `resync_slot_counts`
    /// (`update/window.rs`); the render sizes itself from a fresh
    /// `SlotListConfig` and never writes it back. Its readers (the drag
    /// slot→item mappers, `get_center_item_index`, `prefetch_indices`, the
    /// scrollbar thumb, find-and-expand landing) assume it equals the count
    /// the page renders.
    pub slot_count: usize,
    /// Timestamp of the last scroll event (for transient scrollbar fade animation).
    /// `None` means the scrollbar should be fully hidden.
    pub last_scrolled: Option<Instant>,
    /// Generation counter for scroll events (guards timer deduplication, like volume_change_id).
    pub scroll_generation_id: u64,
    /// Timestamp of the last "flash center" trigger.
    /// When set, the center slot's `HoverOverlay` shows the press animation.
    /// Auto-expires after the overlay's animation duration.
    pub flash_center_at: Option<Instant>,
    /// Multi-selection set of selected item indices (e.g. via Shift/Ctrl-click)
    pub selected_indices: std::collections::BTreeSet<usize>,
    /// The index where a shift-click range selection starts from
    pub anchor_index: Option<usize>,
    /// Slot under the cursor right now, published by per-slot `mouse_area`
    /// in `build_slot_list_slots`. `None` when the cursor is outside every
    /// slot's bounds (chrome, gap, different pane). Read by the cross-pane
    /// drag handlers in lieu of cursor-Y → slot chrome math.
    pub hovered_slot: Option<HoveredSlot>,
    /// `Some` while the rows show as a list instead of slots. The cursor stays
    /// `selected_offset`, else `viewport_offset`, as in the slots, but it no
    /// longer says where the view is scrolled: the wheel moves one and the
    /// keys the other. A "slot index" is then the position among the rows on
    /// screen, headers included.
    list: Option<ListMode>,
    /// Shows the view as this list whatever its setting says, so the shared
    /// list is tested on every view, the ones that ship as slots included.
    #[cfg(test)]
    pub(crate) list_for_test: Option<super::list_layout::ListShape>,
}

/// The transient scrollbar's opacity at `now`, from the last scroll
/// (`SlotListView::last_scrolled`): `0.0` before any scroll, full for the
/// first second, then a half-second linear fade to `0.0`. Pure, so the
/// indicator widget times its own fade at draw time (it asks for the next
/// frame while it shows) instead of needing the view rebuilt per frame.
pub(crate) fn scrollbar_opacity_at(last_scrolled: Option<Instant>, now: Instant) -> f32 {
    let Some(last) = last_scrolled else {
        return 0.0;
    };
    let elapsed = now.saturating_duration_since(last).as_secs_f32();
    const HOLD_DURATION: f32 = 1.0;
    const FADE_DURATION: f32 = 0.5;
    if elapsed < HOLD_DURATION {
        1.0
    } else {
        let fade_progress = (elapsed - HOLD_DURATION) / FADE_DURATION;
        (1.0 - fade_progress).clamp(0.0, 1.0)
    }
}

/// Where a view stood: its cursor and what was in sight, by the rows' numbers
/// ([`SlotListView::stand`]).
#[derive(Debug, Clone)]
pub struct Stand {
    viewport_offset: usize,
    marker: Option<usize>,
    pinned: bool,
    /// A row of a list, and its place in the window: the cursor's, which is
    /// whole. The first in sight can be half hidden, and is shown whole again.
    held: Option<(usize, f32)>,
    /// The first row of all was in sight.
    at_top: bool,
}

impl Stand {
    /// The rows it names.
    pub fn rows(&self) -> impl Iterator<Item = usize> {
        let held = self.held.map(|(row, _)| row);
        (std::iter::once(self.viewport_offset).chain(self.marker)).chain(held)
    }
}

impl SlotListView {
    pub fn new() -> Self {
        Self {
            viewport_offset: 0,
            selected_offset: None,
            selected_offset_pinned: false,
            slot_count: 9,
            last_scrolled: None,
            scroll_generation_id: 0,
            flash_center_at: None,
            selected_indices: std::collections::BTreeSet::new(),
            anchor_index: None,
            hovered_slot: None,
            list: None,
            #[cfg(test)]
            list_for_test: None,
        }
    }

    /// The list the rows show as, `None` while they show as slots.
    pub fn list(&self) -> Option<&ListMode> {
        self.list.as_ref()
    }

    /// Whether the list on record was built from `source`.
    pub fn list_is_current(&self, source: &ListSource) -> bool {
        self.list
            .as_ref()
            .is_some_and(|list| list.source == *source)
    }

    /// Show the rows as a list in a window `height` tall, with `layout` when
    /// the one on record is not current. Coming from the slots, the focused
    /// row is what shows. Any scroll owed to a row is paid here.
    pub fn show_list(&mut self, height: f32, layout: Option<(ListSource, ListLayout)>) {
        if let Some((source, layout)) = layout {
            let layout = Arc::new(layout);
            if let Some(list) = &mut self.list {
                // Other heights or headers push rows out at the edges: a
                // cursor that showed stays on show, as through a resize.
                let cursor = self.selected_offset.unwrap_or(self.viewport_offset);
                let was_missing = list.viewport.layout().missing();
                let shape = |of: &ListSource| (of.metrics, of.grouped, of.look);
                let reshaped = shape(&list.source) != shape(&source);
                if reshaped {
                    // Rows of other heights: that place is another one now.
                    list.opened = None;
                    if list.reveal.is_none() && list.viewport.shows_song(cursor) {
                        list.reveal = Some(ListReveal::Step(cursor));
                    }
                }
                let within = (was_missing + layout.missing() > 0).then(|| layout.item_count());
                list.viewport.set_layout(layout);
                list.source = source;
                if let Some(rows) = within {
                    self.keep_cursor_within(rows);
                }
            } else {
                self.list = Some(ListMode {
                    viewport: ListViewport::new(layout, height),
                    source,
                    reveal: Some(ListReveal::Jump(
                        self.selected_offset.unwrap_or(self.viewport_offset),
                    )),
                    covered: None,
                    seeking: None,
                    opened: None,
                });
            }
        }
        if let Some(list) = &mut self.list {
            list.viewport.set_height(height);
            list.pay_reveal();
            // In a list the marker and the cursor are one row, so the cursor
            // is still there once a removal or a cleared tick drops the marker.
            if let Some(cursor) = self.selected_offset {
                self.viewport_offset = cursor;
            }
        }
    }

    /// Show the rows as slots again, around the focused row.
    pub fn show_slots(&mut self) {
        if let Some(list) = self.list.take() {
            if let Some(cursor) = self.selected_offset {
                self.viewport_offset = cursor;
            }
            // The slots show the loaded rows alone.
            let layout = list.viewport.layout();
            if layout.missing() > 0 {
                self.keep_cursor_within(layout.item_count() - layout.missing());
            }
        }
    }

    /// Bring a cursor back that was on a row a list no longer has: a missing
    /// one, of a list that ended sooner than it said.
    fn keep_cursor_within(&mut self, rows: usize) {
        if self.cursor() < rows {
            return;
        }
        self.selected_offset = None;
        self.selected_offset_pinned = false;
        self.selected_indices.retain(|row| *row < rows);
        self.anchor_index = self.anchor_index.filter(|row| *row < rows);
        self.viewport_offset = rows.saturating_sub(1);
    }

    /// Scroll the list by `pixels` (down is positive), leaving the cursor
    /// where it is. Whether it moved; never in the slots.
    pub fn scroll_list_by(&mut self, pixels: f32) -> bool {
        self.list
            .as_mut()
            .is_some_and(|list| list.viewport.scroll_by(pixels))
    }

    /// Scroll the list to a share of its length (the scrollbar).
    pub fn seek_list(&mut self, fraction: f32) -> bool {
        self.list
            .as_mut()
            .is_some_and(|list| list.viewport.seek(fraction))
    }

    fn reveal(&mut self, reveal: ListReveal) {
        if let Some(list) = &mut self.list {
            list.reveal = Some(reveal);
        }
    }

    /// The cursor's row, where a list is scrolled so that it shows.
    pub fn cursor_on_show(&self) -> Option<usize> {
        let cursor = self.selected_offset.unwrap_or(self.viewport_offset);
        let list = self.list.as_ref()?;
        list.viewport.shows_song(cursor).then_some(cursor)
    }

    /// The cursor's row where a list shows it, and the height the list has
    /// for it: what [`Self::keep_on_show`] reads once the height has changed.
    pub fn cursor_and_height(&self) -> Option<(usize, f32)> {
        let list = self.list.as_ref()?;
        Some((self.cursor_on_show()?, list.viewport.height()))
    }

    /// Show `row` again where the list has got shorter than `height`. One that
    /// kept its height or grew hid nothing, and is left where it was scrolled.
    pub fn keep_on_show(&mut self, (row, height): (usize, f32)) {
        if self
            .list
            .as_ref()
            .is_some_and(|list| list.viewport.height() < height)
        {
            self.show_item(row);
        }
    }

    /// Scroll a list just enough to show `item`, the cursor staying where it
    /// is. The slots always show theirs.
    pub fn show_item(&mut self, item: usize) {
        self.reveal(ListReveal::Step(item));
    }

    /// Show the songs just dropped on `items`. A list holds its picture
    /// through an edit, so a drop at its edge or above its held header would
    /// land out of sight.
    pub fn show_dropped(&mut self, items: Range<usize>) {
        self.reveal(ListReveal::Dropped(items));
    }

    /// Start over at the first row, as other rows replace the ones there were
    /// (a first load, a sort, a search).
    pub fn start_over(&mut self) {
        self.viewport_offset = 0;
        self.reveal(ListReveal::Jump(0));
    }

    /// The cursor's row on record: the marker, or the row the slots centre. In a
    /// list it can be one that is not loaded yet.
    pub fn cursor(&self) -> usize {
        self.selected_offset.unwrap_or(self.viewport_offset)
    }

    /// Put a list's cursor on `row`, its new number after rows came in or went
    /// above it. Nothing scrolls.
    pub fn renumber_cursor(&mut self, row: usize) {
        self.selected_offset = None;
        self.selected_offset_pinned = false;
        self.viewport_offset = row;
    }

    /// The rows whose places are on record: the cursor, its marker, the ticks
    /// and their anchor.
    pub fn places_on_record(&self) -> std::collections::BTreeSet<usize> {
        let mut places = self.selected_indices.clone();
        places.insert(self.viewport_offset);
        places.extend(self.selected_offset);
        places.extend(self.anchor_index);
        places
    }

    /// Other rows took the place of the ones there were, none of them started
    /// over: the cursor and its marker go where `cursor` says, the ticks where
    /// `tick` does, and a tick it knows no place for is dropped. Nothing
    /// scrolls.
    pub fn renumber_all(
        &mut self,
        cursor: impl Fn(usize) -> usize,
        tick: impl Fn(usize) -> Option<usize>,
    ) {
        self.viewport_offset = cursor(self.viewport_offset);
        self.selected_offset = self.selected_offset.map(cursor);
        self.selected_indices = self
            .selected_indices
            .iter()
            .copied()
            .filter_map(&tick)
            .collect();
        self.anchor_index = self.anchor_index.and_then(tick);
    }

    /// The first row of a list that shows clear of the held header.
    pub fn first_on_show(&self) -> Option<usize> {
        let view = self.list.as_ref()?.viewport();
        let mut shown = view.visible_items();
        Some(shown.find(|row| view.shows_song(*row)).unwrap_or(0))
    }

    /// Where the view stands now, for [`Self::stand_again`] once other rows have
    /// been on show.
    pub fn stand(&self, total_items: usize) -> Stand {
        let at_top = self.shows_item(0, total_items);
        let y = |row| self.list.as_ref()?.viewport.shown_at(row);
        // An open parent held at the top says 0, wherever its own row is.
        let cursor = Some(self.cursor()).filter(|row| !at_top && y(*row) > Some(0.0));
        let held = cursor.or_else(|| self.first_on_show());
        Stand {
            viewport_offset: self.viewport_offset,
            marker: self.selected_offset,
            pinned: self.selected_offset_pinned,
            held: held.map(|row| (row, y(row).unwrap_or(0.0))),
            at_top,
        }
    }

    /// Stand where `stand` says, `now` being where its rows are by this time; at
    /// the top what is new shows. False, and nothing done, where the cursor's row
    /// is gone.
    pub fn stand_again(
        &mut self,
        stand: &Stand,
        now: impl Fn(usize) -> Option<usize>,
        total_items: usize,
    ) -> bool {
        let now = |row: usize| if row == 0 { Some(0) } else { now(row) };
        let Some(cursor) = now(stand.marker.unwrap_or(stand.viewport_offset)) else {
            return false;
        };
        let is_list = self.list.is_some();
        self.viewport_offset = if is_list {
            cursor
        } else {
            now(stand.viewport_offset).unwrap_or(cursor)
        };
        self.selected_offset = stand.marker.filter(|_| !is_list).map(|_| cursor);
        self.selected_offset_pinned = stand.pinned && self.selected_offset.is_some();
        let held = stand.held.and_then(|(row, y)| Some((now(row)?, y)));
        self.reveal(match held {
            Some((item, y)) => ListReveal::Hold { item, y },
            None => ListReveal::Jump(cursor),
        });
        if stand.at_top {
            self.show_first_again(total_items);
        }
        true
    }

    /// Slots that showed the first row of all show it again, where their centre
    /// went on with its row as others came in on top: those would never be seen.
    /// The marker stays on the cursor's row.
    pub fn show_first_again(&mut self, total_items: usize) {
        if self.list.is_some() || self.shows_item(0, total_items) {
            return;
        }
        let cursor = self.cursor();
        let ticked = &self.selected_indices;
        let lone_tick = (ticked.len() == 1).then(|| ticked.contains(&cursor));
        if self.selected_offset.is_none() {
            if lone_tick == Some(true) {
                // With a marker on it the tick would read as that marker's.
                return;
            }
            self.selected_offset = Some(cursor);
            self.selected_offset_pinned = true;
        }
        self.viewport_offset = self.slot_count / 2;
        // Out of sight, it is gone back to by the next step, as a list does. A
        // lone tick elsewhere would go with such a step.
        if !self.shows_item(cursor, total_items) && lone_tick != Some(false) {
            self.selected_offset_pinned = false;
        }
    }

    /// The rows of `parent` landed: show some of them.
    pub fn show_opened(&mut self, parent: usize) {
        self.reveal(ListReveal::Opened(parent));
    }

    /// Drop a scroll owed to a row: rows changed out of sight of the cursor,
    /// and the picture holds.
    pub fn stay(&mut self) {
        if let Some(list) = &mut self.list {
            list.reveal = None;
        }
    }

    /// `parent` closes: back to where the list was before it opened, if
    /// nothing scrolled since. Otherwise it stays where it is, at the top if it
    /// was held there. Called while the layout still has its rows.
    pub fn show_closed(&mut self, parent: usize) {
        let Some(list) = &mut self.list else {
            return;
        };
        let back = list
            .opened
            .take()
            .filter(|opened| opened.after == list.viewport.scroll());
        list.reveal = Some(match (back, list.viewport.shown_at(parent)) {
            (Some(opened), _) => ListReveal::Back {
                item: parent,
                scroll: opened.before,
            },
            (None, Some(y)) => ListReveal::Hold { item: parent, y },
            (None, None) => ListReveal::Step(parent),
        });
    }

    /// Keep the row now at `from` where it is in the window: it is about to be
    /// row `to`, as a parent above it closes.
    pub fn hold_row(&mut self, from: usize, to: usize) {
        if let Some(list) = &mut self.list {
            list.reveal = Some(match list.viewport.shown_at(from) {
                Some(y) => ListReveal::Hold { item: to, y },
                None => ListReveal::Step(to),
            });
        }
    }

    /// Bring in the album of `item` when none of its songs shows.
    pub fn show_album(&mut self, item: usize) {
        self.reveal(ListReveal::Album(item));
    }

    /// Whether `item` is on screen (in slots: in one of them).
    pub fn shows_item(&self, item: usize, total_items: usize) -> bool {
        match &self.list {
            Some(list) => list.viewport.shows_song(item),
            None => (0..self.slot_count)
                .any(|slot| self.slot_to_item_index(slot, total_items) == Some(item)),
        }
    }

    /// The items a drag that starts on `slot_index` picks up: a row's own, or
    /// its whole album's on a header, the one held at the top included. An open
    /// parent is a row, held or not: itself alone.
    pub fn items_at_slot(&self, slot_index: usize, total_items: usize) -> Option<Range<usize>> {
        let Some(list) = &self.list else {
            let item = self.slot_to_item_index(slot_index, total_items)?;
            return Some(item..item + 1);
        };
        let layout = list.viewport.layout();
        if slot_index == HELD_SLOT {
            let held = list.viewport.sticky_header()?;
            let items = layout.groups()[held.group].picked();
            return (items.end <= total_items).then_some(items);
        }
        let items = match layout.rows().get(Self::list_row(list, slot_index))? {
            ListRow::Header(group) => layout.groups()[*group].items.clone(),
            ListRow::Disc { item, .. } | ListRow::Song(item) | ListRow::Missing(item) => {
                *item..item + 1
            }
        };
        (items.end <= total_items).then_some(items)
    }

    /// The scrollbar moved the list: the covers of the rows it passes are left
    /// out until it rests ([`Self::seek_settled`]), or until any other scroll
    /// overtakes its settle timer.
    pub fn covers_wait_for_the_seek(&mut self) {
        if let Some(list) = &mut self.list {
            list.seeking = Some(self.scroll_generation_id);
        }
    }

    /// Whether the scrollbar is moving the list, or did so a moment ago.
    pub fn list_is_sought(&self) -> bool {
        self.list
            .as_ref()
            .is_some_and(|list| list.seeking == Some(self.scroll_generation_id))
    }

    /// How far the cursor goes in a view of `total_items` loaded rows: a list
    /// shows the ones the server has beyond them too, and they take it.
    pub fn reach(&self, total_items: usize) -> usize {
        self.list.as_ref().map_or(total_items, |list| {
            let layout = list.viewport.layout();
            if layout.missing() > 0 {
                total_items.max(layout.item_count())
            } else {
                total_items
            }
        })
    }

    /// The scrollbar rested: the rows it stopped on are to be covered.
    pub fn seek_settled(&mut self) {
        if let Some(list) = &mut self.list {
            list.seeking = None;
        }
    }

    /// The rows may want other covers than they did (a column ticked, in this
    /// view or in the one whose columns its open row's take): the next
    /// [`Self::list_rows_changed`] says so.
    pub fn list_wants_covers_again(&mut self) {
        if let Some(list) = &mut self.list {
            list.covered = None;
        }
    }

    /// Whether the list shows other rows than when it was last asked: their
    /// covers are to be fetched.
    pub fn list_rows_changed(&mut self) -> bool {
        let Some(list) = &mut self.list else {
            return false;
        };
        if list.seeking == Some(self.scroll_generation_id) {
            return false;
        }
        let shown = list.viewport.visible_items();
        let source = &list.source;
        if list
            .covered
            .as_ref()
            .is_some_and(|(revision, search, rows)| {
                *revision == source.revision && *search == source.search && *rows == shown
            })
        {
            return false;
        }
        list.covered = Some((source.revision, source.search.clone(), shown));
        true
    }

    fn list_row(list: &ListMode, slot_index: usize) -> usize {
        let (view, first) = (&list.viewport, list.viewport.visible_rows().start);
        if slot_index == HELD_SLOT {
            // The held header's own row, scrolled off above.
            return view
                .sticky_header()
                .map_or(first, |held| view.layout().groups()[held.group].header_row);
        }
        first + slot_index
    }

    /// Step the list's cursor by one row, from wherever it is, and bring it
    /// into view.
    fn step_list_cursor(&mut self, down: bool, total_items: usize) {
        let total_items = self.reach(total_items);
        let from = self
            .get_effective_center_index(total_items)
            .unwrap_or(total_items - 1);
        let to = if down {
            (from + 1).min(total_items - 1)
        } else {
            from.saturating_sub(1)
        };
        self.set_offset(to, total_items);
        self.reveal(ListReveal::Step(to));
    }

    /// Trigger a timed press animation on the center slot.
    /// Called by any action that "activates" the center item (play, Enter, MPRIS, player bar).
    pub fn flash_center(&mut self) {
        self.flash_center_at = Some(Instant::now());
    }

    /// Calculate which item index should be displayed in a given slot
    /// Uses the provided center_slot for dynamic slot count support.
    /// Returns None for out-of-range indices (no wrapping).
    pub fn get_slot_item_index_with_center(
        &self,
        slot_index: usize,
        total_items: usize,
        center_slot: usize,
    ) -> Option<usize> {
        if total_items == 0 {
            return None;
        }

        // Calculate the offset from center
        let offset_from_center = slot_index as i32 - center_slot as i32;
        let target_index = self.viewport_offset as i32 + offset_from_center;

        // Clamp: return None for out-of-range indices instead of wrapping
        if target_index < 0 || target_index >= total_items as i32 {
            return None;
        }

        Some(target_index as usize)
    }

    /// Compute the effective center slot for the current viewport, shared by
    /// rendering (`build_slot_list_slots`) and the drag slot→item mappers.
    ///
    /// `slot_count` bounds the end-push clamp; `center_slot` is the center
    /// source — passed explicitly so the free-function renderer can feed its
    /// `config.center_slot` (keeping that field and the
    /// `center_slot_is_always_middle` invariant the source of truth) while the
    /// drag mappers, which only hold `self.slot_count`, feed `slot_count / 2`.
    /// Both are equal by the invariant, so this is the single standardized
    /// effective-center formula for the non-top-packing path.
    ///
    /// `pub(crate)` (not private) because `build_slot_list_slots` lives in the
    /// sibling `slot_list` module and calls it through `sl: &SlotListView` —
    /// true module privacy is impossible for a cross-module free-fn caller.
    pub(crate) fn effective_center(
        &self,
        total_items: usize,
        slot_count: usize,
        center_slot: usize,
    ) -> usize {
        let items_at_and_after = total_items.saturating_sub(self.viewport_offset);
        let end_push = slot_count.saturating_sub(items_at_and_after);
        center_slot.min(self.viewport_offset).max(end_push)
    }

    /// Map a visual slot index to an absolute item index — the single owner of
    /// the slot→item viewport mapping, shared by rendering and both drag
    /// mappers.
    ///
    /// `center_slot` is the center source (see [`Self::effective_center`]); callers
    /// pass `config.center_slot` (renderer) or `slot_count / 2` (drag mappers),
    /// equal by the `center_slot_is_always_middle` invariant.
    ///
    /// `allow_end` encodes the render-vs-drop divergence:
    /// - `false` (render): rejects `target >= total_items`, and in top-packing
    ///   mode caps at `slot < total_items`.
    /// - `true` (drop): allows `target == total_items` (insert-after-last), and
    ///   in top-packing mode caps at `slot <= total_items`.
    ///
    /// `pub(crate)` for the same cross-module reason as [`Self::effective_center`].
    pub(crate) fn slot_to_item(
        &self,
        slot_index: usize,
        total_items: usize,
        slot_count: usize,
        center_slot: usize,
        allow_end: bool,
    ) -> Option<usize> {
        // A list's held header, from a drag that outlived the list.
        if slot_index == HELD_SLOT {
            return None;
        }
        // Top-packing: slot N maps directly to item N (viewport_offset ignored).
        if total_items < slot_count {
            let in_range = if allow_end {
                slot_index <= total_items
            } else {
                slot_index < total_items
            };
            return if in_range { Some(slot_index) } else { None };
        }
        if total_items == 0 {
            return None;
        }
        let effective_center = self.effective_center(total_items, slot_count, center_slot);
        let offset_from_center = slot_index as i32 - effective_center as i32;
        let target_index = self.viewport_offset as i32 + offset_from_center;
        let upper_ok = if allow_end {
            target_index <= total_items as i32
        } else {
            target_index < total_items as i32
        };
        if target_index < 0 || !upper_ok {
            return None;
        }
        Some(target_index as usize)
    }

    /// Translate a drag-column slot index to an absolute item index.
    ///
    /// Delegates to the shared [`slot_to_item`](Self::slot_to_item) owner with
    /// `allow_end = false` so the drag handler uses exactly the same slot→item
    /// mapping as rendering (rejecting `target >= total_items`).
    pub fn slot_to_item_index(&self, slot_index: usize, total_items: usize) -> Option<usize> {
        if self.list.is_some() {
            return self
                .items_at_slot(slot_index, total_items)
                .map(|items| items.start);
        }
        self.slot_to_item(
            slot_index,
            total_items,
            self.slot_count,
            self.slot_count / 2,
            false,
        )
    }

    /// Like `slot_to_item_index` but allows the result to equal `total_items`.
    ///
    /// Drop targets use insert-before semantics, so `total_items` is a valid
    /// target meaning "after the last item". The regular `slot_to_item_index`
    /// rejects this because it's out of range for *rendering*, but it's valid
    /// for *dropping*. Delegates to the shared
    /// [`slot_to_item`](Self::slot_to_item) owner with `allow_end = true`.
    pub fn slot_to_item_index_for_drop(
        &self,
        slot_index: usize,
        total_items: usize,
    ) -> Option<usize> {
        if let Some(list) = &self.list {
            let row = Self::list_row(list, slot_index);
            return Some(list.viewport.layout().item_at_row(row).min(total_items));
        }
        self.slot_to_item(
            slot_index,
            total_items,
            self.slot_count,
            self.slot_count / 2,
            true,
        )
    }

    /// Calculate opacity for a slot based on distance from a dynamic center
    pub fn calculate_slot_opacity_with_center(slot_index: usize, center_slot: usize) -> f32 {
        let distance = (slot_index as i32 - center_slot as i32).abs();
        let opacity = 1.0 - (distance as f32 * 0.2);
        opacity.max(0.2)
    }

    /// Move viewport up (decrease offset, clamped at 0).
    /// If `selected_offset` is set (click-to-focus), snaps the viewport there
    /// first so scrolling continues from the clicked item rather than the old
    /// viewport position. When the selection is a top-pin
    /// (`selected_offset_pinned`), the snap is skipped and `selected_offset`
    /// advances together with the viewport so the cursor walks through
    /// adjacent rows instead of staying frozen on the pinned target.
    pub fn move_up(&mut self, total_items: usize) {
        if total_items == 0 {
            return;
        }
        if self.list.is_some() {
            self.step_list_cursor(false, total_items);
            return;
        }
        if self.selected_offset_pinned {
            self.viewport_offset = self.viewport_offset.saturating_sub(1);
            if let Some(sel) = self.selected_offset {
                self.selected_offset = Some(sel.saturating_sub(1));
            }
            return;
        }
        // Capture before take(): a Some value here means the single-item
        // selection (if any) was set by `handle_slot_click` as a focus marker
        // and should be dropped on scroll. Checkbox-driven selections leave
        // `selected_offset` at None and survive.
        let was_focus_marker = self.selected_offset.is_some();
        if let Some(sel) = self.selected_offset.take() {
            self.viewport_offset = sel;
        }
        if was_focus_marker && self.selected_indices.len() == 1 {
            self.selected_indices.clear();
            self.anchor_index = None;
        }
        self.viewport_offset = self.viewport_offset.saturating_sub(1);
    }

    /// Move viewport down (increase offset, clamped at total_items - 1).
    /// If `selected_offset` is set (click-to-focus), snaps the viewport there
    /// first so scrolling continues from the clicked item rather than the old
    /// viewport position. When the selection is a top-pin
    /// (`selected_offset_pinned`), the snap is skipped and `selected_offset`
    /// advances together with the viewport so the cursor walks through
    /// adjacent rows instead of staying frozen on the pinned target.
    pub fn move_down(&mut self, total_items: usize) {
        if total_items == 0 {
            return;
        }
        if self.list.is_some() {
            self.step_list_cursor(true, total_items);
            return;
        }
        if self.selected_offset_pinned {
            let max_idx = total_items - 1;
            self.viewport_offset = (self.viewport_offset + 1).min(max_idx);
            if let Some(sel) = self.selected_offset {
                self.selected_offset = Some((sel + 1).min(max_idx));
            }
            return;
        }
        let was_focus_marker = self.selected_offset.is_some();
        if let Some(sel) = self.selected_offset.take() {
            self.viewport_offset = sel;
        }
        if was_focus_marker && self.selected_indices.len() == 1 {
            self.selected_indices.clear();
            self.anchor_index = None;
        }
        self.viewport_offset = (self.viewport_offset + 1).min(total_items - 1);
    }

    /// Set viewport to specific offset (clears selected_offset and the pin).
    /// A plain click leaves its row as a one-row selection that is the focus
    /// marker; the jump drops that row with the marker, as `move_up` /
    /// `move_down` do, because a marker-less one-row set reads as a checkbox
    /// tick (`activation_batch`), which Ctrl+D would then remove off screen
    /// and Enter would play. Ticks and ranges stay.
    pub fn set_offset(&mut self, offset: usize, total_items: usize) {
        if offset < self.reach(total_items) {
            self.viewport_offset = offset;
            if self.selected_offset.take().is_some() && self.selected_indices.len() == 1 {
                self.selected_indices.clear();
                self.anchor_index = None;
            }
            self.selected_offset_pinned = false;
            self.reveal(ListReveal::Jump(offset));
        }
    }

    /// [`Self::set_offset`] that centres the row in a list too, even one that
    /// shows already: Center on Playing, a sort, the roulette's spin.
    pub fn centre_offset(&mut self, offset: usize, total_items: usize) {
        self.set_offset(offset, total_items);
        if offset < self.reach(total_items) {
            self.reveal(ListReveal::Centre(offset));
        }
    }

    /// Show the rows from `top` on, `top` first, with the cursor on `cursor`,
    /// one of them: a heading and the row under it.
    pub fn lead_with(&mut self, top: usize, cursor: usize, total_items: usize) {
        if self.list.is_some() {
            self.set_offset(cursor, total_items);
            self.reveal(ListReveal::Top(top));
            return;
        }
        // `viewport_offset` is the row in the centre slot.
        let centre = top.saturating_add(self.slot_count.max(2) / 2);
        self.set_offset(centre.min(total_items.saturating_sub(1)), total_items);
        self.pin_selected(cursor, total_items);
    }

    /// [`Self::set_offset`] for a row the user moves step by step: a list
    /// scrolls no more than it takes to show it.
    pub fn step_offset(&mut self, offset: usize, total_items: usize) {
        self.step_offset_showing(offset, offset, total_items);
    }

    /// [`Self::step_offset`] with another row than the cursor's to show: the
    /// far end of a block that moved with it.
    pub fn step_offset_showing(&mut self, offset: usize, shown: usize, total_items: usize) {
        self.set_offset(offset, total_items);
        let total_items = self.reach(total_items);
        if offset < total_items && shown < total_items {
            self.reveal(ListReveal::Step(shown));
        }
    }

    /// Set the selected item without moving the viewport.
    /// The selected item will receive "center" styling in the slot list render.
    /// Demotes any prior top-pin to a click-to-focus marker.
    pub fn set_selected(&mut self, offset: usize, total_items: usize) {
        if offset < self.reach(total_items) {
            self.selected_offset = Some(offset);
            self.selected_offset_pinned = false;
        }
    }

    /// Set the selected item as a "top-pin" from find-and-expand.
    /// Behaves like `set_selected` for highlight purposes, but suppresses the
    /// click-to-focus snap on the next mouse-wheel / keyboard scroll so the
    /// viewport advances by 1 row instead of jumping backward to `offset`.
    pub fn pin_selected(&mut self, offset: usize, total_items: usize) {
        if offset < self.reach(total_items) {
            self.selected_offset = Some(offset);
            self.selected_offset_pinned = true;
        }
    }

    /// Clear the multi-selection set and anchor while KEEPING the focus-cursor
    /// marker (`selected_offset`). The `SlotListView`-level counterpart of
    /// [`SlotListPageState::clear_multi_selection`], for callers that hold a
    /// bare `&mut SlotListView` and own their own viewport reset.
    ///
    /// [`SlotListPageState::clear_multi_selection`]: crate::widgets::SlotListPageState::clear_multi_selection
    pub fn clear_multi_selection(&mut self) {
        self.selected_indices.clear();
        self.anchor_index = None;
    }

    /// Clear the multi-selection set, anchor, AND the focus-cursor marker.
    ///
    /// The "wholesale buffer-replace" reset: when the backing buffer is
    /// replaced (background reload, search reset) the retained absolute
    /// `selected_indices` would point at *different* items, so a later
    /// positional batch op would silently target the wrong songs. Drops all
    /// three selection fields together. The viewport offset is left to the
    /// caller (it owns its own anchor-id relocation / clamp).
    pub fn clear_selection_for_refresh(&mut self) {
        self.selected_indices.clear();
        self.anchor_index = None;
        self.selected_offset = None;
    }

    /// Drop only the click-to-focus marker (`selected_offset`), leaving the
    /// multi-selection set and anchor intact. Used after a buffer shrink where
    /// the multi-selection was already cleared separately and only the focus
    /// cursor needs to be cleaned up (the caller still owns its viewport clamp).
    pub fn clear_focus_cursor(&mut self) {
        self.selected_offset = None;
    }

    /// Empty the multi-selection set only, keeping the anchor and the
    /// focus-cursor marker. Used immediately before a batch play action: the
    /// selection has already been read into the play payload, so the indices
    /// are dropped while the cursor stays put.
    pub fn clear_selection_indices_only(&mut self) {
        self.selected_indices.clear();
    }

    /// Clear the multi-selection set and the focus-cursor marker but
    /// deliberately keep the anchor. Used by the find-and-expand prime path,
    /// which resets the page to a clean pre-expand state without disturbing the
    /// anchor the subsequent expand relies on.
    pub fn clear_selection_for_expand_prime(&mut self) {
        self.selected_indices.clear();
        self.selected_offset = None;
    }

    /// Record a scroll event for transient scrollbar animation.
    /// Sets `last_scrolled` to now and increments `scroll_generation_id`.
    pub fn record_scroll(&mut self) {
        self.last_scrolled = Some(Instant::now());
        self.scroll_generation_id = self.scroll_generation_id.wrapping_add(1);
    }

    /// The transient scrollbar's opacity now (see [`scrollbar_opacity_at`]).
    pub fn scrollbar_opacity(&self) -> f32 {
        scrollbar_opacity_at(self.last_scrolled, Instant::now())
    }

    /// The item at the viewport's centre slot: where the list is scrolled,
    /// which is not always the row the user is on. A click under Stable
    /// Viewport highlights a row in place, and a find-and-expand pins its
    /// target to the top slot; the renderer then draws `selected_offset` as
    /// the focused row. Private so that every reader of the row the keys,
    /// Enter and the artwork panel act on goes through
    /// [`Self::get_effective_center_index`] (or
    /// `SlotListPageState::get_center_item_index`): reading this one instead
    /// once made the star, rating, Get Info, Ctrl+D and Shift+arrow keys act
    /// on a row that was not highlighted.
    fn viewport_center_index(&self, total_items: usize) -> Option<usize> {
        let center_slot = self.slot_count / 2;
        self.get_slot_item_index_with_center(center_slot, total_items, center_slot)
    }

    /// The focused row: `selected_offset` when a row is highlighted off the
    /// centre (a click under Stable Viewport, or a find-and-expand pin),
    /// otherwise the viewport's centre. It is the row the renderer draws as
    /// focused, so every key and the artwork panel read this one. `None` while
    /// a list's cursor is on a row that is not loaded yet.
    pub fn get_effective_center_index(&self, total_items: usize) -> Option<usize> {
        if (total_items..self.reach(total_items)).contains(&self.cursor()) {
            return None;
        }
        self.selected_offset
            .filter(|&s| s < total_items)
            .or_else(|| self.viewport_center_index(total_items))
    }

    /// Minimum extra items beyond the visible viewport to prefetch.
    /// Ensures responsive scrolling even on small windows.
    const MIN_PREFETCH_BUFFER: i32 = 3;

    /// Get indices to prefetch around the current viewport.
    ///
    /// Derives the radius from `self.slot_count` so the prefetch window always
    /// covers every visible slot plus a small buffer for smooth scrolling.
    ///
    /// Uses the full `slot_count` (not half) because at list edges
    /// (viewport_offset near 0 or total_items), all visible slots land on
    /// one side of center, requiring radius >= slot_count - 1.
    ///
    /// This is the canonical definition of "what's near the viewport" —
    /// callers should not duplicate this logic.
    ///
    /// A list keeps its own scroll position: the window is what shows there,
    /// and as much again on either side. `total_items` and the indices are
    /// then the view's own rows, as its library holds them: an open parent's
    /// rows stand for the parent.
    pub fn prefetch_indices(&self, total_items: usize) -> Range<usize> {
        if let Some(list) = &self.list {
            let layout = list.viewport.layout();
            let shown = list.viewport.visible_items();
            let buffer = shown.len();
            let first = shown.start.saturating_sub(buffer);
            let end = (shown.end + buffer).min(layout.item_count());
            if first >= end {
                return 0..0;
            }
            let end = (layout.own_row(end - 1) + 1).min(total_items);
            return layout.own_row(first).min(end)..end;
        }
        let radius = (self.slot_count as i32) + Self::MIN_PREFETCH_BUFFER;
        self.indices_to_prefetch(total_items, radius)
    }

    /// [`Self::prefetch_indices`], and the song whose cover the header held at
    /// a list's top shows: the first of an album that can start far above.
    pub fn cover_indices(&self, total_items: usize) -> impl Iterator<Item = usize> + use<> {
        let window = self.prefetch_indices(total_items);
        let held = self
            .list
            .as_ref()
            .and_then(|list| {
                let held = list.viewport.sticky_header()?;
                let layout = list.viewport.layout();
                Some(layout.own_row(layout.groups()[held.group].head_item()))
            })
            .filter(|item| *item < total_items && !window.contains(item));
        held.into_iter().chain(window)
    }

    /// Get indices to prefetch around the current viewport with custom radius.
    ///
    /// Returns indices within [-radius, +radius] of the viewport center,
    /// clamped to valid range (no wrapping).
    ///
    /// # Arguments
    /// * `total_items` - Total number of items in the list
    /// * `radius` - Number of items on each side of center to include
    pub fn indices_to_prefetch(&self, total_items: usize, radius: i32) -> Range<usize> {
        let radius = radius.max(0) as usize;
        let center = self.viewport_offset;
        center.saturating_sub(radius)..(center + radius + 1).min(total_items)
    }
}

impl Default for SlotListView {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_clamped_indexing() {
        let sl = SlotListView::new();
        let center = sl.slot_count / 2;

        // Test with 5 items, offset at 0 (9-slot layout, center=4)
        assert_eq!(sl.get_slot_item_index_with_center(0, 5, center), None); // slot 0 = offset-4 = -4 -> out of range
        assert_eq!(sl.get_slot_item_index_with_center(4, 5, center), Some(0)); // center slot = current offset
        assert_eq!(sl.get_slot_item_index_with_center(8, 5, center), Some(4)); // slot 8 = offset+4 = 4 -> valid
        assert_eq!(sl.get_slot_item_index_with_center(3, 5, center), None); // slot 3 = offset-1 = -1 -> out of range
        assert_eq!(sl.get_slot_item_index_with_center(5, 5, center), Some(1)); // slot 5 = offset+1 = 1 -> valid
    }

    #[test]
    fn test_opacity_gradient() {
        // Test with default 9-slot layout (center at 4)
        assert_eq!(SlotListView::calculate_slot_opacity_with_center(4, 4), 1.0); // center
        assert_eq!(SlotListView::calculate_slot_opacity_with_center(3, 4), 0.8); // one away
        assert_eq!(SlotListView::calculate_slot_opacity_with_center(5, 4), 0.8); // one away
        assert_eq!(SlotListView::calculate_slot_opacity_with_center(0, 4), 0.2); // four away (clamped)
    }

    #[test]
    fn test_opacity_gradient_dynamic_center() {
        // Test with 5-slot layout (center at 2)
        assert_eq!(SlotListView::calculate_slot_opacity_with_center(2, 2), 1.0); // center
        assert_eq!(SlotListView::calculate_slot_opacity_with_center(1, 2), 0.8); // one away
        assert_eq!(SlotListView::calculate_slot_opacity_with_center(3, 2), 0.8); // one away
        assert_eq!(SlotListView::calculate_slot_opacity_with_center(0, 2), 0.6); // two away

        // Test with 3-slot layout (center at 1)
        assert_eq!(SlotListView::calculate_slot_opacity_with_center(1, 1), 1.0); // center
        assert_eq!(SlotListView::calculate_slot_opacity_with_center(0, 1), 0.8); // one away
        assert_eq!(SlotListView::calculate_slot_opacity_with_center(2, 1), 0.8);
        // one away
    }

    #[test]
    fn test_navigation() {
        let mut sl = SlotListView::new();

        sl.move_down(10);
        assert_eq!(sl.viewport_offset, 1);

        sl.move_up(10);
        assert_eq!(sl.viewport_offset, 0);

        sl.move_up(10); // Should clamp at 0 (no wrapping)
        assert_eq!(sl.viewport_offset, 0);

        // Test clamping at the end
        sl.set_offset(9, 10);
        sl.move_down(10); // Should clamp at 9 (last item)
        assert_eq!(sl.viewport_offset, 9);
    }

    #[test]
    fn test_selected_offset_set_and_clear() {
        let mut sl = SlotListView::new();
        assert_eq!(sl.selected_offset, None);

        // set_selected sets selected_offset without touching viewport_offset
        sl.set_offset(5, 20);
        sl.set_selected(8, 20);
        assert_eq!(sl.viewport_offset, 5);
        assert_eq!(sl.selected_offset, Some(8));

        // move_up snaps viewport to selected (8), then decrements → 7
        sl.move_up(20);
        assert_eq!(sl.selected_offset, None);
        assert_eq!(sl.viewport_offset, 7);

        // Re-set and verify move_down snaps then increments → 11
        sl.set_selected(10, 20);
        assert_eq!(sl.selected_offset, Some(10));
        sl.move_down(20);
        assert_eq!(sl.selected_offset, None);
        assert_eq!(sl.viewport_offset, 11);

        // Re-set and verify set_offset clears it
        sl.set_selected(10, 20);
        sl.set_offset(2, 20);
        assert_eq!(sl.selected_offset, None);
        assert_eq!(sl.viewport_offset, 2);
    }

    #[test]
    fn test_effective_center_index() {
        let mut sl = SlotListView::new();

        // Without selected_offset, returns viewport center
        sl.set_offset(5, 20);
        assert_eq!(sl.get_effective_center_index(20), Some(5));

        // With selected_offset, returns it instead
        sl.set_selected(12, 20);
        assert_eq!(sl.get_effective_center_index(20), Some(12));

        // viewport_offset is still 5
        assert_eq!(sl.viewport_center_index(20), Some(5));

        // Out-of-range selected_offset falls back to center
        sl.selected_offset = Some(25); // beyond total_items
        assert_eq!(sl.get_effective_center_index(20), Some(5));
    }

    #[test]
    fn test_pin_selected_walks_cursor_with_viewport_on_scroll() {
        // Find-and-expand setup: viewport positions the target at slot 0,
        // and pin_selected marks the highlight as a top-pin (not a
        // click-to-focus marker). Mouse-wheel scrolls must advance the
        // viewport by 1 row (not snap backward to the pinned index) AND
        // advance `selected_offset` in lockstep so a visible cursor walks
        // through adjacent rows instead of staying frozen on the pin.
        let mut sl = SlotListView::new();
        sl.slot_count = 9;
        let target_idx = 200;
        let total = 1000;
        let center_slot = sl.slot_count / 2;

        sl.set_offset(target_idx + center_slot, total);
        sl.pin_selected(target_idx, total);
        assert_eq!(sl.viewport_offset, 204);
        assert_eq!(sl.selected_offset, Some(200));
        assert!(sl.selected_offset_pinned);

        sl.move_down(total);
        assert_eq!(
            sl.viewport_offset, 205,
            "scroll-down on a pinned selection must advance vp by 1, not snap"
        );
        assert_eq!(
            sl.selected_offset,
            Some(201),
            "pinned cursor should walk forward so the user can see where their selection is"
        );
        assert!(sl.selected_offset_pinned);

        sl.move_up(total);
        assert_eq!(sl.viewport_offset, 204);
        assert_eq!(
            sl.selected_offset,
            Some(200),
            "scroll-up walks the cursor back in lockstep with the viewport"
        );
        assert!(sl.selected_offset_pinned);
    }

    #[test]
    fn test_pin_selected_clamps_at_boundaries() {
        // Top boundary: both viewport and cursor should clamp at 0 instead
        // of underflowing.
        let mut sl = SlotListView::new();
        sl.slot_count = 9;
        let total = 10;
        sl.set_offset(0, total);
        sl.pin_selected(0, total);
        sl.move_up(total);
        assert_eq!(sl.viewport_offset, 0);
        assert_eq!(sl.selected_offset, Some(0));

        // Bottom boundary: both should clamp at total - 1.
        sl.set_offset(total - 1, total);
        sl.pin_selected(total - 1, total);
        sl.move_down(total);
        assert_eq!(sl.viewport_offset, total - 1);
        assert_eq!(sl.selected_offset, Some(total - 1));
    }

    #[test]
    fn test_pin_selected_cleared_by_set_offset_and_set_selected() {
        let mut sl = SlotListView::new();
        sl.pin_selected(5, 20);
        assert!(sl.selected_offset_pinned);

        sl.set_offset(10, 20);
        assert_eq!(sl.selected_offset, None);
        assert!(!sl.selected_offset_pinned);

        sl.pin_selected(5, 20);
        assert!(sl.selected_offset_pinned);
        sl.set_selected(7, 20);
        assert_eq!(sl.selected_offset, Some(7));
        assert!(
            !sl.selected_offset_pinned,
            "set_selected should demote a top-pin to click-to-focus semantics"
        );
    }

    #[test]
    fn test_set_selected_bounds() {
        let mut sl = SlotListView::new();

        // Should not set selected_offset beyond total_items
        sl.set_selected(10, 5);
        assert_eq!(sl.selected_offset, None);

        // Should not set on empty list
        sl.set_selected(0, 0);
        assert_eq!(sl.selected_offset, None);

        // Valid set
        sl.set_selected(4, 5);
        assert_eq!(sl.selected_offset, Some(4));
    }

    #[test]
    fn test_prefetch_covers_all_visible_slots() {
        // For any slot_count, prefetch_indices must cover everything
        // the viewport can show (slot_count/2 in each direction from center).
        // Test mid-list, start-of-list, and end-of-list (the original bug was at edges).
        let total_items = 500;
        for slot_count in [1, 3, 5, 9, 11, 15, 21, 29] {
            for viewport_offset in [0, total_items / 2, total_items - 1] {
                let mut sl = SlotListView::new();
                sl.slot_count = slot_count;
                sl.viewport_offset = viewport_offset;

                let indices: Vec<usize> = sl.prefetch_indices(total_items).collect();
                let half = slot_count / 2;
                // Every slot visible from center must be in the prefetch set
                for offset in 0..=half {
                    let expected = viewport_offset + offset;
                    if expected < total_items {
                        assert!(
                            indices.contains(&expected),
                            "slot_count={slot_count}, vp={viewport_offset}: missing index \
                             {expected} (offset +{offset})"
                        );
                    }
                    if let Some(expected_neg) = viewport_offset.checked_sub(offset) {
                        assert!(
                            indices.contains(&expected_neg),
                            "slot_count={slot_count}, vp={viewport_offset}: missing index \
                             {expected_neg} (offset -{offset})"
                        );
                    }
                }
            }
        }
    }

    // ---------------------------------------------------------------------
    // Characterization tests for the slot->item viewport mapping.
    //
    // These pin TODAY's behavior of `slot_to_item_index` /
    // `slot_to_item_index_for_drop` / the render path before the mapping was
    // centralized on `slot_to_item`. They are the regression net guarding the
    // refactor: the three formerly-duplicated formula copies must stay
    // byte-for-byte equivalent, and the render-vs-drop divergences (`<` vs
    // `<=` top-packing caps, `>=` vs `>` range rejects) must be preserved
    // exactly.
    // ---------------------------------------------------------------------

    /// Inline copy of the pre-refactor render-path effective_center formula
    /// (non-top-packing branch of `build_slot_list_slots`). Used by the
    /// characterization tests to assert the refactor preserves the math.
    fn legacy_effective_center(vp: usize, total_items: usize, slot_count: usize) -> usize {
        let center_slot = slot_count / 2;
        let items_at_and_after = total_items.saturating_sub(vp);
        let end_push = slot_count.saturating_sub(items_at_and_after);
        center_slot.min(vp).max(end_push)
    }

    #[test]
    fn slot_to_item_index_matches_render_path_mid_list() {
        let mut sl = SlotListView::new();
        sl.slot_count = 9;
        sl.viewport_offset = 20;
        let total_items = 100;
        let effective_center = legacy_effective_center(20, total_items, 9);

        for slot in 0..9 {
            assert_eq!(
                sl.slot_to_item_index(slot, total_items),
                sl.get_slot_item_index_with_center(slot, total_items, effective_center),
                "slot {slot}: drag mapper must equal the render path (reject >=, same center)"
            );
        }
    }

    #[test]
    fn slot_to_item_index_for_drop_allows_end_boundary() {
        // Pin the non-top-packing `>=` (render) vs `>` (drop) range divergence.
        // It only becomes observable when a slot maps to exactly total_items;
        // with total_items >= slot_count that requires the viewport to sit one
        // past the last index (end_push pins effective_center at slot_count, so
        // the bottom slot resolves to total_items). Render rejects this as
        // out-of-range for drawing; drop allows it as insert-after-last.
        let mut sl = SlotListView::new();
        sl.slot_count = 9;
        let total_items = 9; // == slot_count, so non-top-packing branch
        sl.viewport_offset = 10; // one past the last index

        // Find the slot that maps to exactly total_items under the drop path.
        let end_slot = (0..9)
            .find(|&slot| sl.slot_to_item_index_for_drop(slot, total_items) == Some(total_items))
            .expect("a slot must map to total_items when vp sits one past the end");

        assert_eq!(
            sl.slot_to_item_index_for_drop(end_slot, total_items),
            Some(total_items),
            "drop path allows target == total_items (insert-after-last)"
        );
        assert_eq!(
            sl.slot_to_item_index(end_slot, total_items),
            None,
            "render path rejects target == total_items (out of range for drawing)"
        );
    }

    #[test]
    fn slot_to_item_top_packing_render_vs_drop_caps() {
        // Fewer items than slots → top-packing (slot N maps to item N).
        let mut sl = SlotListView::new();
        sl.slot_count = 9;
        sl.viewport_offset = 0;
        let total_items = 3;

        for slot in 0..9 {
            let render = sl.slot_to_item_index(slot, total_items);
            let drop = sl.slot_to_item_index_for_drop(slot, total_items);

            if slot < total_items {
                assert_eq!(
                    render,
                    Some(slot),
                    "render: slot {slot} < total maps directly"
                );
            } else {
                assert_eq!(render, None, "render: slot {slot} >= total is empty");
            }

            if slot <= total_items {
                assert_eq!(drop, Some(slot), "drop: slot {slot} <= total maps directly");
            } else {
                assert_eq!(drop, None, "drop: slot {slot} > total is rejected");
            }
        }

        // The boundary slot that distinguishes < from <=.
        assert_eq!(sl.slot_to_item_index(total_items, total_items), None);
        assert_eq!(
            sl.slot_to_item_index_for_drop(total_items, total_items),
            Some(total_items),
            "the == boundary is the render-vs-drop divergence in top-packing mode"
        );
    }

    #[test]
    fn slot_to_item_end_push_clamp_matches_legacy() {
        // Near the end with more items than slots: end_push clamps
        // effective_center. The drag mapper must reproduce the legacy
        // center_slot.min(vp).max(end_push) → get_slot_item_index_with_center
        // result exactly.
        let mut sl = SlotListView::new();
        sl.slot_count = 9;
        sl.viewport_offset = 11;
        let total_items = 12;
        let effective_center = legacy_effective_center(11, total_items, 9);

        for slot in 0..9 {
            assert_eq!(
                sl.slot_to_item_index(slot, total_items),
                sl.get_slot_item_index_with_center(slot, total_items, effective_center),
                "slot {slot}: end_push clamp path must match legacy formula"
            );
        }
    }

    #[test]
    fn effective_center_equals_config_center_slot_invariant() {
        // The standardized center source uses center_slot = slot_count / 2 —
        // exactly the value SlotListConfig stores in `center_slot` by the
        // `center_slot_is_always_middle` invariant. Verify the shared
        // `effective_center` helper equals the inline legacy formula across a
        // range of slot counts / viewport offsets / list lengths.
        for slot_count in [1usize, 3, 5, 9, 11, 29] {
            for total_items in [slot_count, slot_count + 1, slot_count * 3, 500] {
                for vp in [0usize, total_items / 2, total_items.saturating_sub(1)] {
                    let mut sl = SlotListView::new();
                    sl.slot_count = slot_count;
                    sl.viewport_offset = vp;
                    assert_eq!(
                        sl.effective_center(total_items, slot_count, slot_count / 2),
                        legacy_effective_center(vp, total_items, slot_count),
                        "slot_count={slot_count}, total={total_items}, vp={vp}"
                    );
                }
            }
        }
    }
}
