---
paths:
  - "src/main.rs"
  - "src/theme/{look,font}.rs"
  - "src/update/{settings,config,playback,player_bar,default_playlist_picker,playlists,text_input_dialog,theater}.rs"
  - "src/update/tests_player_settings.rs"
---

# Gotchas: Live Settings

- **Scalar settings live on `Nokkvi.settings` only**: never keep a second copy in the app state. A control that changes one writes `self.settings.<field>` synchronously, then persists (and pushes to the engine where needed); `handle_player_settings_loaded` replaces it wholesale. Before `PlayerSettingsLoaded` lands the app runs on `shipped_live_settings()` (`the_app_starts_from_the_shipped_settings`), never config.toml, because the load handler's edges compare against the starting value. The look flags are theme atomics written only by `theme::apply_settings_look`: by the load handler, and by `main` before the window opens from config.toml's `[settings]` (`startup_live_settings`), so the login screen draws the user's look. Held elsewhere and restored on load: per-view column flags (`restore_from`), the equalizer (`playback.eq_state`) and the saved EQ presets and profiles (`eq_modal`).
- **Font is global, not per-theme**: `font_family` lives in `LivePlayerSettings` / `TomlSettings` and routes to config.toml.
