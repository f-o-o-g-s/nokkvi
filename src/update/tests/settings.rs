//! Tests for settings dispatch update handlers.
//!
//! Interface-tab keys (`strip_*`, `*_artwork_overlay`, etc.) and the
//! migrated general-tab side-effect keys (`light_mode`, `local_music_path`,
//! `show_album_artists_only`, `artwork_resolution`, `verbose_config`) all
//! route through `define_settings!` in
//! `nokkvi_data::services::settings_tables`. The data crate owns the
//! dispatch + apply round-trip tests; the UI-side coverage below verifies
//! that `dispatch_settings_side_effect` translates each
//! [`SettingsSideEffect`] variant into the right user-visible follow-up:
//! toast pushed at the right level, `LoadArtists` / Tick task chained,
//! verbose-config TOML toast surfaced.
//!
//! The `artwork_overlay_*` tests below cover the `handle_player_settings_loaded`
//! path: when settings with `albums_artwork_overlay = false` (or any other
//! per-view variant) arrive, the corresponding process-global theme atomic must
//! be flipped. Each test saves the prior value and restores it on exit to avoid
//! bleeding state into the shared `UI_MODE` statics for parallel tests.

use nokkvi_data::{
    services::settings_tables::SettingsSideEffect,
    types::{
        player_settings::{LivePlayerSettings, VerboseConfig},
        toast::ToastLevel,
        view_columns::ViewColumns,
    },
};

use crate::test_helpers::*;

#[test]
fn side_effect_none_does_not_push_a_toast() {
    let mut app = test_app();
    assert!(app.toast.toasts.is_empty());

    let _task = app.dispatch_settings_side_effect(SettingsSideEffect::None);

    assert!(
        app.toast.toasts.is_empty(),
        "SettingsSideEffect::None must be a pure pass-through"
    );
}

#[test]
fn side_effect_toast_info_pushes_info_toast() {
    let mut app = test_app();

    let _task = app.dispatch_settings_side_effect(SettingsSideEffect::Toast {
        level: ToastLevel::Info,
        message: "hello".to_string(),
    });

    assert_eq!(app.toast.toasts.len(), 1);
    assert_eq!(app.toast.toasts[0].level, ToastLevel::Info);
    assert_eq!(app.toast.toasts[0].message, "hello");
}

#[test]
fn side_effect_toast_success_pushes_success_toast() {
    let mut app = test_app();

    let _task = app.dispatch_settings_side_effect(SettingsSideEffect::Toast {
        level: ToastLevel::Success,
        message: "done".to_string(),
    });

    assert_eq!(app.toast.toasts.len(), 1);
    assert_eq!(app.toast.toasts[0].level, ToastLevel::Success);
}

#[test]
fn side_effect_toast_warning_pushes_warning_toast() {
    let mut app = test_app();

    let _task = app.dispatch_settings_side_effect(SettingsSideEffect::Toast {
        level: ToastLevel::Warning,
        message: "heads up".to_string(),
    });

    assert_eq!(app.toast.toasts.len(), 1);
    assert_eq!(app.toast.toasts[0].level, ToastLevel::Warning);
}

#[test]
fn side_effect_toast_error_pushes_error_toast() {
    let mut app = test_app();

    let _task = app.dispatch_settings_side_effect(SettingsSideEffect::Toast {
        level: ToastLevel::Error,
        message: "boom".to_string(),
    });

    assert_eq!(app.toast.toasts.len(), 1);
    assert_eq!(app.toast.toasts[0].level, ToastLevel::Error);
}

#[test]
fn side_effect_load_artists_does_not_push_a_toast() {
    // The `Task<Message>` returned by `dispatch_settings_side_effect` is
    // opaque to unit tests, so we can only assert on observable state. The
    // important property is that emitting `LoadArtists` does NOT also push
    // a toast — that would be a UX regression on the show-album-artists
    // toggle, where the legacy arm intentionally ran silent.
    let mut app = test_app();

    let _task = app.dispatch_settings_side_effect(SettingsSideEffect::LoadArtists);

    assert!(app.toast.toasts.is_empty());
}

#[test]
fn side_effect_set_light_mode_atomic_does_not_push_a_toast() {
    crate::test_helpers::ConfigFile::hold();
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    // The legacy `general.light_mode` arm only flipped the theme atomic and
    // wrote `config.toml`; it never surfaced a toast. The audit warns
    // against asserting on the process-global theme atomic in tests, so we
    // verify the silent contract: no toast surfaces on a side-effect run.
    let mut app = test_app();
    let prior_state = crate::theme::is_light_mode();

    let _task =
        app.dispatch_settings_side_effect(SettingsSideEffect::SetLightModeAtomic(!prior_state));

    assert!(
        app.toast.toasts.is_empty(),
        "SetLightModeAtomic must not push a toast; it only flips the atomic + config.toml"
    );

    // Restore via the same side effect so BOTH the global atomic and the
    // `settings.light_mode` key it wrote to config.toml return to their
    // prior values — a bare set_light_mode would leave the file inverted.
    let _ = app.dispatch_settings_side_effect(SettingsSideEffect::SetLightModeAtomic(prior_state));
}

/// A change of `verbose_config` rewrites config.toml and says how it went:
/// one message per mode, a warning naming the error when the write failed.
#[test]
fn a_verbose_config_rewrite_tells_how_it_went() {
    use crate::update::settings::verbose_rewrite_toast;
    for mode in [VerboseConfig::On, VerboseConfig::Off, VerboseConfig::Clean] {
        let ok = verbose_rewrite_toast(mode, &Ok(())).expect("a success");
        assert!(ok.starts_with("Config "), "{mode:?}: {ok}");
        let failed =
            verbose_rewrite_toast(mode, &Err(anyhow::anyhow!("disk full"))).expect_err("a warning");
        assert!(failed.contains("disk full"), "{mode:?}: {failed}");
    }
    let messages: std::collections::HashSet<String> =
        [VerboseConfig::On, VerboseConfig::Off, VerboseConfig::Clean]
            .into_iter()
            .filter_map(|mode| verbose_rewrite_toast(mode, &Ok(())).ok())
            .collect();
    assert_eq!(messages.len(), 3, "each mode says what it did");
}

/// Logged out there is no manager to write through, and nothing is said.
#[test]
fn a_verbose_config_change_without_a_session_writes_and_says_nothing() {
    let mut app = test_app();
    let _task = app.dispatch_settings_side_effect(SettingsSideEffect::WriteVerboseConfig {
        mode: VerboseConfig::On,
    });
    assert!(app.toast.toasts.is_empty());
}

#[test]
fn player_settings_loaded_albums_artwork_overlay_false_clears_atomic() {
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = test_app();
    let prior = crate::theme::albums_artwork_overlay();

    let _ = app.handle_player_settings_loaded(LivePlayerSettings {
        albums_artwork_overlay: false,
        ..Default::default()
    });

    assert!(
        !crate::theme::albums_artwork_overlay(),
        "albums_artwork_overlay atomic must be false after loading settings with false"
    );

    // Restore to avoid bleeding state between tests.
    crate::theme::set_albums_artwork_overlay(prior);
}

#[test]
fn player_settings_loaded_albums_artwork_overlay_true_sets_atomic() {
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    // Force the atomic to false first so the test is self-contained regardless
    // of the initial global state (avoids false-pass when it's already true).
    crate::theme::set_albums_artwork_overlay(false);
    let mut app = test_app();

    let _ = app.handle_player_settings_loaded(LivePlayerSettings {
        albums_artwork_overlay: true,
        ..Default::default()
    });

    assert!(
        crate::theme::albums_artwork_overlay(),
        "albums_artwork_overlay atomic must be true after loading settings with true"
    );

    // Restore default (true — the real default from toml_settings.rs).
    crate::theme::set_albums_artwork_overlay(true);
}

