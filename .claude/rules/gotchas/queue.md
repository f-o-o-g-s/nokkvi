---
paths:
  - "data/src/backend/queue*.rs"
  - "data/src/backend/app_service.rs"
  - "data/src/services/queue/**"
  - "data/src/types/queue*.rs"
  - "data/src/utils/reorder.rs"
  - "src/update/{queue,cross_pane_drag,editor,loader_target}.rs"
  - "src/update/hotkeys/queue.rs"
  - "src/update/tests/{queue,page_loader}.rs"
  - "src/update/tests_queue_filter.rs"
  - "src/views/queue/**"
  - "src/main.rs"
---

# Gotchas: Queue & Indices

## Queue & Indices

- **Queue rows are addressed by `entry_id` (per-row `u64`), not indices, not `track_number`**: `track_number` is a 1-based position label stamped at backend projection (`build_queue_song_ui_view_data`, `data/src/backend/queue.rs`); it drifts the moment the UI applies an optimistic local mutation and stays stale until the next projection. Every path that names an existing queue row carries its `entry_id`, Shift+↑/↓ included (blocked while a search is active; ticked rows move as a block, `move_ticked_queue_rows`): the backend can hold rows the UI has not loaded. `FocusCurrentPlaying` / `FocusOnSong` carry the `u64` and the handler finds `position(|s| s.entry_id == eid)`. `MoveItem` (single-row drag) carries `source_entry_id` snapshotted at pick time, so a mid-drag viewport shift (playback auto-follow) or reload can't re-resolve it to another row, plus a live drop index `to` (`to == len` appends); the handler captures the backend target as `MoveBatchTarget::AboveEntry` / `BelowEntry` (the last row shown, never "the end": the backend can hold rows after it; `queue_move_target`) BEFORE the optimistic reorder shifts indices, then persists through `move_queue_batch_by_entry_ids`, as `MoveBatch` does.
- **The Queue's rows are borrowed, a search's too**: `filter_queue_songs()` returns `ShownRows` (`nokkvi_data::utils::search`: every row, or a search's matches as positions into `library.queue_songs`, by `shown_rows`' one match rule), so a view rebuild, which runs at the display's rate while a visualizer or timed lyrics play, copies no row (a copy per match cost 6 ms a frame at 20k rows). The slot list, the row pane and the prefetch planners read rows through `SlotRows` (`widgets/slot_list.rs`: a slice or `ShownRows`). `handle_queue` resolves slot indices against the same rows: it keeps only the search's positions (`shown_at`, from `queue_search_positions`) and rebuilds `ShownRows::at_positions` where it reads them, borrowing `library.queue_songs` through the field path, which stays disjoint from `&mut self.queue_page`, so a message costs O(viewport). Derive `rows` where it is read (a `&mut self` call ends the borrow), and refresh `shown_at` in any arm that changes the search, the order, or (under a search) the rows. A new arm follows the same shape.
- **Batch reorders go through `move_block_before`** (`nokkvi_data::utils::reorder`): the queue's `MoveBatch` arm and the playlist editor's batch drop resolve their pick-time entry_ids to live positions in one `HashSet` pass, then move the block in one more (O(n + k), rows moved, never cloned). The backend's `move_batch_by_entry_ids` resolves and moves the same way under the queue write guard, so the optimistic mirror and the queue run one algorithm. A new multi-row reorder calls it too. A move beside a row that has left the queue moves nothing.
- **The selection holds positions, so every change of the rows settles it**: a reload (each song change runs one) puts the ticks back on their songs by `entry_id` (`ticked_queue_entries` / `retick_queue_entries`; a song that left takes its tick along), or Ctrl+D would take the highlighted playing row. A plain click's one-row marker is no tick. A sort, a removal and a drag clear `selected_indices` + `anchor_index`; a single-row drag does at its pick, in the queue and the playlist editor. The reload keeps the highlight on its song (`focused_queue_entry` / `refocus_queue_entry`, by `entry_id` through the filtered rows, after the viewport is clamped to them), dropping it when the song is gone or off screen; with Auto-Follow Playing on, the re-centre on the playing row then takes the marker, as it always did.
- **A queue sort runs twice**: the UI sorts its rows at once, the backend the rows that play, and the next reload shows the backend's. Both key through `QueueSortMode::sort_key`, with descending in the key; a `.reverse()` after sorting flips runs of ties (`sort_queue_orders_rows_like_the_ui`). Album also orders an album's songs by disc and track (`AlbumPlace`), the same way in both directions.
- **Queue sort label is demote-only**: `apply_queue_sort` is the SOLE promoter of the sort dropdown's applied state; `revalidate_queue_sorted()` (on `Nokkvi`) re-verifies the live order against the applied mode and only demotes to the grayed "Unsorted" placeholder. It runs from `handle_queue_loaded` and after every in-place reorder (drag, batch drag, Shift+arrow move): a new in-place queue mutation calls it too, or the dropdown lies about the order.
