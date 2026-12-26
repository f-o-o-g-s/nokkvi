//! Settings item definitions — maps config structs to slot-list-navigable items
//!
//! Each `SettingItem` represents a single configurable value with its current value,
//! default, valid range/options, display label, and category grouping.
//! Builder functions produce `Vec<SettingItem>` per settings tab from live config state.

// `SettingValue`, `SettingMeta`, `SettingItem`, and `SettingsEntry` live in the
// data crate so the macro-emitted `build_<tab>_tab_settings_items` helpers
// (also in the data crate, see `define_settings!`) can return a
// `Vec<SettingsEntry>` directly. Re-exported here so existing
// `crate::views::settings::items::*` import paths keep resolving.
pub(crate) use nokkvi_data::types::{
    setting_item::{ActivateKind, SettingItem, SettingMeta, SettingsEntry},
    setting_value::SettingValue,
};

/// Wrapper around the macro-emitted `Vec<SettingsEntry>` returned by
/// `build_<tab>_tab_settings_items`, with a single-use `take(key)` accessor
/// that drains rows in display order.
///
/// The hand-written `items_<tab>.rs` builders need to interleave the
/// `define_settings!`-emitted rows with section headers, conditional rows, and
/// ToggleSet rows. They previously reached for an inline closure to look up
/// each row by key and remove it from the underlying `Vec`. This helper
/// centralizes that pattern so the same panic-on-miss semantics
/// (`"missing macro row for {key}"`) are guaranteed across all three sites
/// (`items_general.rs`, `items_interface.rs`, `items_playback.rs`).
pub(crate) struct MacroRows {
    rows: Vec<SettingsEntry>,
}

impl MacroRows {
    /// Wrap a freshly-built `Vec<SettingsEntry>` (the output of any
    /// `build_<tab>_tab_settings_items` helper).
    pub(crate) fn new(rows: Vec<SettingsEntry>) -> Self {
        Self { rows }
    }

    /// Remove and return the row whose `SettingItem.key` matches `key`.
    ///
    /// Panics with `"missing macro row for {key}"` if no row matches —
    /// matching the original inline closure's behavior. This is the correct
    /// abort semantic for builder code: a missing macro row means the
    /// `define_settings!` table and the `items_<tab>.rs` display order drifted,
    /// which would otherwise show up as a silently missing row in the UI.
    pub(crate) fn take(&mut self, key: &str) -> SettingsEntry {
        let pos = self
            .rows
            .iter()
            .position(|e| matches!(e, SettingsEntry::Item(it) if it.key.as_ref() == key))
            .unwrap_or_else(|| panic!("missing macro row for {key}"));
        self.rows.remove(pos)
    }

    /// Assert that every macro-emitted row was consumed, naming any leftovers.
    ///
    /// Call as the last statement before returning `items` from each
    /// `build_<tab>_items` builder. A leftover row means a `take()` was
    /// forgotten — without this guard the row would silently vanish from the
    /// UI. For rows that should render conditionally, the convention is
    /// take-unconditionally-then-push-conditionally (unused rows just drop),
    /// so consumption stays data-independent and the per-tab structure tests
    /// exercise every key on every branch.
    ///
    /// Panics in debug builds (so tests fail naming the key); release builds
    /// log a warning and render without the leftover rows — mirroring the
    /// panic-in-debug / warn-in-release precedent used elsewhere.
    pub(crate) fn finish(self) {
        let leftovers: Vec<&str> = self
            .rows
            .iter()
            .filter_map(|e| match e {
                SettingsEntry::Item(it) => Some(it.key.as_ref()),
                SettingsEntry::Header { .. } => None,
            })
            .collect();
        if leftovers.is_empty() {
            return;
        }
        if cfg!(debug_assertions) {
            panic!(
                "unconsumed macro rows (take() them, or take unconditionally and push \
                 conditionally): {leftovers:?}"
            );
        }
        tracing::warn!(
            ?leftovers,
            "unconsumed macro rows — rendering the settings tab without them"
        );
    }
}

// ============================================================================
// Tab Builder Re-exports
// ============================================================================

// Re-export `GeneralSettingsData` so the inline `#[cfg(test)] mod tests`
// below can refer to it by short name (the General tab's tests are written at
// this module's level rather than inside a tab-specific scope). The
// Interface/Playback equivalents are imported directly by the tests that
// need them via `super::super::items_<tab>::...`. Production code reads each
// struct from `nokkvi_data::types::settings_data` directly.
#[cfg(test)]
pub(crate) use super::items_general::GeneralSettingsData;
pub(crate) use super::{
    items_general::build_general_items,
    items_hotkeys::{build_hotkeys_items, key_to_hotkey_action},
    items_interface::build_interface_items,
    items_playback::build_playback_items,
    items_theme::build_theme_items,
    items_visualizer::build_visualizer_items,
};

#[cfg(test)]
mod tests {
    use super::{
        super::{
            sentinel::SentinelKind,
            test_support::{assert_section_keys, extract_keys, header_labels},
        },
        *,
    };
    use crate::visualizer_config::{VisualizerConfig, keys as vkeys};

    /// Count real items (excluding headers) in a settings entry list
    fn count_items(entries: &[SettingsEntry]) -> usize {
        entries
            .iter()
            .filter(|e| matches!(e, SettingsEntry::Item(_)))
            .count()
    }

    /// Helper: build a 1-row `Vec<SettingsEntry>` containing only a Bool item
    /// with the supplied key, for `MacroRows` test setup.
    fn bool_item(key: &'static str) -> SettingsEntry {
        SettingItem::bool_val(SettingMeta::new(key, "label", "Test"), true, true)
    }

