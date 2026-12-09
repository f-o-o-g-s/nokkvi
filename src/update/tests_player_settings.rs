//! Tests for the `Nokkvi.settings: LivePlayerSettings` substruct
//!
//! Pins the shape of the player-settings consolidation: the 18 persisted
//! fields that previously hung loose on `Nokkvi` now live inside the
//! `settings: LivePlayerSettings` substruct. UI-runtime flags (e.g.
//! `start_view_applied`, `pending_expand`) stay loose on `Nokkvi` and
//! must remain directly accessible.
//!
//! Also pins the EQ-modal sibling pattern: `eq_modal: EqModalState`
//! is a peer of `info_modal` / `about_modal`, replacing the 4 EQ-modal
//! fields that previously lived on `WindowState`.

use nokkvi_data::types::{
    player_settings::{
        ArtworkResolution, EnterBehavior, LibraryPageSize, LivePlayerSettings, VerboseConfig,
    },
    settings::PersistedPlayerSettings,
};

use crate::test_helpers::*;

// ══════════════════════════════════════════════════════════════════════
//  LivePlayerSettings substruct — pin shape and load behavior
// ══════════════════════════════════════════════════════════════════════

#[test]
fn nokkvi_default_preserves_pre_substruct_field_values() {
    // Pins the pre-consolidation default values for the 18 mirror fields.
    //
    // `LivePlayerSettings` derives `Default`, which zeroes every scalar
    // field (scrobbling_enabled=false, scrobble_threshold=0.0, start_view="",
    // stable_viewport=false, auto_follow_playing=false; the nested
    // view_columns carries real defaults via ViewColumns). Before the
    // substruct refactor these five were hand-defaulted to non-zero
    // values on `Nokkvi`. `Nokkvi::default()` now restores them via
    // struct-update syntax; this test prevents that restoration from
    // silently disappearing.
    let app = test_app();
    let defaults = LivePlayerSettings::default();

    // Five fields hand-restored on Nokkvi (different from derive defaults).
    assert!(
        app.settings.scrobbling_enabled,
        "scrobbling_enabled must default to true"
    );
    assert!(
        (app.settings.scrobble_threshold - 0.50).abs() < f32::EPSILON,
        "scrobble_threshold must default to 0.50"
    );
    assert_eq!(
        app.settings.start_view, "Harbour",
        "start_view must default to \"Harbour\""
    );
    assert!(
        app.settings.stable_viewport,
        "stable_viewport must default to true"
    );
    assert!(
        app.settings.auto_follow_playing,
        "auto_follow_playing must default to true"
    );

    // The remaining 13 mirror fields follow LivePlayerSettings::default()
    // (all bool=false, all empty String/Option=None/Default enum).
    assert_eq!(
        app.settings.show_album_artists_only,
        defaults.show_album_artists_only
    );
    assert_eq!(
        app.settings.suppress_library_refresh_toasts,
        defaults.suppress_library_refresh_toasts
    );
    assert_eq!(app.settings.show_tray_icon, defaults.show_tray_icon);
    assert_eq!(app.settings.close_to_tray, defaults.close_to_tray);
    assert_eq!(app.settings.enter_behavior, defaults.enter_behavior);
    assert_eq!(app.settings.local_music_path, defaults.local_music_path);
    assert_eq!(app.settings.library_page_size, defaults.library_page_size);
    assert_eq!(
        app.settings.default_playlist_id,
        defaults.default_playlist_id
    );
    assert_eq!(
        app.settings.default_playlist_name,
        defaults.default_playlist_name
    );
    assert_eq!(
        app.settings.quick_add_to_playlist,
        defaults.quick_add_to_playlist
    );
    assert_eq!(
        app.settings.queue_show_default_playlist,
        defaults.queue_show_default_playlist
    );
    assert_eq!(app.settings.verbose_config, defaults.verbose_config);
    assert_eq!(app.settings.artwork_resolution, defaults.artwork_resolution);
}

