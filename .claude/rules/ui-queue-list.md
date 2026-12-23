---
paths:
  - "src/widgets/{list_layout,list_view}.rs"
  - "src/widgets/{slot_list_view,drag_column,scroll_indicator}.rs"
  - "src/views/song_list_pane.rs"
  - "src/update/tests/queue_list.rs"
---

# Queue Layouts (Slots, List, Albums)

`general.queue_layout` (`QueueLayout`; the toolbar button cycles it): Slots is the slot list (widgets-slot-list.md); List and Albums are one pixel-scrolled list, Albums with a header over each run of an album's songs. Only the Queue has them: the playlist editor and every library view draw slots.

- **`SlotListView.list: Option<ListMode>` is the switch** (`None` = slots). Item indices mean the same in all three, so the keys, the selection, drags, menus and prefetch share one code path. Cursor and scroll are apart in a list: `get_effective_center_index` is the cursor, the wheel (`ScrollListBy`) and the scrollbar (`ScrollListTo`) never move it, and a key step reveals it with the least scrolling. The sync copies `selected_offset` into `viewport_offset`, so the cursor stays put when a removal or a cleared tick drops the marker. "The viewport's centre" means nothing in a list.
- **A slot index is a visible child**, headers and "Disc N" lines included. Map one through `slot_to_item_index` (a header is its first song), `items_at_slot` (a drag: a header is its whole album) or `slot_to_item_index_for_drop`, never by adding the scroll.
- **Geometry is pure and lives in `list_layout.rs`** (`ListLayout` rows, groups and tops; `ListViewport` scroll, reveal, sticky header, anchoring). `sync_queue_list` (`update/window.rs`, run by `resync_slot_counts` after every message) rebuilds it only when `ListSource` changed: the rows' revision, the search, the row sizes, the grouping. `QueueRows` (`state/library.rs`) stamps a new revision on every `&mut` borrow, so borrow it mutably only to change it.
- **A reveal is owed, then paid at the sync** (`ListReveal`, `pay_reveal`): a handler that reorders rows and moves the cursor still holds the old layout. `Step` scrolls the least; `Jump` (`set_offset`, Auto-Follow) leaves a row that shows with the next two below it and centres any other (`follow`). `Centre` (`centre_offset`: Center on Playing, a sort, the roulette) always centres. `Album` (a header click) moves only when none of the album's songs shows whole, so what the click selected is in sight (`reveal_group`).
- **The cursor can be out of sight, so what acts on it shows it first**: Ctrl+D on such a row scrolls to it and removes on the next press (`handle_remove_from_queue_key`; ticks and the CLI verb act at once), Enter's song is followed when hidden (`queue_list_hides`), and a window resize (`cursor_on_show`) or a step between List and Albums (`show_list`) keeps a cursor that showed in view. The Random sort comes back as `QueueLoaderMessage::Shuffled` and centres like the others.
- **"On screen" is `ListViewport::shows_song`**: the song's own row, clear of the held header. `visible_items` counts a header as its first song and rows behind the held one: use it for covers only.
- **`random_moves_never_leave_the_list_broken`** (`update/tests/queue_list.rs`) sends random messages and checks the invariants after each; a failure prints its seed. Add a new queue message to it.
- **Covers are planned after the sync** (`cover_new_queue_rows`, the end of the root `update`): a handler plans its own from the scroll it started with. `cover_indices` adds the held header's cover, whose song can be far above. While the scrollbar is dragged they wait for it to rest (`covers_wait_for_the_seek`), and a wheel notch that overtakes its settle timer ends the wait.
- **An edit holds the picture still**: a new layout follows the shift most visible rows share, unless one kept its place (a drop inside the window). The top stays the top, the end stays the end.
- **Auto-Follow shows a row once in a list** (`QueuePage::follow_due`): dropping songs above the playing one changes its index, and following that pulled a scrolled list away. Slots recentre as always.
- **Scroll and row heights are whole screen pixels** (`ListMetrics::pixel`, from the interface scale times the compositor's), with the rest of a scroll carried (`leftover`): text and row lines at a fraction of a pixel turn soft, and a slow touchpad sends steps that would each round to none.
- **Only visible rows are built** (`list_view.rs`), in a `DragColumn::scrolled(first_y)` that clips and hit-tests inside its bounds. The sticky header is that column's `held` child: drawn last, hit first, dragged as `HELD_SLOT` (its own row can be off screen). The real one behind it is drawn empty, so one context-menu id never mounts twice. A song let go on it, from the list or another pane, goes above the first row clear of it, which `list_view.rs` works out once for both. As a layer above the column it hid the pointer from it, and an upward drag stalled there.
- **A drag republishes its target on a redraw** when the rows moved under a pointer at rest, so the drop line stays on the gap a release uses.
- **Shift+Up/Down on whole albums steps past a whole album** (`move_ticked_queue_rows`, `step_block_target`), or it would split the one it passes; other ticked rows step one row. The cursor stays on its own song (Enter plays the album from its first), and the list shows the leading end of the block.
- **A row under a header leads with its track number** (`slot_list_track_number`; no cell when none of the album's songs has one). The Index column counts the queue.
- **In Albums a row's leading cells share one cell of fixed width**, so stars, time and heart line up between a song under a header and a lone song, which keeps its own cover and artist.
- An X11 test window doubles each wheel notch; measure the wheel step on Wayland.
