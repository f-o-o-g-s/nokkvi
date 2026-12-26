//! Per-tab settings tables backing the [`define_settings!`][crate::define_settings]
//! macro.
//!
//! Each submodule invokes the macro once with the entries it owns. The macro
//! emits, per tab:
//!
//! - `TAB_<TAB>_SETTINGS: &[SettingDef]` — declarative table.
//! - `tab_<tab>_contains(key) -> bool` — quick presence check for a tab's keys.
//! - `dispatch_<tab>_tab_setting(key, value, &mut SettingsManager)` — sync
//!   persistence dispatcher.
//! - `apply_toml_<tab>_tab(ts, p)` — TOML→`PersistedPlayerSettings` copy step.
//! - `dump_<tab>_tab_player_settings(src, out)` — `PersistedPlayerSettings`→
//!   UI-facing `LivePlayerSettings` copy step (drives
//!   `Message::PlayerSettingsLoaded`).
//! - `write_<tab>_tab_toml(ps, ts)` — UI-facing `LivePlayerSettings`→TOML
//!   copy step (inverse of `apply_toml_<tab>_tab`; called from
//!   `TomlSettings::from_player_settings`).
//!
//! See [`crate::types::setting_def`] for the macro and supporting types and
//! [`crate::types::settings_side_effect`] for the typed side-effect enum the
//! `on_dispatch:` hook returns.

pub mod columns;
pub mod general;
pub mod interface;
pub mod playback;
pub mod visualizer;

#[cfg(test)]
mod lock_watchpoint_test;

pub use columns::{
    apply_toml_columns_tab, dump_columns_tab_player_settings, write_columns_tab_toml,
};
pub use general::{
    TAB_GENERAL_SETTINGS, apply_toml_general_tab, dispatch_general_tab_setting,
    dump_general_tab_player_settings, write_general_tab_toml,
};
pub use interface::{
    TAB_INTERFACE_SETTINGS, apply_toml_interface_tab, dispatch_interface_tab_setting,
    dump_interface_tab_player_settings, write_interface_tab_toml,
};
pub use playback::{
    TAB_PLAYBACK_SETTINGS, apply_toml_playback_tab, dispatch_playback_tab_setting,
    dump_playback_tab_player_settings, write_playback_tab_toml,
};
pub use visualizer::{TAB_VISUALIZER_SETTINGS, dispatch_visualizer_tab_setting};

pub use crate::types::settings_side_effect::SettingsSideEffect;
use crate::types::{
    player_settings::LivePlayerSettings, settings::PersistedPlayerSettings,
    visualizer_config::VisualizerConfig,
};

/// The live settings for `p` and `visualizer`: the runtime-only fields, then
/// every tab's `read:` copy steps. `SettingsManager::get_player_settings`
/// and [`shipped_live_settings`] both come through here, so a fresh install's
/// values and the ones a load hands the UI are projected the same way.
pub fn live_from_persisted(
    p: &PersistedPlayerSettings,
    visualizer: &VisualizerConfig,
) -> LivePlayerSettings {
    let mut out = LivePlayerSettings {
        // Runtime-only fields: they live in redb only and never round-trip
        // through config.toml, so the dumpers below do NOT touch them.
        volume: p.volume as f32,
        default_playlist_id: p.default_playlist_id.clone(),
        default_playlist_name: p.default_playlist_name.clone(),
        active_playlist_id: p.active_playlist_id.clone(),
        active_playlist_name: p.active_playlist_name.clone(),
        active_playlist_comment: p.active_playlist_comment.clone(),
        active_playlist_duration: p.active_playlist_duration,
        active_playlist_updated: p.active_playlist_updated.clone(),
        active_playlist_public: p.active_playlist_public,
        active_playlist_song_count: p.active_playlist_song_count,

        // config.toml `[visualizer]` only (never redb): mirrored wholesale,
        // not through a dumper.
        visualizer: visualizer.clone(),

        ..Default::default()
    };
    dump_general_tab_player_settings(p, &mut out);
    dump_interface_tab_player_settings(p, &mut out);
    dump_playback_tab_player_settings(p, &mut out);
    // The consolidated view-column dumper: every column boolean of the
    // slot-list views and the rules preview.
    dump_columns_tab_player_settings(p, &mut out);
    out
}