#[test]
fn nokkvi_default_overrides_match_persisted_defaults() {
    // Cross-struct agreement pin: the five fields `Nokkvi::default()`
    // hand-restores (see src/main.rs) must equal `PersistedPlayerSettings`'s
    // shipped defaults. These are the only fields where Live::default() and
    // Persisted::default() are designed to match — the rest stay all-zero on
    // first launch until `PlayerSettingsLoaded` overwrites them. If a future
    // defaults retune desyncs main.rs from the persisted side, this fails.
    //
    // Complements `nokkvi_default_preserves_pre_substruct_field_values`: that
    // test pins the literal values; this one pins agreement with the source of
    // truth so the two can't silently drift apart.
    let app = test_app();
    let p = PersistedPlayerSettings::default();

    assert_eq!(app.settings.scrobbling_enabled, p.scrobbling_enabled);
    assert!((app.settings.scrobble_threshold - p.scrobble_threshold as f32).abs() < f32::EPSILON);
    assert_eq!(app.settings.start_view, p.start_view);
    assert_eq!(app.settings.stable_viewport, p.stable_viewport);
    assert_eq!(app.settings.auto_follow_playing, p.auto_follow_playing);
}

#[test]
fn handle_player_settings_loaded_replaces_settings_substruct() {
    // The handler mirrors every process-global theme atomic (and re-reads
    // light_mode from the real config), so serialize with the other
    // theme-mutating test families.
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = test_app();

    // Construct non-default values for each of the 18 mirror fields. The
    // handler does additional work (engine pushes, column visibility,
    // theme atomics) that requires an app_service or theme state — those
    // side effects are tested elsewhere. Here we only pin that the
    // substruct itself ends up holding the loaded values.
    let settings = LivePlayerSettings {
        scrobbling_enabled: false,
        scrobble_threshold: 0.75,
        start_view: "Albums".to_string(),
        stable_viewport: false,
        auto_follow_playing: false,
        show_album_artists_only: true,
        suppress_library_refresh_toasts: true,
        show_tray_icon: true,
        close_to_tray: true,
        enter_behavior: EnterBehavior::AppendAndPlay,
        local_music_path: "/srv/music".to_string(),
        library_page_size: LibraryPageSize::Large,
        default_playlist_id: Some("pl-42".to_string()),
        default_playlist_name: "Favourites".to_string(),
        quick_add_to_playlist: true,
        queue_show_default_playlist: true,
        verbose_config: VerboseConfig::On,
        artwork_resolution: ArtworkResolution::High,
        ..LivePlayerSettings::default()
    };

    let _ = app.handle_player_settings_loaded(settings);

    assert!(!app.settings.scrobbling_enabled);
    assert!((app.settings.scrobble_threshold - 0.75).abs() < f32::EPSILON);
    assert_eq!(app.settings.start_view, "Albums");
    assert!(!app.settings.stable_viewport);
    assert!(!app.settings.auto_follow_playing);
    assert!(app.settings.show_album_artists_only);
    assert!(app.settings.suppress_library_refresh_toasts);
    assert!(app.settings.show_tray_icon);
    assert!(app.settings.close_to_tray);
    assert_eq!(app.settings.enter_behavior, EnterBehavior::AppendAndPlay);
    assert_eq!(app.settings.local_music_path, "/srv/music");
    assert_eq!(app.settings.library_page_size, LibraryPageSize::Large);
    assert_eq!(app.settings.default_playlist_id, Some("pl-42".to_string()));
    assert_eq!(app.settings.default_playlist_name, "Favourites");
    assert!(app.settings.quick_add_to_playlist);
    assert!(app.settings.queue_show_default_playlist);
    assert_eq!(app.settings.verbose_config, VerboseConfig::On);
    assert_eq!(app.settings.artwork_resolution, ArtworkResolution::High);
}

/// A load hands the whole equalizer to `eq_state`, the one runtime copy the
/// streams read: the master switch, the layout that plays, the ten sliders
/// and the Parametric band list.
#[test]
fn settings_load_pushes_the_equalizer_layouts_into_eq_state() {
    use nokkvi_data::audio::eq::{EqBand, EqBandKind, EqMode};

    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = test_app();
    let bands = vec![
        EqBand::new(EqBandKind::LowShelf, 105.0, 5.5, 0.7),
        EqBand {
            enabled: false,
            ..EqBand::new(EqBandKind::Peak, 3158.0, -1.8, 3.67)
        },
    ];
    let gains = [4.0, 3.5, 1.5, 0.0, -1.5, -0.5, 0.5, 2.0, 3.5, 4.0];
    let settings = LivePlayerSettings {
        eq_enabled: true,
        eq_mode: EqMode::Parametric,
        eq_bands: bands.clone(),
        eq_gains: gains,
        ..LivePlayerSettings::default()
    };

    let _ = app.handle_player_settings_loaded(settings);

    let eq = &app.playback.eq_state;
    assert!(eq.is_enabled());
    assert_eq!(eq.mode(), EqMode::Parametric);
    assert_eq!(*eq.parametric_bands(), bands);
    assert_eq!(eq.graphic_gains(), gains, "the sliders keep their values");
    assert_eq!(eq.active_bands(), bands, "the band list is what plays");

    // A later load back to the sliders (an older config) switches the layout
    // and empties the band list.
    let _ = app.handle_player_settings_loaded(LivePlayerSettings {
        eq_gains: gains,
        ..LivePlayerSettings::default()
    });
    let eq = &app.playback.eq_state;
    assert_eq!(eq.mode(), EqMode::Graphic);
    assert!(eq.parametric_bands().is_empty());
    assert!(!eq.is_enabled());
}

