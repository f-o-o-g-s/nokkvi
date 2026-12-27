//! Shared expansion state for slot list views
//!
//! Provides `ExpansionState<C>` for managing inline expansion of parent items
//! into their children, and `SlotListEntry<P, C>` for the unified flattened list entries.
//! Used by Albums (→ Tracks), Artists (→ Albums), Playlists (→ Tracks), Genres (→ Tracks).

use nokkvi_data::utils::noun::Noun;

use crate::widgets::SlotListPageState;

/// Generic slot list entry — either a parent item or an expanded child item.
/// `I` is how a child names its parent: an owned id by default, a borrowed
/// one in the list a view builds per frame ([`FlatRow`]).
#[derive(Debug, Clone)]
pub enum SlotListEntry<P, C, I = String> {
    Parent(P),
    /// Child within an expanded parent (child data, parent_id)
    Child(C, I),
}

/// One row of the list a view renders ([`ExpansionState::build_flattened_list`]):
/// the caller's own parent or the expansion's own child, and the open
/// parent's id, all borrowed.
pub(crate) type FlatRow<'a, P, C> = SlotListEntry<&'a P, &'a C, &'a str>;

/// Generic inline expansion state
///
/// Tracks which parent is expanded, its loaded children, and the slot list offset
/// before expansion (for restoring on collapse).
#[derive(Debug)]
pub struct ExpansionState<C: Clone> {
    /// ID of the currently expanded parent (at most one at a time)
    pub expanded_id: Option<String>,
    /// Child items loaded for the expanded parent
    pub children: crate::state::RevisedRows<C>,
    /// Slot List offset before expansion, for restoring on collapse
    pub parent_offset: usize,
    /// The parent whose children were asked for and have not landed yet:
    /// set when an expand asks for a load, dropped by a collapse, a clear or
    /// the next expand. A load that lands for any other parent is late (the
    /// user closed that row, opened another, or re-sorted the list) and is
    /// dropped by [`Self::takes_children`] instead of re-opening a row the
    /// user left.
    awaiting: Option<String>,
    /// Where [`Self::open_index`] last found the open parent.
    open_at: std::cell::Cell<usize>,
}

impl<C: Clone> Default for ExpansionState<C> {
    fn default() -> Self {
        Self {
            expanded_id: None,
            children: Default::default(),
            parent_offset: 0,
            awaiting: None,
            open_at: Default::default(),
        }
    }
}

impl<C: Clone> ExpansionState<C> {
    /// Whether any item is currently expanded
    pub fn is_expanded(&self) -> bool {
        self.expanded_id.is_some()
    }

    /// Note that `parent_id`'s children are on their way (an expand asked
    /// for them), so their load is taken when it lands.
    pub fn await_children(&mut self, parent_id: &str) {
        self.awaiting = Some(parent_id.to_string());
    }

    /// Whether a children load for `parent_id` still has a row to land in:
    /// the parent the last expand asked for, or the one already open (a
    /// refetch of its rows). Anything else is a late answer.
    pub fn takes_children(&self, parent_id: &str) -> bool {
        self.awaiting.as_deref() == Some(parent_id) || self.is_expanded_parent(parent_id)
    }

    /// Store loaded children for the given parent
    pub fn set_children<P>(
        &mut self,
        parent_id: String,
        children: Vec<C>,
        parents: &[P],
        common: &mut SlotListPageState,
    ) {
        self.expanded_id = Some(parent_id);
        self.awaiting = None;
        self.children = children.into();
        // Clear stale click-to-focus selection state so that
        // `has_multi_selection` returns to false and the center-slot
        // fallback highlight works correctly for expanded child rows.
        common.clear_multi_selection();
        // Recalculate slot list with new flattened count
        let flattened_len = self.flattened_len(parents);
        common.slot_list.set_offset(
            common
                .slot_list
                .viewport_offset
                .min(flattened_len.saturating_sub(1)),
            flattened_len,
        );
    }

    /// [`Self::set_children`] for the rows an expand asked for. A list keeps
    /// its cursor on the row it is on, whatever that row's number is now, and
    /// brings in some of the rows of a parent that opened; the rows of one that
    /// was open already come in without a move.
    pub fn land_children<P>(
        &mut self,
        parent_id: String,
        children: Vec<C>,
        parents: &[P],
        id_fn: impl Fn(&P) -> &str,
        common: &mut SlotListPageState,
    ) {
        let parent = parents.iter().position(|p| id_fn(p) == parent_id);
        let (Some(parent), Some(_)) = (parent, common.slot_list.list()) else {
            self.set_children(parent_id, children, parents, common);
            return;
        };
        let had = self.children_of(&parent_id).len();
        let now = children.len();
        let cursor = common.slot_list.cursor();
        self.set_children(parent_id, children, parents, common);
        common.slot_list.renumber_cursor(if cursor > parent + had {
            cursor - had + now
        } else {
            cursor.min(parent + now)
        });
        if had == 0 {
            common.slot_list.show_opened(parent);
        } else {
            common.slot_list.stay();
        }
    }

    /// The open parent's place in `parents`. Remembered between calls, which
    /// a view makes for every row it draws or acts on: the walk is over ids,
    /// and a library has thousands.
    fn open_index<P>(&self, parents: &[P], id_fn: impl Fn(&P) -> &str) -> Option<usize> {
        let open = self.expanded_id.as_deref()?;
        let known = self.open_at.get();
        if parents.get(known).is_some_and(|p| id_fn(p) == open) {
            return Some(known);
        }
        let found = parents.iter().position(|p| id_fn(p) == open)?;
        self.open_at.set(found);
        Some(found)
    }

    /// The last place in `parents` a reload is to bring back, or
    /// [`Self::close_if_gone`] closes what is there: the open parent's, and
    /// that of one whose children are on their way.
    pub fn last_open<P>(&self, parents: &[P], id_fn: impl Fn(&P) -> &str) -> Option<usize> {
        let awaited = self.awaiting.as_deref();
        let awaited = awaited.and_then(|id| parents.iter().position(|p| id_fn(p) == id));
        self.open_index(parents, id_fn).max(awaited)
    }

