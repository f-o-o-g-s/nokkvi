---
paths:
  - "src/views/stats/**"
  - "src/widgets/chart/**"
  - "src/{update,state}/{stats,listened,recap}.rs"
  - "src/views/recap/**"
  - "data/src/backend/listened_stats.rs"
  - "data/src/services/listenbrainz_stats.rs"
  - "src/update/tests/{stats*,recap,queued_marks}.rs"
  - "src/{state,update/hotkeys}/marks.rs"
  - "data/src/types/stats/**"
---
# Stats

Numbers over the server's play log for a week, month, year or all of it. The log and its songs: ui-history.md. What nokkvi heard itself: play-record.md. Lists in general: ui-library-lists.md.

## The page

- **The page is a list whose rows have heights of their own** (`StatsTarget`): slots of one height can't hold a chart, so it stays a list whatever the user picked. A new section takes a `StatsRow`, a `StopKey`, a height in `StatsTarget::items` and an arm in `page.rs`. Every row is a stop.
- **Plain words where something is missing belong to the row above** (`StatsState::note_under`, drawn by `over_note`): a row of their own would be a stop with nothing to do. The height counts them.
- **What moves rows without a new number goes into `StatsTarget::look`** (the tiles stacked in a narrow page): the list then brings the ring back into sight.
- **Rows change through `change_stats`**: it keeps the ring and an open row menu on what they were on (`StopKey`: a song by its id), as new plays reorder the lists under them.
- **`settle_stats` works everything out after a message**, `view()` only draws: the numbers off the UI thread, one run at a time, stamped with period, log and day (`StatsStamp`); then the own record, the year on offer and the cover pane.
- **Its rows and their heights are laid out again right after `settle_stats`** (`resync_settled_pages`, the History's after `settle_history` too): `resync_slot_counts` ran before it, and a frame drawn between the two had the new rows at the old heights. What changes rows later than that lays them out itself.
- **The page opens on the running period, and goes on following the log until the first read ends or the user acts** (`opened`, `stepped`): the kept log can end last week.
- **The server's log is read whatever the History shows** (`server_plays`, `server_song`): its numbers, the recap on offer and the own record need it. Beside ListenBrainz's plays it lies in `HistoryState::aside`, and its news is read there (`check_server_news_aside`): a swap of the source would take the History's rows away with every play.
- **Songs still being read** (`waits_for_songs`) hold back the lists and the hours only; plays, days and bars are right without them.
- **The period bar is planned in one place** (`PeriodBar`): the name has the room of the widest of its kind, so the arrows stay under the pointer. In a narrow page the recap's button goes first, then the name gets short (three forms), then it is cut; both arrows stay.
- **An artist can be missing from the Artists view** (a guest, a compilation, with only album artists listed there): `look_for_artist` asks the server first, and opens their plays in the History (`Whose::Artist`) instead.
- **Love and rating keys never go by a copy held here** (`CenterItem::Unread`, `Marks`, `update/hotkeys/marks.rs`): the log's songs come off the disk and the page shows no heart, so an old copy would overwrite a rating unseen. The server is asked first, then told the change; what is pressed meanwhile adds up and waits for both (a song's love is through with its five stars). Words after half a second of waiting. No answer in 10 s: words, and what waits is dropped. Loaded library rows and ListenBrainz's songs have no say either. Where nothing can be marked `stats_unmarkable` says why.
- **A song queued from here or from the History plays at once and has its marks read after** (`reading_marks`, around the play or add): it goes in as the old copy, over a good one the queue may hold. The answer is one change of the queue and one reload of its rows; a love or rating given in nokkvi wins over it while the server wasn't through with that one yet as it was asked (`OwnMarks`; 10 s where no word of it came), and the play count only goes up. Until the rows draw that answer, or where it never came, the Queue's keys and the `love` / `rate ±N` verbs ask first (`Marks::is_unread_in_queue`); a row with known marks acts at once. Each request of 100 songs fails by itself. A new way to queue a kept song goes through it, as a mix does (`song_ids_of`).
- **Shift+L means the opposite of the heart its row draws** (the History, a queued old copy; `MarkPress::Love { drawn }`): where the server has that already nothing is sent, or a love would put five stars over a rating given elsewhere. Without a heart to see (Stats, a hidden column) it turns around what the server has. Two presses for the same heart are none, and say so.
- **Every love and rating that goes to the server is counted while it is on its way** (`counting_change`, in `star_item_task`, `set_item_rating_task` and a love's five stars): a key that asks first waits for it, whatever view it came from, and an answer asked for before it is asked for again. A new write of either goes through it.
- **An artist's menu has Show Plays where the others have Get Info**; an album's has neither, as the History can't be narrowed to an album.
- **Leave through `leave_stats_for(view, row)`** right before the switch: Escape comes back to that row.
- **Days of the user's own** are picked in the History's calendar in its span mode (`DayPicker::for_span`): two presses or Enters, either end first, days without plays too. The arrows then step by as many days (`Period::Days`). It opens from the toolbar and from the period's name, a stop between the arrows (`PeriodPick::Days`): a menu with empty `trigger_bounds` hangs from the name, as a key knows no place.
- **A heading over a chart names what moved last**, the pointer or the ring (`keys_in`, `bar_named`, `hour_named`): the pointer rests where it clicked while the keys go on.
- **Buttons that are rows act on the first click** (`RowPress::Acts`: Show 100, Clear This Record); every other row takes the ring first where Stable Viewport says so.
- **A song that is always skipped is in no log**: `look_up_skipped_songs` asks for it by id once the record is in, and `StatsState::song` finds it for cover, menu and Shift+A alike.

## With ListenBrainz as the source

`StatsState::source` follows the History's source once a token is set; the state is `Listened` (`src/state/listened.rs`), its handlers `src/update/listened.rs`.

- **The numbers are ListenBrainz's own counts, never a walk through the listens** (a long account has hundreds of thousands): seven ranges alone (this and the last week, month, year, and all time), so the arrows go one step back and "Choose Days" isn't offered.
- **Five parts, one request at a time, in the page's order** (`ListenedPart::ALL`): the next one goes out from `settle_listened` once the last is in. Another range or a Refresh drops the one on its way and bumps the generation; what is held stays for the session, until a Refresh, another day or another token.
- **What it has no answer for is left out** (`tiles()`, `tabs()`, `tile_state()`): hours, new artists, days in a row, busiest day and genres never, a part with a 204 for that range. Never draw it as 0.
- **The period is the one the answer names, not the calendar's**: "this year" can be months old and "last week" a week further back. Every place that says whose numbers these are says when they were counted (`counted_words`, the oldest part's day); a part about another period than the bars is left out.
- **Its days are UTC and its weeks start on Monday**, while the hours are moved to this clock: the chart by days says "days in UTC".
- **Entries the library lacks have no id**: drawn faint, no cover, no menu, Enter says so. A heading's menu counts them out loud (`RowItems::without` for an add). Look a song up through `StatsState::song`, never `server_song` alone.
- **Two artists of one name are never added up** (`Shared`, `ranked`): the library's is the one with its own MusicBrainz id, and the most played where the library has none for it; the others read as lacking, all of them when the library's id is a third one. Editions of an album, and recordings of a song, are one entry, in the library or not. Works that share a title ("I. Allegro", `names_a_part`) stay apart by their ids.
- **A part that failed is `Waiting` again once it is asked for** (`Listened::show`): with its trouble cleared it would read as an empty list.
- **An error about one part lets the next one go out; one that would come back (offline, 429, token) ends the asking** until a Refresh or the next visit. The words are `listens_trouble`'s; the error's own text can hold a user's name, so it is never logged.