#[test]
fn build_settings_view_data_reads_from_substruct() {
    let mut app = test_app();
    app.settings.start_view = "Songs".to_string();
    app.settings.stable_viewport = false;
    app.settings.auto_follow_playing = false;
    app.settings.show_album_artists_only = true;
    app.settings.suppress_library_refresh_toasts = true;
    app.settings.show_tray_icon = true;
    app.settings.close_to_tray = true;
    app.settings.verbose_config = VerboseConfig::On;
    app.settings.local_music_path = "/media/lib".to_string();
    app.settings.scrobbling_enabled = false;
    app.settings.scrobble_threshold = 0.33;
    app.settings.quick_add_to_playlist = true;
    app.settings.default_playlist_name = "MyPL".to_string();
    app.settings.queue_show_default_playlist = true;
    app.settings.stream_format = nokkvi_data::types::player_settings::StreamFormat::Opus;
    app.settings.stream_max_bitrate = nokkvi_data::types::player_settings::StreamMaxBitrate::Kbps96;

    let data = app.build_settings_view_data();

    // GeneralSettingsData reflects substruct values
    assert_eq!(data.general.start_view.as_ref(), "Songs");
    assert!(!data.general.stable_viewport);
    assert!(!data.general.auto_follow_playing);
    assert!(data.general.show_album_artists_only);
    assert!(data.general.suppress_library_refresh_toasts);
    assert!(data.general.show_tray_icon);
    assert!(data.general.close_to_tray);
    assert_eq!(data.general.verbose_config.as_ref(), "On");
    assert_eq!(data.general.local_music_path.as_ref(), "/media/lib");

    // PlaybackSettingsData reflects substruct values
    assert!(!data.playback.scrobbling_enabled);
    assert!((data.playback.scrobble_threshold - 0.33).abs() < 1e-6);
    assert!(data.playback.quick_add_to_playlist);
    assert_eq!(data.playback.default_playlist_name.as_ref(), "MyPL");
    assert!(data.playback.queue_show_default_playlist);
    assert_eq!(data.playback.stream_format.as_ref(), "Opus");
    assert_eq!(data.playback.stream_max_bitrate.as_ref(), "96 kbps");
}

#[test]
fn ui_runtime_flags_stay_loose_on_nokkvi() {
    let app = test_app();

    // Each of these field accesses is a compile-time pin: removing one
    // of the loose UI-runtime fields (or accidentally moving it into the
    // `settings` substruct) will fail to compile here, NOT silently in
    // a 1500-LOC update handler.
    let _: bool = app.start_view_applied;
    let _: bool = app.suppress_next_auto_center;
    let _: bool = app.pending_expand.center_only;
    let _: &Option<crate::state::PendingExpand> = &app.pending_expand.target;
    let _: &Option<crate::state::PendingTopPin> = &app.pending_expand.top_pin;
    let _: &Option<String> = &app.server_version;

    // Spot-check the defaults so the test does work beyond field access.
    assert!(!app.start_view_applied);
    assert!(!app.suppress_next_auto_center);
    assert!(!app.pending_expand.center_only);
    assert!(app.pending_expand.target.is_none());
    assert!(app.pending_expand.top_pin.is_none());
    assert!(app.server_version.is_none());
}

// ══════════════════════════════════════════════════════════════════════
//  EqModalState sibling extraction — pin shape and defaults
// ══════════════════════════════════════════════════════════════════════

#[test]
fn eq_modal_state_defaults_match_expected() {
    let state = crate::widgets::eq_modal::EqModalState::default();
    assert!(!state.open, "EqModalState.open must default to false");
    assert!(
        !state.save_mode,
        "EqModalState.save_mode must default to false"
    );
    assert!(
        state.save_name.is_empty(),
        "EqModalState.save_name must default to empty"
    );
    assert!(
        state.custom_presets.is_empty(),
        "EqModalState.custom_presets must default to empty Vec"
    );
}