#[test]
fn player_settings_loaded_artists_artwork_overlay_flips_atomic() {
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = test_app();
    let prior = crate::theme::artists_artwork_overlay();

    let _ = app.handle_player_settings_loaded(LivePlayerSettings {
        artists_artwork_overlay: false,
        ..Default::default()
    });
    assert!(!crate::theme::artists_artwork_overlay());

    crate::theme::set_artists_artwork_overlay(prior);
}

#[test]
fn player_settings_loaded_songs_artwork_overlay_flips_atomic() {
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = test_app();
    let prior = crate::theme::songs_artwork_overlay();

    let _ = app.handle_player_settings_loaded(LivePlayerSettings {
        songs_artwork_overlay: false,
        ..Default::default()
    });
    assert!(!crate::theme::songs_artwork_overlay());

    crate::theme::set_songs_artwork_overlay(prior);
}

#[test]
fn player_settings_loaded_playlists_artwork_overlay_flips_atomic() {
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = test_app();
    let prior = crate::theme::playlists_artwork_overlay();

    let _ = app.handle_player_settings_loaded(LivePlayerSettings {
        playlists_artwork_overlay: false,
        ..Default::default()
    });
    assert!(!crate::theme::playlists_artwork_overlay());

    crate::theme::set_playlists_artwork_overlay(prior);
}

// ============================================================================
// Themeable-flag mirror completeness guard (audit rank 8)
// ============================================================================
//
// `handle_player_settings_loaded` mirrors every settings-driven theme field
// (`settings.rounded_mode`, `settings.nav_layout`, …) into a process-global
// theme atomic via a 1:1 block of `crate::theme::set_*(settings.*)` calls
// (playback.rs). The 5 per-view `*_artwork_overlay` tests above each pin ONE
// field; this test is the all-fields completeness sweep. Adding a new themeable
// field to `LivePlayerSettings` + a getter/setter in `theme.rs` but FORGETTING
// the matching `set_*` mirror line leaves the new field unreflected on load —
// this test pre-seeds every atomic to the OPPOSITE of the value it will load,
// runs the handler, and asserts each getter now equals the loaded value. A
// missing mirror line leaves the stale (pre-seeded) value and the assertion
// fires, naming the exact field so the maintainer finds the dropped `set_*`.
//
// EXCLUDED: `light_mode`. The handler calls `set_light_mode` from
// `load_light_mode_from_config()` (config.toml), NOT `settings.light_mode` —
// it is not a `LivePlayerSettings` field, so it is correctly out of scope.
//
// LOSSY GETTERS AVOIDED: `is_rounded_mode()` collapses the 3-variant
// `RoundedMode` to a bool (PlayerOnly -> false), and `slot_row_height()`
// returns f32 pixels. The faithful getters `rounded_mode()` /
// `slot_row_height_variant()` are used instead.