    #[test]
    fn macro_rows_take_returns_matching_entry() {
        let rows = vec![
            bool_item("a"),
            SettingsEntry::Header {
                label: "header",
                icon: "assets/icons/monitor.svg",
            },
            bool_item("b"),
        ];
        let mut macro_rows = MacroRows::new(rows);
        let taken = macro_rows.take("a");
        match taken {
            SettingsEntry::Item(item) => assert_eq!(item.key.as_ref(), "a"),
            SettingsEntry::Header { .. } => panic!("expected Item, got Header"),
        }
        // Underlying rows shrink by 1; "b" is still reachable.
        assert_eq!(macro_rows.rows.len(), 2);
        let still_there = macro_rows.take("b");
        assert!(matches!(still_there, SettingsEntry::Item(it) if it.key.as_ref() == "b"));
    }

    #[test]
    #[should_panic(expected = "missing macro row for nope")]
    fn macro_rows_take_missing_key_panics() {
        let mut macro_rows = MacroRows::new(Vec::new());
        let _ = macro_rows.take("nope");
    }

    #[test]
    #[should_panic(expected = "missing macro row for a")]
    fn macro_rows_take_then_take_same_key_panics() {
        let mut macro_rows = MacroRows::new(vec![bool_item("a")]);
        let _ = macro_rows.take("a");
        let _ = macro_rows.take("a");
    }

    #[test]
    #[should_panic(expected = "unconsumed macro rows")]
    fn macro_rows_finish_panics_on_leftover_keys() {
        let mut macro_rows = MacroRows::new(vec![bool_item("a"), bool_item("forgotten")]);
        let _ = macro_rows.take("a");
        macro_rows.finish();
    }

    #[test]
    fn macro_rows_finish_is_quiet_when_fully_consumed() {
        let mut macro_rows = MacroRows::new(vec![bool_item("a"), bool_item("b")]);
        let _ = macro_rows.take("a");
        let _ = macro_rows.take("b");
        macro_rows.finish();
    }

    #[test]
    fn visualizer_items_structure() {
        let config = VisualizerConfig::default();
        let theme = nokkvi_data::types::theme_file::ThemeFile::default();
        let entries = build_visualizer_items(&config, &theme, "everforest");

        assert_eq!(
            header_labels(&entries),
            vec![
                "Frame",
                "Signal",
                "Bars",
                "Bar Colors (Dark)",
                "Bar Colors (Light)",
                "Lines",
                "Scope",
                "MilkDrop"
            ],
            "Visualizer tab section headers diverge",
        );

        let restore = SentinelKind::RestoreVisualizer.to_key();
        assert_section_keys(
            &entries,
            "Frame",
            &[
                restore.as_str(),
                vkeys::HEIGHT_PERCENT,
                vkeys::CARD_HEIGHT_PERCENT,
                vkeys::CARD_OVER_COVER,
                vkeys::OPACITY,
                vkeys::BLOOM,
                vkeys::BLOOM_INTENSITY,
                vkeys::BEAT_REACTIVITY,
                vkeys::CRT,
            ],
        );
        assert_section_keys(
            &entries,
            "Signal",
            &[
                vkeys::NOISE_REDUCTION,
                vkeys::LOWER_CUTOFF_FREQ,
                vkeys::HIGHER_CUTOFF_FREQ,
                vkeys::AUTO_SENSITIVITY,
            ],
        );
        assert_section_keys(
            &entries,
            "Bars",
            &[
                vkeys::BARS_PLACEMENT,
                vkeys::WAVES,
                vkeys::WAVES_SMOOTHING,
                vkeys::MONSTERCAT,
                vkeys::BARS_MAX_BARS,
                vkeys::BARS_BAR_WIDTH_MIN,
                vkeys::BARS_BAR_WIDTH_MAX,
                vkeys::BARS_BAR_SPACING,
                vkeys::BARS_BORDER_WIDTH,
                vkeys::BARS_LED_BARS,
                vkeys::BARS_LED_SEGMENT_HEIGHT_PERCENT,
                vkeys::BARS_GRADIENT_MODE,
                vkeys::BARS_GRADIENT_ORIENTATION,
                vkeys::BARS_PEAK_GRADIENT_MODE,
                vkeys::BARS_PEAK_MODE,
                vkeys::BARS_PEAK_HOLD_TIME,
                vkeys::BARS_PEAK_FADE_TIME,
                vkeys::BARS_PEAK_FALL_SPEED,
                vkeys::BARS_PEAK_HEIGHT_RATIO,
                vkeys::BARS_BAR_DEPTH_3D,
                vkeys::BARS_FLASH_INTENSITY,
                vkeys::BARS_TRAILS,
                vkeys::BARS_ECHO,
                vkeys::BARS_REFLECTION,
                vkeys::BARS_REFLECTION_BELOW_COVER,
                vkeys::BARS_HORIZON,
            ],
        );
        assert_section_keys(
            &entries,
            "Bar Colors (Dark)",
            &[
                "dark.visualizer.border_color",
                "dark.visualizer.border_opacity",
                "dark.visualizer.led_border_opacity",
                "dark.visualizer.bar_gradient_colors",
                "dark.visualizer.peak_gradient_colors",
            ],
        );
        assert_section_keys(
            &entries,
            "Bar Colors (Light)",
            &[
                "light.visualizer.border_color",
                "light.visualizer.border_opacity",
                "light.visualizer.led_border_opacity",
                "light.visualizer.bar_gradient_colors",
                "light.visualizer.peak_gradient_colors",
            ],
        );
        assert_section_keys(
            &entries,
            "Lines",
            &[
                vkeys::LINES_PLACEMENT,
                vkeys::LINES_POINT_COUNT,
                vkeys::LINES_LINE_THICKNESS,
                vkeys::LINES_OUTLINE_THICKNESS,
                vkeys::LINES_OUTLINE_OPACITY,
                vkeys::LINES_ANIMATION_SPEED,
                vkeys::LINES_GRADIENT_MODE,
                vkeys::LINES_FILL_OPACITY,
                vkeys::LINES_GLOW_INTENSITY,
                vkeys::LINES_MIRROR,
                vkeys::LINES_STYLE,
                vkeys::LINES_BOAT,
                vkeys::LINES_TRAILS,
                vkeys::LINES_ECHO,
                vkeys::LINES_REFLECTION,
                vkeys::LINES_REFLECTION_BELOW_COVER,
                vkeys::LINES_HORIZON,
            ],
        );
        assert_section_keys(
            &entries,
            "Scope",
            &[
                vkeys::SCOPE_PLACEMENT,
                vkeys::SCOPE_RADIUS,
                vkeys::SCOPE_SENSITIVITY,
                vkeys::SCOPE_POINT_COUNT,
                vkeys::SCOPE_LINE_THICKNESS,
                vkeys::SCOPE_FILL_OPACITY,
                vkeys::SCOPE_GLOW_INTENSITY,
                vkeys::SCOPE_OUTLINE_THICKNESS,
                vkeys::SCOPE_OUTLINE_OPACITY,
                vkeys::SCOPE_GRADIENT_MODE,
                vkeys::SCOPE_ANIMATION_SPEED,
                vkeys::SCOPE_STYLE,
                vkeys::SCOPE_PARTICLES,
                vkeys::SCOPE_PARTICLE_COUNT,
                vkeys::SCOPE_PARTICLE_SPEED,
                vkeys::SCOPE_BEAM,
                vkeys::SCOPE_TRAILS,
                vkeys::SCOPE_ECHO,
                vkeys::SCOPE_TUNNEL,
            ],
        );
        assert_section_keys(
            &entries,
            "MilkDrop",
            &[
                vkeys::MILKDROP_PLACEMENT,
                vkeys::MILKDROP_PRESET_INTERVAL_SECS,
                vkeys::MILKDROP_PRESET_CROSSFADE_SECS,
                vkeys::MILKDROP_SWITCH_ON_TRACK_CHANGE,
                vkeys::MILKDROP_PRESET_SOURCE,
                vkeys::MILKDROP_RENDER_QUALITY,
                vkeys::MILKDROP_SHOW_PRESET_NAMES,
            ],
        );

        // Single coarse backstop: the per-section pins above sum to
        // 9 + 4 + 26 + 5 + 5 + 17 + 19 + 7 = 92. Catches an item landing OUTSIDE
        // the pinned sections (which the section asserts cannot see).
        assert_eq!(count_items(&entries), 92);
    }

