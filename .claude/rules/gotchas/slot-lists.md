---
paths:
  - "src/widgets/slot_list*.rs"
  - "src/widgets/{base_slot_list_layout,picker_modal}.rs"
  - "src/views/{albums,artists,genres,playlists,queue,songs,playlist_editor}/**"
  - "src/views/{mod,expansion,harbour,radios,similar,song_list_pane,row_menu,browsing_panel}.rs"
  - "src/update/{slot_list,navigation,cross_pane_drag,queue,editor,roulette,loader_target,library_refresh}.rs"
  - "src/update/{albums,artists,songs,genres,playlists,harbour,radios,similar}.rs"
  - "src/update/components/**"
  - "src/update/hotkeys/{navigation,queue,star_rating}.rs"
  - "src/update/tests/{slot_list,focused_row,cross_pane_drag,components}.rs"
  - "src/state/{panes,pending,playlist_editor}.rs"
---

# Gotchas: Slot Lists & Selection

Expansion gotchas: gotchas/expansion.md. Load-time selection and viewport rules: gotchas/paged-loads.md.

## Multi-Selection & Batch

- **Ctrl+click toggle**: deselecting the highlighted row moves `selected_offset` to the nearest row still selected (`None` once the set empties), so the keys that act on the focused row (Ctrl+D, star, Get Info) never take a row the user just let go of. Ctrl+D with a selection removes the selection (`queue_removal_row`), as a library view's Enter and Shift+A take theirs. A viewport jump (`SlotListView::set_offset`: a scrollbar drag, auto-follow) drops the focus marker and the one-row set a plain click left as that marker, as the keyboard steps do; a marker-less one-row set otherwise reads as a tick (`activation_batch`), which Ctrl+D would remove off screen.
- **Shift+click range** clears the selection first, then adds `anchor_index` through the clicked row. **Context menu batch**: `evaluate_context_menu()` keeps the selection only when the clicked row is in it; otherwise the selection becomes that row.
- **Settle the slot list when rows leave it**: `SlotListPageState::settle_after_shrink(total)` drops the selection, its anchor and the focus marker (positions into shifted rows) and clamps the viewport; a kept marker snaps the next scroll back past the end, where every slot renders empty. The queue's and the editor's removals go through it.
- **The focused row is the highlighted row, not the viewport's centre**: a Stable Viewport click and a find-and-expand top pin both move `selected_offset`, which the renderer draws as focused. Every reader of "the row the user is on" (a key, an IPC reply, Enter, the artwork panel) takes `common.get_center_item_index` (`SlotListView::get_effective_center_index` on a bare list); the raw viewport centre is private to `slot_list_view.rs` (`update/tests/focused_row.rs`). A reorder that moves the focused row also clears the selection set, which names other rows afterwards.
- **Keyboard scroll drops the click focus**: `SlotListView::move_up/down` drop the click marker (and a single click's one-row set) so a stale highlight can't linger; checkbox selections survive, and under a find-and-expand top pin the marker moves with the viewport.
- **Which rows a view shows under a search**: the library views search on the server and render their buffer as it came back, so a question about their rows reads the buffer; only the Queue and Radios filter client-side (`filter_queue_songs` / `filter_radio_stations` ARE their render rules and slot-index maps), and the playlist editor renders its whole buffer. A client re-filter of a library buffer disagrees with the server wherever its matching does (Navidrome folds accents); `focused_list_is_empty` is the pattern.
- **Search clears the whole selection**: `handle_search_query_changed` (every view's search, Harbour's mirror included) drops indices, anchor and focus marker, because indices are relative to the filtered list and a non-empty set suppresses the center ring.
- **So does every other library-view reorder or buffer replace**: `clear_selection_for_refresh()` (all three fields), never `set_offset` alone (the marker and a click's one-row set only) or `clear_multi_selection` alone (keeps the marker). The queue keeps its marker instead and puts it back on its song (gotchas/queue.md "The selection holds positions").

## Cross-pane drag

- **The batch is decided at activation**: `cross_pane_drag.selection_count` is set when the drag passes its 5 px threshold: a pressed row inside the selection drags the whole selection, otherwise the selection resets to that row. The press itself leaves the selection alone, since it would race the row's checkbox toggle.
- **A row says the pointer left it only while it is drawn**: one that goes away under a pointer at rest leaves `hovered_slot` set, and the next press (`hovered_drag_source`) or drop (`compute_queue_drop_slot`, `compute_editor_drop_slot`) takes it: a drag in the playlist editor added a song pointed at in Songs before. `take_screen_change` runs `forget_hovered_rows()` when the lists drawn, or their places, changed (`OnScreen::same_lists`: the views and the browsing panel's tab); `pane_layout_changed` runs it too, since a pane that stays can move in the tree; entering Theater Mode clears its own. A new place that draws a slot list joins `OnScreen`. A modal needs nothing: the row it covers says so at the next redraw.
- **A press in slots asks which row the hovered slot has by now** (`items_at_slot` with the rows there are now): a pointer at rest says nothing when the wheel turns or rows come in under it, so the `item_index` it noted is the row from before. A test that sets `hovered_slot` by hand gives the slot that row is drawn in.
- **The pressed row is snapshotted**: the row hovered at press (`pressed_item`) is copied into the drag at activation, decoupled from later state changes. It is a flattened index (gotchas/expansion.md "A flattened index never indexes the parent list"); the row that gets queued was right all along, since activation marks the pressed row and the drop's `set_selected` only repeats that.
