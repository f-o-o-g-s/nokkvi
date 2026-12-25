---
paths:
  - "src/views/{library_row,library_cells,header_row,line_columns,list_menu}.rs"
  - "src/update/library_lists.rs"
  - "src/update/tests/library_lists.rs"
  - "data/src/types/{library_lists,list_columns,name_set}.rs"
---
# Library views as lists

Every library view, Radios and the playlist editor can be drawn as one pixel-scrolled list (ui-list.md has the list itself: layout, scroll, opening a row). Slots is the start, for new installs too.

- **`library_lists` says which are lists** (`Nokkvi::settings`, a `NameSet` of `LibraryList`; Settings' Show as a List). Change it through `Nokkvi::show_as_list`; a view's rows ask `Nokkvi::list_shape(list, albums)` in their `ListTarget::shape`. The Queue keeps `queue_layout`.
- **A list's columns are its own**: `page.list_columns`, one enum and key per view (`ListColumn`), never Slots' ticks. A missing key means `C::starting()` for good, so a change to a starting set changes it for everyone who never ticked. Only the Queue's follow Slots until the first tick.
- **Ask what shows, never the set**: `Nokkvi::list_ticks(list) -> Option<RowTicks>` (`None` = slots), which a view gets as `ViewData.columns` and the select-all bar reads. A sort brings its own value in whether its column is ticked or not (`RowTicks::of`; Artist and Favorited bring the artist and the heart).
- **The toolbar** (`views/list_menu.rs`): `ToolbarData.list` gives the layout button (`ListToolbar::button`) and the menu (`ListToolbar::menu`: Slots' ticks as they were, or every list's Row Height and Spacing over the view's columns). Radios use `rows_menu`, which has no ticks. The playlist editor has no button: its badge in Settings switches it. A pick is `XMessage::List(ListMenuMessage<C>)`, run at the root by `handle_list_menu` for every view; the page never sees it.
- **One row for every view** (`library_row.rs`): `LibraryRows::columns(width, &ticks)` decides once for the whole list, `row(LibraryRow, ..)` draws closed, open and child rows in either Row Height, and the view's closure says what each `LibraryCell` holds (`SongCells` and `AlbumCells` in `library_cells.rs` do for songs and albums). An open row keeps the columns of the closed ones, so nothing in it moves; a child's figures stand under its parent's (`child_columns`).
- **A header row is `header_row`** (`header_row.rs`): the Queue's and Songs' album headers and every open parent.
- **Rows draw content on their ground; the view adds the press**: `primary_slot_button` for a row that plays, `highlight_only_slot_button` for one that doesn't. The width to give them is the cell less `card_padding.x()` and the Select column.