    /// Every dispatchable Visualizer-table key renders exactly one UI row —
    /// the table (dispatch) and the builder (display) cannot drift. The
    /// builder's MacroRows::finish() guards the other direction (a table row
    /// the builder forgot to take panics in debug).
    #[test]
    fn every_visualizer_scalar_key_has_a_ui_row() {
        let config = VisualizerConfig::default();
        let theme = nokkvi_data::types::theme_file::ThemeFile::default();
        let entries = build_visualizer_items(&config, &theme, "everforest");
        let keys = extract_keys(&entries);
        for def in nokkvi_data::services::settings_tables::TAB_VISUALIZER_SETTINGS {
            assert!(
                keys.contains(&def.key),
                "Visualizer table key {} has no UI row",
                def.key
            );
        }
    }

    #[test]
    fn visualizer_items_key_paths() {
        let config = VisualizerConfig::default();
        let theme = nokkvi_data::types::theme_file::ThemeFile::default();
        let entries = build_visualizer_items(&config, &theme, "everforest");
        let keys = extract_keys(&entries);

        // Spot-check critical key paths that config_writer depends on
        assert!(
            keys.contains(&vkeys::NOISE_REDUCTION),
            "Missing noise_reduction key"
        );
        assert!(
            keys.contains(&vkeys::BARS_BAR_SPACING),
            "Missing bar_spacing key"
        );
        assert!(
            keys.contains(&vkeys::BARS_GRADIENT_MODE),
            "Missing gradient_mode key"
        );
        assert!(
            keys.contains(&vkeys::BARS_PEAK_MODE),
            "Missing peak_mode key"
        );
        assert!(
            keys.contains(&vkeys::AUTO_SENSITIVITY),
            "Missing auto_sensitivity key"
        );
        assert!(
            keys.contains(&vkeys::BARS_BAR_DEPTH_3D),
            "Missing bar_depth_3d key"
        );
        assert!(
            keys.contains(&"dark.visualizer.bar_gradient_colors"),
            "Missing dark bar_gradient_colors key"
        );
        assert!(
            keys.contains(&"light.visualizer.bar_gradient_colors"),
            "Missing light bar_gradient_colors key"
        );
    }

    #[test]
    fn visualizer_items_value_types() {
        let config = VisualizerConfig::default();
        let theme = nokkvi_data::types::theme_file::ThemeFile::default();
        let entries = build_visualizer_items(&config, &theme, "everforest");

        for entry in &entries {
            if let SettingsEntry::Item(item) = entry {
                let k = item.key.as_ref();
                if super::super::sentinel::SentinelKind::from_key(k).is_some() {
                    // Sentinel keys (restore buttons, etc.) — skip
                } else if k == vkeys::NOISE_REDUCTION || k == vkeys::MONSTERCAT {
                    // Float settings
                    assert!(
                        matches!(item.value, SettingValue::Float { .. }),
                        "Expected Float for {}, got {:?}",
                        item.key,
                        item.value
                    );
                } else if k == vkeys::WAVES
                    || k == vkeys::BARS_LED_BARS
                    || k == vkeys::AUTO_SENSITIVITY
                {
                    // Bool settings
                    assert!(
                        matches!(item.value, SettingValue::Bool(_)),
                        "Expected Bool for {}, got {:?}",
                        item.key,
                        item.value
                    );
                } else if k == vkeys::BARS_GRADIENT_MODE
                    || k == vkeys::BARS_GRADIENT_ORIENTATION
                    || k == vkeys::BARS_PEAK_GRADIENT_MODE
                    || k == vkeys::BARS_PEAK_MODE
                {
                    // Enum settings
                    assert!(
                        matches!(item.value, SettingValue::Enum { .. }),
                        "Expected Enum for {}, got {:?}",
                        item.key,
                        item.value
                    );
                } else if k.contains("gradient_colors") {
                    // Color arrays
                    assert!(
                        matches!(item.value, SettingValue::ColorArray(_)),
                        "Expected ColorArray for {}, got {:?}",
                        item.key,
                        item.value
                    );
                }
                // Other items are fine
            }
        }
    }