/// What a fresh install runs with: [`PersistedPlayerSettings::default`] and
/// [`VisualizerConfig::shipped`], projected as a load projects them. Every
/// Settings row resets to its value here (`define_settings!`'s `shipped:`),
/// and the UI starts from it before the first load.
pub fn shipped_live_settings() -> LivePlayerSettings {
    live_from_persisted(
        &PersistedPlayerSettings::default(),
        &VisualizerConfig::shipped(),
    )
}

/// Every row of the three settings tabs, one at a time: what it is sent
/// lands in the setting it is named after and nowhere else, and it shows it.
#[cfg(test)]
mod every_row_tests {
    use serde_json::{Map, Value};

    use super::{
        TAB_GENERAL_SETTINGS, TAB_INTERFACE_SETTINGS, TAB_PLAYBACK_SETTINGS,
        dispatch_general_tab_setting, dispatch_interface_tab_setting,
        dispatch_playback_tab_setting,
    };
    use crate::{
        services::{settings::SettingsManager, state_storage::StateStorage, storage_keys},
        types::{
            player_settings::{
                ArtworkStretchFit, LivePlayerSettings, NormalizationLevel, RoundedMode,
            },
            setting_def::SettingDef,
            setting_item::SettingsEntry,
            setting_value::SettingValue,
            settings_data::{GeneralSettingsData, InterfaceSettingsData, PlaybackSettingsData},
        },
    };

    /// The two keys that are no one setting's: `light_mode` picks the theme's
    /// half on the UI side and stores nothing here, and the Player Style row
    /// is the card switch and the bar's style together
    /// (`a_player_style_pick_and_back_leaves_config_toml_as_it_was`).
    const NOT_ONE_SETTING: [&str; 2] = ["general.light_mode", "general.player_bar_style"];

    /// The setting a key is named after, as app.redb spells it: the key's
    /// last word, with or without its unit.
    fn field_of(key: &str, saved: &Map<String, Value>) -> String {
        // Two were a switch before they were a mode: one kept the switch's
        // saved name, the other left it for a new one.
        match key {
            "general.lyrics_mode" => return "lyrics_enabled".to_owned(),
            "general.volume_normalization" => return "volume_normalization_mode".to_owned(),
            _ => {}
        }
        let name = key.rsplit('.').next().unwrap_or(key);
        ["", "_secs", "_ms", "_db"]
            .iter()
            .map(|unit| format!("{name}{unit}"))
            .find(|field| saved.contains_key(field))
            .unwrap_or_else(|| panic!("{key} names no saved setting"))
    }

    /// The rows of all three tabs over `live`, by key.
    fn rows(live: &LivePlayerSettings) -> std::collections::BTreeMap<String, SettingValue> {
        [
            super::general::build_general_tab_settings_items(&GeneralSettingsData::from_live(live)),
            super::interface::build_interface_tab_settings_items(
                &InterfaceSettingsData::from_live(live),
            ),
            super::playback::build_playback_tab_settings_items(&PlaybackSettingsData::from_live(
                live,
            )),
        ]
        .into_iter()
        .flatten()
        .filter_map(|entry| match entry {
            SettingsEntry::Item(item) => Some((item.key.into_owned(), item.value)),
            SettingsEntry::Header { .. } => None,
        })
        .collect()
    }

    /// Everything app.redb's settings hold, by field.
    fn saved(storage: &StateStorage) -> Map<String, Value> {
        let blob: Value = storage
            .load(storage_keys::USER_SETTINGS)
            .expect("read")
            .expect("saved");
        blob["player"].as_object().expect("the player part").clone()
    }

