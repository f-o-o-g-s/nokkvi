---
paths:
  - "src/{config_writer,theme_config,visualizer_config,main}.rs"
  - "src/theme/**"
  - "src/update/{settings,config,playback,player_bar,default_playlist_picker,playlists,text_input_dialog,theater}.rs"
  - "src/update/tests_player_settings.rs"
  - "src/views/settings/**"
  - "src/widgets/eq_modal.rs"
  - "data/src/utils/paths.rs"
  - "data/src/credentials.rs"
  - "data/src/services/radio_scrobble/source.rs"
  - "data/src/services/{toml_settings_io,settings,theme_loader}.rs"
  - "data/src/services/settings_tables/**"
  - "data/src/backend/settings.rs"
  - "data/src/types/player_settings*.rs"
  - "data/src/types/player_settings/**"
  - "data/src/types/toml_*.rs"
  - "data/src/types/setting*.rs"
---

# Gotchas: Config & Persistence

- **Every TOML read-modify-write goes through `edit_config_doc` or `edit_existing_config_doc`** (`data/src/utils/paths.rs`): the first for config.toml (a missing file starts empty), the second for theme files (a missing file is an error). Both return `Err` and write nothing when the file can't be read or parsed, so a typo stays the user's to fix instead of being "repaired" by a rewrite holding only the edited keys. Surface that `Err` at the UI boundary with a toast.
- **A write from memory must not undo an edit memory has not loaded** (`LOADED`, `data/src/utils/paths.rs`): the watcher polls every 100 ms and its reload is a task, so until then memory holds the old values of whatever was edited from outside. `record_loaded` (called by `read_all_toml_sections`) and each clean `write_atomic` keep the hash of the content memory matches; `edit_toml_file` compares the file it reads against it. A file that differs holds an unloaded edit: the write goes through `write_renamed` with nothing recorded, so the watcher takes it for an outside change and reloads, and `SectionWrite::write_into` (`toml_settings_io.rs`) writes only the keys that differ from `SettingsManager.loaded` (the three sections as memory held them at the last load or write) instead of replacing `[settings]`, `[hotkeys]` or `[views]` whole (in place: a changed key keeps its comments, an inline-table section stays inline). `a_write_keeps_its_image_so_a_later_hand_edit_of_that_key_stands` pins that every manager writer updates its image. A new writer of what memory holds uses `edit_config_doc_from_memory`; a new loader that puts a file in memory calls `record_loaded`, or its file stays untracked (theme files are, on purpose). Before 2026-12-10 an edit followed within 100 ms by any app save was put back, and an edit to another section was kept in the file but never loaded.
- **A table copied into config.toml from another `toml_edit` document must forget its position** (`follow_the_parent`, `toml_settings_io.rs`): `toml_edit` prints tables sorted by the position they were parsed at, and a table with none prints after the table before it. `insert_section` and `key_item` both paste tables parsed from a section's own serialization, so both clear the positions (the section itself keeps the place the file gives it). Before 2026-12-10 a save that added tables to `[settings]` (an EQ band or profile) printed the extra ones after `[hotkeys]` and `[views]` until the next save; the data read back the same. `a_save_with_more_tables_keeps_them_under_their_section` pins the order for both save paths.
- **A value config.toml holds that can't be read costs that value only** (`section_leniently`, `data/src/services/toml_settings_io.rs`): `[settings]`, `[hotkeys]` and `[views]` are read value by value when they fail as a whole, a rejected key takes the value in effect (`CurrentSections`), and `TomlSections::problems()` names it for the reload toast (startup only logs it). Those three sections are written back whole on the next save, so a reader that drops the section for one bad key deletes every other hand edit. Startup exports redb to the file only when it parsed and has no `[settings]` (`needs_migration`): read "couldn't be read" and "isn't there" apart. Before 2026-11-28 one wrongly typed value emptied `[settings]` at launch.
- **Scalar settings live on `Nokkvi.settings` only**: no second copy elsewhere in the app state. A control that changes one writes `self.settings.<field>` synchronously and then persists (and pushes to the engine where needed), so the field is current between reloads; `handle_player_settings_loaded` replaces it wholesale. Do not add a second copy. A setting read before `PlayerSettingsLoaded` lands needs its persisted default hand-restored in `Nokkvi::default()` (`LivePlayerSettings` derives an all-zero `Default`); `live_controls_start_at_their_persisted_defaults` pins the live controls. Still held elsewhere, restored from settings on load: per-view column flags (on the pages, `restore_from`), the whole equalizer (`playback.eq_state`: master switch, layout mode, slider gains, parametric band list) and the saved EQ presets and profiles (`eq_modal.custom_presets`, `eq_modal.profiles`).
- **Font is global, not per-theme**: `font_family` lives in `LivePlayerSettings` / `TomlSettings` and routes to `config.toml`. EQ modal `pick_list` must explicitly receive the active app font.