    #[test]
    fn visualizer_items_defaults_match_config() {
        let config = VisualizerConfig::shipped();
        let theme = nokkvi_data::types::theme_file::ThemeFile::default();
        let entries = build_visualizer_items(&config, &theme, "everforest");

        // When built from what a new install has, value should equal default for every item
        // (skip __ sentinel keys — they're action buttons, not config values)
        for entry in &entries {
            if let SettingsEntry::Item(item) = entry {
                if super::super::sentinel::SentinelKind::from_key(&item.key).is_some() {
                    continue;
                }
                let val_display = item.value.display();
                let default_display = item.default.display();
                assert_eq!(
                    val_display, default_display,
                    "Setting '{}' value ({}) != default ({}) when built from VisualizerConfig::shipped()",
                    item.key, val_display, default_display
                );
            }
        }
    }

    /// Reset to Default on a Theme row gives what a new install has.
    #[test]
    fn theme_rows_reset_to_the_shipped_values() {
        let shipped = nokkvi_data::services::settings_tables::shipped_live_settings();
        let entries = build_theme_items(
            &nokkvi_data::types::theme_file::ThemeFile::default(),
            shipped.rounded_mode,
            shipped.opacity_gradient,
            shipped.dynamic_accent,
            shipped.dynamic_visualizer,
            false,
        );
        for entry in &entries {
            if let SettingsEntry::Item(item) = entry {
                assert_eq!(item.default.display(), item.value.display(), "{}", item.key);
            }
        }
    }

    /// Browse Themes says which of a theme's colors the album art stands in
    /// for, as long as a switch is on: a pick changes neither switch.
    #[test]
    fn browse_themes_says_what_the_album_art_colors() {
        let note = |accent, visualizer| {
            build_theme_items(
                &nokkvi_data::types::theme_file::ThemeFile::default(),
                nokkvi_data::types::player_settings::RoundedMode::Off,
                false,
                accent,
                visualizer,
                false,
            )
            .into_iter()
            .find_map(|entry| match entry {
                SettingsEntry::Item(item) if item.key == "__theme_picker" => {
                    item.subtitle.map(|text| text.to_string())
                }
                _ => None,
            })
            .expect("the Browse Themes row")
        };
        assert_eq!(note(false, false), "Preview and pick a theme");
        assert_eq!(
            note(true, true),
            "Preview and pick a theme · While music plays, album art colors the accent and \
             visualizer"
        );
        assert_eq!(
            note(true, false),
            "Preview and pick a theme · While music plays, album art colors the accent"
        );
        assert_eq!(
            note(false, true),
            "Preview and pick a theme · While music plays, album art colors the visualizer"
        );
    }

    #[test]
    fn theme_items_structure() {
        let theme = nokkvi_data::types::theme_file::ThemeFile::default();
        let entries = build_theme_items(
            &theme,
            nokkvi_data::types::player_settings::RoundedMode::Off,
            true,
            false,
            false,
            false,
        );

        // The inline per-color editors were stripped (theme colors are edited
        // in the theme TOML file now), so the Theme tab is just the mode/display
        // toggles plus the theme-picker opener.
        assert_eq!(
            header_labels(&entries),
            vec!["Mode", "Display", "Select Theme"],
            "Theme tab section headers diverge",
        );

        assert_section_keys(&entries, "Mode", &["general.light_mode"]);
        assert_section_keys(
            &entries,
            "Display",
            &[
                "general.rounded_mode",
                "general.opacity_gradient",
                "general.dynamic_accent",
                "general.dynamic_visualizer",
            ],
        );

        // Select Theme is a single row: the "Browse Themes…" opener that
        // launches the modal picker (no restore sentinel, no inline list).
        assert_section_keys(&entries, "Select Theme", &["__theme_picker"]);
        assert_eq!(
            entry_on_activate(&entries, "__theme_picker"),
            Some(ActivateKind::ThemePicker),
            "the Browse Themes opener must carry ActivateKind::ThemePicker",
        );
    }

    #[test]
    fn general_items_structure() {
        // Structure-only test — keys are independent of the string values,
        // so the Default sentinels are fine here. Default boolean fields are
        // all `false`; that's enough since the General tab has no
        // conditional rows.
        let data = GeneralSettingsData::default();
        let entries = build_general_items(&data);

        assert_eq!(
            header_labels(&entries),
            vec![
                "Library",
                "Display",
                "Behavior",
                "Window & Tray",
                "Advanced",
                "Account"
            ],
            "General tab section headers diverge",
        );

        let logout = SentinelKind::Logout.to_key();
        assert_eq!(
            extract_keys(&entries),
            vec![
                "general.library_page_size",
                "general.artwork_resolution",
                "general.track_artwork",
                "general.show_album_artists_only",
                "general.similar_artists_online",
                "general.similar_artists_deezer",
                "general.group_artist_albums",
                "general.start_view",
                "general.suppress_library_refresh_toasts",
                "general.enter_behavior",
                "general.enter_shuffle",
                "general.harbour_expandable_shelves",
                "general.stable_viewport",
                "general.auto_follow_playing",
                "general.seek_step",
                "general.show_tray_icon",
                "general.close_to_tray",
                "general.local_music_path",
                "general.verbose_config",
                "general.server_url",
                "general.username",
                logout.as_str(),
            ],
            "General tab item keys diverge (order matters)",
        );
    }

