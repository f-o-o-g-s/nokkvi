---
paths:
  - "src/app_view.rs"
  - "src/widgets/base_slot_list_layout.rs"
  - "src/update/boat.rs"
  - "src/update/tests/{redesign_chrome,boat}.rs"
---

# Artwork Bleed (Lowered Player Bar)

When the current view renders its artwork column beside the list (Horizontal; never in split-view or Theater Mode), `home_view` lowers the player bar: `Nokkvi::lowered_player_bar_width` resolves the list's width from the same config the view builds (`horizontal_artwork_side_width` mirrors the render, for a column the window's full height), and `dock_chrome` stacks the top chrome (the top nav bar and/or the Metadata Strip row) and the player bar over `main_content` at that width, so the artwork runs the window's full height beside them in every nav layout and strip mode. The bar is lowered only while both bars are at home (`chrome_is_home`; the pane layout can dock either elsewhere); `lowered_list_width` is that width without asking where the player is.

- **The view leaves room through `ArtworkBleed`** (`Nokkvi::artwork_bleed` → `*ViewData.bleed` → `BaseSlotListLayoutConfig.bleed`): `top` is the band the list keeps empty for the docked top chrome (`slot_list::top_chrome_height()`), `bottom` pins the list column's width and ends it with a band as tall as the bar's reserve (`player_bar_reserve()`: 0 while Over the Cover lifts the bar, which then draws in a layer of its own). `chrome_height_with_header` is built on the same `top_chrome_height()` plus that reserve, so the list keeps its rows. Probe configs and split-view pass `ArtworkBleed::NONE`.
- **One tree shape**: every nav layout docks through `dock_chrome`, whose widget tree is the same lowered or not and has a fixed place for each bar on each edge (`WindowBars`), so the nav's, the strip's and the bar's state survive a flip. The lowered nav and bar lay out against their own width (the nav's breakpoints, the bar's mode culling and width gates).
- **The chrome riding on the bar shares its x-range**, `Nokkvi::bottom_chrome_span` (clear of the sidebar; beside the artwork column only as wide as the lowered bar): `toast_insets` derives from it, and the bottom-band visualizer and its boat (`bottom_band_layers`, the boat's wrap margin in `update/boat.rs`) draw across it, so neither crosses the artwork column.
