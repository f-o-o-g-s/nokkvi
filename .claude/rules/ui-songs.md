---
paths:
  - "src/views/songs/**"
  - "src/views/{similar,similar_list}.rs"
  - "src/update/{songs,similar}.rs"
  - "src/update/tests/{songs_list,similar_list}.rs"
---
# Songs and Similar as lists

What every library list does alike: ui-library-lists.md. Rows that are not loaded yet: gotchas/list-loading.md.

- **Album Headers work in the Album and Artist sorts only** (`SongsPage::has_album_headers`: the tick and `sorted_by_album`), because a header stands over a run of neighbours and only those two keep an album's songs together. Under Artist an album by several artists comes in several runs, each with a header of its own, and a run of one song is a plain row with its cover. A search keeps the sort, so it keeps the headers.
- **A header is the Queue's** (`song_list_pane::album_header`, its facts from `AlbumHeading::on_show`), without count and time: a run can still be growing, page by page.
- **A song under a header is `RowForm::Grouped`**: one line in both Row Heights, its track number where a lone row has its cover (`LibraryRows::under_headers` keeps that room when covers are off), no album, and its artist only where it is not the header's.
- **A header stands for its loaded songs**: a click is `SelectRange`, a drag brings `items_at_slot`, and its menu is `AlbumMenuAction(range, entry)`, which ticks the album (unless it is ticked whole already) and runs the entry on its first song, as a ticked row's menu does. So its menu offers only entries that take the ticks (`batch_entries`). Where the loaded rows end inside the album the menu waits for the rest of it (`RowAct::Album`, gotchas/list-loading.md); the click and the drag take what is loaded. Like a row's menu it leaves the cursor alone; the click moves it, and so asks for the large cover.
- **Similar** has no headers, no stars and no text links, keeps the server's order, and a press only marks its row (`RowPress::Marks`), as in Slots.
