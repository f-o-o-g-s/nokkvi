---
paths:
  - "src/widgets/cover_card/visualizer.rs"
  - "src/widgets/cover_card/ground.rs"
---

# The visualizer inside the Now Playing card

Placement `now_playing_card` (each mode its own) draws the visualizer in the card itself (`widgets/cover_card/visualizer.rs`), so it follows the card to any pane, dock or cover. `Nokkvi::visualizer_slots` routes it: the lifted, the docked or the pane's card on screen takes it, a Visualizer pane claims it first, and with no card, or Theater Mode's, it goes over the cover.

- **Scope and MilkDrop fill a picture** (`PictureVisualizerPlacement`, no bottom band), so they go on the card's own cover in every shape of card, never behind the controls; a card with no room for its cover (`draws_small_cover`) sends them over the big one. Drawn under `MINIATURE` px the Scope is its ring alone (`Visualizer::miniature`). MilkDrop runs only while `milkdrop_panel_visible` counts the card as a panel.
- **Bars and Lines have two spots** (`CardVisualizer::spot`): on the cover at full strength where it sits above the controls (`card_over_cover`, on by default), else behind everything. The band is `card_height_percent` of the cover or of the card, a setting apart from `height_percent`, which is sized for the big cover.
- **Behind text it is dimmed by its colours**: `legible_share` finds the most strength at which every shade of the bars (`drawn_shades`) still leaves the small text its contrast, held between `LEAST_SHARE` and `MOST_SHARE`. The finished scene is multiplied by it once (`scene_strength`, `dim_scene`), on top of the Opacity setting: a share of each coat added up past it wherever two lay on each other. Everywhere else `Visualizer::strength` fades the coats with Opacity. **`Visualizer::plain()` leaves out what draws past that strength** (bloom, glow, flash, beat, film, the Reflection's water, the Horizon's stacked rows): a new effect that adds light or a ground joins that list; Trails and Echo take the max of two pixels and stay.
- **The small text over them** takes the stronger of its own ink and the title's a step back (`small_over_bars`).
- **A scaled card** (`widgets::scaled`) hands the shader bounds already multiplied, so the card passes `drawn_at(scale)` and sizes its bar count from the scaled width.
- **The sliding lifted card fades it** (`shown`): the finished picture is put at the top left of what the clip leaves of its canvas (`render` in `shader.rs`), so on a card that leaves through its cover's top the bars would stand still, cut at the bottom. MilkDrop is placed by its own bounds and only cut, so it slides along unfaded. A card fully hidden asks for no frames (`visualizer_drawn_nowhere`).
- **The layer is always there** (a `Space` when unused), because `Stack` matches its children by position. The boat is not drawn in the card.
- **MilkDrop's preset controls** head both of the card's menus while it plays there (`with_card_presets`). The open preset picker holds the lifted card up (`preset_picker_previews_on_the_card`): hidden, it would preview nothing. What a cover changes for MilkDrop (its menu, the lyrics' blurred backdrop) asks `milkdrop_over_cover`, never the mode alone.
- **A menu pick moves every mode** (`place_every_visualizer`, one write and one toast when it fails), so `v` keeps the visualizer where it was put; Scope and MilkDrop go over the cover for Bottom Band, and Reset to Defaults moves them all too (`every_visualizer_is_at`). The Settings rows still place each mode alone.
- **The card's menus** list Placement, ticked for the mode that is on, and Draw Over the Card's Cover only while it has something to choose (`card_visualizer_groups`, `stacks_small_cover`), and neither while a Visualizer pane has every mode; the other rows write through `handle_visualizer_config_write`.