#[test]
fn player_settings_loaded_mirrors_all_theme_atomics() {
    use nokkvi_data::types::player_settings::{
        ArtworkColumnMode, ArtworkStretchFit, NavDisplayMode, NavLayout, RoundedMode,
        SlotRowHeight, StripClickAction, StripSeparator, TrackInfoDisplay,
    };

    // Serialize against the 5 artwork-overlay tests: this sweep sets the same
    // process-global `*_artwork_overlay` atomics (plus ~22 others), so without
    // the shared lock one test's restore could clobber another's assertion.
    let _guard = crate::theme::THEME_MODE_LOCK.lock();

    // --- Snapshot every mutated atomic so nothing bleeds into other tests. ---
    let prior_rounded_mode = crate::theme::rounded_mode();
    let prior_nav_layout = crate::theme::nav_layout();
    let prior_nav_display_mode = crate::theme::nav_display_mode();
    let prior_track_info_display = crate::theme::track_info_display();
    let prior_slot_row_height = crate::theme::slot_row_height_variant();
    let prior_opacity_gradient = crate::theme::is_opacity_gradient();
    let prior_slot_text_links = crate::theme::is_slot_text_links();
    let prior_horizontal_volume = crate::theme::is_horizontal_volume();
    let prior_font_family = crate::theme::font_family();
    let prior_strip_show_title = crate::theme::strip_show_title();
    let prior_strip_show_artist = crate::theme::strip_show_artist();
    let prior_strip_show_album = crate::theme::strip_show_album();
    let prior_strip_show_format_info = crate::theme::strip_show_format_info();
    let prior_strip_merged_mode = crate::theme::strip_merged_mode();
    let prior_strip_click_action = crate::theme::strip_click_action();
    let prior_strip_show_labels = crate::theme::strip_show_labels();
    let prior_strip_separator = crate::theme::strip_separator();
    let prior_albums_overlay = crate::theme::albums_artwork_overlay();
    let prior_artists_overlay = crate::theme::artists_artwork_overlay();
    let prior_songs_overlay = crate::theme::songs_artwork_overlay();
    let prior_playlists_overlay = crate::theme::playlists_artwork_overlay();
    let prior_artwork_column_mode = crate::theme::artwork_column_mode();
    let prior_artwork_column_stretch_fit = crate::theme::artwork_column_stretch_fit();
    let prior_artwork_cover = crate::theme::artwork_cover();
    let prior_cover_pane_fit = crate::theme::cover_pane_fit();
    let prior_theater_cover_fit = crate::theme::theater_cover_fit();
    let prior_cover_extend_edges = crate::theme::cover_extend_edges();
    let prior_artwork_column_width_pct = crate::theme::artwork_column_width_pct();
    let prior_artwork_auto_max_pct = crate::theme::artwork_auto_max_pct();
    let prior_artwork_vertical_height_pct = crate::theme::artwork_vertical_height_pct();

    // --- Pre-seed every atomic to a value DISTINCT from what we'll load. ---
    // Without this, a dropped `set_*` line could coincidentally already hold
    // the target value and the test would pass falsely. Each pre-seed is the
    // enum's #[default] / the opposite bool / a different float from the load.
    crate::theme::set_rounded_mode(RoundedMode::On);
    crate::theme::set_nav_layout(NavLayout::Top);
    crate::theme::set_nav_display_mode(NavDisplayMode::TextOnly);
    crate::theme::set_strip_or_mini(TrackInfoDisplay::Off);
    crate::theme::set_slot_row_height(SlotRowHeight::Default);
    crate::theme::set_opacity_gradient(false);
    crate::theme::set_slot_text_links(false);
    crate::theme::set_horizontal_volume(false);
    crate::theme::set_font_family("NokkviPreSeedDistinctFont".to_string());
    crate::theme::set_strip_show_title(false);
    crate::theme::set_strip_show_artist(false);
    crate::theme::set_strip_show_album(false);
    crate::theme::set_strip_show_format_info(false);
    crate::theme::set_strip_merged_mode(false);
    crate::theme::set_strip_click_action(StripClickAction::GoToQueue);
    crate::theme::set_strip_show_labels(false);
    crate::theme::set_strip_separator(StripSeparator::Dot);
    crate::theme::set_albums_artwork_overlay(false);
    crate::theme::set_artists_artwork_overlay(false);
    crate::theme::set_songs_artwork_overlay(false);
    crate::theme::set_playlists_artwork_overlay(false);
    crate::theme::set_artwork_column_mode(ArtworkColumnMode::Auto);
    crate::theme::set_artwork_column_stretch_fit(ArtworkStretchFit::Cover);
    crate::theme::set_artwork_cover(nokkvi_data::types::player_settings::ArtworkCover::Show);
    crate::theme::set_cover_pane_fit(nokkvi_data::types::player_settings::CoverPaneFit::Native);
    crate::theme::set_theater_cover_fit(nokkvi_data::types::player_settings::CoverPaneFit::Native);
    crate::theme::set_cover_extend_edges(false);
    crate::theme::set_artwork_column_width_pct(0.99);
    crate::theme::set_artwork_auto_max_pct(0.99);
    crate::theme::set_artwork_vertical_height_pct(0.99);

    // --- Build a LivePlayerSettings with every themeable field non-default. ---
    // Floats compare exactly: the atomics store `f32::to_bits` and the getters
    // do `from_bits`, an exact round-trip, so `==` is safe here.
    let settings = LivePlayerSettings {
        rounded_mode: RoundedMode::PlayerOnly,
        nav_layout: NavLayout::Side,
        nav_display_mode: NavDisplayMode::IconsOnly,
        track_info_display: TrackInfoDisplay::TopBar,
        slot_row_height: SlotRowHeight::Spacious,
        opacity_gradient: true,
        slot_text_links: true,
        horizontal_volume: true,
        font_family: "NokkviTestSentinelFont".to_string(),
        strip_show_title: true,
        strip_show_artist: true,
        strip_show_album: true,
        strip_show_format_info: true,
        strip_merged_mode: true,
        strip_click_action: StripClickAction::CopyTrackInfo,
        strip_show_labels: true,
        strip_separator: StripSeparator::Pipe,
        albums_artwork_overlay: true,
        artists_artwork_overlay: true,
        songs_artwork_overlay: true,
        playlists_artwork_overlay: true,
        artwork_column_mode: ArtworkColumnMode::AlwaysVerticalStretched,
        artwork_column_stretch_fit: ArtworkStretchFit::Fill,
        artwork_cover: nokkvi_data::types::player_settings::ArtworkCover::HideEverywhere,
        cover_pane_fit: nokkvi_data::types::player_settings::CoverPaneFit::Stretch,
        theater_cover_fit: nokkvi_data::types::player_settings::CoverPaneFit::Crop,
        cover_extend_edges: true,
        artwork_column_width_pct: 0.37,
        artwork_auto_max_pct: 0.55,
        artwork_vertical_height_pct: 0.42,
        ..Default::default()
    };

    let mut app = test_app();
    let _ = app.handle_player_settings_loaded(settings.clone());

    // --- Assert every settings-driven getter now reflects the loaded value. ---
    // Each message names the field so a future skipped mirror line points the
    // maintainer at the exact missing `crate::theme::set_*` call in playback.rs.
    assert_eq!(
        crate::theme::rounded_mode(),
        settings.rounded_mode,
        "rounded_mode not mirrored (missing set_rounded_mode in handle_player_settings_loaded)"
    );
    assert_eq!(
        crate::theme::nav_layout(),
        settings.nav_layout,
        "nav_layout not mirrored (missing set_nav_layout)"
    );
    assert_eq!(
        crate::theme::nav_display_mode(),
        settings.nav_display_mode,
        "nav_display_mode not mirrored (missing set_nav_display_mode)"
    );
    assert_eq!(
        crate::theme::track_info_display(),
        settings.track_info_display,
        "track_info_display not mirrored (missing set_strip_or_mini)"
    );
    assert_eq!(
        crate::theme::slot_row_height_variant(),
        settings.slot_row_height,
        "slot_row_height not mirrored (missing set_slot_row_height)"
    );
    assert_eq!(
        crate::theme::is_opacity_gradient(),
        settings.opacity_gradient,
        "opacity_gradient not mirrored (missing set_opacity_gradient)"
    );
    assert_eq!(
        crate::theme::is_slot_text_links(),
        settings.slot_text_links,
        "slot_text_links not mirrored (missing set_slot_text_links)"
    );
    assert_eq!(
        crate::theme::is_horizontal_volume(),
        settings.horizontal_volume,
        "horizontal_volume not mirrored (missing set_horizontal_volume)"
    );
    assert_eq!(
        crate::theme::font_family(),
        settings.font_family,
        "font_family not mirrored (missing set_font_family)"
    );
    assert_eq!(
        crate::theme::strip_show_title(),
        settings.strip_show_title,
        "strip_show_title not mirrored (missing set_strip_show_title)"
    );
    assert_eq!(
        crate::theme::strip_show_artist(),
        settings.strip_show_artist,
        "strip_show_artist not mirrored (missing set_strip_show_artist)"
    );
    assert_eq!(
        crate::theme::strip_show_album(),
        settings.strip_show_album,
        "strip_show_album not mirrored (missing set_strip_show_album)"
    );
    assert_eq!(
        crate::theme::strip_show_format_info(),
        settings.strip_show_format_info,
        "strip_show_format_info not mirrored (missing set_strip_show_format_info)"
    );
    assert_eq!(
        crate::theme::strip_merged_mode(),
        settings.strip_merged_mode,
        "strip_merged_mode not mirrored (missing set_strip_merged_mode)"
    );
    assert_eq!(
        crate::theme::strip_click_action(),
        settings.strip_click_action,
        "strip_click_action not mirrored (missing set_strip_click_action)"
    );
    assert_eq!(
        crate::theme::strip_show_labels(),
        settings.strip_show_labels,
        "strip_show_labels not mirrored (missing set_strip_show_labels)"
    );
    assert_eq!(
        crate::theme::strip_separator(),
        settings.strip_separator,
        "strip_separator not mirrored (missing set_strip_separator)"
    );
    assert_eq!(
        crate::theme::albums_artwork_overlay(),
        settings.albums_artwork_overlay,
        "albums_artwork_overlay not mirrored (missing set_albums_artwork_overlay)"
    );
    assert_eq!(
        crate::theme::artists_artwork_overlay(),
        settings.artists_artwork_overlay,
        "artists_artwork_overlay not mirrored (missing set_artists_artwork_overlay)"
    );
    assert_eq!(
        crate::theme::songs_artwork_overlay(),
        settings.songs_artwork_overlay,
        "songs_artwork_overlay not mirrored (missing set_songs_artwork_overlay)"
    );
    assert_eq!(
        crate::theme::playlists_artwork_overlay(),
        settings.playlists_artwork_overlay,
        "playlists_artwork_overlay not mirrored (missing set_playlists_artwork_overlay)"
    );
    assert_eq!(
        crate::theme::artwork_column_mode(),
        settings.artwork_column_mode,
        "artwork_column_mode not mirrored (missing set_artwork_column_mode)"
    );
    assert_eq!(
        crate::theme::artwork_column_stretch_fit(),
        settings.artwork_column_stretch_fit,
        "artwork_column_stretch_fit not mirrored (missing set_artwork_column_stretch_fit)"
    );
    assert_eq!(
        crate::theme::artwork_cover(),
        settings.artwork_cover,
        "artwork_cover not mirrored (missing set_artwork_cover)"
    );
    assert_eq!(
        crate::theme::cover_pane_fit(),
        settings.cover_pane_fit,
        "cover_pane_fit not mirrored (missing set_cover_pane_fit)"
    );
    assert_eq!(
        crate::theme::theater_cover_fit(),
        settings.theater_cover_fit,
        "theater_cover_fit not mirrored (missing set_theater_cover_fit)"
    );
    assert_eq!(
        crate::theme::cover_extend_edges(),
        settings.cover_extend_edges,
        "cover_extend_edges not mirrored (missing set_cover_extend_edges)"
    );
    assert_eq!(
        crate::theme::artwork_column_width_pct(),
        settings.artwork_column_width_pct,
        "artwork_column_width_pct not mirrored (missing set_artwork_column_width_pct)"
    );
    assert_eq!(
        crate::theme::artwork_auto_max_pct(),
        settings.artwork_auto_max_pct,
        "artwork_auto_max_pct not mirrored (missing set_artwork_auto_max_pct)"
    );
    assert_eq!(
        crate::theme::artwork_vertical_height_pct(),
        settings.artwork_vertical_height_pct,
        "artwork_vertical_height_pct not mirrored (missing set_artwork_vertical_height_pct)"
    );

    // --- Restore every mutated atomic from the snapshot. ---
    crate::theme::set_rounded_mode(prior_rounded_mode);
    crate::theme::set_nav_layout(prior_nav_layout);
    crate::theme::set_nav_display_mode(prior_nav_display_mode);
    crate::theme::set_strip_or_mini(prior_track_info_display);
    crate::theme::set_slot_row_height(prior_slot_row_height);
    crate::theme::set_opacity_gradient(prior_opacity_gradient);
    crate::theme::set_slot_text_links(prior_slot_text_links);
    crate::theme::set_horizontal_volume(prior_horizontal_volume);
    crate::theme::set_font_family(prior_font_family);
    crate::theme::set_strip_show_title(prior_strip_show_title);
    crate::theme::set_strip_show_artist(prior_strip_show_artist);
    crate::theme::set_strip_show_album(prior_strip_show_album);
    crate::theme::set_strip_show_format_info(prior_strip_show_format_info);
    crate::theme::set_strip_merged_mode(prior_strip_merged_mode);
    crate::theme::set_strip_click_action(prior_strip_click_action);
    crate::theme::set_strip_show_labels(prior_strip_show_labels);
    crate::theme::set_strip_separator(prior_strip_separator);
    crate::theme::set_albums_artwork_overlay(prior_albums_overlay);
    crate::theme::set_artists_artwork_overlay(prior_artists_overlay);
    crate::theme::set_songs_artwork_overlay(prior_songs_overlay);
    crate::theme::set_playlists_artwork_overlay(prior_playlists_overlay);
    crate::theme::set_artwork_column_mode(prior_artwork_column_mode);
    crate::theme::set_artwork_column_stretch_fit(prior_artwork_column_stretch_fit);
    crate::theme::set_artwork_cover(prior_artwork_cover);
    crate::theme::set_cover_pane_fit(prior_cover_pane_fit);
    crate::theme::set_theater_cover_fit(prior_theater_cover_fit);
    crate::theme::set_cover_extend_edges(prior_cover_extend_edges);
    crate::theme::set_artwork_column_width_pct(prior_artwork_column_width_pct);
    crate::theme::set_artwork_auto_max_pct(prior_artwork_auto_max_pct);
    crate::theme::set_artwork_vertical_height_pct(prior_artwork_vertical_height_pct);
}

