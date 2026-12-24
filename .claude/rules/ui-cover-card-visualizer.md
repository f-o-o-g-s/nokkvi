---
paths:
  - "src/widgets/cover_card/visualizer.rs"
  - "src/widgets/cover_card/ground.rs"
---

# The visualizer inside the Now Playing card

Placement `now_playing_card` (Bars and Lines, each its own) draws the visualizer in the card itself (`widgets/cover_card/visualizer.rs`), so it follows the card to any pane or cover. `Nokkvi::visualizer_slots` routes it: the lifted card or a card pane on screen takes it, a Visualizer pane claims it first, and with no card it goes over the cover.

- **Two spots** (`CardVisualizer::spot`): a card whose cover sits above the controls draws it on that cover at full strength (`card_over_cover`, on by default) or behind everything; a card whose cover sits beside the controls always draws it behind. The band is `card_height_percent` of the cover or of the card, a setting apart from `height_percent`, which is sized for the big cover.
- **Behind text it is dimmed by its colours**: `legible_share` walks up to the first strength at which a bar colour would take the small text under its contrast (4.5, or 3.0 on Frosted, whose picture already sits near the limit), held between `LEAST_SHARE` and `MOST_SHARE`. It multiplies the Opacity setting. `Visualizer::plain()` leaves out what draws past that strength: bloom, glow, flash, beat, film, the Reflection's near-opaque water and the Horizon's stacked rows. A new effect that adds light or a ground joins that list; Trails and Echo take the max of two pixels and stay.
- **A scaled card** (`widgets::scaled`) hands the shader bounds already multiplied, so the card passes `drawn_at(scale)` and sizes its bar count from the scaled width.
- **The sliding lifted card fades it** (`shown`): a clipped canvas squeezes the offscreen picture instead of cutting it. A card fully hidden asks for no frames (`visualizer_drawn_nowhere`).
- **The layer is always there** (a `Space` when unused), because `Stack` matches its children by position. The boat is not drawn in the card.
- **The card's menus** list Placement for the mode that is on, and Draw Over the Card's Cover while the placement is the card's (`card_visualizer_groups`); both write through `handle_visualizer_config_write`, and Reset to Defaults covers them.
