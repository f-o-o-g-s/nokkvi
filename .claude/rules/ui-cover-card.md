---
paths:
  - "src/widgets/cover_card.rs"
  - "src/update/cover_card.rs"
  - "src/update/bar_over_cover.rs"
  - "src/update/tests/bar_over_cover.rs"
---

# Over the Cover, style Card: the Now Playing card

`settings.player_bar_over_cover_style` (`OverCoverStyle`: `Card`, the default, or `Bar`; a Settings row under the Over the Cover toggle, shown while it is on) picks what Over the Cover draws on its host. Card draws no player bar there but a panel inset over the cover (`widgets/cover_card.rs`): the song, the seek bar with its times, the transport and the volume. Where it goes and when it shows are the lifted bar's (ui-bar-over-cover.md); this file is what the card changes. `Nokkvi::cover_card_style()` is the one test (the setting on AND the style Card); with the style Bar or the setting off, every card term is gated off.

## What it draws

- **The bar's own view data and messages** (`CoverCardData { bar: &PlayerBarViewData, starred, song_menu, has_local_path, ground, size, cover }` → `Element<PlayerBarMessage>`), so every press runs the bar's handlers. `cover_card_with_menu` wraps it under its own menu ("Its menus").
- **Rows**: the song (title, artist · album, the heart through `StripContextEntry::ToggleStar`, the ≡ where `bar_has_app_menu()`, the ⋯); the seek row (the user's seek style with `ProgressBar::unplayed` in the card's ink, which every style reads through `unplayed_colour`; elapsed and remaining as the card's own labels outside the track, in boxes as wide as the song's widest time); the transport (shuffle and repeat as plain glyphs with the accent pill when on, prev · play · next, the volume icon and slider). Radio: the station and the ICY title, no heart, an inert 2 px line and a LIVE tag for the seek row.
- **The wheel anywhere on the card sets the volume**, as anywhere on the docked bar: the card is wrapped in the bar's own `player_bar::wheel_volume` (one step for the slider, the bar and the card: `volume_slider::wheel_step`); the slider takes its wheel first. A hidden card gets no cursor from its gate, so the wheel there reaches the cover. `cover_card.rs` `tests::wheel` lays the card out on the software renderer (`tiny-skia`, no GPU) and wheels on it.
- **The ⋯ is the bar's modes menu, bare** (`PlayerModesMenu::bare`, `OpenMenu::PlayerModes`, anchored on the ⋯'s bounds): `player_bar::card_mode_rows` lists every mode the card draws no button for, in `KEBAB_GROUPS` order through `mode_descriptor`, whatever the bar's Mode Buttons list says (the card has no row of mode buttons). No badge: some mode in it is nearly always on. Open, the ⋯ wears the accent pill.
- **The ≡ is the bar's `HamburgerMenu`, bare**: the bar keeps modes (kebab) and actions (hamburger) apart, and `PlayerModesMenu` draws check rows only.
- **Width steps** (the cover's logical width): under `COMPACT_COVER_WIDTH` (440) the compact rows, no album, and the volume as its icon alone; under `TIGHT_COVER_WIDTH` (400) 12 px padding instead of 16; under `NARROW_COVER_WIDTH` (360) shuffle and repeat move to the ⋯'s first group. On the full card a flat play button is 44 px and a round one 48, on the compact card 40 (`Metrics::for_width`): the square fills its corners.
- **Edges**: the text sits at the padding, the buttons `BUTTON_INSET` closer, so glyphs line up with the text; the ⋯ is `KEBAB_WIDTH` wide (a vertical ellipsis inks its middle).
- **Corners** take `ui_radius_lg_player()` (player chrome). Text and icons keep the theme's colours on every ground: the ground keeps them legible.
- **A fixed layer count**: `GROUND_LAYERS` ground layers under one content layer whatever the ground, so a ground change never moves the content's widget state (a marquee, a slider drag; gotchas/view-tree.md "`Stack` diffs by position").

## Its menus

- **A right press on the card opens the card's own menu** (`ContextMenuId::CoverCard`, `Nokkvi::cover_card_menu`): the settings that shape the card and none of the docked bar's (its style, the mode-button checks, Show Active Mode Buttons: the card draws none of them). `cover_card_setting_groups` is the one list its rows and its Reset to Defaults (`LayoutMessage::ResetCoverCardSettings` → `reset_writes`) read: Over the Cover (`BAR_OVER_COVER`, the way out), Over the Cover Style, Card Surface (`PaneSetting::CardSurface`, on this menu only), Auto-Hide, the seek style in force (`seek_style_in_force`: the mini player's own under the Mini Player, as the Seek Bar pane). Built by `settings_menu`, the pane menus' builder: the Settings rows' words, ticks and write path. Its reset turns Over the Cover off, as the bar's and the cover's do.
- **A right press on the song (title, artist · album) opens the song's menu**, the strip's (`wrap_strip_context_menu_as`), under `ContextMenuId::CoverCardSong`: a top strip can be on screen beside the card, and under the strip's id one right press would open both. A station has none, so the press reaches the card's menu, as on the bar's radio strip. The card's wrapper is `inner_menus_first`, so the song keeps its press.
- `bar_menu_open()` holds the card up while either is open; unfocus closes them, and so does the card going while the bar stays lifted (`close_the_cards_menus_once_it_goes`: the style turned to Bar, the editor withholding it).

## Geometry: on the cover, not the host

- **The card's box is the COVER** (`host_cover_rect(host)`: a Native cover's centred `min(w, h)` square, any other fill the whole host; a Visualizer or Lyrics pane counts as filled). Browsing Art following a view takes the view's picture at Cover Pane Fit, whatever Cover Art says of the playing cover (`host_cover_fills`); a collage view (Genres, Playlists, Harbour) draws a centred square in any fit, which it does not know, so over a filling fit there the card spans the pane. The box is its `OverflowPin` scissor, its `PointerGate` and the hover test, so the card rises from the cover's own edge. The band around a Native square is the pane's ground, not the cover.
- **One function places it**: `card_slid_rect(cover, from_top, offset)` (`card_rect` is offset 0): width `cover.width - 2 · card_margin` (4 %, 16-32 px) capped at `CARD_MAX_WIDTH`, centred, `card_gutter` (5 %, 16-40 px) from the edge it sits on; the slide moves it its height plus its gutter past that edge. The drawing (`cover_card_layer` in `app_view.rs`) and the pointer's tests (`cover_card_rect`: the slid rect cut to the box) both read it. A second copy of the geometry drifts.
- **A short cover takes the compact card** (`card_body`): too short for the card its width picks plus the usual gutters, it takes the compact rows and 12 px padding, and its gutters shrink to what is left, down to `CARD_MIN_GUTTER`. The width alone still decides the album and the volume slider.
- **Its host rule is its own**: `host_roomy(host)` reads the style alone, not the setting (so with Over the Cover off, the menus' door in names the cover the style in force would take). For Card it asks `cover_fits_card`: at least `CARD_MIN_COVER_WIDTH` (260) wide and `card_fits` (the compact card with `CARD_MIN_GUTTER` above and below). So the card sits on the 260-560 px covers the bar floats off, and floats off a cover too short for it that the bar would sit on.
- **`cover_card_place()`** → `CardPlace { host, area, from_top }`, `None` while docked, withheld or in the Bar style. Floating (`host` `None`), `area` is `floating_bar_rect()`. `from_top` is `lifted_bar_edge` Top (Browsing Art following a view). The layout editor previews and withholds it through `bar_place` / `bar_withheld`, as the bar.

## The ground (Card Surface)

- `settings.player_bar_card_surface` (`CoverCardSurface`: `Tinted`, the default, or `Theme`), a row under the style row, shown for the Card style; on the card's own menu, not the bar's or the cover's. `cover_card_ground` (app_view.rs) picks `CardGround::Tinted { color, shown }` or `Theme`.
- **Tinted** is the playing cover's main colour (`CoverPalette::primary`) at Oklch L 0.27 in dark mode, 0.90 in light, keeping its share of chroma (`AccentSeed::tone`), with chroma held to `TINT_WARM_CHROMA` on warm hues (`warm_weight`: 40-120° with a 10° ramp at each end; orange and yellow went rust and olive). Opaque: a translucent ground let the visualizer's bricks and the cover's lettering read through.
- **The tint is read as the dynamic accent reads a cover** (`update/cover_card.rs`; `cover_card_tint_task`, level-set from the 100 ms tick, only while the card is lifted on Tinted): nothing while the slot (`artwork.cover_card_tint`) or the job on its way (`cover_card_tint_pending`) holds this cover from either cached size; the accent's palette where `dynamic_accent.seeds` has read this cover; else the mini through the shared `cover_job`. `handle_cover_card_tint_ready` clears the guard for its own job and lands only for the cover playing now. A failed read lands as no tint (Theme).
- **Over a cover that is not the playing one, every surface is Theme** (`host_shows_playing_cover(host)` false: Browsing Art following a view shows the view's album). Floating keeps the setting: no picture under it contradicts the colour, which names the song the card shows.
- **The fade**: a new cover's tint fades in over the Theme ground in `GROUND_FADE` (200 ms) from its arrival (`cover_card_ground_shown`; `cover_card_fading` asks for frames). Another reading of the same cover keeps its arrival, so it never fades in twice. Across two covers: the old tint, Theme until the new tint lands, then the fade.

## What the card changes in the lifted bar's behaviour

- **`lifted_bar_rect(now)` is the card's shown rect** (`cover_card_rect`), so the hover hold, the stopped-pointer re-test, the theater icon and the toasts read the card. Beside the card on the cover is the cover; the cover, not the pane around it, brings the card up.
- **A left press on the shown card holds it until the release** (`LiftedBarState::card_pressed`, from the window's press stream, captured or not): a slider captures the moves while it drags, so no hover hold sees them. Unfocus and a dock / lift flip release it.
- **The card always names the song**: a song that changes by itself reveals it wherever the strip is drawn (`note_bar_changes` asks `cover_card_style() || lifted_bar_names_song()`).
- **The theater corner icon** (`theater_corner_rise_over_card`) moves only where the card AT REST covers the icon's rect (`CORNER_BUTTON_SIZE`, `CORNER_INSET` in from the cover's corner): gone while the card is down, riding on the card's top with its inset while it shows, gone while no room is left above the card. Elsewhere rise 0; the floating card moves no icon.
- **Toasts ride on the card only where the card AT REST reaches into `TOAST_BAND`** (derived from `app_view::TOAST_*`) under the toast's span, as on the bar (ui-bar-over-cover.md "When it shows"). Judged where it slides, a card passed through the band, carried the toast up, then dropped it.
- **The card draws its own seek bar and song name even while a Seek Bar or Metadata Strip pane draws them**: it is one self-contained object.

## Tests

`src/update/tests/bar_over_cover.rs` `mod card`: the host rule and the door in, the short cover, the floating card, the hover and press holds, the song reveal, the tint reads, the theater icon, the toasts and the editor; `mod card_menu`: its menu's rows, its reset, the holds, Auto-Hide on the other menus. The widget's geometry and the tint's tones test in their own `#[cfg(test)]` modules.
