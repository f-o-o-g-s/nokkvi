---
paths:
  - "src/widgets/cover_card/{ground,mod,tests}.rs"
  - "src/update/cover_card.rs"
---

# The Now Playing card's ground (Card Surface), ink and layers

What the card is drawn on and in (`widgets/cover_card/ground.rs`) and the work its ground needs (`update/cover_card.rs`). Where the card sits is ui-cover-card.md; its rows ui-cover-card-rows.md. `cover_card_in_use()` (lifted in the Card style, withheld by the editor too, or a card pane drawn) gates the work its ground needs; `cover_card_style()` is the card's one gate (ui-cover-card.md).

## The ground (Card Surface)

- `settings.player_bar_card_surface` (`CoverCardSurface`: `Tinted`, the default, `Frosted` or `Theme`), a Settings row under the style row, shown for the Card style and while the layout holds a Now Playing Card pane (settings-view.md); on the card's own menu and the card pane's, not the bar's or the cover's. `cover_card_ground` (app_view.rs) picks `CardGround::Tinted { color, shown }`, `Frosted(FrostedCover)` or `Theme`. `cover_card_ground_task`, from the 100 ms tick, runs the surface's own work: the tint's read, or the full-size ask and the frost job.
- **Tinted** is the playing cover's main colour (`CoverPalette::primary`) at Oklch L 0.27 in dark mode, 0.90 in light, keeping its share of chroma (`AccentSeed::tone`), with chroma held to `TINT_WARM_CHROMA` on warm hues (`warm_weight`: 40-120° with a 10° ramp at each end; orange and yellow went rust and olive). Opaque: a translucent ground let the visualizer's bricks and the cover's lettering read through.
- **The tint is read as the dynamic accent reads a cover** (`update/cover_card.rs`; `cover_card_tint_task`, level-set from the tick, only while the card is in use on Tinted): nothing while the slot (`artwork.cover_card_tint`) or the job on its way (`cover_card_tint_pending`) holds this cover from either cached size; the accent's palette where `dynamic_accent.seeds` has read this cover; else the mini through the shared `cover_job`. `handle_cover_card_tint_ready` clears the guard for its own job and lands only for the cover playing now. A failed read lands as no tint (Theme).
- **Over a cover that is not the playing one, Tinted is Theme** (`host_shows_playing_cover(host)` false: Browsing Art following a view shows the view's album), and Frosted keeps its own frost and small cover: the card shows its own cover, so nothing under it names the wrong album. Floating, and in a pane, both keep the setting: no picture under them contradicts the colour, which names the song the card shows.
- **The fade**: a new cover's tint fades in over the Theme ground in `GROUND_FADE` (200 ms) from its arrival (`cover_card_ground_shown`; `cover_card_fading` asks for frames, also for a Frosted fade). Another reading of the same cover keeps its arrival, so it never fades in twice. Across two covers: the old tint, Theme until the new tint lands, then the fade. Frosted does not dip through Theme: the old cover stays whole until the new one fades in over it (ui-cover-card-frosted.md).

## Ink, corners and layers

- **Corners** take `ui_radius_lg_player()` (player chrome); the small cover `ui_radius_md_player()`, a step under. Flat mode squares the card, the frost and the small cover alike.
- **The ink** (`Ink::on(surface)`): on Tinted and Theme the theme's own tiers (`fg0` title, `fg2` small text, `fg4` dimmed skips), the ground keeping them legible. On Frosted those tiers are too dim for a picture (the ground would have to go near black), so everything takes `fg0`: the title whole, the subtitle, times and icons at 82 % under light text and whole under dark (`cover_frost::small_ink`), the seek bar's unplayed part, the volume rail and a station's line at `FROSTED_TRACK` (20 %: at 30 % played and unplayed nearly match on a bright ground).
- **A fixed layer count**: `GROUND_LAYERS` (4) ground layers (Theme ground with the shadow, the picture or tint underneath, the one fading in over it, the rim), then the rows, then the small cover, whatever the surface and wherever the small cover sits (beside, above, or a `Space`), so a ground change, a surface change or a pane crossing the stacking step never moves the rows' widget state (a marquee, a slider drag; gotchas/view-tree.md "`Stack` diffs by position"). `a_volume_drag_outlives_a_step_of_the_card` presses the slider, re-diffs the card stacked and on Tinted, and releases.
- **The small cover is a `Stack` of its own** (`small_cover`): the plain tile with the placeholder glyph (the radio tower for a station, a disc otherwise, fading out as a picture fades in), the picture underneath, the picture fading in, the rim. iced draws a layer's boxes before its pictures, so a rim on the picture's layer would hide under it. The tile is always there on Frosted, so the card never changes size when a cover is slow or missing.

## Frosted

- **The ground is the whole playing cover, blurred, with the cover sharp and small beside the rows** (`CardGround::Frosted(FrostedCover)`, drawn by `ground_layers` and `small_cover`; the widget's side is above and in ui-cover-card-geometry.md). How the pictures are made, held, faded and keyed is in ui-cover-card-frosted.md, which loads with `cover_frost.rs` and `update/cover_card.rs`.
