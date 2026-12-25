---
paths:
  - "src/update/{list_loading,list_target,loader_target,library_refresh}.rs"
  - "src/state/list_loading.rs"
  - "src/widgets/scroll_indicator.rs"
  - "src/update/tests/list_loading.rs"
---

# Gotchas: Loading in a Scrolling List

A paged view (Songs, Albums, Artists) whose `slot_list.list()` is `Some` loads through `update/list_loading.rs`. The slots keep `needs_fetch` and one page at a time (gotchas/paged-loads.md). `Nokkvi::loads_as_list::<T>()` tells them apart.

- **The list is as long as the server says from the first page on.** `ListTarget::missing` (total less loaded) goes into `ListSource` and `ListLayout::with_missing`, which appends `ListRow::Missing` rows. `list_view` draws them (a number, no view involved). `PagedBuffer` stays one run from row 0.
- **An index can name a row the view has no data for.** The cursor goes there (`SlotListView::cursor`, bounded by `reach(loaded)`), and `get_effective_center_index` is then `None`. Ticks are loaded rows only, a click's marker aside. A page landing keeps the picture: loaded rows by key, missing ones by their number in the library (`own_row`, since an open parent's rows count among the items).
- **What to ask for is looked at after every update** (`lists_load`, the end of the root `update`), from the last row on show, never the cursor: one request for everything from the loaded end to there plus `AHEAD`, in whole pages (`rows_to_ask`). Nothing while a request is out, the bar is moving or came to rest under 150 ms ago (`list_is_sought`), the view is off screen, or the roulette spins it.
- **A failure is asked again after the next scroll** (`ListAsks::failed` holds the `scroll_generation_id`), the watchdog's timeout included (`list_rows_timed_out`). Without it every update asks again. An empty page ends the list at the loaded rows, for the same reason.
- **An action on a missing row waits, caught once in `dispatch_message`** (`await_missing_row`), so no page handler sees such a row. It runs through `update` when the row is here and is dropped when the cursor moves, the view is left, a modal opens, the list is replaced or the request fails (`is_awaited`). A new message that acts on the cursor, the ticks or a clicked row joins `slot_list_act` or `hotkey_act`; one that is left out finds no row and does nothing.
- **A background reload that comes while rows are on their way waits for them** (`ListAsks::reload_waits`): sent at once it cut the list back to the rows it had. It covers the rows on show, and the cursor's while that stays under `MAX_RELOAD_ROWS`.
- **Finds keep the rows** (`keep_rows_for_find`, `go_on_finding`) and double them each request, unless a search or filter narrows the list. The slots start again from row 0.
- **The marks carry a `PageSlot`**, so a replaced list needs no clearing: its epoch no longer matches.
- **A held scrollbar keeps the length it was grabbed with** (`ScrollbarState::grabbed_ratio`), because rows that land can change the height of the list.
- **`random_moves_never_leave_a_loading_list_broken`** (`update/tests/list_loading.rs`) plays a server that answers late, twice, out of turn or not at all. Add a new loading message to it.
