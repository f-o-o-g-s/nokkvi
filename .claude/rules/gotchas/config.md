---
paths:
  - "src/{config_writer,theme_config,visualizer_config}.rs"
  - "data/src/utils/paths.rs"
  - "data/src/credentials.rs"
  - "data/src/services/radio_scrobble/source.rs"
  - "data/src/services/{toml_settings_io,settings,theme_loader,config_format}.rs"
  - "data/src/types/{toml_*,visualizer_config}.rs"
  - "data/src/types/hotkey_config/action.rs"
---

# Gotchas: Config & Persistence

How a setting lives in memory is in `gotchas/live-settings.md`.

- **Every TOML read-modify-write goes through `edit_config_doc` or `edit_existing_config_doc`** (`data/src/utils/paths.rs`): the first for config.toml (a missing file starts empty), the second for theme files (a missing file is an error). Both write nothing and return `Err` when the file can't be read or parsed, so a typo stays the user's to fix instead of being "repaired" by a rewrite holding only the edited keys. Surface that `Err` at the UI boundary with a toast.
- **One writer for config.toml's sections, key by key** (`SectionWrite`, `toml_settings_io.rs`): `[settings]`, `[hotkeys]`, `[views]` and `[visualizer]` are written only by `SettingsManager` from memory, and every save PATCHES the section: a key memory holds is set in place (comments stay), left as written when the file already holds that value (floats compared as `f32`, `tidy_floats`), or dropped when back at its default outside Verbose On. Unknown keys, other sections and inline layouts are left alone, so an older nokkvi keeps a newer build's keys and the user's comments. A section the file lacks is written whole. A new writer of what memory holds goes through `edit_config_doc_from_memory`, never a whole-section insert.
- **A key that leaves the schema is listed, or it lives forever** (`config_format.rs`): since saves keep unknown keys, a key removed from `TomlSettings`, `TomlViewPreferences`, `VisualizerConfig` or the hotkey map needs a `KEY_CHANGES` row in the same commit (`Retired`, `RetiredTable`, or `RenamedTo { key, since }`). Every from-memory write stamps `config_format = CONFIG_FORMAT`, never lowering a newer file's; raise `CONFIG_FORMAT` when a rename needs to tell older files apart.
- **A write from memory must not undo an edit memory has not loaded** (`LOADED`, `paths.rs`): the watcher reloads up to 100 ms late, so `record_loaded` (called by `read_all_toml_sections`) and each clean `write_atomic` keep the hash of what memory matches, and `edit_toml_file` compares the file against it. A file that differs holds an unloaded edit: the write goes through `write_renamed` with nothing recorded (the watcher reloads it) and patches only the keys that differ from `SettingsManager.loaded` (`SectionImages`). Every manager writer updates its image (`a_write_keeps_its_image_so_a_later_hand_edit_of_that_key_stands`). A new loader that puts a file in memory calls `record_loaded`, or its file stays untracked (theme files are, on purpose).
- **A table copied in from another `toml_edit` document must forget its position** (`follow_the_parent`): `toml_edit` prints tables sorted by their parsed position, so `insert_section` and `key_item` clear it on every pasted table (`a_save_with_more_tables_keeps_them_under_their_section`).
- **A value that can't be read costs that value only** (`section_leniently`): a section that fails as a whole is read value by value, tables inside it too (`[visualizer.bars]`), a rejected key keeps the value in effect (`CurrentSections`), and `TomlSections::problems()` names it: for the reload toast, and at a launch for the toast of the first login (`load_notice`, `LoginSuccess::config_notice`; every session reads the file again, so `Nokkvi::told_config_notice` keeps an account switch from saying it again). The next save writes every key memory holds, so a reader that drops the whole section for one bad key overwrites every other hand edit. Startup exports redb to the file only when it parsed and has no `[settings]` (`needs_migration`): keep "couldn't be read" and "isn't there" apart.