// ============================================================================
// Column-visibility restore wiring (audit rank 6)
// ============================================================================
//
// `handle_player_settings_loaded` must rebuild every page's `column_visibility`
// struct from the persisted `LivePlayerSettings` via the macro-generated
// `restore_from`. These tests pin (a) that the handler wires `restore_from` for
// all seven pages and reads the right per-column field, and (b) the total number
// of macro-owned column fields, so a future `*_show_*` column added to
// `ViewColumns` without a macro entry trips this guard instead of
// silently snapping back to default on load.

#[test]
fn player_settings_loaded_restores_all_column_visibility() {
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = test_app();

    // Every one of the 57 column `*_show_*` fields, set to an alternating
    // true/false pattern by declaration order so each adjacent pair differs.
    // Any assertion below fails if `restore_from` read the wrong field (the
    // realistic drift is a copy-pasted `@ token` matching a neighbor) or if the
    // handler skipped a page. The non-column `*_show_*` fields
    // (queue_show_default_playlist + 5 strip_show_*) are left at their defaults
    // via `..Default::default()`. The 5 preview_* fields are set for
    // exhaustiveness but not asserted here — the preview has no persistent page;
    // it restores at session mount (mount_rules_session), not on this event.
    let settings = LivePlayerSettings {
        view_columns: ViewColumns {
            // Queue
            queue_show_select: true,
            queue_show_index: false,
            queue_show_thumbnail: true,
            queue_show_stars: false,
            queue_show_album: true,
            queue_show_duration: false,
            queue_show_love: true,
            queue_show_plays: false,
            queue_show_genre: true,
            // Artists
            artists_show_select: true,
            artists_show_index: false,
            artists_show_thumbnail: true,
            artists_show_stars: false,
            artists_show_albumcount: true,
            artists_show_songcount: false,
            artists_show_plays: true,
            artists_show_love: false,
            // Genres
            genres_show_select: true,
            genres_show_index: false,
            genres_show_thumbnail: true,
            genres_show_albumcount: false,
            genres_show_songcount: true,
            // Playlists
            playlists_show_select: true,
            playlists_show_index: false,
            playlists_show_thumbnail: true,
            playlists_show_songcount: false,
            playlists_show_duration: true,
            playlists_show_updatedat: false,
            playlists_show_stars: true,
            playlists_show_love: false,
            // Albums
            albums_show_select: true,
            albums_show_index: false,
            albums_show_thumbnail: true,
            albums_show_stars: false,
            albums_show_songcount: true,
            albums_show_plays: false,
            albums_show_love: true,
            // Songs
            songs_show_select: true,
            songs_show_index: false,
            songs_show_thumbnail: true,
            songs_show_stars: false,
            songs_show_album: true,
            songs_show_duration: false,
            songs_show_plays: true,
            songs_show_love: false,
            songs_show_genre: true,
            // Similar
            similar_show_select: true,
            similar_show_index: false,
            similar_show_thumbnail: true,
            similar_show_album: false,
            similar_show_duration: true,
            similar_show_love: false,
            // Preview — restored into Nokkvi.rules_editor.preview_column_visibility by this
            // same event (no persistent page; asserted below like the 7 views)
            preview_show_stars: true,
            preview_show_love: false,
            preview_show_plays: true,
            preview_show_genre: false,
            preview_show_duration: true,
        },
        ..Default::default()
    };

    let _ = app.handle_player_settings_loaded(settings.clone());

    // Queue
    let q = app.queue_page.column_visibility;
    assert_eq!(q.select, settings.view_columns.queue_show_select);
    assert_eq!(q.index, settings.view_columns.queue_show_index);
    assert_eq!(q.thumbnail, settings.view_columns.queue_show_thumbnail);
    assert_eq!(q.stars, settings.view_columns.queue_show_stars);
    assert_eq!(q.album, settings.view_columns.queue_show_album);
    assert_eq!(q.duration, settings.view_columns.queue_show_duration);
    assert_eq!(q.love, settings.view_columns.queue_show_love);
    assert_eq!(q.plays, settings.view_columns.queue_show_plays);
    assert_eq!(q.genre, settings.view_columns.queue_show_genre);

    // Artists
    let a = app.artists_page.column_visibility;
    assert_eq!(a.select, settings.view_columns.artists_show_select);
    assert_eq!(a.index, settings.view_columns.artists_show_index);
    assert_eq!(a.thumbnail, settings.view_columns.artists_show_thumbnail);
    assert_eq!(a.stars, settings.view_columns.artists_show_stars);
    assert_eq!(a.albumcount, settings.view_columns.artists_show_albumcount);
    assert_eq!(a.songcount, settings.view_columns.artists_show_songcount);
    assert_eq!(a.plays, settings.view_columns.artists_show_plays);
    assert_eq!(a.love, settings.view_columns.artists_show_love);

    // Genres
    let g = app.genres_page.column_visibility;
    assert_eq!(g.select, settings.view_columns.genres_show_select);
    assert_eq!(g.index, settings.view_columns.genres_show_index);
    assert_eq!(g.thumbnail, settings.view_columns.genres_show_thumbnail);
    assert_eq!(g.albumcount, settings.view_columns.genres_show_albumcount);
    assert_eq!(g.songcount, settings.view_columns.genres_show_songcount);

    // Playlists
    let p = app.playlists_page.column_visibility;
    assert_eq!(p.select, settings.view_columns.playlists_show_select);
    assert_eq!(p.index, settings.view_columns.playlists_show_index);
    assert_eq!(p.thumbnail, settings.view_columns.playlists_show_thumbnail);
    assert_eq!(p.songcount, settings.view_columns.playlists_show_songcount);
    assert_eq!(p.duration, settings.view_columns.playlists_show_duration);
    assert_eq!(p.updatedat, settings.view_columns.playlists_show_updatedat);
    assert_eq!(p.stars, settings.view_columns.playlists_show_stars);
    assert_eq!(p.love, settings.view_columns.playlists_show_love);

    // Albums
    let al = app.albums_page.column_visibility;
    assert_eq!(al.select, settings.view_columns.albums_show_select);
    assert_eq!(al.index, settings.view_columns.albums_show_index);
    assert_eq!(al.thumbnail, settings.view_columns.albums_show_thumbnail);
    assert_eq!(al.stars, settings.view_columns.albums_show_stars);
    assert_eq!(al.songcount, settings.view_columns.albums_show_songcount);
    assert_eq!(al.plays, settings.view_columns.albums_show_plays);
    assert_eq!(al.love, settings.view_columns.albums_show_love);

    // Songs
    let s = app.songs_page.column_visibility;
    assert_eq!(s.select, settings.view_columns.songs_show_select);
    assert_eq!(s.index, settings.view_columns.songs_show_index);
    assert_eq!(s.thumbnail, settings.view_columns.songs_show_thumbnail);
    assert_eq!(s.stars, settings.view_columns.songs_show_stars);
    assert_eq!(s.album, settings.view_columns.songs_show_album);
    assert_eq!(s.duration, settings.view_columns.songs_show_duration);
    assert_eq!(s.plays, settings.view_columns.songs_show_plays);
    assert_eq!(s.love, settings.view_columns.songs_show_love);
    assert_eq!(s.genre, settings.view_columns.songs_show_genre);

    // Similar
    let si = app.similar_page.column_visibility;
    assert_eq!(si.select, settings.view_columns.similar_show_select);
    assert_eq!(si.index, settings.view_columns.similar_show_index);
    assert_eq!(si.thumbnail, settings.view_columns.similar_show_thumbnail);
    assert_eq!(si.album, settings.view_columns.similar_show_album);
    assert_eq!(si.duration, settings.view_columns.similar_show_duration);
    assert_eq!(si.love, settings.view_columns.similar_show_love);

    // Preview — the persistent field on Nokkvi (no page), restored by the same
    // handler. Alternating T/F above so an `@ token` field-swap in the preview
    // `define_view_columns!` macro is caught here like the seven views.
    let pv = app.rules_editor.preview_column_visibility;
    assert_eq!(pv.stars, settings.view_columns.preview_show_stars);
    assert_eq!(pv.love, settings.view_columns.preview_show_love);
    assert_eq!(pv.plays, settings.view_columns.preview_show_plays);
    assert_eq!(pv.genre, settings.view_columns.preview_show_genre);
    assert_eq!(pv.duration, settings.view_columns.preview_show_duration);
}