    #[test]
    fn interface_items_structure() {
        use super::super::items_interface::{InterfaceSettingsData, build_interface_items};
        // Defaults fall through every conditional gate: `artwork_column_mode
        // = "test-default"` resolves to `ArtworkColumnMode::Auto` (not
        // stretched), `track_info_display` to a non-MiniPlayer mode, and
        // `toolbar_style` to the shipped Compact, under which One Strip's row
        // shows and Auto-hide's do not; so the stretch-fit knob, the Visible
        // Controls ToggleSet, and the auto-hide rows are all absent from this
        // baseline. Their gates are pinned by the dedicated tests below and in
        // items_interface.rs.
        let data = InterfaceSettingsData::default();
        let entries = build_interface_items(&data);

        assert_eq!(
            header_labels(&entries),
            vec![
                "Navigation",
                "Lists",
                "Player",
                "Font & Icons",
                "Metadata Strip",
                "Artwork Overlays",
                "Artwork Column",
                "Theater"
            ],
            "Interface tab section headers diverge",
        );

        assert_eq!(
            extract_keys(&entries),
            vec![
                "general.nav_layout",
                "general.nav_one_strip",
                "general.nav_view_button",
                "general.nav_display_mode",
                "__toggle_nav_tabs",
                "__toggle_nav_buttons",
                "general.nav_menu_at_end",
                "general.number_keys_follow_tab_order",
                "__reset_tab_order",
                "__edit_layout",
                "general.lock_pane_sizes",
                "general.queue_layout",
                "__toggle_library_lists",
                "general.slot_row_height",
                "general.list_row_height",
                "general.list_spacing",
                "general.slot_text_links",
                "general.scrollbar_visibility",
                "general.toolbar_style",
                "general.player_bar_style",
                "general.horizontal_volume",
                "__toggle_bar_modes_queue",
                "__toggle_bar_modes_audio",
                "general.player_bar_show_active_modes",
                "general.seekbar_style",
                "general.player_bar_over_cover",
                "general.ui_scale",
                "font_family",
                "general.icon_set",
                "general.track_info_display",
                "__toggle_strip_fields",
                "general.strip_merged_mode",
                "general.strip_show_labels",
                "general.strip_separator",
                "general.strip_click_action",
                "__toggle_artwork_overlays",
                "general.artwork_column_mode",
                "general.artwork_cover",
                "general.cover_pane_fit",
                "general.cover_extend_edges",
                "general.artwork_auto_max_pct",
                "general.artwork_vertical_height_pct",
                "general.theater_cover_fit",
                "general.theater_controls",
                "general.theater_window_fullscreen",
            ],
            "Interface tab baseline item keys diverge (order matters)",
        );
    }

    #[test]
    fn interface_items_artwork_column_stretched_adds_fit_knob() {
        use super::super::items_interface::{InterfaceSettingsData, build_interface_items};

        // Absent at baseline (Auto mode)…
        let baseline = build_interface_items(&InterfaceSettingsData::default());
        assert!(
            !extract_keys(&baseline).contains(&"general.artwork_column_stretch_fit"),
            "stretch-fit knob must be absent outside stretched modes",
        );

        // …and appended last in stretched mode.
        let data = InterfaceSettingsData {
            artwork_column_mode: "Always (Stretched)".into(),
            ..Default::default()
        };
        let stretched = build_interface_items(&data);
        assert_eq!(
            extract_keys(&stretched).last().copied(),
            Some("general.artwork_column_stretch_fit"),
            "stretched mode appends the fit knob as the final row",
        );
    }

    #[test]
    fn playback_items_structure_off_mode() {
        use super::super::items_playback::{PlaybackSettingsData, build_playback_items};
        // `volume_normalization = "test-default"` matches neither "AGC" nor
        // any ReplayGain label, so the conditional knobs are omitted; the
        // rating reminder is disabled by default so only its enable toggle
        // shows (timing rows are gated off).
        let data = PlaybackSettingsData::default();
        let entries = build_playback_items(&data);

        assert_eq!(
            header_labels(&entries),
            vec![
                "Transitions",
                "Fading",
                "Volume Normalization",
                "Streaming Quality",
                "Scrobbling",
                "Radio Scrobbling",
                "UI Sounds",
                "Notifications",
                "Rating Reminder",
                "Playlists",
                "Discord"
            ],
            "Playback tab section headers diverge",
        );

        assert_eq!(
            extract_keys(&entries),
            vec![
                "general.crossfade_enabled",
                "general.lyrics_mode",
                "general.lyrics_fetch_online",
                "general.lyrics_backdrop_blur",
                "general.lyrics_word_highlight",
                "general.lyrics_alignment",
                "general.lyrics_text_size",
                "general.lyrics_other_lines",
                "general.crossfade_duration",
                "general.crossfade_curve",
                "general.crossfade_min_track",
                "general.crossfade_album_gapless",
                "general.bit_perfect",
                "general.rewind_on_previous",
                "general.autoplay_enabled",
                "general.skip_low_rated",
                // Fading (the fade enables / skip mode default off, so their
                // duration rows are gated out here — see the enabled-variant
                // test).
                "general.smooth_track_starts",
                "general.fade_on_pause",
                "general.fade_on_stop",
                "general.fade_on_skip",
                "general.fade_radio_transitions",
                "general.skip_silence",
                "general.crossfade_offset",
                "general.crossfade_bar_snap",
                "general.volume_normalization",
                "general.stream_format",
                "general.stream_max_bitrate",
                "general.scrobbling_enabled",
                "general.scrobble_threshold",
                "general.radio_scrobbling_enabled",
                "general.radio_scrobble_threshold_secs",
                "general.radio_now_playing_enabled",
                "__set_listenbrainz_token",
                "__verify_listenbrainz",
                "__set_lastfm_credentials",
                "__connect_lastfm",
                "__disconnect_lastfm",
                "general.sfx_volume",
                "general.song_change_notification",
                "general.rating_reminder_enabled",
                "general.rating_change_notification_enabled",
                "general.love_change_notification_enabled",
                "general.quick_add_to_playlist",
                "general.default_playlist_name",
                "general.queue_show_default_playlist",
                "general.discord_presence",
                "general.discord_app_id",
            ],
            "Playback tab Off-mode item keys diverge (order matters)",
        );
    }

