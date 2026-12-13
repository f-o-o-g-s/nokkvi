---
paths:
  - "src/update/{modals,text_input_dialog,slot_list,zoom,tray}.rs"
  - "src/update/{*_modal,*_picker}.rs"
  - "src/update/hotkeys/{mod,navigation}.rs"
  - "src/widgets/{*_modal,*_picker,text_input_dialog}.rs"
  - "src/services/tray.rs"
  - "src/update/tests/{modals,default_playlist_picker,milkdrop_picker,zoom}.rs"
---

# Window-Level Surfaces (Modals, Zoom, Tray)

Split off by surface: `ui-theater.md`, `ui-eq-modal.md`, `ui-trawl.md`, `ui-accounts.md` (the account switcher), `ui-artwork-bleed.md` (the lowered player bar).

## Modals

**One registry for the root overlays** (`update/modals.rs`): `ActiveModal` names the root modals and `ActiveModal::STACK` lists them top to bottom, the smaller, more transient surface higher (`stack_order_is_pinned`). `Nokkvi::top_modal()` is the open one highest in STACK, and every site matches on it exhaustively: the draw order (`wrap_with_global_overlays` walks STACK bottom-up through `modal_overlay`, one fixed `Stack` layer per modal with a placeholder while closed, so a modal opening under an open one never shifts it and drops its focus); the key gate in `handle_raw_key_event` (only Escape plus the keys `ActiveModal::takes_action` gives the top modal pass; the media keys, `MEDIA_KEY_ACTIONS`, and the zoom keys, `ZOOM_ACTIONS`, pass every modal); Escape (`handle_clear_search` closes the top modal first, one per press, through `close_modal` = that modal's own Close message, ahead of a roulette spin); the slot-list routing (`handle_modal_list_key`; the scrollbar-fade and seek-settled timers always reach the view); and logout (`discard_modal` for every STACK entry, never Close, whose side effects are wrong there). A new root modal goes into the enum, STACK and the pin, then each site's compile error. View-hosted sub-pickers (the settings font/theme pickers, the rules-editor pickers) are not root modals. Every root modal goes through `theme::modal_scaffold`: a backdrop `mouse_area` whose press closes it, wrapped in `opaque()` so pointer events never reach the view behind.

- **About** (`widgets/about_modal.rs`): metadata and diagnostics with a theme-adaptive logo; the Commit row hides when built outside a git context.
- **Info**: Get Info's two-column property table (`widgets/info_modal.rs`), one `InfoModalItem` variant per type.
- **Default Playlist Picker** and **MilkDrop Preset Picker** run on the shared `widgets/picker_modal.rs` shell (widgets-overlays.md), so a search keeps the centered entry when it still matches. The MilkDrop picker (`m`, Theater Passthrough, or the MilkDrop panel menu; MilkDrop mode only) previews the centered row live: Enter or a row click chooses AND locks, any other close restores the preset and lock from open; the key gate's `MilkdropPicker` arm also takes the raw arrows. Heart / eye / Favorites-chip clicks refocus the search field.

## Arrows over modals and edits

Bare Left/Right are Seek Backward / Forward; Shift+Left/Right cycle the sort mode. Both handlers (`handle_seek_step`, `handle_cycle_sort_mode`) call `Nokkvi::horizontal_arrow_context` (`update/hotkeys/navigation.rs`) as their FIRST statement, above the SFX play and `reveal_current_toolbar()`, so wherever the arrows already EDIT something the edit wins whichever pair was pressed: the Trawl tray while its modal is on top (`modal_is_top(ActiveModal::Trawl)`, first in every Trawl route, `handle_settings_category_motion` included), `EditLeft` / `EditRight` in Settings. Otherwise the obscured view gets stray SFX and a stranded toolbar reveal lock. Elsewhere the sort cycle plays its SFX and reveals the toolbar while a seek does neither: a held key repeats ~25x/s, so both would be stranded. The pure `horizontal_arrow_owner()` names the owning context and is what tests assert; it returns `View` in Theater Mode, so bare arrows seek even over Settings. The smart-playlist rules editor and its date picker take LITERAL arrows for `CycleCell` before any binding lookup, so bare arrows never seek there (a rebound seek key does). Bare Up/Down: gotchas/hotkeys.md.

## Interface Scale (window zoom)

`settings.ui_scale` (0.5..=2.0; Zoom In / Out / Reset, default Ctrl+= / Ctrl+- / Ctrl+0; the `zoom` verb) is handed to iced through the daemon's `.scale_factor(Nokkvi::scale_factor)` (`update/zoom.rs`), which multiplies it into the compositor's scale, so every logical size, the shaders and the menus scale with no per-widget code. Read the factor through `Nokkvi::ui_scale()`: the derived `LivePlayerSettings::default()` holds 0.0, which it reads as 100%. iced re-sends `Resized` with the new logical size only on its next loop turn, so every change goes through `ui_scale_changed`, which moves `Nokkvi.window` to `old size × old factor / new factor` in the same update. `window.scale_factor` is the compositor's scale alone. The first frame is drawn at config.toml's factor (`seed_startup_ui_scale`, run in `main` before the daemon). The zoom keys pass every modal, the rules editor and Theater Mode. Fixed-size artwork requests (`THUMBNAIL_SIZE`, 80 px) are not scaled, so a thumbnail drawn wider than 80 physical px is upscaled.

## System Tray

`src/services/tray.rs` runs a ksni StatusNotifierItem on its own thread; `update/tray.rs` handles `TrayEvent`, window-close-to-tray when `close_to_tray` is on, and the hamburger's Close to Tray (`handle_close_to_tray`, listed only while `show_tray_icon` is on and a no-op without it, since nothing else could reopen the window; it ignores `close_to_tray`, which governs only the X button). Every quit goes through `handle_quit_app`: leave theater, `begin_shutdown` (bounded by `QUIT_BUDGET`), then `ShutdownComplete` → `iced::exit()`. Every "bring the window back" caller goes through `Nokkvi::show_window`, whose `ShowOutcome` is `AlreadyOpen` (flags the window with `request_user_attention`), `Opened` (reopened from the tray) or `Opening` when a window is already on its way (the boot gap, or a second show before `WindowOpened`), which does nothing; the `show` IPC verb echoes it.
