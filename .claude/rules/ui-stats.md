---
paths:
  - "src/views/stats/**"
  - "src/widgets/chart/**"
  - "src/{update,state}/stats.rs"
  - "src/update/tests/stats*.rs"
  - "data/src/types/stats/**"
---
# Stats

Numbers over the server's play log for a week, month, year or all of it. The log and its songs: ui-history.md. What nokkvi heard itself: play-record.md. Lists in general: ui-library-lists.md.

## The page

- **The page is a list whose rows have heights of their own** (`StatsTarget`): slots of one height can't hold a chart, so it stays a list whatever the user picked. A new section takes a `StatsRow`, a `StopKey`, a height in `StatsTarget::items` and an arm in `page.rs`. Every row is a stop.
- **Plain words where something is missing belong to the row above** (`StatsState::note_under`, drawn by `over_note`): a row of their own would be a stop with nothing to do. The height counts them.
- **Rows change through `change_stats`**: it keeps the ring and an open row menu on what they were on (`StopKey`: a song by its id), as new plays reorder the lists under them.
- **`settle_stats` works everything out after a message**, `view()` only draws: the numbers off the UI thread, one run at a time, stamped with period, log and day (`StatsStamp`); then the own record, the year on offer and the cover pane.
- **The page opens on the running period, and goes on following the log until the first read ends or the user acts** (`opened`, `stepped`): the kept log can end last week.
- **The server's log, whatever the History shows** (`server_plays`, `server_song`). Beside ListenBrainz's plays it lies in `HistoryState::aside`, and its news is read there (`check_server_news_aside`): a swap of the source would take the History's rows away with every play.
- **Songs still being read** (`waits_for_songs`) hold back the lists and the hours only; plays, days and bars are right without them.
- **The period bar is planned in one place** (`PeriodBar`): the name has the room of the widest of its kind, so the arrows stay under the pointer. In a narrow page the recap's button goes first, then the name gets short, then it is cut; both arrows stay.
- **An artist can be missing from the Artists view** (a guest, a compilation, with only album artists listed there): `look_for_artist` asks the server first, and opens their plays in the History (`Whose::Artist`) instead.
- **Leave through `leave_stats_for(view, row)`** right before the switch: Escape comes back to that row.

## What the numbers mean

- **Hours are song lengths added up**, and always say "estimated" (`estimate`; minutes under an hour). The own record's are "heard". The two are never added together.
- **A song the server lost** counts in plays, days, hours and bars, but in no list and in no number of songs, artists or albums.
- **"New" needs the plays from before the log** (`before_log`): an artist with a song whose count isn't known is not called new.
- **The period before is cut to the same length** while the period runs: a month up to today against the last one up to the same day.

## The charts (`widgets/chart`)

- **They hold no state**: numbers, size and look go in, and what the pointer is over goes out as a message and comes back as input. The recap and its saved picture draw the same ones.
- **The pointer is looked up on every frame too**: a scroll takes the chart away under a pointer at rest, and no move tells. It publishes on a change only, or it would redraw for good.
- **The picked bar keeps its color and the others go faint**: in some themes the brighter accent is hardly another color. An hour gets a ring, as its shade is its number.
