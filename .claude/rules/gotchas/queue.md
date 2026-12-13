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

- **Queue rows are addressed by `entry_id` (per-row `u64`), not indices, not `track_number`**: `track_number` is a 1-based queue-position label stamped at backend-projection time (`build_queue_song_ui_view_data` in `data/src/backend/queue.rs`). It drifts the moment the UI applies an optimistic local mutation, and stays stale until the backend re-projection arrives. Every path that names an existing queue row carries its `entry_id`; the one index-addressed write is Shift+↑/↓ (`move_queue_item(from, to)`, blocked while a search is active). The Focus path mirrors: `FocusCurrentPlaying` / `FocusOnSong` carry `u64` and the handler does `position(|s| s.entry_id == eid)` — never compare `track_number`. `MoveItem` (single-row drag) carries `source_entry_id` snapshotted at pick time — a mid-drag viewport shift (playback auto-follow) or reload can't re-resolve it to a different row — plus a live drop index `to` (`to == len` appends past the last row); the handler captures the backend target as `MoveBatchTarget::AboveEntry`/`End` BEFORE the optimistic reorder shifts indices, then persists via `move_queue_batch_by_entry_ids`, same as `MoveBatch`.
- **The Queue's rows are borrowed, a search's too**: `filter_queue_songs()` returns `ShownRows` (`nokkvi_data::utils::search`: every row, or a search's matches as positions into `library.queue_songs`, by `shown_rows`' one match rule), so a view rebuild, which runs at the display's rate while a visualizer or timed lyrics play, copies no row (a copy per match was 6 ms a frame at 20k rows and a one-letter search). The slot list, the row pane and the prefetch planners read rows through `SlotRows` (`widgets/slot_list.rs`: a slice or `ShownRows`). `handle_queue` resolves slot indices against the same rows: it keeps only the search's positions (`shown_at`, from `queue_search_positions`) and rebuilds `ShownRows::at_positions` where it reads them, borrowing `library.queue_songs` through the field path, which stays disjoint from `&mut self.queue_page`, so a message costs O(viewport). Derive `rows` where it is read (a `&mut self` call ends the borrow), and refresh `shown_at` in any arm that changes the search, the order, or (under a search) the rows. A new arm follows the same shape.
- **Batch reorders go through `move_block_before`** (`nokkvi_data::utils::reorder`): the queue's `MoveBatch` arm and the playlist editor's batch drop resolve their pick-time entry_ids to live positions in one `HashSet` pass, then move the block in one more (O(n + k), rows moved, never cloned; proptest-pinned against the old remove/insert loop). The backend's `move_batch_by_entry_ids` resolves and moves the same way under the queue write guard, so the optimistic mirror and the queue run one algorithm. A new multi-row reorder calls it too.
- **Stale multi-selection across refreshes**: `handle_queue_loaded` and `apply_queue_sort` clear `selected_indices` + `anchor_index`. Without this, indices kept pointing at whatever rows occupied those positions after a consume-mode auto-advance / external refresh — different songs. The reload keeps the highlight on its song instead (`focused_queue_entry` / `refocus_queue_entry`, by `entry_id` through the filtered rows, after the viewport is clamped to them), dropping it when the song is gone or off screen; with Auto-Follow Playing on, the re-centre on the playing row then takes the marker, as it always did.
- **A queue sort runs twice**: the UI sorts its rows at once, the backend the rows that play, and the next reload shows the backend's. Both key through `QueueSortMode::sort_key`, with descending in the key; a `.reverse()` after sorting flips runs of ties (`sort_queue_orders_rows_like_the_ui`).
- **Queue sort label is demote-only**: `apply_queue_sort` is the SOLE promoter of the sort dropdown's applied state; `revalidate_queue_sorted()` (on `Nokkvi`) re-verifies the live order against the applied mode and only demotes to the grayed "Unsorted" placeholder. It runs from `handle_queue_loaded` and after every in-place reorder (drag, batch drag, Shift+arrow move) — any new in-place queue mutation must call it or the dropdown lies about the order.
