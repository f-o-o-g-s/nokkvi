---
paths:
  - "src/views/history/**"
  - "src/{update,state}/history.rs"
  - "src/update/tests/history.rs"
  - "data/src/backend/history.rs"
  - "data/src/services/history_store.rs"
  - "data/src/services/api/{scrobble_log,listenbrainz_listens}.rs"
  - "data/src/types/{history,history_rows,history_facts}.rs"
---
# History

The server's play log (`/api/scrobble`, Navidrome 0.64), newest first, under a line per day. Lists in general: ui-library-lists.md.

- **Rows are numbers into the log they were built from**: `HistoryState::rebuild` turns `plays` into `rows`, and `laid_out` is the log those numbers mean. Between `take_log` and the next rebuild `plays` is already the new one, so whatever names a row by identity (`row_id`, `day_at`) reads `laid_out`. Read through `plays`, every cursor moved by the number of new plays.
- **Change the rows through `history_rows_changed`**: it carries the cursor, the slots' scroll place, the ticks, an open row menu and a drag to the rows they were on. Row 0 stays row 0, so at the top a new play shows. A new thing that names a row by number joins it there.
- **New plays arrive by a flag**: whoever learns of one sets `news_due` (nokkvi's counted scrobble, entering the view, a server event), and `settle_history`, after every message, asks once while the view is on screen (`log_news`: the newest rows, or the whole log when they don't join on). One that fails says nothing; the next catches up.
- **A server event with songs and albums is a play, one with songs alone a star or rating** (`history_hears`): Navidrome names a play's song, album and artist.
- **Songs off the disk are read again once a session, when they show** (`songs_due`, `songs_to_check`). What changes here while that read runs wins: `update_song` takes the song out of it.
- **The kept file** is written at the end of a load and when the view is left, whole, never per play. Its layout is bincode with `VERSION` in front: a changed field of `KeptLog`, `HistorySong` or `Song` raises it (`the_kept_layout_changes_only_with_its_version`).
- **Counts are the log's**, in the cover pane and the Plays column (`plays_of`): the server's own play count also has the plays from before there was a log.
- **The cover pane's words are worked out in `settle_panel`**, once per row, log and day, never in `view()`: they walk the whole log.
- **What the rows are narrowed to is a `HistoryFilter`**: the search, the folds, the open runs and the one song of Show Plays (`one_song`). `known`, the counts, the days and so the calendar follow it. A search and Show Plays start unfolded with folds of their own (`search_changed`), and have no runs.
- **Headings and open runs take no tick** (`HistoryRow::takes_tick`): a selection is exactly the ticked plays; a closed run stands for its own. A day's or run's menu, Shift+A and a drag still mean all its plays (`songs_for`: each song once, oldest first).
- **Albums Played in a Row** (`history_show_runs`, off by default): three plays or more of one album in a day are a `Run`, an open one is followed by its `InRun` rows. A run is named by its oldest play, since new ones come at its other end; `Moved::near` finds the run or day a play went into.
- **Folding keeps the heading in place**: `toggle_history_day` / `toggle_history_run` hold the row (`hold_row`) and put the cursor on it.
- **Show Plays' bar** stands between the header and the select-all bar and is counted in `SlotListChrome::height` (`filter_bar`). A click on it or Escape shows everything again, on the same play (`show_all_plays`). Enter under it plays the song once.