    /// Build the flattened list of parents + expanded children.
    ///
    /// Every row is borrowed. A view calls this on each frame (the display's
    /// rate while a song plays), so a copy per row costs more than the rest
    /// of the frame once a few hundred rows are loaded: cloning and dropping
    /// the album rows was 55% of the UI thread in the Albums view.
    pub fn build_flattened_list<'a, P>(
        &'a self,
        parents: &'a [P],
        id_fn: impl Fn(&P) -> &str,
    ) -> Vec<FlatRow<'a, P, C>> {
        let open = self.expanded_id.as_deref();
        let mut entries = Vec::with_capacity(parents.len() + self.children.len());
        for parent in parents {
            entries.push(SlotListEntry::Parent(parent));
            if let Some(open_id) = open.filter(|open_id| id_fn(parent) == *open_id) {
                entries.extend(
                    self.children
                        .iter()
                        .map(|child| SlotListEntry::Child(child, open_id)),
                );
            }
        }
        entries
    }

    /// Get the total flattened length without allocating the full list (O(1))
    pub fn flattened_len<P>(&self, parents: &[P]) -> usize {
        if self.expanded_id.is_some() {
            parents.len() + self.children.len()
        } else {
            parents.len()
        }
    }

    /// Count how many child entries appear before `flat_index` in the flattened list.
    ///
    /// Used by Albums/Playlists `SlotListPageMessage::ActivateCenter` to compute the track index
    /// within the expanded parent without building the full flattened list.
    /// Returns 0 when nothing is expanded.
    pub fn count_children_before<P>(
        &self,
        flat_index: usize,
        parents: &[P],
        id_fn: impl Fn(&P) -> &str,
    ) -> usize {
        self.open_index(parents, id_fn).map_or(0, |open| {
            flat_index.saturating_sub(open + 1).min(self.children.len())
        })
    }

    /// The index in `parents` of the parent row at flattened `flat_index`.
    /// A flattened index also counts the expanded children above the row, so
    /// it only equals the parent's own index above the expansion.
    pub fn parent_index_at<P>(
        &self,
        flat_index: usize,
        parents: &[P],
        id_fn: impl Fn(&P) -> &str,
    ) -> usize {
        flat_index.saturating_sub(self.count_children_before(flat_index, parents, id_fn))
    }

    /// The flattened index of the parent at `index` in `parents`: past the
    /// expanded parent, its children sit in between. The inverse of
    /// [`Self::parent_index_at`] for parent rows.
    pub fn flat_index_of_parent<P>(
        &self,
        index: usize,
        parents: &[P],
        id_fn: impl Fn(&P) -> &str,
    ) -> usize {
        let expanded_above = self
            .open_index(parents, id_fn)
            .is_some_and(|open| open < index);
        if expanded_above {
            index + self.children.len()
        } else {
            index
        }
    }

    /// The index in `parents` of the row at flattened `flat_index`, or of its
    /// parent when the row is an expanded child. Views that load artwork by
    /// parent index resolve the centered row through this.
    pub fn owning_parent_index<P>(
        &self,
        flat_index: usize,
        parents: &[P],
        id_fn: impl Fn(&P) -> &str,
    ) -> Option<usize> {
        match self.get_entry_at(flat_index, parents, &id_fn)? {
            SlotListEntry::Parent(_) => Some(self.parent_index_at(flat_index, parents, &id_fn)),
            SlotListEntry::Child(..) => self.open_index(parents, &id_fn),
        }
    }

    /// Build the dotted-decimal sub-index label for an expanded child row,
    /// e.g. `"236.1"` for the first child of the parent displayed at index 236.
    ///
    /// `parents` is the un-flattened parent slice (artists, albums, …).
    /// `flat_index` is the child's position in the flattened list. Returns
    /// `"<parent_display_index>.<child_position>"` where both indices are
    /// 1-based — matching the parent-row index column produced by
    /// `slot_list_index_column`.
    pub fn child_sub_index_label<P>(
        &self,
        flat_index: usize,
        parents: &[P],
        id_fn: impl Fn(&P) -> &str,
    ) -> String {
        let children_before = self.count_children_before(flat_index, parents, id_fn);
        let parent_flat_idx = flat_index.saturating_sub(children_before).saturating_sub(1);
        let child_position = children_before + 1;
        format!("{}.{}", parent_flat_idx + 1, child_position)
    }

    /// Resolve the entry at the slot list's current center, if any.
    ///
    /// Wraps the three-step lookup (`flattened_len → get_center_item_index →
    /// get_entry_at`) into a single call so handlers don't have to repeat
    /// the dance at every site. Returns `None` when the list is empty or the
    /// center is past the end.
    pub fn resolve_center<'a, P>(
        &'a self,
        parents: &'a [P],
        common: &SlotListPageState,
        id_fn: impl Fn(&P) -> &str,
    ) -> Option<SlotListEntry<&'a P, &'a C>> {
        let total = self.flattened_len(parents);
        let idx = common.get_center_item_index(total)?;
        self.get_entry_at(idx, parents, id_fn)
    }

    /// Get a single entry at a flattened index without building the full list.
    ///
    /// Returns a borrowed `SlotListEntry` reference, avoiding the full Vec allocation
    /// that `build_flattened_list` requires.
    pub fn get_entry_at<'a, P>(
        &'a self,
        idx: usize,
        parents: &'a [P],
        id_fn: impl Fn(&P) -> &str,
    ) -> Option<SlotListEntry<&'a P, &'a C>> {
        let (Some(open), Some(open_id)) = (self.open_index(parents, id_fn), &self.expanded_id)
        else {
            return parents.get(idx).map(SlotListEntry::Parent);
        };
        if idx <= open {
            return parents.get(idx).map(SlotListEntry::Parent);
        }
        match self.children.get(idx - open - 1) {
            Some(child) => Some(SlotListEntry::Child(child, open_id.clone())),
            None => parents
                .get(idx - self.children.len())
                .map(SlotListEntry::Parent),
        }
    }

    /// The rows at flattened `indices`, in the order given; an index past the
    /// end drops out. Batch actions map these to their payload items.
    pub fn rows_at<'a, P>(
        &'a self,
        indices: impl IntoIterator<Item = usize> + 'a,
        parents: &'a [P],
        id_fn: impl Fn(&P) -> &str + 'a,
    ) -> impl Iterator<Item = SlotListEntry<&'a P, &'a C>> + 'a {
        indices
            .into_iter()
            .filter_map(move |i| self.get_entry_at(i, parents, &id_fn))
    }

    /// The 0-based ordinal of the CHILD at flattened `idx` within the
    /// expanded parent's children, or `None` when `idx` is a parent row or
    /// out of range. The playlist remove-by-position path depends on the
    /// ORDINAL, never the song id — a playlist can contain the same song
    /// twice, so an id lookup would be ambiguous.
    pub fn child_ordinal_at<P>(
        &self,
        idx: usize,
        parents: &[P],
        id_fn: impl Fn(&P) -> &str,
    ) -> Option<usize> {
        if !self.is_expanded() {
            return None;
        }
        let mut flat_idx = 0;
        for parent in parents {
            if flat_idx == idx {
                return None; // a parent row
            }
            flat_idx += 1;
            if Some(id_fn(parent)) == self.expanded_id.as_deref() {
                let child_offset = idx.checked_sub(flat_idx)?;
                if child_offset < self.children.len() {
                    return Some(child_offset);
                }
                flat_idx += self.children.len();
            }
        }
        None
    }

    /// Collapse expansion and restore slot list offset to parent position
    pub fn collapse<P>(
        &mut self,
        parents: &[P],
        id_fn: impl Fn(&P) -> &str,
        common: &mut SlotListPageState,
    ) {
        let parent_idx = self.open_index(parents, id_fn);
        if self.expanded_id.is_some() {
            // Ticks are positions, and the rows below move up: they go, as
            // they do when children land ([`Self::set_children`]).
            common.clear_multi_selection();
        }
        self.expanded_id = None;
        self.awaiting = None;
        self.children.clear();
        if let Some(idx) = parent_idx {
            common.handle_set_offset(idx, parents.len());
            common.slot_list.show_closed(idx);
        }
    }

    /// Silently clear expansion state (for sort/search/viewtype changes that reload data)
    pub fn clear(&mut self) {
        self.expanded_id = None;
        self.awaiting = None;
        self.children.clear();
    }

    /// Close the open parent if a reload of `parents` came without it: its
    /// rows would count as rows there are ([`Self::flattened_len`]) with no
    /// parent to stand under, and the cursor could step past the last one. An
    /// expand still waiting for the rows of such a parent ends with it.
    pub fn close_if_gone<P>(
        &mut self,
        parents: &[P],
        id_fn: impl Fn(&P) -> &str,
        common: &mut SlotListPageState,
    ) {
        let gone = |id: &String| !parents.iter().any(|p| id_fn(p) == id);
        self.awaiting.take_if(|id| gone(id));
        if self.expanded_id.as_ref().is_some_and(gone) {
            self.clear();
            common.settle_after_shrink(parents.len());
        }
    }

    /// Check if a given ID is the expanded parent (for styling)
    pub fn is_expanded_parent(&self, id: &str) -> bool {
        self.expanded_id.as_deref() == Some(id)
    }

    /// The loaded children of `parent_id`: empty unless that parent is the
    /// expanded one, so a row never borrows another row's children.
    pub fn children_of(&self, parent_id: &str) -> &[C] {
        if self.is_expanded_parent(parent_id) {
            &self.children
        } else {
            &[]
        }
    }

    // ── Shared update() helpers ─────────────────────────────────────────
    //
    // These methods extract identical match-arm logic that was previously
    // copy-pasted across Albums, Artists, Genres, and Playlists views.

    /// Handle navigate-up for expansion-aware views.
    /// Returns the center item index after navigation (for artwork loading).
    pub fn handle_navigate_up<P>(
        &self,
        parents: &[P],
        common: &mut SlotListPageState,
    ) -> Option<usize> {
        let len = self.flattened_len(parents);
        common.handle_navigate_up(len);
        common.get_center_item_index(len)
    }

    /// Handle navigate-down for expansion-aware views.
    /// Returns the center item index after navigation (for artwork loading).
    pub fn handle_navigate_down<P>(
        &self,
        parents: &[P],
        common: &mut SlotListPageState,
    ) -> Option<usize> {
        let len = self.flattened_len(parents);
        common.handle_navigate_down(len);
        common.get_center_item_index(len)
    }

    /// Handle set-offset for expansion-aware views.
    /// Returns the center item index after setting offset (for artwork loading).
    pub fn handle_set_offset<P>(
        &self,
        offset: usize,
        parents: &[P],
        common: &mut SlotListPageState,
    ) -> Option<usize> {
        let len = self.flattened_len(parents);
        common.handle_set_offset(offset, len);
        common.get_center_item_index(len)
    }

    /// Handle click-to-focus select for expansion-aware views.
    /// Highlights the item without moving the viewport.
    /// Returns the selected item index (for artwork loading).
    pub fn handle_select_offset<P>(
        &self,
        offset: usize,
        modifiers: iced::keyboard::Modifiers,
        parents: &[P],
        common: &mut SlotListPageState,
    ) -> Option<usize> {
        let len = self.flattened_len(parents);
        common.handle_slot_click(offset, len, modifiers);
        common.get_center_item_index(len)
    }

    /// Handle the ExpandCenter toggle pattern (Shift+Enter).
    ///
    /// Encapsulates the ~30-line toggle logic previously duplicated across
    /// Albums, Artists, Genres, and Playlists views.
    ///
    /// Returns `Some(parent_id)` if a new expansion should be requested from root.
    /// Returns `None` if the toggle was fully handled (collapsed or toggled off).
    pub fn handle_expand_center<P: Clone>(
        &mut self,
        parents: &[P],
        id_fn: impl Fn(&P) -> &str,
        common: &mut SlotListPageState,
    ) -> Option<String> {
        let total = self.flattened_len(parents);
        let center_idx = common.get_center_item_index(total)?;
        let entry = self.get_entry_at(center_idx, parents, &id_fn)?;

        if self.is_expanded() {
            // Center is on a child — collapse
            if matches!(&entry, SlotListEntry::Child(..)) {
                self.collapse(parents, &id_fn, common);
                return None;
            }
            // Center is on a parent
            if let SlotListEntry::Parent(parent) = &entry {
                let pid = id_fn(parent).to_string();
                if self.is_expanded_parent(&pid) {
                    // Same parent — toggle off (collapse)
                    self.collapse(parents, &id_fn, common);
                    return None;
                }
                // Different parent — collapse current, start new expansion
                self.collapse(parents, &id_fn, common);
                if let Some(orig_idx) = parents.iter().position(|p| id_fn(p) == pid) {
                    self.parent_offset = common.slot_list.viewport_offset;
                    common.handle_set_offset(orig_idx, parents.len());
                    common.slot_list.hold_row(center_idx, orig_idx);
                    self.await_children(&pid);
                    return Some(pid);
                }
                return None;
            }
        }
        // Not expanded — expand the centered parent
        let parent = parents.get(center_idx)?;
        self.parent_offset = common.slot_list.viewport_offset;
        common.slot_list.show_item(center_idx);
        let pid = id_fn(parent).to_string();
        self.await_children(&pid);
        Some(pid)
    }

    // ── Sort/search convenience methods ─────────────────────────────────
    //
    // These combine clear() + SlotListPageState delegation, replacing 5-line
    // match arms with 3-line calls in each view.

    /// Handle sort mode change: clear expansion and delegate to common.
    /// Returns `Some(new_mode)` if the mode actually changed.
    pub fn handle_sort_mode_selected(
        &mut self,
        sort_mode: crate::widgets::view_header::SortMode,
        common: &mut SlotListPageState,
    ) -> Option<crate::widgets::view_header::SortMode> {
        self.clear();
        use crate::widgets::SlotListPageAction;
        match common.handle_sort_mode_selected(sort_mode) {
            SlotListPageAction::SortModeChanged(vt) => Some(vt),
            _ => None,
        }
    }

    /// Handle sort order toggle: clear expansion and delegate to common.
    /// Returns `Some(ascending)` if order changed.
    pub fn handle_toggle_sort_order(&mut self, common: &mut SlotListPageState) -> Option<bool> {
        self.clear();
        use crate::widgets::SlotListPageAction;
        match common.handle_toggle_sort_order() {
            SlotListPageAction::SortOrderChanged(asc) => Some(asc),
            _ => None,
        }
    }

    /// Handle search query change: clear expansion and delegate to common.
    /// Returns `Some(query)` if search changed.
    pub fn handle_search_query_changed(
        &mut self,
        query: String,
        total_items: usize,
        common: &mut SlotListPageState,
    ) -> Option<String> {
        self.clear();
        use crate::widgets::SlotListPageAction;
        match common.handle_search_query_changed(query, total_items) {
            SlotListPageAction::SearchChanged(q) => Some(q),
            _ => None,
        }
    }
}