    /// Values the row can be sent that differ from the one it has.
    fn other_values(value: &SettingValue) -> Vec<SettingValue> {
        match value {
            SettingValue::Bool(on) => vec![SettingValue::Bool(!on)],
            SettingValue::Enum { val, options } => options
                .iter()
                .filter(|option| *option != val)
                .map(|option| SettingValue::Enum {
                    val: (*option).to_owned(),
                    options: options.clone(),
                })
                .collect(),
            SettingValue::Int {
                val,
                min,
                max,
                step,
                unit,
            } => {
                let val = if val == min { *max } else { *min };
                let (min, max, step) = (*min, *max, *step);
                vec![SettingValue::Int {
                    val,
                    min,
                    max,
                    step,
                    unit,
                }]
            }
            SettingValue::Float {
                val,
                min,
                max,
                step,
                unit,
            } => {
                let val = if (val - min).abs() < 1e-6 { *max } else { *min };
                let (min, max, step) = (*min, *max, *step);
                vec![SettingValue::Float {
                    val,
                    min,
                    max,
                    step,
                    unit,
                }]
            }
            SettingValue::Text(_) => vec![SettingValue::Text("typed".to_owned())],
            SettingValue::HexColor(_)
            | SettingValue::ColorArray(_)
            | SettingValue::Hotkey(_)
            | SettingValue::ToggleSet(_) => Vec::new(),
        }
    }

    #[test]
    fn every_row_changes_its_own_setting_and_no_other() {
        let declared: Vec<&SettingDef> = [
            TAB_GENERAL_SETTINGS,
            TAB_INTERFACE_SETTINGS,
            TAB_PLAYBACK_SETTINGS,
        ]
        .into_iter()
        .flatten()
        .collect();
        assert!(declared.len() > 100, "only {} rows", declared.len());

        let tmp = tempfile::tempdir().expect("tempdir");
        let storage = StateStorage::new(tmp.path().join("rows.redb")).expect("storage");
        for def in declared {
            if NOT_ONE_SETTING.contains(&def.key) {
                continue;
            }
            let mut mgr = SettingsManager::for_test(storage.clone());
            // A first save, so there is something to compare with.
            mgr.set_volume(0.5).expect("save");
            let before = saved(&storage);
            let live = mgr.get_player_settings();
            let shown_before = rows(&live);
            let field = field_of(def.key, &before);

            // A key without a row of its own is one chip of a set, a switch,
            // or a choice whose row the Settings page builds itself.
            let now = shown_before.get(def.key).cloned().unwrap_or_else(|| {
                let choice = |val: &str, options: &[&'static str]| SettingValue::Enum {
                    val: val.to_owned(),
                    options: options.to_vec(),
                };
                match def.key {
                    "general.artwork_column_stretch_fit" => choice(
                        live.artwork_column_stretch_fit.as_label(),
                        ArtworkStretchFit::LABELS,
                    ),
                    "general.normalization_level" => choice(
                        live.normalization_level.as_label(),
                        NormalizationLevel::LABELS,
                    ),
                    "general.rounded_mode" => {
                        choice(live.rounded_mode.as_label(), RoundedMode::LABELS)
                    }
                    "general.replay_gain_preamp_db" | "general.replay_gain_fallback_db" => {
                        SettingValue::Int {
                            val: 0,
                            min: 2,
                            max: 3,
                            step: 1,
                            unit: " dB",
                        }
                    }
                    _ => match before.get(&field).and_then(Value::as_bool) {
                        Some(on) => SettingValue::Bool(on),
                        None => panic!("{}: no row, no switch", def.key),
                    },
                }
            });
            let sent = other_values(&now);
            assert!(!sent.is_empty(), "{}: nothing to send it", def.key);

            for value in sent {
                let what = format!("{} set to {}", def.key, value.display());
                let mut mgr = SettingsManager::for_test(storage.clone());
                mgr.set_volume(0.5).expect("save");
                let done = dispatch_general_tab_setting(def.key, value.clone(), &mut mgr)
                    .or_else(|| dispatch_interface_tab_setting(def.key, value.clone(), &mut mgr))
                    .or_else(|| dispatch_playback_tab_setting(def.key, value.clone(), &mut mgr));
                assert!(matches!(done, Some(Ok(_))), "{what}: {done:?}");

                let after = saved(&storage);
                let changed: Vec<&String> = after
                    .iter()
                    .filter(|(key, value)| before.get(*key) != Some(*value))
                    .map(|(key, _)| key)
                    .collect();
                assert_eq!(changed, [&field], "{what} changed these");

                let shown = rows(&mgr.get_player_settings());
                for (key, now) in &shown {
                    let want = if key == def.key {
                        &value
                    } else {
                        &shown_before[key]
                    };
                    assert_eq!(now.display(), want.display(), "{what}: the row {key}");
                }
            }
        }
    }
}

