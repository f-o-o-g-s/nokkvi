//! Consolidated view-column copy-steps for all 7 slot-list views + the rules
//! preview.
//!
//! ONE `define_settings!` invocation owns every `<view>_show_<col>` boolean
//! (Queue 9, Albums 7, Songs 9, Artists 8, Genres 5, Playlists 8, Similar 6,
//! Preview 5 — 57 total) via the `view_columns:` clause, emitting the three
//! orchestrator
//! copy functions:
//!
//! - `apply_toml_columns_tab(ts, p)` — TOML → redb-backed
//!   `PersistedPlayerSettings` (called from `apply_toml_settings_to_internal`)
//! - `dump_columns_tab_player_settings(src, out)` — redb-backed → UI-facing
//!   `LivePlayerSettings` (called from `SettingsManager::get_player_settings`)
//! - `write_columns_tab_toml(ps, ts)` — UI-facing → TOML (called from
//!   `TomlSettings::from_player_settings_with_existing`)
//!
//! The `assert_exhaustive:` ident emits `assert_all_view_columns_covered`, a
//! never-called function that destructures `ViewColumns` with NO `..` rest
//! pattern — adding a field to `ViewColumns` without declaring it here is an
//! E0027 compile error, replacing the old runtime `VIEW_COLUMN_COUNTS`
//! parity table.
//!
//! Companion to `define_view_columns!` (UI crate, `src/views/mod.rs`), which
//! owns the per-view column enum + visibility struct + `ColumnPersist` impl.
//! The UI-side guards (`column_macro_covers_expected_field_count`,
//! `column_visibility_defaults_agree_with_the_shipped_columns`) pin the
//! cross-crate field-set parity.
//!
//! The `settings:` list is deliberately empty — column visibility renders in
//! each view's header dropdown, not as Settings-tab rows, so nothing here is
//! dispatchable (`tab:` is required by the macro grammar but unused with an
//! empty settings list).
//!
//! WARNING (review #11): the grammar also emits `TAB_COLUMNS_SETTINGS`
//! (empty), `tab_columns_contains` (always false), an always-`None`
//! `dispatch_columns_tab_setting`, and an empty items builder. They look
//! identical to the four real tabs' artifacts but are permanent no-ops —
//! NEVER chain `dispatch_columns_tab_setting` into the settings dispatch
//! chain and never treat this invocation's `tab`/`data_type`/`mgr_type`
//! params as a pattern to copy. Only the three re-exported copy functions
//! above are real.

crate::define_settings! {
    // Unused with an empty settings list (the macro only transcribes `tab:`
    // into per-entry SettingDefs), but required by the grammar.
    tab: crate::types::setting_def::Tab::Interface,
    data_type: crate::types::settings_data::InterfaceSettingsData,
    mgr_type: crate::services::settings::SettingsManager,
    items_fn: build_columns_tab_settings_items,
    settings_const: TAB_COLUMNS_SETTINGS,
    contains_fn: tab_columns_contains,
    dispatch_fn: dispatch_columns_tab_setting,
    apply_fn: apply_toml_columns_tab,
    dump_fn: dump_columns_tab_player_settings,
    write_fn: write_columns_tab_toml,
    // Unused with no rows, but required by the grammar.
    shipped: crate::types::settings_data::InterfaceSettingsData::default(),
    settings: [],
    view_columns: {
        fields: [
            // -- Queue (9) --
            queue_show_stars,
            queue_show_album,
            queue_show_duration,
            queue_show_love,
            queue_show_plays,
            queue_show_index,
            queue_show_thumbnail,
            queue_show_genre,
            queue_show_select,
            // -- Albums (7) --
            albums_show_stars,
            albums_show_songcount,
            albums_show_plays,
            albums_show_love,
            albums_show_index,
            albums_show_thumbnail,
            albums_show_select,
            // -- Songs (9) --
            songs_show_stars,
            songs_show_album,
            songs_show_duration,
            songs_show_plays,
            songs_show_love,
            songs_show_index,
            songs_show_thumbnail,
            songs_show_genre,
            songs_show_select,
            // -- Artists (8) --
            artists_show_stars,
            artists_show_albumcount,
            artists_show_songcount,
            artists_show_plays,
            artists_show_love,
            artists_show_index,
            artists_show_thumbnail,
            artists_show_select,
            // -- Genres (5) --
            genres_show_index,
            genres_show_thumbnail,
            genres_show_albumcount,
            genres_show_songcount,
            genres_show_select,
            // -- Playlists (8) --
            playlists_show_index,
            playlists_show_thumbnail,
            playlists_show_songcount,
            playlists_show_duration,
            playlists_show_updatedat,
            playlists_show_select,
            playlists_show_stars,
            playlists_show_love,
            // -- Similar (6) --
            similar_show_index,
            similar_show_thumbnail,
            similar_show_album,
            similar_show_duration,
            similar_show_love,
            similar_show_select,
            // -- History (10) --
            history_show_select,
            history_show_time,
            history_show_thumbnail,
            history_show_stars,
            history_show_album,
            history_show_genre,
            history_show_duration,
            history_show_plays,
            history_show_love,
            history_show_runs,
            // -- Preview (5) --
            preview_show_stars,
            preview_show_love,
            preview_show_plays,
            preview_show_genre,
            preview_show_duration,
        ],
        assert_exhaustive: assert_all_view_columns_covered,
    }
}