#[test]
fn nokkvi_has_eq_modal_sibling_field() {
    // Compile-time pin: removing `eq_modal: EqModalState` from Nokkvi (or
    // accidentally moving it back into WindowState) will fail to compile
    // here, NOT silently leak EQ-modal state into the window-dimensions
    // catch-all.
    let app = test_app();
    let _: &crate::widgets::eq_modal::EqModalState = &app.eq_modal;
    let _: &crate::widgets::info_modal::InfoModalState = &app.info_modal;
    let _: &crate::widgets::about_modal::AboutModalState = &app.about_modal;

    // EQ-modal state lives on its own struct now, not under window.
    assert!(!app.eq_modal.open);
    assert!(!app.eq_modal.save_mode);
    assert!(app.eq_modal.save_name.is_empty());
    assert!(app.eq_modal.custom_presets.is_empty());

    // WindowState shape is now just dimensions + modifiers — pin the
    // remaining four fields so the field set doesn't quietly regrow.
    let _: f32 = app.window.width;
    let _: f32 = app.window.height;
    let _: f32 = app.window.scale_factor;
    let _: iced::keyboard::Modifiers = app.window.keyboard_modifiers;
}

#[test]
fn live_controls_start_at_their_persisted_defaults() {
    // Volume, SFX and Seek Step are read straight from `settings` before
    // `PlayerSettingsLoaded` lands, so they start at the persisted defaults
    // rather than `LivePlayerSettings`' all-zero derive.
    let app = test_app();
    let persisted = PersistedPlayerSettings::default();
    assert!((f64::from(app.settings.volume) - persisted.volume).abs() < 1e-6);
    assert!((f64::from(app.settings.sfx_volume) - persisted.sfx_volume).abs() < 1e-6);
    assert_eq!(
        app.settings.sound_effects_enabled,
        persisted.sound_effects_enabled
    );
    assert_eq!(app.settings.seek_step_secs, persisted.seek_step_secs);
    assert_eq!(app.settings.lyrics_mode, persisted.lyrics_mode);
    assert_eq!(
        app.settings.similar_artists_online,
        persisted.similar_artists_online
    );
    assert_eq!(
        app.settings.similar_artists_deezer,
        persisted.similar_artists_deezer
    );
    assert_eq!(
        app.settings.group_artist_albums,
        persisted.group_artist_albums
    );
    // The Streaming Quality rows read Original / 128 kbps until the load,
    // like a fresh install.
    assert_eq!(app.settings.stream_format, persisted.stream_format);
    assert_eq!(
        app.settings.stream_max_bitrate,
        persisted.stream_max_bitrate
    );
}