## What the numbers mean

- **Hours are song lengths added up**, and always say "estimated" (`estimate`; minutes under an hour). The own record's are "heard". The two are never added together.
- **What a bar stands for is the chart's to say** (`Stats::span`), set by whoever builds the bars: the first and the last are cut to the days there are, so on the 1st of a month the newest month has one day. Never read it off a bar's `from` and `to`.
- **A song the server lost** counts in plays, days, hours and bars, but in no list and in no number of songs, artists or albums.
- **"New" needs the plays from before the log** (`before_log`): an artist with a song whose count isn't known is not called new.
- **The period before is cut to the same length** while the period runs: a month up to today against the last one up to the same day. The words then say "by now" or "by then", in every length of them (`Tile::says`).

## The charts (`widgets/chart`)

- **They hold no state**: numbers, size and look go in, and what the pointer is over goes out as a message and comes back as input. The recap and its saved picture draw the same ones.
- **The pointer is looked up on every frame too**: a scroll takes the chart away under a pointer at rest, and no move tells. It publishes on a change only, or it would redraw for good.
- **The picked bar keeps its color and the others go faint**: in some themes the brighter accent is hardly another color. An hour gets a ring, as its shade is its number.

## Your Year (`views/recap`)

- **ListenBrainz's year goes through the page's own path** (`AppService::top_of`): the same names added up, the same covers looked up. Its totals stay the year in music's.
- **A finished year ListenBrainz has no summary of is the server log's** (`without_a_summary`), and says so: it makes them in January, and its 404 for the year reads like the one for an unknown user (`year_in_music`).
- **Clicks and keys turn plates by different messages**: `Click(PlateTurn)` rests for the first half second (the second click of a double click on the button) and while the file dialog is open (a click beside it); `Step` and `GoTo`, the keys', always work.
- **The dots and both arrows are one group at the left**, so nothing in the foot moves from plate to plate, whatever cover stands beside it.
- **Covers are drawn through `RecapCover::at(pixels)`**: the renderer takes no smaller copies of a big picture, and a 1000 px cover drawn at 60 flickers with stray pixels. The copies are made off the UI thread. The saved picture is drawn from whole covers of its own size (`cut_covers`).
- **One save at a time, in two steps** (`Saving`): a place is chosen, then written beside it and renamed.
