---
paths:
  - "src/views/row_menu.rs"
  - "src/update/components/row_menu.rs"
  - "src/update/instant_mix.rs"
  - "src/widgets/context_menu.rs"
  - "data/src/types/instant_mix.rs"
  - "src/update/tests/{row_menus,mix_menu,instant_mix}.rs"
---

# Row Menus & Instant Mix

The shared contract (groups joined by `join_groups`, one path from an entry to `handle_row_action`) is in ui-views.md "Context Menus & Toasts".

## Row menus

- **Group order**: what plays now (`PLAYS`: Shuffle Play, Instant Mix), what adds (`ADDS`), what opens a panel (Find Similar, Top Songs, Similar Artists), what is about the row (Show Plays, Get Info, Show in File Manager), then a destructive entry alone at the end. The queue's list is `views::queue::queue_row_entries()` (its removals second, the Library Browser last, since it is about the view), the strip's `strip_entries`, a station's `radio_entries`.
- **Whose entries**: library views `LibraryContextEntry` (label in `library_entry_view`, `takes_selection`); the queue `QueueContextEntry` (the shared ones as `Library(..)`); the strip `StripContextEntry`; stations `RadioContextEntry`; playlist parents add `PlaylistContextEntry`. A view keeps only its own entries in its own action enum: Remove from Playlist, a playlist row's `PlaylistContextEntry`, the Similar tab's whole-list entries (Replace Queue with All Found is `SimilarAction::PlayAll`, played in place). Large artwork panels take a `Vec<PanelMenuEntry<Message>>` built at the call site (widgets-overlays.md).
- **Song rows keep their source** (`SongRow`): Show in File Manager uses the path only on the native API's rows (Songs, album tracks); playlist tracks, Similar results and queue rows ask the server by id, since Navidrome makes up a Subsonic answer's path unless the player reports real paths. Artists' `batch_rows` puts a section header's albums in its place, once each; a header alone offers only `section_menu()`'s batch entries.
- **Show Songs / Hide Songs, Show Albums / Hide Albums** (`LibraryContextEntry::Unfold`) stand first in the panel group of a parent row, in lists only: `*Page::list_menu(open)` = `with_unfold(&parent_menu(), RowHolds::_, open)`. The page runs it as `FocusAndExpand(row)`, and `is_expand_action` gives it the sound of Shift+Enter.
- Expansion views read their menus from `*Page::parent_menu()` / `child_menu()`. `update/tests/row_menus.rs` walks every offered entry (each acts) and every view's menus (a batch entry takes the ticked rows or the clicked one; a single-row entry acts as with nothing ticked and keeps the ticks).
- **Quick Add** (`quick_add_to_playlist` on and a default playlist set): `AddToDefaultPlaylist` ("Add to "<name>"") stands right above Add to Playlist in every menu that has it. No builder lists it: `with_quick_add` puts it in as the menu is drawn (`wrap_with_library_menu`, the queue's `queue_menu`) from `RowMenus::quick_add`, which `Nokkvi::row_menus()` fills and every view's `menus` field carries beside the open menu. The entry takes its target along (`quick_add_target`, read at the pick) as `PlaylistsFetchedForAddToPlaylist::quick_add`; Add to Playlist sends none, so it always asks. A default that turned smart or vanished toasts and opens the dialog. Its saved name follows a rename when the playlists load and at every add from a row menu (`follow_default_playlist_name`).
- **Show Plays** (`ShowPlays`, song rows, the strip and the artists of Stats; opens History on that song: ui-history.md) is listed by the builders and taken out as a menu is drawn (`offered`, from `RowMenus::play_log`; the strip's `StripOffers`) where the server keeps no play log.
- **Remove Duplicates** (queue and editor row menus, under Remove from Queue / Playlist) acts on the whole list, never the clicked row or the selection; its toast text is `components::duplicates_removed_text`.

## Instant Mix

`LibraryContextEntry::InstantMix` (queue rows through `QueueContextEntry::Library`, the strip's `StripContextEntry::InstantMix`; `update/instant_mix.rs`): a mix of songs like the row replaces the queue and plays, with no panel (Find Similar is the browse-first twin). It sits under Shuffle Play on every row that has one, and on playlist rows, Similar results, queue rows and the now-playing strip; not in the playlist editor, not on stations.

- **One way to ask**: a row menu sends `RowAction::InstantMix(MixRequest)` (`row_menu::mix_request`: the rows' Trawl seeds; queue rows by song id, `MixRequest::for_queue_rows`), run by `Nokkvi::start_instant_mix`, which Harbour's row uses too. The key (Ctrl+M, `ExitOnly` in Theater Mode) and `nokkvi instant-mix` send the menu's own message for the focused row (`focused_mix_ask`: one of the ticked rows when there are some, which keeps the selection whole; exhaustive over `View`).
- **Two phases**: the ask sets the busy flag (`harbour.instant_mix_building`, one build app-wide; a second ask toasts) and a sticky toast keyed `BUILDING_TOAST_KEY`, and resolves the mix through `shell_task` with nothing else changed. `InstantMixMessage::Resolved` takes the toast down, then plays through `queue_play_task_settled` (the play prologue runs only here), toasts why not, or drops a mix the user outran (`mix_still_wanted`: no `guard_play_action` and no other station since the ask, which the `MixTicket` carries, and no play waiting for a list's row). A session end dismisses the toast in `reset_session_state`, since the answer is dropped with the session. A build is bounded by `MIX_BUILD_BUDGET` (`within_budget`): the API client sets no read timeout, and one stuck build would lock every later ask.
- **How it lands**: a mix for ONE song plays that song first (`lone_song`, `mix_queue`) unless `MixRequest::lead_with_seed` is false (Harbour's pre-drawn picks: a lone pick is a song just heard). When the seed is the queue's current song at the ask (`mix_current_song`: loaded, playing or paused, queue mode) or has become it by the landing, that row keeps its place and the mix replaces the rest (`AppService::continue_with_mix`), resumed if it was paused at the ask and still is: restarted from 0:00 it lost its position and counted a second play. The landing goes to the Queue view only while the user is still on the view they asked from and never in Theater Mode (`MixTicket::landed_message`). A multi-selection is one mix (backend-queue.md "Instant mix").