#[cfg(test)]
mod reset_tests {
    use crate::types::{
        setting_item::SettingsEntry,
        setting_value::SettingValue,
        settings_data::{
            GeneralSettingsData, InterfaceSettingsData, PlaybackSettingsData,
            VisualizerSettingsData,
        },
    };

    fn default_of(entries: Vec<SettingsEntry>, key: &str) -> String {
        entries
            .into_iter()
            .find_map(|e| match e {
                SettingsEntry::Item(item) if item.key == key => Some(item.default.display()),
                SettingsEntry::Item(_) | SettingsEntry::Header { .. } => None,
            })
            .unwrap_or_else(|| panic!("no row {key}"))
    }

    /// Reset to Default gives what a fresh install has (the owner's call,
    /// 2026-12-12). These three rows reset to another value from June to
    /// 2026-12-12: Row Density to Default, Merged Mode and Suppress Library
    /// Refresh Toasts to off.
    #[test]
    fn the_rows_that_disagreed_reset_to_the_shipped_value() {
        let interface =
            super::interface::build_interface_tab_settings_items(&InterfaceSettingsData::default());
        assert_eq!(
            default_of(interface.clone(), "general.slot_row_height"),
            "Compact"
        );
        assert_eq!(default_of(interface, "general.strip_merged_mode"), "On");
        let general =
            super::general::build_general_tab_settings_items(&GeneralSettingsData::default());
        assert_eq!(
            default_of(general, "general.suppress_library_refresh_toasts"),
            "On"
        );
    }

    /// A choice says Default only where a new install starts on it. Row
    /// Density's 70 px step kept the name for months after Compact shipped.
    #[test]
    fn a_choice_called_default_is_the_one_a_new_install_has() {
        let live = super::shipped_live_settings();
        let tabs = [
            super::general::build_general_tab_settings_items(&GeneralSettingsData::from_live(
                &live,
            )),
            super::interface::build_interface_tab_settings_items(
                &InterfaceSettingsData::from_live(&live),
            ),
            super::playback::build_playback_tab_settings_items(&PlaybackSettingsData::from_live(
                &live,
            )),
        ];
        let mut found = 0;
        for entry in tabs.into_iter().flatten() {
            let SettingsEntry::Item(item) = entry else {
                continue;
            };
            let SettingValue::Enum { val, options } = &item.value else {
                continue;
            };
            for choice in options.iter().filter(|each| each.starts_with("Default")) {
                found += 1;
                assert_eq!(*choice, val, "{}", item.key);
            }
        }
        assert_eq!(found, 2, "Library Page Size and Artwork Resolution");
    }

    /// On a fresh install every row reads its reset value, so Reset to
    /// Default is a no-op there (the Settings page skips the write when the
    /// two display alike). A row's default is its own `read_field` over the
    /// tab's `shipped:` data, so this holds by construction once the tabs
    /// build that data from the shipped settings, which is what it checks.
    #[test]
    fn a_fresh_install_reads_every_rows_reset_value() {
        let live = super::shipped_live_settings();
        let tabs = [
            super::general::build_general_tab_settings_items(&GeneralSettingsData::from_live(
                &live,
            )),
            super::interface::build_interface_tab_settings_items(
                &InterfaceSettingsData::from_live(&live),
            ),
            super::playback::build_playback_tab_settings_items(&PlaybackSettingsData::from_live(
                &live,
            )),
            super::visualizer::build_visualizer_tab_settings_items(&VisualizerSettingsData::from(
                &live.visualizer,
            )),
        ];
        let mut rows = 0;
        for item in tabs.into_iter().flatten().filter_map(|e| match e {
            SettingsEntry::Item(item) => Some(item),
            SettingsEntry::Header { .. } => None,
        }) {
            rows += 1;
            assert_eq!(item.value.display(), item.default.display(), "{}", item.key);
        }
        assert!(rows > 150, "only {rows} rows were built");
    }
}
