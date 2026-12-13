---
paths:
  - "src/theme/**"
  - "src/widgets/**"
  - "src/views/**"
  - "src/app_view.rs"
  - "src/update/cross_pane_drag.rs"
---

# Gotchas: Theme & Accent

Dynamic-accent internals and theme tests: gotchas/dynamic-accent.md.

- **A filled accent surface is `accent_fill()` with `on_accent_fill()` ink, never `bg0_hard()` or `fg*()`**: under the dynamic accent the fill shade only clears 3:1 against the chrome, so `bg0_hard()` ink on it can drop under AA, and a light fill on a dark palette hides `fg0()`. `on_accent_fill()` clears 4.5:1 on BOTH fill shades. A one-off fill with its own ink can use `legible_text_on(fill)` instead (≥ 4.58:1 always; the dialog check mark and the drag badge do). An opaque accent `selection` under `fg0()` text in a `text_input` uses `selection_color()`.
- **Accent TEXT stays on `accent()` / `accent_bright()`**: the text shade (4.5:1 against `bg0_hard`..`bg2` under the dynamic accent). Moving a text site to `accent_fill()` drops it to the fill floor.
- **`hover_tint_on_accent()` measures, it does not key on the mode**: it returns whichever of `bg0_hard()` / `fg0()` contrasts more with the `accent_fill()` fill (the surfaces that opt in via `on_accent_surface` are fill-shade surfaces).
- **Text drawn over `fg0` text that must stand out is marked by hue, not lightness**: on every shipped theme the accent sits at or below the lightness of dimmed text, so a grey cover accent drew the active lyric line as a dimmed one. It takes the lyric line's hue check (gotchas/dynamic-accent.md).
- **A test that reads the live accent** (or anything derived from it, like `selected_fill_resolved()` or a `SlotListSlotStyle`) more than once and compares takes `THEME_MODE_LOCK`, or a concurrent accent test can swap it in between.