#[test]
fn column_macro_covers_expected_field_count() {
    use std::mem::size_of;

    // Completeness guard. Each `*ColumnVisibility` is a struct of `bool` fields,
    // one per column the macro owns; `size_of` == field count (bool is 1 byte,
    // no padding for an all-bool struct). The sum across the 8 production
    // visibility structs (7 view pages + the preview) MUST equal the number of
    // column `*_show_*` fields the
    // macro restores. This guard trips when a column is ADDED or REMOVED in a
    // `define_view_columns!` invocation without updating the count below — the
    // realistic drift. It does NOT auto-detect a brand-new `ViewColumns`
    // `*_show_*` field that lacks a macro entry (a settings-only field leaves the
    // struct sizes unchanged); catching that direction relies on also adding the
    // column + its per-page round-trip assertion.
    //
    // 57 column fields total today (verified against
    // data/src/types/view_columns.rs). The 6 INTENTIONALLY-EXCLUDED
    // `*_show_*` fields are NOT columns and must NOT be counted here:
    //   - queue_show_default_playlist  (header chip, read directly in app_view)
    //   - strip_show_title / strip_show_artist / strip_show_album /
    //     strip_show_format_info / strip_show_labels  (metadata-strip toggles)
    const EXPECTED_COLUMN_FIELDS: usize = 57;

    let total = size_of::<crate::views::queue::QueueColumnVisibility>()
        + size_of::<crate::views::artists::ArtistsColumnVisibility>()
        + size_of::<crate::views::genres::GenresColumnVisibility>()
        + size_of::<crate::views::playlists::PlaylistsColumnVisibility>()
        + size_of::<crate::views::albums::AlbumsColumnVisibility>()
        + size_of::<crate::views::songs::SongsColumnVisibility>()
        + size_of::<crate::views::similar::SimilarColumnVisibility>()
        + size_of::<crate::state::PreviewColumnVisibility>();

    assert_eq!(
        total, EXPECTED_COLUMN_FIELDS,
        "column-visibility field count drifted: a column was added/removed in a \
         define_view_columns! invocation. Update EXPECTED_COLUMN_FIELDS and ensure \
         the matching LivePlayerSettings field + macro @ token exist (see comment)."
    );
}

#[test]
fn column_visibility_defaults_agree_with_the_shipped_columns() {
    // domain-types-3 guard: before `PlayerSettingsLoaded` a page draws its own
    // macro-declared `{View}ColumnVisibility::default()`, which must be what a
    // new install starts with (`ViewColumns::shipped()`). Retune a column in
    // one place without the other and this fails naming the view.
    let live = nokkvi_data::services::settings_tables::shipped_live_settings();

    assert_eq!(
        crate::views::queue::QueueColumnVisibility::default(),
        crate::views::queue::QueueColumnVisibility::restore_from(&live),
        "Queue column defaults drifted from ViewColumns::shipped()"
    );
    assert_eq!(
        crate::views::queue::QueuePage::default().list_columns,
        live.queue_list_columns,
        "the Queue's list columns drifted from the shipped settings"
    );
    assert_eq!(
        crate::views::albums::AlbumsColumnVisibility::default(),
        crate::views::albums::AlbumsColumnVisibility::restore_from(&live),
        "Albums column defaults drifted from ViewColumns::shipped()"
    );
    assert_eq!(
        crate::views::artists::ArtistsColumnVisibility::default(),
        crate::views::artists::ArtistsColumnVisibility::restore_from(&live),
        "Artists column defaults drifted from ViewColumns::shipped()"
    );
    assert_eq!(
        crate::views::genres::GenresColumnVisibility::default(),
        crate::views::genres::GenresColumnVisibility::restore_from(&live),
        "Genres column defaults drifted from ViewColumns::shipped()"
    );
    assert_eq!(
        crate::views::playlists::PlaylistsColumnVisibility::default(),
        crate::views::playlists::PlaylistsColumnVisibility::restore_from(&live),
        "Playlists column defaults drifted from ViewColumns::shipped()"
    );
    assert_eq!(
        crate::views::songs::SongsColumnVisibility::default(),
        crate::views::songs::SongsColumnVisibility::restore_from(&live),
        "Songs column defaults drifted from ViewColumns::shipped()"
    );
    assert_eq!(
        crate::views::similar::SimilarColumnVisibility::default(),
        crate::views::similar::SimilarColumnVisibility::restore_from(&live),
        "Similar column defaults drifted from ViewColumns::shipped()"
    );
    assert_eq!(
        crate::state::PreviewColumnVisibility::default(),
        crate::state::PreviewColumnVisibility::restore_from(&live),
        "Preview column defaults drifted from ViewColumns::shipped()"
    );
}