    /// M5: each fade duration row appears only when its enable is on (the
    /// AGC-target / rating-reminder conditional pattern — rows are taken
    /// unconditionally so `finish()` stays data-independent, pushed
    /// conditionally).
    #[test]
    fn playback_items_structure_fading_enables_gate_duration_rows() {
        use super::super::items_playback::{PlaybackSettingsData, build_playback_items};
        let both = PlaybackSettingsData {
            fade_on_pause: true,
            fade_on_stop: true,
            fade_on_skip: "Crossfade".into(),
            ..Default::default()
        };
        assert_section_keys(
            &build_playback_items(&both),
            "Fading",
            &[
                "general.smooth_track_starts",
                "general.fade_on_pause",
                "general.fade_pause_ms",
                "general.fade_on_stop",
                "general.fade_stop_ms",
                "general.fade_on_skip",
                "general.fade_skip_secs",
                "general.fade_radio_transitions",
                "general.skip_silence",
                "general.crossfade_offset",
                "general.crossfade_bar_snap",
            ],
        );

        let pause_only = PlaybackSettingsData {
            fade_on_pause: true,
            ..Default::default()
        };
        assert_section_keys(
            &build_playback_items(&pause_only),
            "Fading",
            &[
                "general.smooth_track_starts",
                "general.fade_on_pause",
                "general.fade_pause_ms",
                "general.fade_on_stop",
                "general.fade_on_skip",
                "general.fade_radio_transitions",
                "general.skip_silence",
                "general.crossfade_offset",
                "general.crossfade_bar_snap",
            ],
        );

        // M7: the skip duration row also follows Boundary Fade (either real
        // mode shows it; the Off / test-default labels keep it hidden).
        let skip_boundary = PlaybackSettingsData {
            fade_on_skip: "Boundary Fade".into(),
            ..Default::default()
        };
        assert_section_keys(
            &build_playback_items(&skip_boundary),
            "Fading",
            &[
                "general.smooth_track_starts",
                "general.fade_on_pause",
                "general.fade_on_stop",
                "general.fade_on_skip",
                "general.fade_skip_secs",
                "general.fade_radio_transitions",
                "general.skip_silence",
                "general.crossfade_offset",
                "general.crossfade_bar_snap",
            ],
        );
    }

    #[test]
    fn playback_items_structure_rating_reminder_enabled_shows_timing_rows() {
        use super::super::items_playback::{PlaybackSettingsData, build_playback_items};
        // Enabled + percentage trigger surfaces both the timing dropdown and
        // the percentage knob.
        let percentage = PlaybackSettingsData {
            rating_reminder_enabled: true,
            rating_reminder_trigger: "Percentage Played".into(),
            ..Default::default()
        };
        assert_section_keys(
            &build_playback_items(&percentage),
            "Rating Reminder",
            &[
                "general.rating_reminder_enabled",
                "general.rating_change_notification_enabled",
                "general.love_change_notification_enabled",
                "general.rating_reminder_trigger",
                "general.rating_reminder_percent",
            ],
        );

        // On-scrobble trigger hides the percentage knob.
        let scrobble = PlaybackSettingsData {
            rating_reminder_enabled: true,
            rating_reminder_trigger: "On Scrobble".into(),
            ..Default::default()
        };
        assert_section_keys(
            &build_playback_items(&scrobble),
            "Rating Reminder",
            &[
                "general.rating_reminder_enabled",
                "general.rating_change_notification_enabled",
                "general.love_change_notification_enabled",
                "general.rating_reminder_trigger",
            ],
        );
    }

    #[test]
    fn playback_items_structure_agc_mode_shows_target_level() {
        use super::super::items_playback::{PlaybackSettingsData, build_playback_items};
        // AGC mode adds the target-level dropdown beneath the mode picker.
        let data = PlaybackSettingsData {
            volume_normalization: "AGC".into(),
            ..Default::default()
        };
        assert_section_keys(
            &build_playback_items(&data),
            "Volume Normalization",
            &[
                "general.volume_normalization",
                "general.normalization_level",
            ],
        );
    }

    #[test]
    fn playback_items_structure_replay_gain_mode_shows_rg_knobs() {
        use super::super::items_playback::{PlaybackSettingsData, build_playback_items};
        // RG modes add the four ReplayGain knobs beneath the mode picker.
        let data = PlaybackSettingsData {
            volume_normalization: "ReplayGain (Track)".into(),
            ..Default::default()
        };
        assert_section_keys(
            &build_playback_items(&data),
            "Volume Normalization",
            &[
                "general.volume_normalization",
                "general.replay_gain_preamp_db",
                "general.replay_gain_fallback_db",
                "general.replay_gain_fallback_to_agc",
                "general.replay_gain_prevent_clipping",
            ],
        );
    }

    /// The Streaming Quality section holds its two rows in every
    /// normalization mode: the conditional AGC / ReplayGain knobs land in
    /// Volume Normalization above it, never inside it, and Max Bitrate shows
    /// whatever the format (its subtitle says when it applies).
    #[test]
    fn playback_items_structure_streaming_quality_holds_format_then_bitrate() {
        use super::super::items_playback::{PlaybackSettingsData, build_playback_items};
        for mode in ["Off", "AGC", "ReplayGain (Track)", "ReplayGain (Album)"] {
            for format in ["Original", "Opus", "MP3"] {
                let data = PlaybackSettingsData {
                    volume_normalization: mode.into(),
                    stream_format: format.into(),
                    ..Default::default()
                };
                assert_section_keys(
                    &build_playback_items(&data),
                    "Streaming Quality",
                    &["general.stream_format", "general.stream_max_bitrate"],
                );
            }
        }
    }