/// The Interface rows read their values back from the theme atomics, and only
/// `handle_player_settings_loaded` fills those on a load: a field it forgets
/// to apply leaves its row (and the look it controls) on the old value while
/// the setting itself changed. Loads two settings that differ in every
/// Interface field, and checks the rows against each.
#[test]
fn every_interface_field_is_applied_on_settings_load() {
    use nokkvi_data::{
        services::settings_tables::{
            dump_columns_tab_player_settings, dump_general_tab_player_settings,
            dump_interface_tab_player_settings, dump_playback_tab_player_settings,
        },
        types::{
            player_settings::{
                ArtworkColumnMode, ArtworkCover, ArtworkStretchFit, CollapsedAppearance, IconSet,
                NavDisplayMode, NavLayout, ScrollbarVisibility, SeekbarStyle, SlotRowHeight,
                StripClickAction, StripSeparator, TheaterControls, ToolbarStyle, TrackInfoDisplay,
            },
            settings_data::InterfaceSettingsData,
        },
    };

    // `font_family` is a process-wide font other tests draw with, so both
    // loads carry the same value (it is also set on its own path,
    // `SettingsAction::WriteFontFamily`).
    const SAME_IN_BOTH: &[&str] = &["font_family"];

    // The shipped defaults, as a fresh install loads them.
    let persisted = PersistedPlayerSettings::default();
    let mut shipped = LivePlayerSettings::default();
    dump_general_tab_player_settings(&persisted, &mut shipped);
    dump_interface_tab_player_settings(&persisted, &mut shipped);
    dump_playback_tab_player_settings(&persisted, &mut shipped);
    dump_columns_tab_player_settings(&persisted, &mut shipped);

    let changed = LivePlayerSettings {
        nav_layout: NavLayout::Side,
        nav_display_mode: NavDisplayMode::IconsOnly,
        track_info_display: TrackInfoDisplay::TopBar,
        player_bar_style: nokkvi_data::types::player_settings::PlayerBarStyle::MiniPlayer,
        slot_row_height: SlotRowHeight::Spacious,
        horizontal_volume: !shipped.horizontal_volume,
        autohide_toolbar: !shipped.autohide_toolbar,
        autohide_toolbar_height: 12,
        autohide_toolbar_grip: !shipped.autohide_toolbar_grip,
        autohide_collapsed_appearance: CollapsedAppearance::Hairline,
        toolbar_style: ToolbarStyle::Compact,
        mini_player_show_volume: !shipped.mini_player_show_volume,
        mini_player_show_modes: !shipped.mini_player_show_modes,
        mini_player_show_artwork: !shipped.mini_player_show_artwork,
        seekbar_style: SeekbarStyle::Waveform,
        mini_player_seekbar_style: SeekbarStyle::Cells,
        slot_text_links: !shipped.slot_text_links,
        number_keys_follow_tab_order: !shipped.number_keys_follow_tab_order,
        nav_tab_order: vec!["radio".to_string(), "queue".to_string()],
        nav_hidden_items: vec!["genres".to_string(), "harbour".to_string()],
        player_bar_menu_modes: vec!["shuffle".to_string(), "lyrics".to_string()],
        player_bar_show_active_modes: !shipped.player_bar_show_active_modes,
        lock_pane_sizes: !shipped.lock_pane_sizes,
        nav_menu_at_end: !shipped.nav_menu_at_end,
        scrollbar_visibility: ScrollbarVisibility::Hidden,
        icon_set: IconSet::Lucide,
        strip_show_title: !shipped.strip_show_title,
        strip_show_artist: !shipped.strip_show_artist,
        strip_show_album: !shipped.strip_show_album,
        strip_show_format_info: !shipped.strip_show_format_info,
        strip_merged_mode: !shipped.strip_merged_mode,
        strip_show_labels: !shipped.strip_show_labels,
        strip_separator: StripSeparator::Dot,
        strip_click_action: StripClickAction::DoNothing,
        albums_artwork_overlay: !shipped.albums_artwork_overlay,
        artists_artwork_overlay: !shipped.artists_artwork_overlay,
        songs_artwork_overlay: !shipped.songs_artwork_overlay,
        playlists_artwork_overlay: !shipped.playlists_artwork_overlay,
        artwork_column_mode: ArtworkColumnMode::Never,
        artwork_column_stretch_fit: ArtworkStretchFit::Fill,
        artwork_cover: ArtworkCover::HideEverywhere,
        cover_pane_fit: nokkvi_data::types::player_settings::CoverPaneFit::Stretch,
        theater_cover_fit: nokkvi_data::types::player_settings::CoverPaneFit::Crop,
        theater_controls: TheaterControls::AlwaysHidden,
        theater_window_fullscreen: !shipped.theater_window_fullscreen,
        artwork_auto_max_pct: 0.5,
        artwork_vertical_height_pct: 0.25,
        ui_scale: 1.5,
        ..shipped.clone()
    };

    // Two loads only expose a forgotten field when the two settings differ
    // there, so a new field fails here until `changed` sets it.
    let rows = |live: &LivePlayerSettings| {
        debug_fields(&format!("{:#?}", InterfaceSettingsData::from_live(live)))
    };
    let unchanged: Vec<String> = rows(&shipped)
        .into_iter()
        .zip(rows(&changed))
        .filter(|((field, a), (_, b))| a == b && !SAME_IN_BOTH.contains(&field.as_str()))
        .map(|((field, _), _)| field)
        .collect();
    assert!(
        unchanged.is_empty(),
        "`changed` must differ from the shipped settings in every field: {unchanged:?}"
    );

    // The handler mirrors every process-global theme atomic, so serialize
    // with the other theme-mutating tests.
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = test_app();
    for live in [&changed, &shipped] {
        let _ = app.handle_player_settings_loaded(live.clone());
        let built = debug_fields(&format!("{:#?}", app.build_settings_view_data().interface));
        let stale: Vec<String> = built
            .into_iter()
            .zip(rows(live))
            .filter(|((_, got), (_, want))| got != want)
            .map(|((field, _), _)| field)
            .collect();
        assert!(stale.is_empty(), "not applied on settings load: {stale:?}");
    }
}

/// `(field, value)` for each line of a struct's `{:#?}` output.
fn debug_fields(pretty: &str) -> Vec<(String, String)> {
    pretty
        .lines()
        .filter_map(|line| line.trim().split_once(": "))
        .map(|(field, value)| (field.to_owned(), value.to_owned()))
        .collect()
}