// ── Batch payload builder ───────────────────────────────────────────────────

use nokkvi_data::types::batch::{BatchItem, BatchPayload};

/// Build a `BatchPayload` from an iterator of indices and a mapper closure.
///
/// This is the universal batch fold pattern extracted from all 5 view files.
/// Each view provides a closure that maps a flat index to an `Option<BatchItem>`
/// (resolving through its expansion state to determine the correct item type).
///
/// Returns an empty payload if no indices map successfully.
pub(crate) fn build_batch_payload(
    indices: impl IntoIterator<Item = usize>,
    mut mapper: impl FnMut(usize) -> Option<BatchItem>,
) -> BatchPayload {
    indices
        .into_iter()
        .filter_map(&mut mapper)
        .fold(BatchPayload::new(), |p, item| p.with_item(item))
}

// ── Shared child row renderers ──────────────────────────────────────────────

use iced::{
    Alignment, Element, Length, Widget as _,
    widget::{container, row, text},
};
use nokkvi_data::utils::formatters;

use crate::widgets::{
    SlotListPageMessage,
    slot_list::{
        FavoriteIconKind, SLOT_LIST_SLOT_PADDING, SlotListRowContext, child_slot_button,
        slot_list_favorite_icon, slot_list_labeled_index_column, slot_list_metadata_column,
        slot_list_text,
    },
};