    /// What nokkvi's player row on the server forces closes the Streaming
    /// Quality section, read-only, only while it forces something: a forced
    /// transcoding, or a max bit rate alone.
    #[test]
    fn playback_items_structure_streaming_quality_ends_with_the_servers_override() {
        use nokkvi_data::types::player_override::{ForcedTranscoding, PlayerOverride};

        use super::super::items_playback::{PlaybackSettingsData, build_playback_items};
        let forced = Some(ForcedTranscoding {
            format: "mp3".to_owned(),
            default_bitrate_kbps: Some(192),
        });
        for found in [PlayerOverride::of(forced, 0), PlayerOverride::of(None, 96)] {
            let data = PlaybackSettingsData {
                server_player_override: found,
                ..Default::default()
            };
            assert_section_keys(
                &build_playback_items(&data),
                "Streaming Quality",
                &[
                    "general.stream_format",
                    "general.stream_max_bitrate",
                    "general.server_player_override",
                ],
            );
        }
    }

    /// Find the first `SettingItem` matching `key` and assert it carries the
    /// "Enter ↵" dialog/picker flag (`needs_enter_hint == true`). Used by the
    /// regression tests below for tier-0 defect #0.3.
    fn assert_entry_needs_enter_hint(entries: &[SettingsEntry], key: &str) {
        let found = entries
            .iter()
            .find_map(|e| match e {
                SettingsEntry::Item(it) if it.key.as_ref() == key => Some(it),
                _ => None,
            })
            .unwrap_or_else(|| panic!("missing settings entry for key {key}"));
        assert!(
            found.needs_enter_hint,
            "Expected SettingItem '{key}' to have needs_enter_hint=true (dialog/picker row should show \"Enter ↵\" affordance)"
        );
    }

    /// Regression test for tier-0 defect #0.3 — the Font Family row in the
    /// Interface tab opens a picker on Enter, so the renderer must show the
    /// "Enter ↵" hint when it is centered. Prior to the fix, the renderer
    /// gated the hint on a dead-letter key string (`theme.font.family`)
    /// instead of the live key (`font_family`), silently dropping the
    /// affordance.
    #[test]
    fn interface_items_font_family_has_enter_hint() {
        use super::super::items_interface::{InterfaceSettingsData, build_interface_items};
        let data = InterfaceSettingsData::default();
        let entries = build_interface_items(&data);
        assert_entry_needs_enter_hint(&entries, "font_family");
    }

    /// Regression test for tier-0 defect #0.3 — the Default Playlist row in
    /// the Playback tab opens the default-playlist picker on Enter.
    /// Previously the renderer's hint gate omitted this key entirely.
    #[test]
    fn playback_items_default_playlist_name_has_enter_hint() {
        use super::super::items_playback::{PlaybackSettingsData, build_playback_items};
        let data = PlaybackSettingsData::default();
        let entries = build_playback_items(&data);
        assert_entry_needs_enter_hint(&entries, "general.default_playlist_name");
    }

    /// Regression test for tier-0 defect #0.3 — the Local Music Path row in
    /// the General tab opens a free-text input dialog on Enter. This row
    /// was the only one of the three that *did* render the hint pre-fix
    /// (the renderer's string match included it); the test guards against
    /// future regressions when the structural flag replaces the match.
    #[test]
    fn general_items_local_music_path_has_enter_hint() {
        let data = GeneralSettingsData::default();
        let entries = build_general_items(&data);
        assert_entry_needs_enter_hint(&entries, "general.local_music_path");
    }

    /// Find the first `SettingItem` matching `key` and return its
    /// `on_activate` intent.
    fn entry_on_activate(entries: &[SettingsEntry], key: &str) -> Option<ActivateKind> {
        entries
            .iter()
            .find_map(|e| match e {
                SettingsEntry::Item(it) if it.key.as_ref() == key => Some(it),
                _ => None,
            })
            .unwrap_or_else(|| panic!("missing settings entry for key {key}"))
            .on_activate
    }

    /// The three dialog/picker rows carry a structural `on_activate` intent so
    /// `EditActivate` dispatches on the enum instead of string-matching the key.
    /// Guards against a key rename silently dropping the action while leaving the
    /// (flag-driven) Enter hint intact.
    #[test]
    fn setting_items_carry_on_activate_intent() {
        use super::super::{
            items_interface::{InterfaceSettingsData, build_interface_items},
            items_playback::{PlaybackSettingsData, build_playback_items},
        };

        let interface = build_interface_items(&InterfaceSettingsData::default());
        assert_eq!(
            entry_on_activate(&interface, "font_family"),
            Some(ActivateKind::FontPicker),
            "font_family row should carry FontPicker activation intent"
        );

        let general = build_general_items(&GeneralSettingsData::default());
        assert_eq!(
            entry_on_activate(&general, "general.local_music_path"),
            Some(ActivateKind::TextInputDialog),
            "local_music_path row should carry TextInputDialog activation intent"
        );

        let playback = build_playback_items(&PlaybackSettingsData::default());
        assert_eq!(
            entry_on_activate(&playback, "general.default_playlist_name"),
            Some(ActivateKind::PlaylistPicker),
            "default_playlist_name row should carry PlaylistPicker activation intent"
        );
    }

    #[test]
    fn setting_value_increment_decrement_roundtrip() {
        // Float
        let float_val = SettingValue::Float {
            val: 0.5,
            min: 0.0,
            max: 1.0,
            step: 0.1,
            unit: "",
        };
        let incremented = float_val.increment().unwrap();
        if let SettingValue::Float { val, .. } = incremented {
            assert!((val - 0.6).abs() < 1e-10, "Float increment failed");
        }

        // Int
        let int_val = SettingValue::Int {
            val: 5,
            min: 0,
            max: 10,
            step: 1,
            unit: "",
        };
        let decremented = int_val.decrement().unwrap();
        if let SettingValue::Int { val, .. } = decremented {
            assert_eq!(val, 4, "Int decrement failed");
        }

        // Bool
        let bool_val = SettingValue::Bool(false);
        let toggled = bool_val.increment().unwrap();
        assert!(matches!(toggled, SettingValue::Bool(true)));

        // Enum
        let enum_val = SettingValue::Enum {
            val: "a".to_string(),
            options: vec!["a", "b", "c"],
        };
        let next = enum_val.increment().unwrap();
        if let SettingValue::Enum { val, .. } = next {
            assert_eq!(val, "b");
        }

        // Enum wraps around
        let enum_last = SettingValue::Enum {
            val: "c".to_string(),
            options: vec!["a", "b", "c"],
        };
        let wrapped = enum_last.increment().unwrap();
        if let SettingValue::Enum { val, .. } = wrapped {
            assert_eq!(val, "a", "Enum should wrap around");
        }
    }

