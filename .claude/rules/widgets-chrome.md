---
paths:
  - "src/widgets/{player_bar,progress_bar,volume_slider,track_info_strip,format_info}.rs"
---

# Widgets: Player Bar & Seek Bar

The nav bars are in `widgets-nav.md`.

## Player Bar (`player_bar.rs`)

Adaptive layout via `PlayerBarLayout`, computed width-driven and hysteretic in `compute_layout(width, prev)`; modes fold into the kebab one at a time as the window narrows. `CULL_ORDER` and `CULL_ENTER_WIDTHS` are index-coupled (a `const _: () = assert!` pins the lengths); the thresholds are hand-tuned, and the rule for adding a mode is on `CULL_ENTER_WIDTHS`. Transports are always prev / play-pause / next; Stop stays reachable through MPRIS and `nokkvi stop`. `effective_player_bar_layout()` overrides `compute_layout`'s output at render only.

**The user picks which mode buttons the bar shows** (`settings.player_bar_menu_modes`, a list of `ModeId::key`s, empty by default; the Settings badges' `general.bar_mode_*` keys go to `Nokkvi::set_bar_mode_shown` ahead of the settings tables). A mode in the list sits in the kebab at every width, still showing its state. The list reaches the bar as `PlayerBarLayout::menu_modes` (a `MenuModes` bit set put on at the view-data site; `compute_layout` stays width-only). `kebab_mode_count` means how many buttons the width has no room for, so the modes left fold in `CULL_ORDER` only once they outnumber that room. **Show Active Mode Buttons** brings a kept button back while its mode is on: `home_view` sets `layout.menu_modes` to `player_bar::menu_modes_in_force(..)`, which reads the same `mode_descriptor(..).active` the button's fill and the menu's check box read, never a second copy of "is this mode on". Everything that asks goes through `is_in_kebab`, `has_kebab` and `inline_mode_count`, never `kebab_mode_count` itself.

**The bar has a right-click menu of its own settings** (`Nokkvi::player_bar_with_menu`, `ContextMenuId::PlayerBar`): `pane_setting_menu(PanelKind::PlayerBar)`, so the docked bar and a bar pane list the same rows (ui-layout-panels-menus.md "Settings on a pane's menu"), with the Over the Cover group (one Player Bar row) after Player Bar Style, then (while on) the Over the Cover Style group and the Auto-Hide row. The Now Playing card has its own menu instead (ui-cover-card.md "Its menus"), through the same `chrome_with_settings_menu`. It wraps the bar with `ContextMenu::inner_menus_first()`: by default a context menu takes a right press before its base, which would swallow the metadata strip's song menu inside the bar. A new surface that wraps menus of its own does the same.

**The bar carries no seek bar while a pane draws it** (`theme::seek_in_pane()`, set by `Nokkvi::sync_seek_host`; ui-layout-bars.md "The Seek Bar panel"): the control row keeps a `Space` there. The fold thresholds exist to leave the seek bar room, so every caller of `compute_layout` passes its width through `Nokkvi::bar_fold_width`, which adds `seekless_fold_credit(app_menu)` (`a_bar_folded_with_the_seekless_credit_still_fits_its_sections`), and `sync_seek_host` folds again when the flag flips. The MiniPlayer takes no credit: its scrub is a row of its own, which it drops instead.

**`mode_descriptor(ModeId, data)` owns each mode's face**, tooltip, kebab label, message, `active`, `enabled` and `shown_inline`, for both the inline row and the kebab; only the orderings live outside it (`inline_modes` walks `CULL_ORDER` reversed, `kebab_rows` walks `KEBAB_GROUPS`, and so does `card_mode_rows`, the card's ⋯). The queue-flow modes and Lyrics are `enabled: false` during radio, in both places. Autoplay's state is the `autoplay_enabled` setting, not a backend mode flag.

Theater Mode reuses the bar unchanged (ui-theater.md "Theater Mode"), and so does Over the Cover's Bar style, which lifts it onto a cover (ui-bar-over-cover.md). Its Card style draws the Now Playing card (ui-cover-card-rows.md) from the bar's view data and messages. **Two heights**: `player_bar_height()` is what the bar draws; `player_bar_reserve()` is the room it takes (0 while lifted), and every caller that keeps room for the bar reads the reserve. `docked_player_bar_height()` is the docked bar's, for the grid. `Nokkvi::mini_player_artwork()` surfaces the cached large artwork only in `MiniPlayer` mode.

**The mini player is the bar's style, not a place for the strip** (`settings.player_bar_style`, mirrored to `theme::player_bar_style()`; **ask `theme::is_mini_player()`**, never `track_info_display() == MiniPlayer`). `TrackInfoDisplay::MiniPlayer` stays in the enum only so old configs parse: `PersistedPlayerSettings::settle_player_bar_style` turns it into the style plus `Off`, and the theme's strip functions treat it as no strip. With the mini player the bar carries no strip whatever the place says (`player_bar_strip_mode_edge` is `None`); a place in the top chrome draws as usual. Tests that walk the old six looks use `theme::set_strip_or_mini`.

**The Mini Player style** draws a full-width scrub in its own Seekbar Style (`theme::mini_player_seekbar_style()`, default Capsule, while the standard bar reads `theme::seekbar_style()`, default Classic, so neither bar changed look when the setting arrived), above a content row. `wide_for_three_section` (hysteretic, deliberately BELOW the cull range so modes cull while the layout stays centred) picks three sections (metadata | transports | modes + volume) or one cluster with every mode folded. Volume is rightmost in both; the bar height is the same in both.

## Progress Bar (`progress_bar.rs`)

Custom seekable widget drawn in one of the `SeekbarStyle`s; only Classic has a grabbable handle (`SeekbarStyle::has_grab_handle`), and the handle-less styles seek from anywhere on the track. The handle draws in its own `with_layer()` pass so it sits above neighbouring quads; the seek tooltip is a real `overlay()` so it z-orders above other widgets. Drag-release publishes `Seek` once; between ticks the handle interpolates `last_position + elapsed`. `time_labels` measures its caps against templates (`widest_time_template`, `padded_digit_template`) so the track's edges hold while the numbers move. The waveform arrives as `PlayerBarViewData.waveform` (backend-waveform.md "Waveform envelopes"). `interactive(false)` (radio, or a live transcode: `Nokkvi::seek_available()`) is decoupled from `hide_handle`. The handle-less styles re-read their hover on every `RedrawRequested`, so the tooltip follows a bar sliding under a resting pointer.

## Track info strip

Now-playing metadata, drawn by one place at a time: a bar or the Metadata Strip pane (ui-layout-bars.md "The Metadata Strip panel"). `MergedStripFields::merged()` builds the merged-mode marquee string for both the nav bar and the strip.
