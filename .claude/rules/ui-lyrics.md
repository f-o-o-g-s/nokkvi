---
paths:
  - "src/update/{lyrics,frame,theater}.rs"
  - "src/state/lyrics.rs"
  - "src/views/queue/view.rs"
  - "src/widgets/lyrics_viewport.rs"
  - "src/update/tests/lyrics.rs"
  - "data/src/types/lyrics.rs"
---

# Lyrics (UI)

## Lyrics Overlay

A lyrics layer overlays the now-playing cover (handler `update/lyrics.rs`, state `src/state/lyrics.rs`; resolve pipeline via `Message::LyricsLoader`, `LyricsIndexReady` / `LyricsBlurReady` / `LyricsCoverHeld`). The Lyrics setting is a `LyricsMode`: Off, On, or Auto (the layer only once the playing song's lookup found lyrics; Toggle Lyrics overrides that for the playing song only and never writes the setting). Which gate reads which: gotchas/lyrics.md "Two lyrics gates". It is an **overlay, not a modal**: it renders only when the cover panel shows the now-playing track (`cover_shows_now_playing` in `views/queue/view.rs`), behind a frosted-cover backdrop. In Theater Mode the words stand beside the cover instead (ui-theater-split.md). The panel locks to the playing track's cover while playback runs, and while paused too whenever the layer is up (`QueueViewData::cover_locks_to_playing`); otherwise it follows the centered row, so a pause that unlocked it would drop the sheet. Identity gates: gotchas/lyrics.md "Lyrics overlay identity".

**Two kinds of sheet**, told apart by `LrcDocument.synced` (carried as `LyricsPanelData.synced`):
- **Synced**: the active line is accented and the column glides between lines (`eased_center`), snapping on seek-sized jumps (`LYRICS_SNAP_INDEX_DELTA`).
- **Plain**: untimed lyrics from the server, or LRCLIB's `plainLyrics` when it has nothing synced (never cached to disk). No line is ever accented (gotchas/lyrics.md "A plain lyric sheet's stamps are all"); a flat `PLAIN_BAND_LINES` band carries the eye instead, centred by the pure `drift_center`, so a seek and a wheel notch both jump.

**The per-frame tick (`update/frame.rs`) is the SINGLE publisher of the column center** for both kinds; `clear()` / `promote_next()` park the glide so a new sheet's pre-roll can't republish the previous track's line into the next dissolve.

**Frames run only while something wants them** (`Nokkvi::frames_wanted`, pinned by `update/tests/frame.rs`): a matched sheet following a running transport on a surface that draws it (`lyrics_surface_visible` with `lyrics_layer_wanted`), a visualizer that something on screen draws (`visualizer_drawn_nowhere`) within `VISUALIZER_SETTLE` of the transport, Theater Mode's chrome moving or its split's light (ui-theater-split.md), the lifted bar or card sliding and the card's ground fading (ui-bar-over-cover-motion.md, ui-cover-card-ground.md), the Harbour scene with music or a present user, a lyrics glide or dissolve in flight, or a column center short of `lyrics_center_target`. Plain playback wants none: the seek bar, the marquee and the now-playing glow each ask for their own redraws, so none of them rebuilds the view. `Nokkvi::frame_demand` picks the source: `window::frames()` for anything that tracks the music or the hand, a 60 fps `AMBIENT_FRAME` timer when the Harbour scene alone moves (a frame message rebuilds the whole view, so left on it burned a full core at 120 Hz on an idle Harbour). Everything else that animates requests its own frames in its widget (`shell.request_redraw()` on `RedrawRequested`). The tick drops to `TICK_IDLE` once nothing plays, animates or toasts and only the idle poll arrived within `TICK_LIVELY_HOLD` (`Nokkvi::tick_interval`). A new animation that reads the clock in `draw` does one or the other, or it steps with the tick while paused.

**Word timing** (a TTML / enhanced-LRC sidecar, the server's `cueLine` layer, an enhanced `.lrc` in the store) fills `LrcLine.words`; with Lyrics: Word Highlight (`general.lyrics_word_highlight`: Off / Sweep / Word) not Off, the ACTIVE line of such a sheet keeps the base ink and the sung words are painted over it in accent. The pure input is `LrcLine::word_cursor(line_end, clock_ms)` (data crate, where its tests pin each word's end); the clock is the lyric clock (gotchas/lyrics.md "The lyric clock is not the position"). Lines without word timing, plain sheets, the dissolving sheet and Off render as before.

**The wheel** is the one event the viewport captures, and only over a non-empty plain sheet with a non-zero converted delta; it publishes a LINE delta (`QueueMessage::LyricsWheel`) that returns from `handle_queue`'s pointer-motion fast-path block.

## Lyrics Viewport (widget)

`lyrics_viewport.rs` is an `advanced::Widget` that centres the column on the published center, with a legibility scrim over the cover.

- **Event-transparent by design, with ONE exception**: `mouse_interaction` always returns default, and `update` captures nothing but a `WheelScrolled` over a non-empty PLAIN sheet whose converted delta is non-zero, so the artwork's right-click menu, left-click and every wheel over a synced sheet or the empty state pass through to the panel beneath. The wheel callback is a plain `fn(f32) -> Message` passed BESIDE the panel data (through `lyrics_text_layer` and the two `base_slot_list_layout` panel helpers), never inside `LyricsPanelData`: that struct is built on `Nokkvi` with no message type in scope and must stay `Copy` (the artwork panel rebuilds it inside `responsive` `Fn` closures). It publishes a delta in lines, never an absolute.
- **Word-level highlight**: the active line is drawn in base ink, then the SAME cached paragraph is filled again in `lyrics_accent()`, clipped to per-row rectangles over the sung words (the text pipeline trims glyph quads per pixel, so a front mid-glyph is exact). The boxes come from `measure_words` (`Paragraph::buffer().layout_runs()`, real wrapping, centring and bidi, scaled by the paragraph's `hint_factor()`), cached in `State.active_words`; `accent_fills` is the pure, unit-tested geometry. A cue whose text can't be found in the line falls back to the whole-line accent.
- **Alignment** (`LyricsPanelData.align`): every line, the dissolving sheet and the no-match note are placed by the pure `line_x` from their own `min_bounds()` width and shaped with the matching `align_x`, so a wrapped line's rows follow; the alignment is part of `ShapeKey`, so a switch reshapes. The word boxes are paragraph-relative, so the highlight follows the line.
- **Two fits** (`SheetFit`): `Panel` over a cover (every slot as tall as the tallest line) and `Column` beside it (each line its own height, `Slots`). Positions go through `Slots`, never index × pitch.
- **Text size and fade**: every dimension that scales goes through ONE scale, `lyric_text_scale` = `panel_fit_scale` × Lyrics: Text Size (clamped; zero, the live settings before the saved ones load, reads as 100%), so font, line pitch, padding, inset, halo and sweep bloom all follow it, and `shape_key` carries it: a size change reshapes, a steady panel never does. Past 100% the slot's row cap grows with the size (`slot_row_cap`, in the key), so a line the bigger text wraps further keeps its rows. `falloff_steps` maps Lyrics: Other Lines to the alphas `falloff_at` interpolates (Normal is the `NEAR_ALPHA` / `MID_ALPHA` / `FAR_ALPHA` constants); a plain sheet fades past its band by the same steps.
