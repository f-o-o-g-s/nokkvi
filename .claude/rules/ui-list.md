---
paths:
  - "src/update/list_target.rs"
  - "src/update/tests/{list_target,*_list}.rs"
  - "src/widgets/{list_layout,list_view,slot_list_view}.rs"
  - "src/views/expansion.rs"
---

# The Shared Scrolled List

One pixel-scrolled list serves every view that can show its rows as one (`SlotListView.list: Some`; `None` = slots). The Queue's own part (its layouts, columns, reorder, Auto-Follow): ui-queue-list.md.

- **A view joins through its `ListTarget`** (`update/list_target.rs`; the impl sits in the view's own `src/update/<view>.rs`), and the editor, the Radios and the Similar tab join the same way: `VIEW` is `None` for Similar, and `common` is `None` while no playlist is edited. `shape` alone says whether the view is a list now, and how high its rows are. `with_list_target!` and `LISTS` are the only places that name every target.
- **The layout is built again only when `ListSource` changed**: the row sizes, the grouping, a search made here (`SEARCHES_HERE`; a server's search sends other rows) and `revision`, one number for the rows and one for the open parent's own. A revision is never used twice, across a reset too: `PagedBuffer::generation`, `RevisedRows`, `QueueRows`. They count every `&mut` borrow, so borrow mutably only to change the rows.
- **`items()[i]` is the row at slot index `i`**, an open parent's own rows included (`tree_items`), so the cursor, the ticks, menus and drags share one code path with the slots. A row's `key` is its place's identity (`RowKeys::of(parent, id)`): the same after a reload, and two for an album that is there twice. The picture is held by it.
- **An open row is a real row, held at the top while its own rows pass** (`ListGroup::lead`), where an album header is a row with no item. `render_item` draws it in both places. It is `ListMetrics::header` high in One Line and keeps its closed height in Two Lines (`ListMetrics::open`). An open album with several discs gets their lines; only `shape.albums` draws headers. `ListItem::open` says which row is open, not the rows under it: an artist without an album has none, and its row still opens. `ctx.group` is an album header's, never an open parent's: a click under a header that ticked its songs takes the song, under a parent it plays.
- **Opening and closing move the least they can** (`ListReveal::{Opened, Hold, Back}`): nothing while three of the opened rows show (`ROWS_OPENED`), or all it has, else just enough for three. Closing goes back to where the list was if nothing scrolled since, else the row stays where it is, at the top if it was held. A row opened under an open one stays under the pointer. `ExpansionState` asks for these; a view adds nothing.
- **A reload that lost the open parent closes it** (`ExpansionState::close_if_gone`, in each loaded handler), or its rows stay on as phantoms after the last one. A reload reaches down to that parent (`last_open`, slots too) while that is under `MAX_RELOAD_ROWS`, so one the server still has stays open. Closing drops the ticks, which counted the rows that left.
- **`resync_slot_counts` pays what a handler owes**: it runs after every message, syncs the lists and lands the reveal; then `lists_show_more` calls `on_show` for each list whose visible rows changed and is on screen. So a handler never plans covers or a page from the scroll it started with, and a resize fetches with no pretend click. While the scrollbar is dragged that waits for it to rest (`ListRests`).
- **`start_over()` is how a new set of rows begins** (a first load, a sort, a search): cursor and scroll at the first row. Setting `viewport_offset = 0` by hand leaves a list scrolled.
- **An edit is no new set of rows**: a list stays on its rows and its cursor on its own, where the slots start at the top. Playlists reload through `reload_playlists_after_edit`, never `Message::LoadPlaylists`; Radios put the cursor back in `handle_radio_stations_loaded` (`radio_list_place`) and only a sort goes through `sort_radio_stations`.
- **Center on Playing centres in every list**, through `handle_centre_offset`. Its row is the one shown: the Queue and Radios look among a search's matches, and it counts an open parent's own rows; Genres once landed short by them, in the slots too.
- **A drag from an album header takes the album's loaded songs** (`CrossPaneDragUi::pressed_rows`), unless all of them are ticked already: then it takes the ticks.
- **A test turns any view into a list with `slot_list.list_for_test`**, holding `THEME_MODE_LOCK`, since the row sizes read the theme. `random_moves_*` in `tests/list_target.rs` checks the invariants after each random message; add a new message to it.
