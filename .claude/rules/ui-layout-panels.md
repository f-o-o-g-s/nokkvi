---
paths:
  - "src/update/layout.rs"
  - "src/layout_view.rs"
  - "src/app_view.rs"
  - "src/update/tests/layout.rs"
  - "src/update/browsing_panel.rs"
  - "src/state/track_info.rs"
---

# Panels: the browsing panel and Track Info

The model, focus and visibility rules, and the index of the other panel files, are in `ui-layout.md`.

## The browsing panel

- The Ctrl+E browsing panel splits whatever pane the queue is in, where that pane is at least `SPLIT_IN_PANE_MIN_WIDTH` wide (`queue_pane_fits_split`). In a narrower one the split view takes the whole content area while the queue has the keyboard (`split_zoomed`, a term of `layout_active`), and closes when the keyboard leaves the queue (`close_zoomed_split`). `split_view_active` and `queue_pane_width` read the same test. Its library tabs leave out a view on screen in a pane (`browsing_tab_allowed`; `reconcile_browsing_tab` moves it off one that just got a pane), and a jump lands in it only from the queue and onto a tab it may show (`jump_lands_in_browsing_pane`).
- A press in either half gives it the keyboard (`PressFirst` in `split_view_content`, `SplitViewMessage::PanePressed`), before the pressed row acts. `current_view` stays the queue (or the editor) while the library half has the keys, so a key that edits the list beside it asks `focused_browsing_tab()` first (Ctrl+D, Move Track).
- Only the panel's own tab turns a play into an add: `library_play_adds_to_queue(view)` takes the view the action came from (ui-views.md "Enter on a row").
- **Rows drag from a library pane into the queue**: with the queue on screen in a pane, a press on a row of a Songs / Albums / Artists / Genres pane arms the cross-pane drag as the browsing panel's tab does (`hovered_drag_source`), and the drop runs that view's `AddCenterToQueue` at the hovered queue slot.

## Track Info

**Track Info** (`PanelKind::TrackInfo`, `track_info_pane`) is the playing song as a heading (`track_info_lines`: title / artist / album, or station / ICY title / ICY artist) and, in a pane at least `TRACK_INFO_TABLE_MIN_HEIGHT` tall, the rows Get Info lists (`InfoModalItem::from_song(..).properties()` less the heading's three) in a read-only table that scrolls. `track_info_lists_details` is the one test both the view and the fetch read. The rows are fetched fresh per song (`/api/song`) into `Nokkvi.track_info`: `track_info_tick`, at the end of every playback tick, asks when the panel lists details and lacks the playing song's, so a song change, the panel coming on screen and a pane dragged taller need no hook; `TrackInfoLoaded` lands only for the song still shown; `handle_library_changed` marks the rows stale when the server names the song. A station lists its stream with no request. It is no `PlayingSurface` and no list (Ctrl+Arrow steps over it). A click on the heading sends `Message::StripClicked`, and a right-click opens the strip's menu under the panel's own id (`wrap_strip_context_menu_as`), since the strip can be on screen beside it.
