---
paths:
  - "src/views/{library_list,library_row,library_cells,header_row,line_columns,list_menu}.rs"
  - "src/views/{albums,artists,genres,playlists}/list.rs"
  - "src/update/library_lists.rs"
  - "src/update/tests/{library_lists,list_texts,albums_list,artists_list}.rs"
  - "data/src/types/{library_lists,list_columns,name_set}.rs"
  - "src/views/{radios_list,genres/list,playlists/list}.rs"
  - "src/update/tests/{genres_list,playlists_list,radios_list}.rs"
---
# Library views as lists

Every library view, Radios and the playlist editor can be drawn as one pixel-scrolled list (ui-list.md has the list itself: layout, scroll, opening a row). Slots is the start, for new installs too.

- **`library_lists` says which are lists** (`Nokkvi::settings`, a `NameSet` of `LibraryList`; Settings' Show as a List). Change it through `Nokkvi::show_as_list`; a view's rows ask `Nokkvi::list_shape(list, albums)` in their `ListTarget::shape`. The Queue keeps `queue_layout`.
- **A list's columns are its own**: `page.list_columns`, one enum and key per view (`ListColumn`), never Slots' ticks. A missing key means `C::starting()` for good, so a change to a starting set changes it for everyone who never ticked. Only the Queue's follow Slots until the first tick.
- **Ask what shows, never the set**: `Nokkvi::list_ticks(list) -> Option<RowTicks>` (`None` = slots), which a view gets as `ViewData.columns` and the select-all bar reads. A sort brings its own value in whether its column is ticked or not (`RowTicks::of`; Artist and Favorited bring the artist and the heart).
- **The toolbar** (`views/list_menu.rs`): `ToolbarData.list` gives the layout button (`ListToolbar::button`) and the menu (`ListToolbar::menu`: Slots' ticks as they were, or every list's Row Height and Spacing over the view's columns). `menu_of` offers only some of the ticks: Playlists leave out Stars and Love where the server has neither, as Slots do. Radios use `rows_menu`, which has no ticks. The playlist editor has no button, and neither has the browsing panel's Full toolbar, where it cut the count short (`ToolbarData::layout_button`; Similar's own header asks `panel_button`): their badges in Settings switch them. A pick is `XMessage::List(ListMenuMessage<C>)`, run at the root by `handle_list_menu` for every view; the page never sees it.
- **One row for every view** (`library_row.rs`): `LibraryRows::columns(width, &ticks)` decides once for the whole list, `row(LibraryRow, ..)` draws closed, open and child rows in either Row Height, and the view's closure says what each `LibraryCell` holds (`SongCells` and `AlbumCells` in `library_cells.rs` do for songs and albums). An open row keeps the columns of the closed ones, so nothing in it moves; a child's figures stand under its parent's (`child_columns`).
- **A view whose rows open draws through `LibraryListView`** (`library_list.rs`). `view.rs` picks `list` or `slots`; `views/<view>/list.rs` says what a row holds and its menu, and the frame works the columns out once (`ListLines`) and puts the press, the menu and the Select box around each row, in that order.
- **The rows under an open one show what their own view's list shows** (`child_song_ticks`, `child_album_ticks`), but Select and Index follow the open view, which draws them. A song gets its track number's room even without a number, so the names line up; its artist shows where it is not the album's. An album under its artist says its year (`BesideAlbum::Year`), and on Appears On its artist, ticked or not (`Guest`), who outstays the tags in a narrow row (`RowNames::second_first`, `FitRow::rest_first`): nothing else in the list names them.
- **A line among those rows is `child_line`**: a disc of an open album, a release type of an artist, on the rows' ground with its name where theirs start (`ListLines::child_start`). A disc under an album header keeps the Queue's bare line; `list_view` tells the two apart by `ListGroup::lead`.
- **Two Lines say a row's counts under its name, closed as open**, so opening one moves nothing: `RowTicks::facts_under_names` takes them out of the columns (a no-op in One Line) and `FactsUnder::said` picks the ticked ones, or all of them on an open row. An open row in One Line keeps an empty cell where a count stood before a column that still shows (Playlists' `Updated`).
- **A count is the same link wherever it stands** (while text links are on), in the columns, in the second line and in slots: the count of what a row unfolds to is a `NameLink` to `FocusAndExpand`, so it opens the row and closes it, as its menu does (`with_unfold`, ui-row-menus.md); a genre's or an artist's song count goes to Songs. So a second name comes in parts with a link each (`RowNames::second`), drawn as one text while the links are off.
- **A test reads a whole view with `list_texts::texts_of`** (each text and where it stands) and clicks it with `click_at`. A widget that wraps rows passes `operate` on, or the texts under it go missing.
- **A header row is `header_row`** (`header_row.rs`): the Queue's and Songs' album headers and every open parent.
- **Rows draw content on their ground; the view adds the press**: `primary_slot_button` for a row that plays, `highlight_only_slot_button` for one that doesn't. The width to give them is the cell less `card_padding.x()` and the Select column.
- **The rows under a parent go in by one cover, whether the parent shows one or not** (`child_columns`): a genre has none, and its albums read like rows of the view when they stood at its name.
- **A cover too small for four tiles shows one** (`RowCover::at_size`, `TILE_LEAST`), so One Line playlists have one picture and four when open. A station without a logo has `RowCover::Glyph`.
- **Covers are asked for the rows on show** (`children_on_show`: an open playlist can hold 10 000 songs), from `ListTarget::on_show`. A tick in one view's menu can bring covers into another's open rows, so `handle_list_menu` makes every list ask again (`lists_want_covers_again`).
