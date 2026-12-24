---
paths:
  - "src/widgets/cover_card/visualizer.rs"
  - "src/widgets/cover_card/ground.rs"
---

# The visualizer inside the Now Playing card

Placement `now_playing_card` (each mode its own) draws the visualizer in the card itself (`widgets/cover_card/visualizer.rs`), so it follows the card to any pane or cover. `Nokkvi::visualizer_slots` routes it: the lifted card or a card pane on screen takes it, a Visualizer pane claims it first, and with no card it goes over the cover.

- **Scope and MilkDrop fill a picture** (`PictureVisualizerPlacement`, no bottom band), so they go on the card's own cover in every shape of card, never behind the controls; a card with no room for its cover (`draws_small_cover`) sends them over the big one. Under `MINIATURE` px the Scope is its ring alone (`Visualizer::miniature`). MilkDrop runs only while `milkdrop_panel_visible` counts the card as a panel.
- **Bars and Lines have two spots** (`CardVisualizer::spot`): a card whose cover sits above the controls draws it on that cover at full strength (`card_over_cover`, on by default) or behind everything; a card whose cover sits beside the controls always draws it behind. The band is `card_height_percent` of the cover or of the card, a setting apart from `height_percent`, which is sized for the big cover.
- **Behind text it is dimmed by its colours**: `legible_share` walks up to the first strength at which a shade of the bars (`drawn_shades`: the theme's colours, and what Swell, Pulse and a 3D bar's faces make of them) would take the small text under its contrast (4.6, or 3.0 on Frosted, whose picture already sits near the limit), held between `LEAST_SHARE` and `MOST_SHARE`. The finished scene is multiplied by it once (`scene_strength`, `dim_scene`), on top of the Opacity setting: a share of each coat added up past it wherever two lay on each other (a thick line's joints, a 3D bar's faces). Everywhere else `Visualizer::strength` fades the coats with Opacity and the scene is drawn as it is. `Visualizer::plain()` leaves out what draws past that strength: bloom, glow, flash, beat, film, the Reflection's near-opaque water and the Horizon's stacked rows. A new effect that adds light or a ground joins that list; Trails and Echo take the max of two pixels and stay.
- **The small text over them** takes the stronger of its own ink and the title's a step back (`small_over_bars`): most themes' own is the stronger one, Svalbard's is a dim tier.
- **A scaled card** (`widgets::scaled`) hands the shader bounds already multiplied, so the card passes `drawn_at(scale)` and sizes its bar count from the scaled width.
- **The sliding lifted card fades it** (`shown`): a clipped canvas squeezes the offscreen picture instead of cutting it. A card fully hidden asks for no frames (`visualizer_drawn_nowhere`).
- **The layer is always there** (a `Space` when unused), because `Stack` matches its children by position. The boat is not drawn in the card.
- **MilkDrop's preset controls** (next, previous, choose, lock, favorite, hide) head both of the card's menus while it plays there (`with_card_presets`), as they end a cover panel's menu. The open preset picker holds the lifted card up (`preset_picker_previews_on_the_card`): hidden, it would preview nothing. What a cover changes for MilkDrop (its menu, the lyrics' blurred backdrop) asks `milkdrop_over_cover`, never the mode alone.
- **A menu pick moves every mode** (`place_every_visualizer`, one write and one toast when it fails), so `v` keeps the visualizer where it was put; Scope and MilkDrop go over the cover for Bottom Band. The Settings rows still place each mode alone.
- **The card's menus** list Placement, ticked for the mode that is on, and Draw Over the Card's Cover while the placement is the card's (`card_visualizer_groups`; Scope and MilkDrop have Placement alone, with two choices); the other rows write through `handle_visualizer_config_write`, and Reset to Defaults covers them.
