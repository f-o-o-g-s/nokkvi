---
paths:
  - "data/src/services/{settings,toml_settings_io,theme_loader}.rs"
  - "data/src/backend/settings.rs"
  - "data/src/types/{settings,player_settings_schema,toml_settings,view_columns}.rs"
  - "data/src/types/{setting_def,settings_side_effect,labeled_enum,theme_file}.rs"
  - "data/src/types/player_settings/**"
  - "data/src/services/settings_tables/**"
  - "src/atomic_u8_enum.rs"
---

# Backend: Settings, config.toml and Theme Files

The Settings view, its rows and `define_settings!` dispatch: settings-view.md. config.toml read and write pitfalls: gotchas/config.md. Where a write lands (`ConfigKey` routing, the watcher's self-write suppression): CLAUDE.md.

## SettingsService and SettingsManager

- `SettingsService` (`backend/settings.rs`) wraps `SettingsManager` (`services/settings.rs`) with only the methods the UI calls on it (module docs). Settings-tab writes skip it: `update/settings.rs` locks `settings_manager()` and calls the `dispatch_*_tab_setting` functions, so a new setting needs no wrapper method.
- `SettingsManager` owns `UserSettings` (`PersistedPlayerSettings` + `ViewPreferences` + `HotkeyConfig`), the `StateStorage`, and a config.toml-only `visualizer: VisualizerConfig` (never in redb). It loads config.toml, merges it with redb, and projects the UI-facing `LivePlayerSettings` on demand (`get_player_settings()`). `reload_from_toml()` changes nothing when the file can't be read or parsed; otherwise it reports the values it couldn't read, which keep their current ones (gotchas/config.md "A value that can't be read costs that value only"). Only an ABSENT `[visualizer]` resets the visualizer to defaults.
- Applying `[settings]` (startup and hot-reload) ends in `PersistedPlayerSettings::validate()`, which clamps hand-edited numerics into the same shared `_MIN` / `_MAX` constants the setters and sliders use (as `VisualizerConfig::validate` does).

## The settings schema

- `LivePlayerSettings` (the live union of every user-tunable knob) and `PersistedPlayerSettings` both come from ONE `player_settings_schema!` table (`types/player_settings_schema.rs`, module docs give the row grammar): a field exists in both, or the one it declares, from a single row. The golden-bytes tests pin the persisted wire (field order, serde attrs, default values). `TomlSettings` is the on-disk shape of `[settings]`.
- **`ViewColumns`** (`types/view_columns.rs`) is the one copy of the per-view column flags, embedded as `view_columns` in all three settings structs. `#[serde(flatten)]` keeps every `{view}_show_*` key flat on both wires (`*_column_keys_stay_flat_*` tests), its hand-written `Default` is what a missing key means (frozen, gotchas/config.md), and `shipped()` the columns a new install starts with. Its field names are wire keys: renaming one needs a migration.
- **`define_settings!`** (`types/setting_def.rs`; settings-view.md "Tables and rows"): each row's copy closures `toml_apply` (TOML → persisted), `read` (persisted → live) and `write` (live → TOML) are required, so the compiler rejects a missing one. Side effects (toasts, atomic flips, library reloads) go back to the UI as `SettingsSideEffect` variants from `on_dispatch`. Hotkey actions follow the same one-table pattern (`define_hotkey_actions!`).
- **Enum macros**: `define_labeled_enum!` backs the label / wire-string enums (settings-view.md "Enum rows take"); `atomic_u8_enum!` (`src/atomic_u8_enum.rs`) backs the enum-typed `UiModeFlags` atomics, whose bytes come from declaration discriminants and are only an in-process cache encoding (persistence goes through the serde wire strings). Both keep unknown input from silently falling through.

## config.toml and theme files

- `services/toml_settings_io.rs` reads and writes config.toml (`config.debug.toml` in debug builds) through `toml_edit`, hot-reloaded by the watcher. `[settings]`, `[hotkeys]`, `[views]` and `[visualizer]` are the manager's (gotchas/config.md "One writer for config.toml's sections"); `src/config_writer.rs` writes the theme files and the odd key outside them through the fail-loud `edit_config_doc` / `edit_existing_config_doc`.
- Theme files (`services/theme_loader.rs`, `~/.config/nokkvi/themes/<name>.toml`, named by `theme = "name"` in config.toml): the built-ins are compiled in with `include_str!` and seeded on first run (`svalbard` is the first-run default); a theme file that is missing or fails to parse loads as Everforest (`ThemeFile::default()`) and is left out of the picker. `ThemePalette::border` is serde-default: empty derives the hairline by darkening `background.hard` 30 %.
