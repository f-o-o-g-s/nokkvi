---
paths:
  - "src/widgets/cover_card/{geometry,mod,tests}.rs"
---

# The Now Playing card's geometry: its body, steps and place

The card's sizes and its place on a cover or in a pane. Every size and step is a constant or function in `widgets/cover_card/geometry.rs`, whose doc comments give the numbers; this file is what has to stay true of them. Which cover hosts it: ui-cover-card.md "Geometry: on the cover, not the host"; what it draws: ui-cover-card-rows.md.

## Its body and width steps

- **The card is one size on every Card Surface**: nothing in `geometry.rs` takes a `CoverCardSurface` (`the_card_is_the_same_size_on_every_surface`). Keep the surface out of it.
- **`card_body(room)` is the one answer** the card's size, its drawing and `draws_small_cover` read. A step decided anywhere else drifts from the drawing.
- **Width steps go by the cover's logical width**, in a pane by that of the cover such a card would be inset in (`CardRoom::cover_width`): compact rows, no album and the volume's icon alone; then tight padding; then shuffle and repeat into the ⋯.
- **As the card narrows, the volume's slider goes to its icon first, then the small cover (the slider comes back), and only then a control.** Both steps come from the rows' width against `Metrics::transport_needs(side)`, never a typed number, so they follow the play button's size. The small cover never costs the card a cover to sit on (`the_card_fits_wherever_its_compact_rows_do`).
- **The song row holds both its lines** (`the_song_row_holds_both_its_lines`): `MarqueeText` clips to the height it is given, so a shorter row cuts the tails off g, p and y with no error. Take the height from the row gaps, or the card and `PANE_MIN_CARD` grow.
- **Nothing gives way to the song's stars, and the card never grows for them** (`stars_fit`, the one answer for the drawing and its tests): they show while the title keeps `STARS_TITLE_FLOOR`, low enough to hold them across the small cover's step (`the_stars_never_blink_as_a_cover_widens`; with the app menu on the row they still give way just past it). `card_body` knows neither the app menu, the ⋯, the mode keys nor the song: those are `Extras`, by the settings alone. `corner_width` is what stands right of the title.
- **`Seats` is the one place that knows where each control stands** (`in_rows`, `in_short_rows`, `in_columns`), and `controls` in `mod.rs` draws each part into its seat (ui-cover-card-rows.md "One widget places the controls"): a part moves by its seat, never by a second layout. The mode keys' seats: ui-cover-card-keys.md.
- **A short cover takes the compact card**, its gutters shrinking to `CARD_MIN_GUTTER`; the width alone still decides the album and the volume slider.

## On a cover

- **One function places it**: `card_slid_rect(cover, position, gutter, offset)` (Theater Mode's gutter is its own, ui-theater.md "The card"). The drawing (`cover_card_layer` in `app_view.rs`: its outer `OverflowPin` and its `PointerGate` box are the clip) and the pointer's tests (`cover_card_rect`) both read it and `card_clip`; a second copy drifts.
- **A hidden card is gone by its height, its gutter AND its shadow's reach** (`card_halo`, read from `card_shadow`): iced draws a container whose bounds overlap its clip by any amount, so a card stopped on the edge left its shadow there for as long as it was hidden.
- **Middle drops out of its own slot** (its rest rect grown by the shadow's reach, cut to the cover), so it sweeps nothing else on the cover. Rising from the cover's bottom edge was rejected: far more travel in the same slide, over the theater icon and Browsing Art's pill.

## In a pane

- **A card pane's card fills its pane and grows with it**: `in_pane(card)`, given `Nokkvi::card_pane_rect`'s size, → `(CardRoom::Pane { size, form }, scale)`, drawn through `Scaled` at `player_bar_scale()`, at the largest scale (1 to `PANE_SCALE_MAX`) that keeps every control and the small cover; a smaller pane takes the width steps.
- **Its margin is `PANE_MARGIN` on each side that ends at the window, a bar, the sidebar, tabs or the editor's title bar, and none where another pane is beyond it** (the grid's gap is the space there). `Nokkvi::card_pane_margin` is the one answer for the drawing (`pane_frame`), the fit and the pane's minimum, so it reads the splits, never fitted sizes. The least pane is `PANE_MIN_CARD` plus that margin (ui-layout-bars.md).
- **The card stacks (small cover above the rows) in a pane at least as tall as wide, or too narrow for the cover beside them**, with the height for a small cover as tall as the rows (`stacked_body`); without it, `in_pane` falls back to the card beside the rows. A bigger stacked pane grows the cover first, then the scale. A card on a cover never stacks (`the_card_over_a_cover_never_stacks`).
- **The wide form: three columns** (`wide_body`, `Columns`), from the width where every mode key fits in one row beside the middle column: `wide_step(app_menu)` works it out from those parts, never a typed number. `Lines` is the height and the two lines every control centres on, so another height takes the same columns.
- **The short card** (`SHORT_CARD`: one line over the seek row, the small cover at the right) is what any pane or dock lower than `PANE_MIN_CARD` gets, by its height alone, so the docked card and a pane's as low are one card.
  - Up to `wide_step` it is `PaneForm::Short(ShortLine)`, each step holding all before it, from the least title each leaves (`least_title`). The width and the app menu alone decide it, never the song: a station keeps the heart's place empty and moves no control (`no_song_moves_a_control_on_the_short_card`). A new part right of the transport is one variant, one width in `parts` and one floor. The album is named only once a usual one fits after the artist (`names_album`).
  - From `wide_step` it is `PaneForm::ShortWide`: the tall one's columns on `SHORT_WIDE_LINES`, so a window dragged lower moves no control sideways and no key changes size (`the_short_wide_card_keeps_the_wide_ones_columns`). The song's text keeps the room it has at the step however wide the card (`Columns::song_end`), so the heart and stars stand with the song, not at a wide column's far end.
  - `Body::inset` is the padding round its small cover, less than `Body::padding` on the short card alone: read it, never the padding, for anything vertical.
- **The width is tested before the pane's scale, and the form drawn larger wins, a tie going to the wide one** (`in_pane_with`), so a taller pane changes its card once (`a_wide_pane_pulled_taller_changes_its_card_once`). Whether the longship is on the card comes from the theme's flags there (`carries_app_menu`), since the drawing, the pictures and the fit all call `in_pane`.
- **What rides on the player bar rides on the band of its rows** (`rows_in_pane`, in the pane's own pixels; `chrome_rect` adds the margins): the toasts and the bottom band. The pane's top can be the window's, so never the pane's own rect.
- **`in_pane` hands back at least the size it fitted the card to**: dividing a pane by its own scale loses a hair to rounding, and the card blinked compact under a dragged divider (`a_card_pane_with_room_for_the_full_card_never_blinks_compact`).

## At a dock

- **The band is one rule** (`dock_band(card)`): `DOCK_GAP`, the pane grid's gap with a split's hairline in it, on the page's side whichever edge the dock is on, and `PANE_MARGIN` on the other three. So a card docked along the window's bottom sits to the pixel where a card pane at its least height has it. `docked_in(band, edge)` is its rect there; `dock_frame(card, edge)` draws the band.
- A docked card is the card of a pane as big (`CardSite::Dock(card)`, its room `in_pane`'s): no step or size of its own.