    #[test]
    fn setting_value_boundary_clamp() {
        // Float at max stays at max
        let at_max = SettingValue::Float {
            val: 1.0,
            min: 0.0,
            max: 1.0,
            step: 0.1,
            unit: "",
        };
        if let SettingValue::Float { val, .. } = at_max.increment().unwrap() {
            assert!((val - 1.0).abs() < 1e-10, "Should clamp at max");
        }

        // Int at min stays at min
        let at_min = SettingValue::Int {
            val: 0,
            min: 0,
            max: 10,
            step: 1,
            unit: "",
        };
        if let SettingValue::Int { val, .. } = at_min.decrement().unwrap() {
            assert_eq!(val, 0, "Should clamp at min");
        }
    }

    #[test]
    fn non_editable_values_return_none() {
        let hex = SettingValue::HexColor("#ff0000".to_string());
        assert!(hex.increment().is_none());
        assert!(hex.decrement().is_none());
        assert!(!hex.is_editable());

        let text = SettingValue::Text("hello".to_string());
        assert!(text.increment().is_none());
        assert!(!text.is_editable());

        let colors = SettingValue::ColorArray(vec!["#ff0000".to_string()]);
        assert!(colors.increment().is_none());
        assert!(!colors.is_editable());
    }

    #[test]
    fn set_fraction_snaps_to_step_and_clamps_for_float() {
        let base = SettingValue::Float {
            val: 0.0,
            min: 0.0,
            max: 1.0,
            step: 0.05,
            unit: "",
        };

        // 0.0 / 0.5 / 1.0 hit min, midpoint, max exactly.
        for (frac, want) in [(0.0_f32, 0.0_f64), (0.5, 0.5), (1.0, 1.0)] {
            let SettingValue::Float { val, .. } = base.set_fraction(frac).unwrap() else {
                panic!("set_fraction returned non-Float variant");
            };
            assert!(
                (val - want).abs() < 1e-9,
                "frac {frac} -> {val} (want {want})"
            );
        }

        // A fraction that lands between steps snaps to the nearest 0.05 multiple.
        let SettingValue::Float { val, .. } = base.set_fraction(0.43).unwrap() else {
            panic!();
        };
        assert!(
            (val - 0.45).abs() < 1e-9,
            "expected snap to 0.45, got {val}"
        );

        // Out-of-range fractions clamp.
        let SettingValue::Float { val, .. } = base.set_fraction(-0.5).unwrap() else {
            panic!();
        };
        assert!((val - 0.0).abs() < 1e-9);
        let SettingValue::Float { val, .. } = base.set_fraction(1.5).unwrap() else {
            panic!();
        };
        assert!((val - 1.0).abs() < 1e-9);
    }

    #[test]
    fn set_fraction_snaps_to_step_and_clamps_for_int() {
        let base = SettingValue::Int {
            val: 0,
            min: 1000,
            max: 22050,
            step: 100,
            unit: " Hz",
        };

        // Endpoints map to min / max exactly.
        let SettingValue::Int { val, .. } = base.set_fraction(0.0).unwrap() else {
            panic!();
        };
        assert_eq!(val, 1000);
        let SettingValue::Int { val, .. } = base.set_fraction(1.0).unwrap() else {
            panic!();
        };
        assert_eq!(val, 22050);

        // Midpoint snaps to nearest step boundary above min.
        let SettingValue::Int { val, .. } = base.set_fraction(0.5).unwrap() else {
            panic!();
        };
        assert_eq!(val % 100, 0, "expected snap to 100 Hz step, got {val}");

        // Non-incrementable variants reject the call.
        assert!(
            SettingValue::Bool(true).set_fraction(0.5).is_none(),
            "Bool should not accept set_fraction"
        );
    }

    #[test]
    fn settings_descriptions_fit_in_footer() {
        let general = crate::views::settings::items_general::GeneralSettingsData::default();
        let interface = crate::views::settings::items_interface::InterfaceSettingsData::default();
        let playback = crate::views::settings::items_playback::PlaybackSettingsData::default();
        let hotkeys = nokkvi_data::types::hotkey_config::HotkeyConfig::default();
        let theme = nokkvi_data::types::theme_file::ThemeFile::default();
        let visualizer = crate::visualizer_config::VisualizerConfig::default();

        let mut all_entries = Vec::new();
        all_entries.extend(crate::views::settings::items_general::build_general_items(
            &general,
        ));
        all_entries
            .extend(crate::views::settings::items_interface::build_interface_items(&interface));
        all_entries.extend(crate::views::settings::items_playback::build_playback_items(&playback));
        all_entries.extend(crate::views::settings::items_hotkeys::build_hotkeys_items(
            &hotkeys, None,
        ));
        all_entries.extend(crate::views::settings::items_theme::build_theme_items(
            &theme,
            nokkvi_data::types::player_settings::RoundedMode::Off,
            true,
            false,
            false,
            false,
        ));
        all_entries.extend(
            crate::views::settings::items_visualizer::build_visualizer_items(
                &visualizer,
                &theme,
                "everforest",
            ),
        );

        for entry in all_entries {
            if let SettingsEntry::Item(item) = entry
                && let Some(subtitle) = item.subtitle
            {
                let newlines = subtitle.chars().filter(|c| *c == '\n').count();
                assert!(
                    newlines <= 4,
                    "Description for '{}' has {} newlines, which exceeds the max of 4. This will overflow the footer.\nDescription:\n{}",
                    item.label,
                    newlines,
                    subtitle
                );
            }
        }
    }
}
