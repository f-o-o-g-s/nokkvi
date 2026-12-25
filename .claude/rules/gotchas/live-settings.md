---
paths:
  - "src/main.rs"
  - "src/theme/{look,font}.rs"
  - "src/update/{settings,config,playback,player_bar,default_playlist_picker,playlists,text_input_dialog,theater}.rs"
  - "src/update/tests_player_settings.rs"
---

# Gotchas: Live Settings

- **Scalar settings live on `Nokkvi.settings` only**: never keep a second copy in the app state. A control that changes one writes `self.settings.<field>` synchronously, then persists (and pushes to the engine where needed); `handle_player_settings_loaded` replaces it wholesale. Before `PlayerSettingsLoaded` lands the app runs on `shipped_live_settings()` (`the_app_starts_from_the_shipped_settings`), never config.toml, because the load handler's edges compare against the starting value. The exception is what the first frame of a resumed session is drawn with (`start_on_saved_look`, called by `boot`): the panes, the start view, the columns (every page's `list_columns` too), the Queue Layout, `library_lists`, List Row Height and List Spacing, the `nav_*` and the `player_bar_*` fields, none of which has an edge there (`every_bar_setting_is_on_the_first_frame` fails on a new one left out). The look flags are theme atomics written only by `theme::apply_settings_look`: by the load handler, and by `main` before the window opens from `startup_settings` (config.toml's `[settings]`, then what app.redb saved, then a new install's: what the load brings), so the login screen draws the user's look. Held elsewhere and restored on load: per-view column flags (`restore_from`), the equalizer (`playback.eq_state`) and the saved EQ presets and profiles (`eq_modal`).
- **Font is global, not per-theme**: `font_family` lives in `LivePlayerSettings` / `TomlSettings` and routes to config.toml.
