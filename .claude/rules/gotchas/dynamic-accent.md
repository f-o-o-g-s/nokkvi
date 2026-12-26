---
paths:
  - "src/theme/**"
  - "src/{theme_config,test_helpers}.rs"
  - "src/state/dynamic_accent.rs"
  - "src/update/dynamic_accent.rs"
  - "src/update/tests/{dynamic_accent,redesign_chrome,settings,milkdrop}.rs"
---

# Gotchas: Dynamic Accent & Theme Tests

How a filled or accented surface picks its colors: gotchas/theme-accent.md.

- **The active lyric line is marked by hue, not lightness**: `lyrics_accent()` reads the `AccentRoles.lyrics` role, which `dynamic_accent::apply` sets to the theme's own accent whenever the cover's `lyric_line_hue` (the smaller of its hue separation from `fg0` and its own chroma) misses `LYRICS_HUE_SEPARATION`; `every_theme_marks_the_lyric_line_by_hue` pins that every shipped accent clears it. Separation alone is not enough: a grey line sits a tinted `fg0`'s whole chroma away from it, so grey covers kept a grey line on about half the shipped themes.
- **Picking or editing a theme leaves both switches alone; nokkvi says what the cover hides**: `CoverFollow::note()` is the one wording for the pick's toast (`apply_theme_preset`) and the Browse Themes subtitle, and it follows the switches, not a playing cover, since many pick a theme before they play anything. A theme file edited by hand gets `hidden_edit_notice()` once a run (`theme_file_edited`; a tool may rewrite the theme all day), judged `THEME_EDIT_SETTLE_TICKS` after its last reload against the theme before its first: an editor that empties the file before writing makes nokkvi read the default theme in between. Switching off on a pick was rejected 2026-12-25: shipped-on and chosen-on are the same `true`, so it would undo a choice.
- **`read_dark_color` is the theme file's palette, not the one on screen**: it skips the dynamic accent on purpose. Cover colours reach a themed MilkDrop preset only through `cover_milkdrop()` (Visualizer From Album Art), and the logo is a per-theme mark, so following the accent alone never rebuilds a preset or recolors the logo.
- **A palette is only shown against the artwork handle it was read from**: `DynamicAccentState.seeds` stores `(handle id, palette)` and the tick requires that id to still be the album's mini or large handle. That lets a late `AccentExtracted` be cached without a staleness check, makes a refreshed cover re-read, and stops the large cover landing after the mini from re-reading the album mid-track.
- **The UI test binary always runs on the built-in default theme** (`load_active_theme_file` under `cfg(test)`, which also skips seeding the user's themes dir), so a palette comparison can't pass on the runner's theme and fail on the others. An invariant that must hold on every palette sweeps `theme::tests::all_builtin_palettes` (the pure functions take the palette as arguments); never lean on the live theme for it.
- **A test that lets cover colors reach `theme::set_cover_colors` takes `THEME_MODE_LOCK` and leaves the global cleared** (its test shorthand `set_dynamic_accent` too): the overlay is process-global like the other theme state. `Nokkvi::dynamic_accent_show` only writes `None` back from the app that set a palette (`DynamicAccentState.applied`), so the unrelated tests that tick a default app never touch it. A test that reads the live accent more than once takes the lock too (gotchas/theme-accent.md).
