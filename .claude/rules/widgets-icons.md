---
paths:
  - "src/embedded_svg.rs"
  - "build.rs"
  - "assets/{icons,icons-phosphor}/**"
---

# Widgets: SVG Icons (`embedded_svg.rs`)

`build.rs` walks **both** `assets/icons/` (Lucide, the path every view references) and `assets/icons-phosphor/`, emitting one `lookup()` + `KNOWN_PATHS` under `OUT_DIR`. A new Lucide icon also needs its Phosphor file and a `NAME_MAP` row (the `icon_name_map_*` tests enforce both).

`get_svg(path)` adds the icon-set layer (`IconSet`, on the `theme::icon_set()` atomic, default Phosphor):

- **Phosphor**: remaps a Lucide path through `NAME_MAP` (sorted, binary-searched). A mapped-but-missing Phosphor file **falls through to the Lucide content**, not to `play.svg`. Entries use the Regular weight, except the filled transport + rating glyphs (`play`, `pause`, `skip-back`, `skip-forward`, `heart-filled`, `star-filled`), which resolve to Fill on purpose.
- **Lucide**: skips the remap.
- A path with no entry returns `play.svg` with a warn log; `all_svg_paths_in_source_are_registered` exists to catch that.

Every icon follows the set through `get_svg`. The boat's drop-anchor sprite is a cached handle, so `set_icon_set` bumps `theme_generation()` to rebuild it; `anchor_svg_ring_top_fraction()` is set-specific (the rope hook sits at a different height in each glyph).

`themed_logo_svg()` rewrites the longship logo's fills through role accessors (`logo_body()`, `logo_shields()`, `logo_wood()`), all read from the theme's DARK palette, so the mark is the same in light and dark mode; the near-black outline (`LOGO_TOKEN_OUTLINE`) stays fixed. `themed_boat_svg_painted()` reshapes the same logo for the Lines boat.