/// Slight leading indent placed before an expanded child's sub-index column,
/// so children read as visually subordinate to the parent row above them.
/// Each additional nesting level adds another 30px step (defensive — no
/// callsite passes `depth > 1` today).
fn child_leading_indent(depth: u8) -> f32 {
    const BASE_INDENT: f32 = 15.0;
    if depth <= 1 {
        BASE_INDENT
    } else {
        BASE_INDENT + 30.0 * (depth as f32 - 1.0)
    }
}

/// The per-tree switches and click messages for [`render_child_track_row`].
/// Named fields, so the two same-typed click messages can't trade places.
pub(crate) struct ChildTrackRowOptions<M> {
    pub(crate) stable_viewport: bool,
    /// Tree depth, for the leading indent and slot style.
    pub(crate) depth: u8,
    pub(crate) on_star_click: Option<M>,
    pub(crate) on_artist_click: Option<M>,
}

/// Render a child **track** row (used by Albums → Tracks and Playlists → Tracks).
///
/// Layout: `[indent] [track#] [title 60%] [artist 20%] [duration 12%] [star 5%]`
///
/// `wrap` lifts a `SlotListPageMessage` into the caller's outer message type
/// (typically `AlbumsMessage::SlotList` / `PlaylistsMessage::SlotList`).
/// The 4-arm modifier-aware click ladder lives in
/// [`crate::widgets::slot_list::primary_slot_click_message`] — this renderer
/// composes through it via [`child_slot_button`].
pub(crate) fn render_child_track_row<'a, M: Clone + 'a + 'static>(
    song: &nokkvi_data::backend::songs::SongUIViewData,
    ctx: &SlotListRowContext,
    sub_index_label: &str,
    wrap: impl Fn(SlotListPageMessage) -> M,
    opts: ChildTrackRowOptions<M>,
) -> Element<'a, M> {
    let ChildTrackRowOptions {
        stable_viewport,
        depth,
        on_star_click,
        on_artist_click,
    } = opts;
    // Visual hierarchy comes from the per-depth `bg0/bg1/bg2` ramp inside
    // `for_slot`'s unfocused branch — not from forcing the now-playing branch.
    let style = ctx.slot_style(false, false, depth);

    let title_size = ctx.metrics.title_size;
    let meta_size = ctx.metrics.metadata_size;
    let star_size = ctx.metrics.star_size_child;

    let track_num = song
        .track
        .map_or_else(|| "-".to_string(), |t| t.to_string());
    let duration_str = formatters::format_time(song.duration);

    let leading_indent = child_leading_indent(depth);

    let content = row![
        container(text("")).width(Length::Fixed(leading_indent)),
        slot_list_labeled_index_column(sub_index_label.to_string(), meta_size, style, ctx.opacity),
        container(slot_list_text(track_num, meta_size, style.subtext_color))
            .width(Length::Fixed(30.0))
            .height(Length::Fill)
            .align_y(Alignment::Center),
        container(crate::widgets::slot_list::slot_list_text_column(
            crate::widgets::slot_list::SlotTextColumn {
                title: song.title.clone(),
                title_on_press: None, // track title doesn't navigate
                title_size,
                subtitle: song.artist.clone(),
                subtitle_on_press: on_artist_click,
                // Standard subtitle size — the artist line is a subtitle like on
                // every parent row, not metadata (which sizes the track#/duration).
                subtitle_size: ctx.metrics.subtitle_size,
                is_bold: true,
            },
            style,
            80, // combined width 60+20
        ),)
        .width(Length::FillPortion(80))
        .height(Length::Fill)
        .clip(true)
        .align_y(Alignment::Center),
        container(slot_list_text(duration_str, meta_size, style.subtext_color))
            .width(Length::FillPortion(12))
            .height(Length::Fill)
            .align_y(Alignment::Center),
        container(slot_list_favorite_icon::<M>(
            song.is_starred,
            style,
            star_size,
            FavoriteIconKind::Heart,
            on_star_click,
        ))
        .width(Length::FillPortion(5))
        .padding(iced::Padding {
            left: 4.0,
            right: 4.0,
            ..Default::default()
        })
        .align_x(Alignment::Center)
        .align_y(Alignment::Center),
    ]
    .spacing(4.0)
    .padding(iced::Padding {
        left: SLOT_LIST_SLOT_PADDING,
        right: 4.0,
        top: 2.0,
        bottom: 2.0,
    })
    .align_y(Alignment::Center)
    .height(Length::Fill);

    child_slot_button(content, ctx, style, stable_viewport, wrap)
}

/// The per-tree switches and click messages for [`render_child_album_row`].
/// Named fields, so the three flags and the four same-typed click messages
/// can't trade places at a call site.
pub(crate) struct ChildAlbumRowOptions<M> {
    /// Prepend a thumbnail column (the view's thumbnail column toggle).
    pub(crate) show_artwork: bool,
    /// Add an artist column: Genres groups albums from different artists;
    /// under Artists the parent row already names the artist.
    pub(crate) show_artist: bool,
    pub(crate) stable_viewport: bool,
    /// Tree depth, for the leading indent and slot style.
    pub(crate) depth: u8,
    pub(crate) on_star_click: Option<M>,
    pub(crate) on_song_count_click: Option<M>,
    pub(crate) on_album_click: Option<M>,
    /// Only used when `show_artist` is set.
    pub(crate) on_artist_click: Option<M>,
    /// Small tags after the album name (Artists: what the section header
    /// doesn't say). Empty for a plain row.
    pub(crate) title_tags: Vec<crate::widgets::slot_list::TitleTag>,
}