#[test]
fn preview_column_visibility_restore_from_reads_settings() {
    // Pin the pure `restore_from` read path directly. Maximally-alternating
    // T/F/T/F/T (every adjacent pair differs, none equals the all-true default)
    // so a `@ token` field-swap in the macro OR a "read the default" bug fails.
    let mut live = LivePlayerSettings::default();
    live.view_columns.preview_show_stars = true;
    live.view_columns.preview_show_love = false;
    live.view_columns.preview_show_plays = true;
    live.view_columns.preview_show_genre = false;
    live.view_columns.preview_show_duration = true;

    let v = crate::state::PreviewColumnVisibility::restore_from(&live);
    assert!(v.stars);
    assert!(!v.love);
    assert!(v.plays);
    assert!(!v.genre);
    assert!(v.duration);
}

#[test]
fn queue_and_songs_dropdown_order_is_pinned() {
    // Characterization pin: `dropdown_entries()` order == macro declaration
    // order, and for Queue/Songs the user-visible dropdown has always rendered
    // Genre right after Album (the pre-`dropdown_entries` hand-written vec!s).
    // A declaration reorder in queue/mod.rs or songs/mod.rs shows up here.
    let queue_labels: Vec<&'static str> = crate::views::queue::QueueColumnVisibility::default()
        .dropdown_entries()
        .into_iter()
        .map(|(_, label, _)| label)
        .collect();
    assert_eq!(
        queue_labels,
        [
            "Select",
            "Index",
            "Thumbnail",
            "Stars",
            "Album",
            "Genre",
            "Duration",
            "Love",
            "Plays",
        ]
    );

    let songs_labels: Vec<&'static str> = crate::views::songs::SongsColumnVisibility::default()
        .dropdown_entries()
        .into_iter()
        .map(|(_, label, _)| label)
        .collect();
    assert_eq!(
        songs_labels,
        [
            "Select",
            "Index",
            "Thumbnail",
            "Stars",
            "Album",
            "Genre",
            "Duration",
            "Plays",
            "Love",
        ]
    );
}

// ============================================================================
// Restore-defaults sentinel routing (Tier 0 #0.2)
// ============================================================================
//
// The Hotkeys tab "Restore Defaults" row uses the key `__restore_all_hotkeys`,
// which is parsed by `SentinelKind::from_key` and routed into
// `handle_restore_defaults` via the typed dispatch. That function returns
// `OpenResetHotkeysDialog` for the all-hotkeys sentinel and
// `OpenResetVisualizerDialog` for `__restore_visualizer`. (Per-color theme
// restores were removed — theme colors are edited in the theme TOML file.)

#[test]
fn handle_restore_defaults_all_hotkeys_opens_reset_dialog() {
    use crate::views::settings::SettingsAction;

    let action =
        crate::views::settings::SettingsPage::handle_restore_defaults("__restore_all_hotkeys");

    assert!(
        matches!(action, SettingsAction::OpenResetHotkeysDialog),
        "__restore_all_hotkeys must route to OpenResetHotkeysDialog, got {action:?}"
    );
}

#[test]
fn handle_restore_defaults_visualizer_opens_reset_dialog() {
    // Non-regression: __restore_visualizer must still open its dialog.
    use crate::views::settings::SettingsAction;

    let action =
        crate::views::settings::SettingsPage::handle_restore_defaults("__restore_visualizer");

    assert!(
        matches!(action, SettingsAction::OpenResetVisualizerDialog),
        "__restore_visualizer must route to OpenResetVisualizerDialog, got {action:?}"
    );
}

// ============================================================================
// Sentinel-key dispatch characterization
// ============================================================================
//
// These tests pin the `__*` sentinel-key dispatch surface so changes to
// SentinelKind cannot silently change observable routing. They cover:
//
//   * `SentinelKind::from_key` parsing for each registered sentinel,
//   * the explicit non-sentinel-ness of `__toggle_*` keys (regular
//     ToggleSet keys that must NOT parse into `SentinelKind`).
//
// The `SentinelKind` enum itself owns from_key/to_key round-trip coverage
// in `settings/sentinel.rs`; these tests are the dispatch-level anchors.

#[test]
fn sentinel_action_logout_parses_to_logout() {
    use crate::views::settings::sentinel::SentinelKind;

    assert_eq!(
        SentinelKind::from_key("__action_logout"),
        Some(SentinelKind::Logout)
    );
}

#[test]
fn sentinel_toggle_keys_are_not_sentinels() {
    // Regular ToggleSet keys — must NOT parse into SentinelKind, since they
    // route through `ToggleSetToggle`, not the EditActivate sentinel dispatch.
    use crate::views::settings::sentinel::SentinelKind;

    assert_eq!(SentinelKind::from_key("__toggle_artwork_overlays"), None);
    assert_eq!(SentinelKind::from_key("__toggle_strip_fields"), None);
}

#[test]
fn player_settings_loaded_restores_full_active_playlist_context() {
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    // Session restore must rebuild a COMPLETE banner context from persisted
    // settings — not a degraded `minimal` one. Regression guard: a restored
    // public playlist previously showed as "Private" with no duration/updated.
    let mut app = test_app();

    let _ = app.handle_player_settings_loaded(LivePlayerSettings {
        active_playlist_id: Some("pl_restore".to_string()),
        active_playlist_name: "Restored Mix".to_string(),
        active_playlist_comment: "comment".to_string(),
        active_playlist_duration: 4321.0,
        active_playlist_updated: "2026-05-27T20:19:59-06:00".to_string(),
        active_playlist_public: true,
        active_playlist_song_count: 42,
        ..Default::default()
    });

    let ctx = app
        .active_playlist_info
        .as_ref()
        .expect("restore must seed the active playlist context");
    assert_eq!(ctx.id, "pl_restore");
    assert_eq!(ctx.name, "Restored Mix");
    assert!(
        (ctx.duration_secs - 4321.0).abs() < f32::EPSILON,
        "duration restored"
    );
    assert_eq!(ctx.updated, "2026-05-27T20:19:59-06:00", "updated restored");
    assert!(ctx.public, "a public playlist must not restore as private");
    assert_eq!(ctx.song_count, 42, "song count restored");
}

#[test]
fn player_settings_loaded_without_active_playlist_clears_context() {
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = test_app();
    app.active_playlist_info = Some(crate::state::ActivePlaylistContext::minimal(
        "stale".into(),
        "Stale".into(),
        String::new(),
    ));

    let _ = app.handle_player_settings_loaded(LivePlayerSettings {
        active_playlist_id: None,
        ..Default::default()
    });

    assert!(
        app.active_playlist_info.is_none(),
        "no persisted active playlist must clear the banner context"
    );
}

// ============================================================================
// Update-path entry-cache rebuilds (settings-view-rebuild-purity-2)
//
// The settings VIEW renders `cached_entries` verbatim — the old per-frame
// rebuild fallback is gone, so every mutation path must repopulate the
// cache through the update handlers. These tests pin each trigger:
// view entry, Escape + re-entry, the chrome crossfade toggle, visualizer
// hot-reload, and the chrome light-mode toggle's dirty mark.
// ============================================================================

/// Read the live `SettingValue` of a cached settings entry by key.
fn cached_setting_value<'a>(
    app: &'a crate::Nokkvi,
    key: &str,
) -> &'a crate::views::settings::items::SettingValue {
    app.settings_page
        .cached_entries
        .iter()
        .find_map(|e| match e {
            crate::views::settings::items::SettingsEntry::Item(item)
                if item.key.as_ref() == key =>
            {
                Some(&item.value)
            }
            _ => None,
        })
        .unwrap_or_else(|| panic!("no cached settings entry for key {key}"))
}

#[test]
fn switch_view_to_settings_populates_cached_entries() {
    let mut app = test_app();
    assert!(
        app.settings_page.cached_entries.is_empty(),
        "fresh app starts with an empty entry cache"
    );

    let _ = app.handle_switch_view(crate::View::Settings);

    assert!(
        !app.settings_page.cached_entries.is_empty(),
        "entering Settings must populate cached_entries"
    );
    assert!(
        !app.settings_page.config_dirty,
        "the on-entry refresh must clear the dirty flag"
    );
}

