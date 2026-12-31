---
paths:
  - "src/views/history/**"
  - "src/{update,state}/{history,listens}.rs"
  - "src/update/tests/{history,listens}.rs"
  - "data/src/backend/{history,listens}.rs"
  - "data/src/services/history_store.rs"
  - "data/src/services/api/scrobble_log.rs"
  - "data/src/services/listenbrainz_history.rs"
  - "data/src/types/{history,history_rows,history_facts}.rs"
---
# History

The server's play log (`/api/scrobble`, Navidrome 0.64), newest first, under a line per day. Lists in general: ui-library-lists.md.

- **Rows are numbers into the log they were built from**: `HistoryState::rebuild` turns `plays` into `rows`, and `laid_out` is the log those numbers mean. Between `take_log` and the next rebuild `plays` is already the new one, so whatever names a row by identity (`row_id`, `day_at`) reads `laid_out`. Read through `plays`, every cursor moved by the number of new plays.
- **Change the rows through `history_rows_changed`**: it carries the cursor, the slots' scroll place, the ticks, an open row menu and a drag to the rows they were on. While row 0 is in sight a new play shows, however the cursor got where it is: the slots, whose centre goes on with its row, show row 0 again with the marker on the cursor's play (`show_first_again`; not under an open row menu). A new thing that names a row by number joins it there.
- **What stays in place is `Held`** (`lay_history_out`): `ByShift` for a changed log; `First` where rows come in above without being new; `InSight` (the cursor's row, or the first shown) for the runs switch, whose rows all move by different amounts. Ticks go through that switch as plays (`plays_ticked`, `rows_ticked`), and a run with only some of them ticked opens.
- **An open row menu follows its play** and closes only when the play has no row any more: a menu that closes under the pointer hands the click to the row behind it. Under it the rows stand still, at the very top too (`keep_history_row_in_sight`). Its entries come as `MenuPick`, without a number, for the row the menu hangs from when the pick is heard. A step of the user's own (`relist_history`: search, fold, jump) closes it.
- **New plays arrive by a flag**: whoever learns of one sets `news_due` (nokkvi's counted scrobble, entering the view, a server event), and `settle_history`, after every message, asks once while the view is on screen (`log_news`: the newest rows, or the whole log when they don't join on). One that fails says nothing; the next catches up, with the songs that were not read too (`want_missing_songs`). After a failed Refresh it is a whole load.
- **A song the server doesn't know is asked for once** (`unknown`): `next_songs`' answer leaves it out, and only `songs_changed` naming it asks again.
- **A server event with songs and albums is a play, one with songs alone a star or rating** (`history_hears`): Navidrome names a play's song, album and artist.
- **Songs off the disk are read again once a session, when they show** (`songs_due`, `songs_to_check`). What changes here while that read runs wins: `update_song` takes the song out of it. Each read has a number, and only the newest one's answer is taken (`accepts_check`). A play counted here (`count_play`) leaves the song to be checked.
- **The kept file** is written at the end of a load and when the view is left, whole, never per play. Its layout is bincode with `VERSION` in front: a changed field of `KeptLog`, `HistorySong` or `Song` raises it (`the_kept_layout_changes_only_with_its_version`).
- **Counts are the log's**, in the cover pane and the Plays column (`plays_of`): the server's own play count also has the plays from before there was a log.
- **A log that couldn't be read has no count** (`Counted::Failed`, `view_header.rs`): the empty view says why, and "0 plays" beside it would be wrong.
- **The cover pane's words are worked out in `settle_panel`**, once per row, log and day, never in `view()`: they walk the whole log.
- **The calendar waits for the first load**: while the log is `filling` a month it asks for gets no answer and reads "Loading..."; the end of any load, a failed one too, sends `DayPickerMessage::Grown` (`recount_calendar`) with the days there are now, and every month is counted again.
- **What the rows are narrowed to is a `HistoryFilter`**: the search, the folds, the open runs and whose plays Show Plays shows (`one_song`: a song, or an artist from Stats, by every song that credits them). `known`, the counts, the days and so the calendar follow it. A search and Show Plays start unfolded with folds of their own (`search_changed`), have no runs, and put the cursor on the first play (`first_hit`): on its day's heading Enter folded what was found.
- **A cleared search leads back** (`history_searched`): to the play the cursor was moved to among the hits, else to where the view stood (`before_search`, a `Place`: rows by what they are, as the log can grow meanwhile). Show Plays picked under a search keeps it in `search_left` and gives it back.
- **Headings and open runs take no tick** (`HistoryRow::takes_tick`): a selection is exactly the ticked plays; a closed run stands for its own. A day's or run's menu, Shift+A and a drag still mean all its plays (`songs_for`: each song once, oldest first).
- **Albums Played in a Row** (`history_show_runs`, off by default): three plays or more of one album in a day are a `Run`, an open one is followed by its `InRun` rows. A run is named by its oldest play, since new ones come at its other end, and names the album's artist; `place_now` finds the run or day a play went into.
- **The slots choose their columns as the list does** (`SlotLine`, by `song_columns`): in a narrow row they leave in the list's order, and a length, a clock time and a heart keep the width they need.
- **Folding keeps the heading in place**: `toggle_history_day` / `toggle_history_run` hold the row (`hold_row`) and put the cursor on it.
- **Show Plays' bar** says "from the server's log" where the user picked ListenBrainz (`listens_picked`), whose counts are others. It stands between the header and the select-all bar and is counted in `SlotListChrome::height` (`filter_bar`). A click on it or Escape shows everything again, or the search it was picked under, on the same play (`show_all_plays`); a click's marker costs no Escape of its own. Enter among one song's plays plays it once. A song never played is read like a missing one, for its cover and words beside the empty list (`cover_song`); "No plays yet" waits for the log itself (`shows_loading`).

## ListenBrainz's plays (`update/listens.rs`, `state/listens.rs`)

- **Two logs, one on show**: `HistoryState::show_source` swaps the whole state with the one in `aside` and bumps the shared generation, so an answer on its way reaches neither. What changes a song goes to both (`update_song`), a play the server may have logged to the server's (`server_may_have_news`), and only the server's log is written to the kept file. For Stats the server's log reads its news where it lies aside (`HistoryLoaderMessage::Aside`).
- **`settle_history_source` decides which**, after every message: the saved `history_source`, but the server's without a token (`listens_token`) and under Show Plays, which knows songs by the server's ids. The saved pick stays through both.
- **The listens held are one stretch without gaps** (`Listens`), read on at either end as the rows run out (`read_more_listens`), one read at a time, never under a search, and resting after a failure, twice as long each time up to 5 minutes. ListenBrainz takes one request a second.
- **A read nobody waits for ends** (`Listens::reads` keeps its task's handle): one left in line would hold up the next. The page the rows run out for goes before a look at what is new (`check_new_listens`, `read_more_listens`).
- **A Refresh keeps the reader's place**: `Newest` while the newest are held, else `Again` with the day on show, joined to the rest; after a jump that failed, that jump. `join` says whether the others are still held: if not, the view starts over at the top.
- **`HistoryRow::More` is the last row while older listens are to come** ("Loading...", or that it couldn't): no play, no tick, no menu, no identity, so a cursor on it stays at its number as a page lands. A cursor that followed the line would read on down the years by itself.
- **Rows that come in above without being new** (`ListensAim::Newer`, after a jump) go through `Held::First`: left at the top, the view would show them and pull in the next page, up through the years.
- **A count is shown only where it is true of the whole history** (`has_whole_log`, `has_whole_day`): no Plays column, no "26 plays" or "First:" in the cover pane, no count on a day a page ends in. The toolbar says "400 loaded • ListenBrainz"; during a Refresh or a jump "Loading..." stands in that count's own room (`Counted::Again`), so no button moves under the pointer.
- **The calendar's months are counted by ListenBrainz only where it rests** (`rest_on_month`, 0.4 s): steps through months and years cost no request. A month is up to three requests, each a message of its own (`MonthCount::rest`): when the calendar has gone on, the rest is not asked for and the month on show is next; coming back goes on from there. What was counted stays in `Listens::months` for the next opening, until Refresh, another token or a newer listen in that month; one on its way is not asked for twice, one that failed is asked for once more after 15 s (`MonthCounts::failed`), and under a search its answer is only kept.
- **A listen without a library song** has no `song_at`: whatever plays or adds goes through `files_gone`, which says so; an add of both says how many stay out (`HistoryAction::AddWithout`).
- **An answer that can't be read is asked for once more** after 2 s (`ListensClient::fetch`): about one in 25 is a page of ListenBrainz's gateway.
- **An error's own text stays out of logs and toasts** (it can hold the user's name): `listens_trouble` has the words.
