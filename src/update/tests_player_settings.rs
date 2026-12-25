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

use nokkvi_data::types::player_settings::{
    ArtworkResolution, EnterBehavior, LibraryPageSize, LivePlayerSettings, VerboseConfig,
};

use crate::test_helpers::*;

// ══════════════════════════════════════════════════════════════════════
//  LivePlayerSettings substruct — pin shape and load behavior
// ══════════════════════════════════════════════════════════════════════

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
    app.settings.skip_low_rated = nokkvi_data::types::player_settings::SkipLowRated::TwoStars;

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
    assert_eq!(data.playback.skip_low_rated.as_ref(), "2 stars and below");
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

/// The Interface rows read their values back from the theme atomics, and only
/// `handle_player_settings_loaded` fills those on a load: a field it forgets
/// to apply leaves its row (and the look it controls) on the old value while
/// the setting itself changed. Loads two settings that differ in every
/// Interface field, and checks the rows against each.
#[test]
fn every_interface_field_is_applied_on_settings_load() {
    use nokkvi_data::types::{
        player_settings::{
            ArtworkColumnMode, ArtworkCover, ArtworkStretchFit, CollapsedAppearance, IconSet,
            NavDisplayMode, NavLayout, ScrollbarVisibility, SeekbarStyle, SlotRowHeight,
            StripClickAction, StripSeparator, TheaterControls, ToolbarStyle, TrackInfoDisplay,
        },
        settings_data::InterfaceSettingsData,
    };

    // `font_family` is a process-wide font other tests draw with, so both
    // loads carry the same value (it is also set on its own path,
    // `SettingsAction::WriteFontFamily`). `player_in_pane` is read off the
    // panes, not the settings.
    const SAME_IN_BOTH: &[&str] = &["font_family", "player_in_pane"];

    // The shipped defaults, as a fresh install loads them.
    let shipped = nokkvi_data::services::settings_tables::shipped_live_settings();

    let changed = LivePlayerSettings {
        nav_layout: NavLayout::Side,
        nav_display_mode: NavDisplayMode::IconsOnly,
        track_info_display: TrackInfoDisplay::TopBar,
        player_bar_card: !shipped.player_bar_card,
        // No pane says what the player is, so the two keys do.
        pane_layout: "main".to_string(),
        player_bar_style: nokkvi_data::types::player_settings::PlayerBarStyle::MiniPlayer,
        slot_row_height: SlotRowHeight::Spacious,
        horizontal_volume: !shipped.horizontal_volume,
        autohide_toolbar: !shipped.autohide_toolbar,
        autohide_toolbar_height: 12,
        autohide_toolbar_grip: !shipped.autohide_toolbar_grip,
        autohide_collapsed_appearance: CollapsedAppearance::Hairline,
        toolbar_style: ToolbarStyle::Full,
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
        player_bar_over_cover: !shipped.player_bar_over_cover,
        player_bar_over_cover_style: nokkvi_data::types::player_settings::OverCoverStyle::Bar,
        player_bar_card_surface: nokkvi_data::types::player_settings::CoverCardSurface::Tinted,
        player_bar_card_corners: nokkvi_data::types::player_settings::CoverCardCorners::Round,
        player_bar_card_position: nokkvi_data::types::player_settings::CoverCardPosition::Top,
        player_bar_card_rating: !shipped.player_bar_card_rating,
        player_bar_card_keys: nokkvi_data::types::player_settings::CoverCardKeys::OnlyActive,
        player_bar_over_cover_auto_hide: !shipped.player_bar_over_cover_auto_hide,
        lock_pane_sizes: !shipped.lock_pane_sizes,
        nav_one_strip: !shipped.nav_one_strip,
        nav_view_button: !shipped.nav_view_button,
        nav_menu_at_end: !shipped.nav_menu_at_end,
        scrollbar_visibility: ScrollbarVisibility::Hidden,
        queue_layout: nokkvi_data::types::player_settings::QueueLayout::Slots,
        list_row_height: nokkvi_data::types::player_settings::ListRowHeight::OneLine,
        list_spacing: nokkvi_data::types::player_settings::ListSpacing::Medium,
        library_lists: nokkvi_data::types::name_set::NameSet(vec!["songs".to_string()]),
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
        cover_extend_edges: !shipped.cover_extend_edges,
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
            .filter(|((field, got), (_, want))| got != want && field != "player_in_pane")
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

/// Until the first load the app runs on what a fresh install has, every
/// field (ui_scale is config.toml's, read at launch: 100% in tests). It used
/// to start from `LivePlayerSettings`' all-zero derive with a few fields
/// restored by hand.
#[test]
fn the_app_starts_from_the_shipped_settings() {
    let app = crate::Nokkvi::default();
    let shipped = nokkvi_data::services::settings_tables::shipped_live_settings();
    assert_eq!(format!("{:?}", app.settings), format!("{shipped:?}"));
}

/// A launch draws the look config.toml names from its first frame, and what a
/// fresh install has where the file names nothing, before any login. The
/// atomics' static values drew a launch that landed on the login screen with
/// square corners and the old row density until the first login.
#[test]
fn a_launch_draws_the_look_config_toml_names_before_any_login() {
    use nokkvi_data::{
        services::settings::startup_live_settings,
        types::{
            player_settings::{RoundedMode, SlotRowHeight, TrackInfoDisplay},
            toml_settings::TomlSettings,
        },
    };

    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let config = TomlSettings {
        rounded_mode: RoundedMode::Off,
        slot_row_height: SlotRowHeight::Spacious,
        ..TomlSettings::default()
    };
    crate::theme::apply_settings_look(&startup_live_settings(Some(&config)));
    assert_eq!(crate::theme::rounded_mode(), RoundedMode::Off);
    assert_eq!(
        crate::theme::slot_row_height_variant(),
        SlotRowHeight::Spacious
    );

    crate::theme::apply_settings_look(&startup_live_settings(None));
    assert_eq!(crate::theme::rounded_mode(), RoundedMode::PlayerOnly);
    assert_eq!(
        crate::theme::slot_row_height_variant(),
        SlotRowHeight::Compact
    );
    assert!(crate::theme::strip_merged_mode());
    assert_eq!(
        crate::theme::track_info_display(),
        TrackInfoDisplay::PlayerBarAbove
    );
    assert!(crate::theme::is_toolbar_compact(), "Compact ships on");
}