#[test]
fn escape_then_reenter_repopulates_entries() {
    let mut app = test_app();
    let _ = app.handle_switch_view(crate::View::Settings);
    assert!(!app.settings_page.cached_entries.is_empty());

    // Top-level Escape exits Settings and clears the cache. The first press
    // only moves the keyboard from the rows to the sidebar.
    let _ = app.handle_settings(crate::views::SettingsMessage::Escape);
    let _ = app.handle_settings(crate::views::SettingsMessage::Escape);
    assert_eq!(
        app.current_view,
        crate::View::Queue,
        "Escape exits to the pre-settings view"
    );
    assert!(
        app.settings_page.cached_entries.is_empty(),
        "top-level Escape clears the entry cache"
    );

    // Re-entry must repopulate even with a clean dirty flag — this pins the
    // `cached_entries.is_empty()` half of the refresh gate.
    let _ = app.handle_switch_view(crate::View::Settings);
    assert!(
        !app.settings_page.cached_entries.is_empty(),
        "re-entering Settings must repopulate cached_entries"
    );
}

#[test]
fn toggle_crossfade_refreshes_cached_playback_entry_when_settings_visible() {
    let mut app = test_app();
    app.settings_page.active_category = crate::views::settings::SettingsTab::Playback;
    let _ = app.handle_switch_view(crate::View::Settings);

    let crate::views::settings::items::SettingValue::Bool(initial) =
        *cached_setting_value(&app, "general.crossfade_enabled")
    else {
        panic!("crossfade_enabled must be a Bool entry");
    };

    // Player-bar mode menu toggle, dispatched while Settings is open.
    let _ = app.update(crate::app_message::Message::Playback(
        crate::app_message::PlaybackMessage::ToggleCrossfade,
    ));

    let crate::views::settings::items::SettingValue::Bool(after) =
        *cached_setting_value(&app, "general.crossfade_enabled")
    else {
        panic!("crossfade_enabled must be a Bool entry");
    };
    assert_eq!(
        after, !initial,
        "the cached crossfade row must reflect the toggled engine flag"
    );
}

#[test]
fn hot_reload_visualizer_via_unified_path() {
    // The load handler mirrors every theme atomic: serialize with the other
    // theme-mutating tests (THEME_MODE_LOCK).
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    // The unified hot-reload chain is SettingsConfigReloaded ->
    // reload_from_toml (re-reads [visualizer]) -> PlayerSettingsLoaded.
    // Exercise its final hop directly: a PlayerSettingsLoaded carrying a
    // fresh visualizer config must land on BOTH the shared render config
    // and the cached settings entries while the Visualizer tab is open —
    // the legacy VisualizerConfigChanged message is gone.
    use crate::visualizer_config::SharedVisualizerConfigExt;

    let mut app = test_app();
    // A running app has already applied its start view — without this the
    // one-shot start_view hop inside handle_player_settings_loaded would
    // navigate off Settings and skip the entries refresh.
    app.start_view_applied = true;
    app.settings_page.active_category = crate::views::settings::SettingsTab::Visualizer;
    let _ = app.handle_switch_view(crate::View::Settings);

    let mut settings = nokkvi_data::types::player_settings::LivePlayerSettings::default();
    settings.visualizer.noise_reduction = 0.33;
    let _ = app.update(crate::app_message::Message::Playback(
        crate::app_message::PlaybackMessage::PlayerSettingsLoaded(Box::new(settings)),
    ));

    assert_eq!(
        app.visualizer_config.snapshot().noise_reduction,
        0.33,
        "unified reload must push the visualizer config to the shared render state"
    );
    match cached_setting_value(&app, crate::visualizer_config::keys::NOISE_REDUCTION) {
        crate::views::settings::items::SettingValue::Float { val, .. } => {
            assert!(
                (val - 0.33).abs() < 1e-9,
                "cached noise_reduction must show the hot-reloaded value, got {val}"
            );
        }
        other => panic!("noise_reduction must be a Float entry, got {other:?}"),
    }
}

#[test]
fn toggle_light_mode_marks_settings_dirty_when_not_on_settings() {
    crate::test_helpers::ConfigFile::hold();
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let prior = crate::theme::is_light_mode();
    let mut app = test_app();
    assert_ne!(
        app.current_view,
        crate::View::Settings,
        "this test exercises the off-Settings dirty mark"
    );
    app.settings_page.config_dirty = false;

    let _ = app.update(crate::app_message::Message::ToggleLightMode);

    assert!(
        app.settings_page.config_dirty,
        "chrome light-mode toggle must mark the settings entry cache dirty"
    );

    // Toggle back so both the atomic and the persisted config.toml value
    // return to their prior state.
    let _ = app.update(crate::app_message::Message::ToggleLightMode);
    assert_eq!(crate::theme::is_light_mode(), prior);
}

#[test]
fn light_mode_write_rebuilds_cached_entries_against_new_atomic() {
    crate::test_helpers::ConfigFile::hold();
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let prior_atomic = crate::theme::is_light_mode();
    let prior_config = crate::theme_config::load_light_mode_from_config();

    // Baseline: Dark in both the atomic and config.toml so the Theme-tab
    // entries are built (and later re-read) from a known mode. The start
    // view was applied long before the user reached Settings — without
    // this, `handle_player_settings_loaded` would yank `current_view` back
    // to the start view mid-test.
    let mut app = test_app();
    app.start_view_applied = true;
    let _ = app.dispatch_settings_side_effect(SettingsSideEffect::SetLightModeAtomic(false));
    app.settings_page.active_category = crate::views::settings::SettingsTab::Theme;
    let _ = app.handle_switch_view(crate::View::Settings);
    match cached_setting_value(&app, "general.light_mode") {
        crate::views::settings::items::SettingValue::Enum { val, .. } => {
            assert_eq!(val, "Dark", "baseline Mode row must show Dark");
        }
        other => panic!("general.light_mode must be an Enum entry, got {other:?}"),
    }

    // Replicate the synchronous order inside `handle_settings_general` for a
    // Theme-tab `general.light_mode = Light` write: the dispatch table's
    // setter is a no-op, `handle_player_settings_loaded` runs FIRST (it
    // re-reads the still-Dark config.toml into the atomic and rebuilds the
    // cached entries), and only THEN does the `SetLightModeAtomic` side
    // effect flip the atomic + persist config.toml.
    let p = app.settings.clone();
    let _ = app.handle_player_settings_loaded(p);
    let _ = app.dispatch_settings_side_effect(SettingsSideEffect::SetLightModeAtomic(true));

    match cached_setting_value(&app, "general.light_mode") {
        crate::views::settings::items::SettingValue::Enum { val, .. } => {
            assert_eq!(
                val, "Light",
                "the cached Mode row must reflect the just-flipped light-mode atomic"
            );
        }
        other => panic!("general.light_mode must be an Enum entry, got {other:?}"),
    }

    // Restore both the persisted config value and the global atomic.
    let _ = app.dispatch_settings_side_effect(SettingsSideEffect::SetLightModeAtomic(prior_config));
    crate::theme::set_light_mode(prior_atomic);
}

// -- Hot-reload outcome → toast ------------------------------------------
//
// A hand edit that config.toml can't apply keeps the current values; the
// toast is how the user learns their edit didn't take.

fn reloaded_settings(skipped: Vec<String>) -> crate::update::config::ReloadedSettings {
    crate::update::config::ReloadedSettings {
        vp: nokkvi_data::types::toml_views::TomlViewPreferences::default().to_all_view_prefs(),
        hotkeys: nokkvi_data::types::hotkey_config::HotkeyConfig::default(),
        settings: LivePlayerSettings::default(),
        skipped,
    }
}