/// Render a child **album** row (used by Artists → Albums and Genres → Albums).
///
/// When `opts.show_artist` is true (Genres view), includes an artist column.
/// When `opts.show_artwork` is true, prepends a thumbnail column sourced from
/// `artwork_handle` (typically `view_data.album_art.get(&album.id)`).
/// Layout: `[indent] [artwork?] [album name] [artist?] [year 12%] [songs 15%] [duration 12%] [star 5%]`
///
/// `wrap` lifts a `SlotListPageMessage` into the caller's outer message type
/// (typically `ArtistsMessage::SlotList` / `GenresMessage::SlotList`). The
/// 4-arm modifier-aware click ladder lives in
/// [`crate::widgets::slot_list::primary_slot_click_message`] — this renderer
/// composes through it via [`child_slot_button`].
pub(crate) fn render_child_album_row<'a, M: Clone + 'a + 'static>(
    album: &nokkvi_data::backend::albums::AlbumUIViewData,
    ctx: &SlotListRowContext,
    sub_index_label: &str,
    artwork_handle: Option<&'a iced::widget::image::Handle>,
    wrap: impl Fn(SlotListPageMessage) -> M,
    opts: ChildAlbumRowOptions<M>,
) -> Element<'a, M> {
    let ChildAlbumRowOptions {
        show_artwork,
        show_artist,
        stable_viewport,
        depth,
        on_star_click,
        on_song_count_click,
        on_album_click,
        on_artist_click,
        title_tags,
    } = opts;
    let style = ctx.slot_style(false, false, depth);

    let title_size = ctx.metrics.title_size;
    let meta_size = ctx.metrics.metadata_size;
    let star_size = ctx.metrics.star_size_child;
    let artwork_size = ctx.metrics.artwork_size;

    let year_str = album
        .year
        .map_or_else(|| "-".to_string(), |y| y.to_string());
    let songs_str = Noun::SONG.count(album.song_count);
    let duration_str = album
        .duration
        .map_or_else(|| "-".to_string(), |d| formatters::format_time(d as u32));

    // Adjust album name width when artist column is shown
    let name_portion = if show_artist { 30 } else { 50 };

    let leading_indent = child_leading_indent(depth);

    let mut content = iced::widget::Row::<Element<'_, _>>::new()
        .push(
            container(text(""))
                .width(Length::Fixed(leading_indent))
                .boxed(),
        )
        .push(slot_list_labeled_index_column(
            sub_index_label.to_string(),
            meta_size,
            style,
            ctx.opacity,
        ));

    if show_artwork {
        use crate::widgets::slot_list::slot_list_artwork_column_filled;
        content = content.push(slot_list_artwork_column_filled(
            artwork_handle,
            artwork_size,
            ctx.is_center,
            false,
            ctx.opacity,
            album.image.loading_fill(),
        ));
    }

    content = content.push(
        container(crate::widgets::slot_list::slot_list_text_column_tagged(
            crate::widgets::slot_list::SlotTextColumn {
                title: album.name.clone(),
                title_on_press: on_album_click,
                title_size,
                subtitle: if show_artist {
                    album.artist.clone()
                } else {
                    String::new()
                },
                subtitle_on_press: if show_artist { on_artist_click } else { None },
                // Standard subtitle size — the artist line is a subtitle like on
                // every parent row, not metadata (which sizes the year/duration).
                subtitle_size: ctx.metrics.subtitle_size,
                is_bold: true,
            },
            title_tags,
            style,
            name_portion + if show_artist { 20 } else { 0 },
        ))
        .width(Length::FillPortion(
            name_portion + if show_artist { 20 } else { 0 },
        ))
        .height(Length::Fill)
        .clip(true)
        .align_y(Alignment::Center)
        .boxed(),
    );

    let content = content
        .push(
            container(slot_list_text(year_str, meta_size, style.subtext_color))
                .width(Length::FillPortion(12))
                .height(Length::Fill)
                .align_y(Alignment::Center)
                .boxed(),
        )
        .push(slot_list_metadata_column(
            songs_str,
            on_song_count_click,
            meta_size,
            style,
            15,
        ))
        .push(
            container(slot_list_text(duration_str, meta_size, style.subtext_color))
                .width(Length::FillPortion(12))
                .height(Length::Fill)
                .align_y(Alignment::Center)
                .boxed(),
        )
        .push(
            container(slot_list_favorite_icon::<M>(
                album.is_starred,
                style,
                star_size,
                FavoriteIconKind::Heart,
                on_star_click,
            ))
            .width(Length::FillPortion(5))
            .padding(iced::Padding {
                left: 4.0,
                right: 4.0,
                ..Default::default()
            })
            .align_x(Alignment::Center)
            .align_y(Alignment::Center)
            .boxed(),
        )
        .spacing(4.0)
        .padding(iced::Padding {
            left: SLOT_LIST_SLOT_PADDING,
            right: 4.0,
            top: 4.0,
            bottom: 4.0,
        })
        .align_y(Alignment::Center)
        .height(Length::Fill);

    child_slot_button(content, ctx, style, stable_viewport, wrap)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, Clone, PartialEq)]
    struct TestParent {
        id: String,
        name: String,
    }
    #[derive(Debug, Clone, PartialEq)]
    struct TestChild {
        id: String,
        title: String,
    }

    fn parents() -> Vec<TestParent> {
        vec![
            TestParent {
                id: "a".into(),
                name: "Alpha".into(),
            },
            TestParent {
                id: "b".into(),
                name: "Beta".into(),
            },
            TestParent {
                id: "c".into(),
                name: "Gamma".into(),
            },
        ]
    }

    fn children() -> Vec<TestChild> {
        vec![
            TestChild {
                id: "c1".into(),
                title: "Track 1".into(),
            },
            TestChild {
                id: "c2".into(),
                title: "Track 2".into(),
            },
        ]
    }

    fn id_fn(p: &TestParent) -> &str {
        &p.id
    }

    #[test]
    fn default_not_expanded() {
        let state: ExpansionState<TestChild> = ExpansionState::default();
        assert!(!state.is_expanded());
        assert_eq!(state.expanded_id, None);
        assert!(state.children.is_empty());
    }

    #[test]
    fn flattened_len_no_expansion() {
        let state: ExpansionState<TestChild> = ExpansionState::default();
        assert_eq!(state.flattened_len(&parents()), 3);
    }

    #[test]
    fn flattened_len_with_expansion() {
        let mut state: ExpansionState<TestChild> = ExpansionState::default();
        let p = parents();
        let mut common = SlotListPageState::default();
        state.set_children("b".into(), children(), &p, &mut common);
        assert_eq!(state.flattened_len(&p), 5);
    }

    #[test]
    fn build_flattened_list_no_expansion() {
        let state: ExpansionState<TestChild> = ExpansionState::default();
        let p = parents();
        let flat = state.build_flattened_list(&p, id_fn);
        assert_eq!(flat.len(), 3);
        for entry in &flat {
            assert!(matches!(entry, SlotListEntry::Parent(_)));
        }
    }

    #[test]
    fn build_flattened_list_children_after_expanded_parent() {
        let mut state: ExpansionState<TestChild> = ExpansionState::default();
        let p = parents();
        let mut common = SlotListPageState::default();
        state.set_children("b".into(), children(), &p, &mut common);
        let flat = state.build_flattened_list(&p, id_fn);
        assert_eq!(flat.len(), 5);
        assert!(matches!(&flat[0], SlotListEntry::Parent(p) if p.id == "a"));
        assert!(matches!(&flat[1], SlotListEntry::Parent(p) if p.id == "b"));
        assert!(matches!(&flat[2], SlotListEntry::Child(c, pid) if c.id == "c1" && *pid == "b"));
        assert!(matches!(&flat[3], SlotListEntry::Child(c, pid) if c.id == "c2" && *pid == "b"));
        assert!(matches!(&flat[4], SlotListEntry::Parent(p) if p.id == "c"));
    }

    /// A view rebuilds this list on every frame, so it borrows its rows: an
    /// entry is the caller's own parent or child, never a copy of it.
    #[test]
    fn build_flattened_list_borrows_its_rows() {
        use std::borrow::Borrow;

        let mut state: ExpansionState<TestChild> = ExpansionState::default();
        let p = parents();
        let mut common = SlotListPageState::default();
        state.set_children("b".into(), children(), &p, &mut common);
        let flat = state.build_flattened_list(&p, id_fn);

        let SlotListEntry::Parent(first) = &flat[0] else {
            panic!("row 0 is a parent");
        };
        assert!(
            std::ptr::eq(<_ as Borrow<TestParent>>::borrow(first), &p[0]),
            "a parent row is the caller's parent"
        );
        let SlotListEntry::Child(child, parent_id) = &flat[2] else {
            panic!("row 2 is the open parent's first child");
        };
        assert!(
            std::ptr::eq(<_ as Borrow<TestChild>>::borrow(child), &state.children[0]),
            "a child row is the expansion's child"
        );
        let open = state.expanded_id.as_deref().unwrap();
        assert!(
            std::ptr::eq(parent_id.as_ptr(), open.as_ptr()),
            "a child row names its parent by the expansion's own id"
        );
    }

    #[test]
    fn get_entry_at_no_expansion() {
        let state: ExpansionState<TestChild> = ExpansionState::default();
        let p = parents();
        assert!(
            matches!(state.get_entry_at(1, &p, id_fn), Some(SlotListEntry::Parent(p)) if p.id == "b")
        );
        assert!(state.get_entry_at(5, &p, id_fn).is_none());
    }

    /// `child_ordinal_at` yields the 0-based ordinal for CHILD rows only —
    /// parent rows and out-of-range indices resolve to `None`. The playlist
    /// remove-by-position path depends on this (ordinal, never song id).
    #[test]
    fn child_ordinal_at_resolves_children_only() {
        let mut state: ExpansionState<TestChild> = ExpansionState::default();
        let p = parents();
        let mut common = SlotListPageState::default();
        state.set_children("b".into(), children(), &p, &mut common);
        // Flattened: [a, b, c1, c2, c]
        assert_eq!(state.child_ordinal_at(0, &p, id_fn), None, "parent a");
        assert_eq!(state.child_ordinal_at(1, &p, id_fn), None, "parent b");
        assert_eq!(state.child_ordinal_at(2, &p, id_fn), Some(0), "first child");
        assert_eq!(
            state.child_ordinal_at(3, &p, id_fn),
            Some(1),
            "second child"
        );
        assert_eq!(state.child_ordinal_at(4, &p, id_fn), None, "parent c");
        assert_eq!(state.child_ordinal_at(9, &p, id_fn), None, "out of range");

        let collapsed: ExpansionState<TestChild> = ExpansionState::default();
        assert_eq!(
            collapsed.child_ordinal_at(1, &p, id_fn),
            None,
            "no expansion → no child ordinals"
        );
    }

    #[test]
    fn get_entry_at_with_expansion() {
        let mut state: ExpansionState<TestChild> = ExpansionState::default();
        let p = parents();
        let mut common = SlotListPageState::default();
        state.set_children("a".into(), children(), &p, &mut common);
        // Flattened: [Parent(a), Child(c1), Child(c2), Parent(b), Parent(c)]
        assert!(
            matches!(state.get_entry_at(0, &p, id_fn), Some(SlotListEntry::Parent(p)) if p.id == "a")
        );
        assert!(
            matches!(state.get_entry_at(1, &p, id_fn), Some(SlotListEntry::Child(c, _)) if c.id == "c1")
        );
        assert!(
            matches!(state.get_entry_at(2, &p, id_fn), Some(SlotListEntry::Child(c, _)) if c.id == "c2")
        );
        assert!(
            matches!(state.get_entry_at(3, &p, id_fn), Some(SlotListEntry::Parent(p)) if p.id == "b")
        );
        assert!(
            matches!(state.get_entry_at(4, &p, id_fn), Some(SlotListEntry::Parent(p)) if p.id == "c")
        );
        assert!(state.get_entry_at(5, &p, id_fn).is_none());
    }

    #[test]
    fn rows_at_keeps_the_given_order_and_drops_out_of_range_indices() {
        let mut state: ExpansionState<TestChild> = ExpansionState::default();
        let p = parents();
        let mut common = SlotListPageState::default();
        state.set_children("a".into(), children(), &p, &mut common);
        // Flattened: [Parent(a), Child(c1), Child(c2), Parent(b), Parent(c)]
        let ids: Vec<&str> = state
            .rows_at([3, 9, 2, 0], &p, id_fn)
            .map(|row| match row {
                SlotListEntry::Parent(parent) => parent.id.as_str(),
                SlotListEntry::Child(child, _) => child.id.as_str(),
            })
            .collect();
        assert_eq!(ids, ["b", "c2", "a"]);
    }

    #[test]
    fn parent_index_at_skips_the_expanded_children_above() {
        let mut state: ExpansionState<TestChild> = ExpansionState::default();
        let p = parents();
        let mut common = SlotListPageState::default();
        state.set_children("a".into(), children(), &p, &mut common);
        // Flattened: [Parent(a), Child(c1), Child(c2), Parent(b), Parent(c)]
        assert_eq!(
            state.parent_index_at(0, &p, id_fn),
            0,
            "the expanded parent"
        );
        assert_eq!(
            state.parent_index_at(3, &p, id_fn),
            1,
            "b, below two children"
        );
        assert_eq!(state.parent_index_at(4, &p, id_fn), 2, "c");

        let collapsed: ExpansionState<TestChild> = ExpansionState::default();
        assert_eq!(collapsed.parent_index_at(2, &p, id_fn), 2, "no expansion");
    }

    #[test]
    fn owning_parent_index_maps_children_to_their_parent() {
        let mut state: ExpansionState<TestChild> = ExpansionState::default();
        let p = parents();
        let mut common = SlotListPageState::default();
        state.set_children("b".into(), children(), &p, &mut common);
        // Flattened: [Parent(a), Parent(b), Child(c1), Child(c2), Parent(c)]
        let owners: Vec<_> = (0..6)
            .map(|i| state.owning_parent_index(i, &p, id_fn))
            .collect();
        assert_eq!(owners, [Some(0), Some(1), Some(1), Some(1), Some(2), None]);
    }

    #[test]
    fn get_entry_at_matches_build_flattened() {
        let mut state: ExpansionState<TestChild> = ExpansionState::default();
        let p = parents();
        let mut common = SlotListPageState::default();
        state.set_children("b".into(), children(), &p, &mut common);
        let flat = state.build_flattened_list(&p, id_fn);
        for (i, expected) in flat.iter().enumerate() {
            let entry = state.get_entry_at(i, &p, id_fn).unwrap();
            match (expected, &entry) {
                (SlotListEntry::Parent(exp), SlotListEntry::Parent(got)) => {
                    assert_eq!(exp.id, got.id, "Parent mismatch at index {i}");
                }
                (SlotListEntry::Child(exp_c, exp_pid), SlotListEntry::Child(got_c, got_pid)) => {
                    assert_eq!(exp_c.id, got_c.id, "Child mismatch at index {i}");
                    assert_eq!(exp_pid, got_pid, "Parent ID mismatch at index {i}");
                }
                _ => panic!("Entry type mismatch at index {i}"),
            }
        }
    }

    #[test]
    fn is_expanded_parent_checks() {
        let mut state: ExpansionState<TestChild> = ExpansionState::default();
        let p = parents();
        let mut common = SlotListPageState::default();
        state.set_children("b".into(), children(), &p, &mut common);
        assert!(state.is_expanded_parent("b"));
        assert!(!state.is_expanded_parent("a"));
        assert!(!state.is_expanded_parent("c"));
    }

    #[test]
    fn children_of_answers_only_for_the_expanded_parent() {
        let mut state: ExpansionState<TestChild> = ExpansionState::default();
        let p = parents();
        let mut common = SlotListPageState::default();
        assert!(state.children_of("b").is_empty(), "nothing expanded yet");

        state.set_children("b".into(), children(), &p, &mut common);
        assert_eq!(state.children_of("b").len(), children().len());
        assert!(
            state.children_of("a").is_empty(),
            "a collapsed row must not see the expanded row's children"
        );
    }

    #[test]
    fn clear_resets_state() {
        let mut state: ExpansionState<TestChild> = ExpansionState::default();
        let p = parents();
        let mut common = SlotListPageState::default();
        state.set_children("b".into(), children(), &p, &mut common);
        assert!(state.is_expanded());
        state.clear();
        assert!(!state.is_expanded());
        assert!(state.children.is_empty());
        assert_eq!(state.flattened_len(&p), 3);
    }

    #[test]
    fn collapse_clears_expansion() {
        let mut state: ExpansionState<TestChild> = ExpansionState::default();
        let p = parents();
        let mut common = SlotListPageState::default();
        state.set_children("b".into(), children(), &p, &mut common);
        assert!(state.is_expanded());
        state.collapse(&p, id_fn, &mut common);
        assert!(!state.is_expanded());
        assert!(state.children.is_empty());
    }

    #[test]
    fn expand_last_parent() {
        let mut state: ExpansionState<TestChild> = ExpansionState::default();
        let p = parents();
        let mut common = SlotListPageState::default();
        state.set_children("c".into(), children(), &p, &mut common);
        assert_eq!(state.flattened_len(&p), 5);
        assert!(
            matches!(state.get_entry_at(3, &p, id_fn), Some(SlotListEntry::Child(c, _)) if c.id == "c1")
        );
        assert!(
            matches!(state.get_entry_at(4, &p, id_fn), Some(SlotListEntry::Child(c, _)) if c.id == "c2")
        );
    }

    #[test]
    fn empty_children_expansion() {
        let mut state: ExpansionState<TestChild> = ExpansionState::default();
        let p = parents();
        let mut common = SlotListPageState::default();
        state.set_children("a".into(), vec![], &p, &mut common);
        assert!(state.is_expanded());
        assert_eq!(state.flattened_len(&p), 3);
    }

    // ── Tests for count_children_before ──────────────────────────────────

    #[test]
    fn count_children_before_no_expansion() {
        let state: ExpansionState<TestChild> = ExpansionState::default();
        let p = parents();
        assert_eq!(state.count_children_before(0, &p, id_fn), 0);
        assert_eq!(state.count_children_before(2, &p, id_fn), 0);
    }

    #[test]
    fn count_children_before_expanded_middle() {
        // Expand "b" → flattened: [a=0, b=1, c1=2, c2=3, c=4]
        let mut state: ExpansionState<TestChild> = ExpansionState::default();
        let p = parents();
        let mut common = SlotListPageState::default();
        state.set_children("b".into(), children(), &p, &mut common);

        // Before parent "a" (idx 0) → 0 children before
        assert_eq!(state.count_children_before(0, &p, id_fn), 0);
        // Before parent "b" (idx 1) → 0 children before
        assert_eq!(state.count_children_before(1, &p, id_fn), 0);
        // At first child c1 (idx 2) → 0 children before it (it IS the first)
        assert_eq!(state.count_children_before(2, &p, id_fn), 0);
        // At second child c2 (idx 3) → 1 child before
        assert_eq!(state.count_children_before(3, &p, id_fn), 1);
        // At parent "c" (idx 4) → 2 children before
        assert_eq!(state.count_children_before(4, &p, id_fn), 2);
    }

    #[test]
    fn count_children_before_expanded_first() {
        // Expand "a" → flattened: [a=0, c1=1, c2=2, b=3, c=4]
        let mut state: ExpansionState<TestChild> = ExpansionState::default();
        let p = parents();
        let mut common = SlotListPageState::default();
        state.set_children("a".into(), children(), &p, &mut common);

        assert_eq!(state.count_children_before(0, &p, id_fn), 0);
        assert_eq!(state.count_children_before(1, &p, id_fn), 0);
        assert_eq!(state.count_children_before(2, &p, id_fn), 1);
        assert_eq!(state.count_children_before(3, &p, id_fn), 2);
    }

    #[test]
    fn count_children_before_expanded_last() {
        // Expand "c" → flattened: [a=0, b=1, c=2, c1=3, c2=4]
        let mut state: ExpansionState<TestChild> = ExpansionState::default();
        let p = parents();
        let mut common = SlotListPageState::default();
        state.set_children("c".into(), children(), &p, &mut common);

        assert_eq!(state.count_children_before(0, &p, id_fn), 0);
        assert_eq!(state.count_children_before(2, &p, id_fn), 0);
        assert_eq!(state.count_children_before(3, &p, id_fn), 0);
        assert_eq!(state.count_children_before(4, &p, id_fn), 1);
    }

    // ── Tests for shared update() helpers ────────────────────────────────

    #[test]
    fn handle_navigate_down_returns_center_index() {
        let state: ExpansionState<TestChild> = ExpansionState::default();
        let p = parents();
        let mut common = SlotListPageState::default();
        // Initial offset is 0, center should be 0
        let result = state.handle_navigate_down(&p, &mut common);
        assert!(result.is_some());
    }

    #[test]
    fn handle_navigate_up_returns_center_index() {
        let state: ExpansionState<TestChild> = ExpansionState::default();
        let p = parents();
        let mut common = SlotListPageState::default();
        // Navigate down first, then back up
        state.handle_navigate_down(&p, &mut common);
        let result = state.handle_navigate_up(&p, &mut common);
        assert!(result.is_some());
    }

    #[test]
    fn handle_expand_center_from_unexpanded() {
        let mut state: ExpansionState<TestChild> = ExpansionState::default();
        let p = parents();
        let mut common = SlotListPageState::default();
        // Set slot list offset so center is on parent "a" (index 0)
        common.slot_list.set_offset(0, p.len());
        let result = state.handle_expand_center(&p, id_fn, &mut common);
        assert_eq!(result, Some("a".to_string()));
    }

    #[test]
    fn handle_expand_center_toggle_off_same_parent() {
        let mut state: ExpansionState<TestChild> = ExpansionState::default();
        let p = parents();
        let mut common = SlotListPageState::default();
        common.slot_list.set_offset(1, p.len());
        // Expand parent "b"
        state.set_children("b".into(), children(), &p, &mut common);
        // Center on parent "b" and toggle — should collapse
        common.slot_list.set_offset(1, state.flattened_len(&p));
        let result = state.handle_expand_center(&p, id_fn, &mut common);
        assert_eq!(result, None);
        assert!(!state.is_expanded());
    }

    #[test]
    fn handle_expand_center_on_child_collapses() {
        let mut state: ExpansionState<TestChild> = ExpansionState::default();
        let p = parents();
        let mut common = SlotListPageState::default();
        // Expand parent "a" with children
        state.set_children("a".into(), children(), &p, &mut common);
        // Center on child (index 1 should be first child of "a")
        let flat_len = state.flattened_len(&p);
        common.slot_list.set_offset(1, flat_len);
        let result = state.handle_expand_center(&p, id_fn, &mut common);
        assert_eq!(result, None);
        assert!(!state.is_expanded());
    }

    #[test]
    fn handle_expand_center_switch_parent() {
        let mut state: ExpansionState<TestChild> = ExpansionState::default();
        let p = parents();
        let mut common = SlotListPageState::default();
        // Expand parent "a"
        state.set_children("a".into(), children(), &p, &mut common);
        // Center on parent "c" (flattened index: a=0, c1=1, c2=2, b=3, c=4)
        let flat_len = state.flattened_len(&p); // 5
        common.slot_list.set_offset(4, flat_len);
        let result = state.handle_expand_center(&p, id_fn, &mut common);
        // Should collapse "a" and request expansion of "c"
        assert_eq!(result, Some("c".to_string()));
        assert!(!state.is_expanded()); // old one collapsed
    }

    // ══════════════════════════════════════════════════════════════════════
    //  build_batch_payload
    // ══════════════════════════════════════════════════════════════════════

    #[test]
    fn build_batch_empty_indices() {
        let payload = super::build_batch_payload(vec![], |_| None);
        assert!(payload.items.is_empty());
    }

    #[test]
    fn build_batch_filters_none() {
        let payload = super::build_batch_payload(vec![0, 1, 2], |i| {
            if i == 1 {
                None
            } else {
                Some(BatchItem::Album(format!("a{i}")))
            }
        });
        assert_eq!(payload.items.len(), 2);
    }

    #[test]
    fn build_batch_preserves_order() {
        let payload =
            super::build_batch_payload(vec![2, 0, 1], |i| Some(BatchItem::Album(format!("a{i}"))));
        assert_eq!(payload.items.len(), 3);
        // Items should match input order: a2, a0, a1
        assert!(matches!(&payload.items[0], BatchItem::Album(id) if id == "a2"));
        assert!(matches!(&payload.items[1], BatchItem::Album(id) if id == "a0"));
        assert!(matches!(&payload.items[2], BatchItem::Album(id) if id == "a1"));
    }

    #[test]
    fn build_batch_all_none_returns_empty() {
        let payload = super::build_batch_payload(vec![0, 1, 2], |_| None);
        assert!(payload.items.is_empty());
    }

    // ══════════════════════════════════════════════════════════════════════
    //  Expansion clears stale selection state (FocusAndExpand highlight bug)
    // ══════════════════════════════════════════════════════════════════════

    /// Regression: when clicking "N songs" link on a non-selected album,
    /// `FocusAndExpand` sets `selected_indices = {clicked_index}` before
    /// expansion. When `set_children` later clears `selected_offset` but
    /// leaves `selected_indices` intact, `has_multi_selection = true` for
    /// all slots, which prevents the center-slot fallback highlight from
    /// activating on child tracks. The track at the viewport center slot
    /// loses its highlight background.
    ///
    /// Fix: `set_children` must clear `selected_indices` and `anchor_index`.
    #[test]
    fn set_children_clears_stale_selection_indices() {
        let mut state: ExpansionState<TestChild> = ExpansionState::default();
        let p = parents();
        let mut common = SlotListPageState::default();

        // Simulate FocusAndExpand: user clicked album at index 0 to expand it.
        // handle_slot_click sets selected_offset + selected_indices + anchor_index.
        common.handle_slot_click(0, p.len(), iced::keyboard::Modifiers::empty());
        assert_eq!(common.slot_list.selected_offset, Some(0));
        assert!(common.slot_list.selected_indices.contains(&0));
        assert_eq!(common.slot_list.anchor_index, Some(0));
        // A second ticked row: `set_offset` drops a lone tick by itself, so
        // only two show that `set_children` clears them.
        common.handle_selection_toggle(2, p.len());
        assert_eq!(common.slot_list.selected_indices.len(), 2);

        // TracksLoaded → set_children clears selected_offset via set_offset,
        // but must ALSO clear selected_indices/anchor_index to prevent
        // has_multi_selection from being true (which disables center highlight).
        state.set_children("a".into(), children(), &p, &mut common);

        assert!(
            common.slot_list.selected_indices.is_empty(),
            "set_children must clear selected_indices so has_multi_selection is false"
        );
        assert_eq!(
            common.slot_list.anchor_index, None,
            "set_children must clear anchor_index"
        );
        assert_eq!(
            common.slot_list.selected_offset, None,
            "set_children must clear selected_offset (via set_offset)"
        );
    }
}
