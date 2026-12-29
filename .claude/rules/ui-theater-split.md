---
paths:
  - "src/{state,update,update/tests}/theater_split.rs"
  - "src/update/theater_card.rs"
  - "src/widgets/theater_light.{rs,wgsl}"
  - "src/widgets/lyrics_viewport.rs"
---

# Theater Mode's Split

While the playing song's words show in Theater Mode, the cover stands on the left and the words on the right, over a slow light in the cover's colors. Theater Lyrics (`TheaterLyrics`: Beside the Cover, the default, or On the Cover, the look before it) turns it off. Files: `update/theater_split.rs` (when it opens, the geometry, the light's colors), `state/theater_split.rs` (the moves), `widgets/theater_light.{rs,wgsl}` (the light), `Nokkvi::theater_stage` (what is drawn). The rest of Theater Mode: ui-theater.md.

## When

- **`theater_split_places()` says whether this window can split at all** (Theater Mode up, the setting, a cover on show, a queue song, room for both by `split_places`); **`theater_split_target(now)` whether it should be split now**: the song's words show (`lyrics_layer_wanted` with a matched sheet that has lines), or it is open and waits (`SplitHold`: a lookup up to `LOOKUP_HOLD`, a stopped player up to `STOPPED_HOLD`, each song's lookup from its own start). Waiting only ever keeps it open: opening for a lookup that finds nothing would swing the cover out and back.
- `theater::tick` steps it (`step_theater_split`) ahead of the chrome. Entering snaps it (`snap_theater_split`: no move, nothing kept of the last visit's words or colors, the cover's colors read ahead by `dynamic_accent_tick` where they are known, a light clock from anywhere in `LIGHT_ROUND`, or every entry would show the same threads); leaving drops it.
- **While a window can split, the panel under it gets no sheet** (`playing_lyrics`), so its cover is neither frosted nor dimmed while a lookup runs. A lookup that found nothing is the exception: Lyrics On shows its note there.
- A lookup is for the song it was asked for, wherever the queue is by then (`dispatch_lyrics_resolve`); a song gone from the queue answers nothing, never "none found", which would close the split.
- Toggle Lyrics in Auto counts an open split as showing lyrics, waiting or not.

## Drawing

- **One clock**: everything drawn reads `TheaterSplit::drawn_at`, the last step's time, and `theater_split_in_motion` asks for the next frame by it. On a clock of its own, a move's last frame drew it nearly done and, paused, no other came.
- `theater_stage` (as `theater_layer`) is one layer of `theater_view`'s fixed `Stack`, every layer of it in an `OverflowPin` (gotchas/view-tree.md "A `Stack` places no layer"): the background, the words, then the cover on top of them. The panel stays under it and draws no visualizer while the split shows (one pipeline each: ui-layout-panels-covers.md "One panel draws the over-cover visualizer").
- **The words and the cover never cross**: closing, the words are gone (`WORDS_OUT`) before the cover's edge gets to them; opening, they wait for it to pass (`WORDS_WAIT`).
- **The visualizer never sees a moving size**: Bars, Lines and Scope draw on the cover at rest and step out while it moves. A bottom band would cross the words, so it plays on the cover too (`visualizer_slots_for`). MilkDrop fills the window behind both, darkened under the words (`words_clearing`). Its presets are dark, so there the words are pale on dark under a light theme too (`split_ink`).
- At a song change the old words leave in `SHEET_OUT_MS` whatever the crossfade's length, and the new ones come in over `SHEET_IN` (`LyricsPanelData::arrival`, theirs alone; `opacity` is the whole sheet's).
- **The sheet is the Queue's at `SheetFit::Column`**: sized by the column, each line its own height, a wrapped line balanced. Its colors are `SheetInk`; the sung line is `theme::ink_that_stands_out` (10:1). A new song's words count as not yet come in until a step has shown them (`sheet_arrival`), or they flash at full strength for a frame.
- **The card** is that of the cover beside the words (`CardRoom::PlainCover`: no small copy of the picture it lies on). It takes its new room at once and rides along with the cover. Which player it is goes by the window, split or not. The exit icon and the toasts keep to the window.
- Theater Mode's right-click menu starts its settings with Theater Lyrics, leaves out the cover's fit rows while split (they shape a cover that fills the window) and keeps MilkDrop's rows, which the panel under the split would else lose (`playing_panel_menu`).

## The light

- **The shader is written from Harbour's** (`caustic_at` / `vnoise`, harbour_light.wgsl): thin threads where two noises are equal. The macOS port's streaks shader is adapted from a Shadertoy of unknown license: keep it out of the tree.
- A thread dims where its noises run level but never goes out (`BORN_LEAST`, `PATCH_LOW`): a gap reads as a drawing fault. Threads and ground are dimmer across the words' column.
- **Its colors come from the cover's palette, whatever its own lightness** (`light_colors`), read also with both cover-color settings off (`dynamic_accent_tick`; the theme keeps its colors then). A dark yellow is mud, so it leans to amber or green (`clear_of_olive`); a black-and-white cover gives grey threads.
- Light or dark goes by the words' ink (`light_is_day`), never by the light mode: six shipped themes have no light colors.
- **It runs with the music.** Paused it coasts to rest (`LIGHT_COAST`) and asks for no frame (`theater_split_in_motion`); a color, theme or song that changes meanwhile still gets its frames (`theater_light_current`). A gap between frames counts as at most 0.1 s, so a hidden window's light goes on from where it was.