#[test]
fn hot_reload_parse_error_toasts_where_the_error_is() {
    use crate::app_message::{Message, ToastMessage};

    let parse_error = toml::from_str::<toml::Value>("[settings").expect_err("unterminated table");
    let error = anyhow::Error::new(parse_error).context("Failed to parse config.toml");

    let msg = crate::update::config::settings_reload_message(Err(error));

    let Message::Toast(ToastMessage::Push(toast)) = msg else {
        panic!("a failed reload must toast, got {msg:?}");
    };
    assert_eq!(toast.level, ToastLevel::Warning);
    assert!(
        toast.message.contains("line 1"),
        "the toast names the TOML error's location: {}",
        toast.message
    );
    assert!(
        !toast.message.contains('\n'),
        "a toast is one line: {}",
        toast.message
    );
}

#[test]
fn hot_reload_with_malformed_sections_toasts_then_applies_the_rest() {
    use crate::app_message::{Message, ToastMessage};

    let msg = crate::update::config::settings_reload_message(Ok(reloaded_settings(vec![
        "[settings] start_view".into(),
        "[visualizer]".into(),
    ])));

    let Message::Toast(ToastMessage::PushThen(toast, next)) = msg else {
        panic!("malformed sections must toast before applying, got {msg:?}");
    };
    assert_eq!(toast.level, ToastLevel::Warning);
    assert!(
        toast.message.contains("[settings] start_view") && toast.message.contains("[visualizer]"),
        "the toast names each skipped section and value: {}",
        toast.message
    );
    assert!(matches!(*next, Message::SettingsReloadDataLoaded(..)));
}

#[test]
fn clean_hot_reload_applies_without_a_toast() {
    let msg = crate::update::config::settings_reload_message(Ok(reloaded_settings(Vec::new())));
    assert!(matches!(
        msg,
        crate::app_message::Message::SettingsReloadDataLoaded(..)
    ));
}

// ============================================================================
// Streaming Quality: what nokkvi's player row on the server forces
// ============================================================================

/// The Streaming Quality section's row keys in the Playback tab the app
/// would show now.
fn streaming_quality_keys(app: &crate::Nokkvi) -> Vec<String> {
    let data = app.build_settings_view_data();
    let entries = crate::views::settings::test_support::playback_entries(&data.playback);
    let mut keys = Vec::new();
    let mut inside = false;
    for entry in &entries {
        match entry {
            nokkvi_data::types::setting_item::SettingsEntry::Header { label, .. } => {
                inside = *label == "Streaming Quality";
            }
            nokkvi_data::types::setting_item::SettingsEntry::Item(item) if inside => {
                keys.push(item.key.to_string());
            }
            nokkvi_data::types::setting_item::SettingsEntry::Item(_) => {}
        }
    }
    keys
}

/// A max bit rate on nokkvi's player row shows a read-only row under
/// Streaming Quality saying what it does and where to change it.
#[test]
fn a_player_row_cap_shows_a_read_only_row_under_streaming_quality() {
    use nokkvi_data::types::{player_override::PlayerOverride, setting_value::SettingValue};
    let mut app = test_app();

    let _ = app.handle_player_override_fetched(PlayerOverride::of(None, 96));

    assert_eq!(
        streaming_quality_keys(&app),
        [
            "general.stream_format",
            "general.stream_max_bitrate",
            "general.server_player_override"
        ]
    );
    let data = app.build_settings_view_data();
    let entries = crate::views::settings::test_support::playback_entries(&data.playback);
    let row = entries
        .iter()
        .find_map(|entry| match entry {
            nokkvi_data::types::setting_item::SettingsEntry::Item(item)
                if item.key == "general.server_player_override" =>
            {
                Some(item.clone())
            }
            _ => None,
        })
        .expect("the row");
    assert!(
        matches!(&row.value, SettingValue::Text(text) if text == "96 kbps limit"),
        "{:?}",
        row.value
    );
    assert_eq!(
        row.subtitle.as_deref(),
        Some(
            "Your server limits this device to 96 kbps, so songs above that always stream as a \
             smaller copy. Change it in Navidrome under Settings > Players."
        )
    );
}

/// The player-row read lands after the Playback tab may already be on
/// screen: the open page shows the row at once, without waiting for
/// something else to rebuild it.
#[test]
fn a_player_row_cap_reaches_an_open_playback_tab_at_once() {
    use nokkvi_data::types::{player_override::PlayerOverride, setting_item::SettingsEntry};
    let mut app = test_app();
    app.current_view = crate::View::Settings;
    app.settings_page.active_category = crate::views::settings::SettingsTab::Playback;
    app.refresh_settings_entries_if_dirty();
    let shows_the_row = |app: &crate::Nokkvi| {
        app.settings_page.cached_entries.iter().any(|entry| {
            matches!(entry, SettingsEntry::Item(item) if item.key == "general.server_player_override")
        })
    };
    assert!(!shows_the_row(&app), "precondition: no override, no row");

    let _ = app.handle_player_override_fetched(PlayerOverride::of(None, 96));

    assert!(shows_the_row(&app), "the open tab shows the row");
}

/// A row that forces nothing (or a read that failed) shows no row.
#[test]
fn no_player_row_override_shows_no_row() {
    let mut app = test_app();
    let _ = app.handle_player_override_fetched(
        nokkvi_data::types::player_override::PlayerOverride::of(None, 96),
    );

    let _ = app.handle_player_override_fetched(None);

    assert_eq!(
        streaming_quality_keys(&app),
        ["general.stream_format", "general.stream_max_bitrate"]
    );
}

/// Which artists the server lists changes with it.
#[test]
fn show_album_artists_only_loads_the_artists_again() {
    use crate::test_session::{loaded, ready};
    let mut app = test_app();
    let sent = ready(app.dispatch_settings_side_effect(SettingsSideEffect::LoadArtists));
    assert_eq!(loaded(&sent), [crate::View::Artists], "{sent:?}");
}

/// Neighbouring switches get different values here: a line that reads its
/// neighbour's goes unseen while they all agree.
#[test]
fn each_views_overlay_switch_loads_its_own_value() {
    use crate::theme::{
        albums_artwork_overlay, artists_artwork_overlay, playlists_artwork_overlay,
        songs_artwork_overlay,
    };
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let shipped = nokkvi_data::services::settings_tables::shipped_live_settings;
    let mut app = test_app();
    for on in [true, false] {
        for only in 0..4 {
            let of = |view| if view == only { on } else { !on };
            let _ = app.handle_player_settings_loaded(LivePlayerSettings {
                albums_artwork_overlay: of(0),
                artists_artwork_overlay: of(1),
                songs_artwork_overlay: of(2),
                playlists_artwork_overlay: of(3),
                ..shipped()
            });
            let shown = [
                albums_artwork_overlay(),
                artists_artwork_overlay(),
                songs_artwork_overlay(),
                playlists_artwork_overlay(),
            ];
            assert_eq!(shown, [of(0), of(1), of(2), of(3)]);
        }
    }
    let _ = app.handle_player_settings_loaded(shipped());
}

/// Both ways to change it write the file, or the next start is in the other
/// mode.
#[test]
fn light_mode_is_written_from_the_menu_and_from_settings() {
    crate::test_helpers::ConfigFile::hold();
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let was = crate::theme::is_light_mode();
    let written = |on: bool| {
        let path = nokkvi_data::utils::paths::get_config_path().expect("a path");
        let file = std::fs::read_to_string(path).unwrap_or_default();
        assert!(file.contains(&format!("light_mode = {on}")), "{on}: {file}");
    };
    let mut app = test_app();
    for on in [!was, was] {
        let _ = app.handle_toggle_light_mode();
        assert_eq!(crate::theme::is_light_mode(), on);
        written(on);
    }
    for on in [!was, was] {
        let _ = app.dispatch_settings_side_effect(SettingsSideEffect::SetLightModeAtomic(on));
        written(on);
    }
}
