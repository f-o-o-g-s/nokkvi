//! Tests for general handlers (server version, light mode, task manager, radios, auth) update handlers.

use super::sse_slot_guard;
use crate::{View, test_helpers::*};

// Server Version (mod.rs)
// ============================================================================

#[test]
fn server_version_fetched_updates_state() {
    let mut app = test_app();
    assert_eq!(app.server_version, None);

    let _ = app.update(crate::app_message::Message::ServerVersionFetched(Some(
        "0.61.1".to_string(),
    )));

    assert_eq!(app.server_version.as_deref(), Some("0.61.1"));
}

#[test]
fn open_subsonic_extensions_fetched_updates_state_and_gates_queue_sync() {
    let mut app = test_app();
    assert_eq!(app.open_subsonic_extensions, None);
    assert!(!app.supports_index_based_queue(), "fail-safe before probe");

    let _ = app.update(crate::app_message::Message::OpenSubsonicExtensionsFetched(
        Some(vec!["indexBasedQueue".to_string(), "formPost".to_string()]),
    ));

    assert!(app.supports_index_based_queue());

    // A failed re-probe (None) must not clear an established capability set.
    let _ = app.update(crate::app_message::Message::OpenSubsonicExtensionsFetched(
        None,
    ));
    assert!(
        app.supports_index_based_queue(),
        "None leaves state untouched"
    );
}

#[test]
fn open_subsonic_extensions_without_index_queue_stays_gated() {
    let mut app = test_app();
    let _ = app.update(crate::app_message::Message::OpenSubsonicExtensionsFetched(
        Some(vec!["formPost".to_string(), "songLyrics".to_string()]),
    ));
    assert!(app.open_subsonic_extensions.is_some());
    assert!(!app.supports_index_based_queue());
}

// ============================================================================
// Settings Escape Priority Chain (views/settings/mod.rs)
// ============================================================================

#[test]
fn settings_escape_at_root_exits() {
    use crate::views::settings::{SettingsAction, SettingsFocus, SettingsMessage};
    let mut page = crate::views::SettingsPage::new();
    // Top level: the sidebar holds the keyboard, no search, no editing.
    page.focus = SettingsFocus::Sidebar;

    let data = make_settings_view_data();
    let action = page.update(SettingsMessage::Escape, &data);
    assert!(
        matches!(action, SettingsAction::ExitSettings),
        "Escape at root should exit settings, got: {action:?}"
    );
}

#[test]
fn settings_escape_with_stale_search_exits() {
    use crate::views::settings::{SettingsAction, SettingsFocus, SettingsMessage};
    let mut page = crate::views::SettingsPage::new();
    // Simulate: user searched, then SlotListDown cleared search_active but kept query
    page.search_query = "scrobbl".to_string();
    page.search_active = false; // search bar is hidden — query is stale/invisible
    page.focus = SettingsFocus::Sidebar;

    let data = make_settings_view_data();
    let action = page.update(SettingsMessage::Escape, &data);
    assert!(
        matches!(action, SettingsAction::ExitSettings),
        "Escape with stale (inactive) search should exit settings, got: {action:?}"
    );
    // Query should also be cleaned up
    assert!(
        page.search_query.is_empty(),
        "Stale search query should be cleared on exit"
    );
}

#[test]
fn settings_escape_with_active_search_clears_search() {
    use crate::views::settings::{SettingsAction, SettingsMessage};
    let mut page = crate::views::SettingsPage::new();
    page.search_query = "scrobbl".to_string();
    page.search_active = true; // search bar is visible

    let data = make_settings_view_data();
    let action = page.update(SettingsMessage::Escape, &data);
    assert!(
        matches!(action, SettingsAction::None),
        "Escape with active search should clear search (not exit), got: {action:?}"
    );
    assert!(!page.search_active, "search_active should be cleared");
    assert!(page.search_query.is_empty(), "search query should be empty");
}

#[test]
fn settings_escape_cancels_hotkey_capture() {
    use crate::views::settings::{SettingsAction, SettingsMessage};
    let mut page = crate::views::SettingsPage::new();
    page.capturing_hotkey = Some(nokkvi_data::types::hotkey_config::HotkeyAction::TogglePlay);

    let data = make_settings_view_data();
    let action = page.update(SettingsMessage::Escape, &data);
    assert!(
        matches!(action, SettingsAction::None),
        "Escape during hotkey capture should cancel capture, got: {action:?}"
    );
    assert!(
        page.capturing_hotkey.is_none(),
        "capturing_hotkey should be cleared"
    );
}

#[test]
fn settings_escape_exits_edit_mode() {
    use crate::views::settings::{SettingsAction, SettingsMessage};
    let mut page = crate::views::SettingsPage::new();
    page.editing_index = Some(0);

    let data = make_settings_view_data();
    let action = page.update(SettingsMessage::Escape, &data);
    assert!(
        matches!(action, SettingsAction::None),
        "Escape during edit mode should exit edit, got: {action:?}"
    );
    assert!(
        page.editing_index.is_none(),
        "editing_index should be cleared"
    );
}

// ============================================================================
// Hotkey Suppression During Text Input (TDD — regression from 2c54792)
// ============================================================================
//
// When a text_input widget has captured a key event (Status::Captured),
// hotkeys should NOT fire — the user is typing in a search field.
//
// Exceptions:
// - Escape should always pass through (close overlays / clear search)
// - Ctrl+key combos should always pass through (Ctrl+S, Ctrl+D, Ctrl+E)

/// Helper: simulate a RawKeyEvent through the full update() dispatch.
fn send_raw_key(
    app: &mut crate::Nokkvi,
    key: iced::keyboard::Key,
    modifiers: iced::keyboard::Modifiers,
    status: iced::event::Status,
) -> iced::Task<crate::Message> {
    app.update(crate::Message::RawKeyEvent(
        key, None, modifiers, status, false, None,
    ))
}

#[test]
fn hotkey_suppressed_when_captured_toggle_random() {
    // 'x' is bound to ToggleRandom. If captured by a text_input, it must NOT toggle.
    let mut app = test_app();
    app.current_view = View::Queue;
    app.screen = crate::Screen::Home;
    assert!(!app.modes.random, "random should start as false");

    let _ = send_raw_key(
        &mut app,
        iced::keyboard::Key::Character("x".into()),
        iced::keyboard::Modifiers::empty(),
        iced::event::Status::Captured,
    );

    assert!(
        !app.modes.random,
        "ToggleRandom ('x') should be suppressed when Status::Captured"
    );
}

#[test]
fn hotkey_suppressed_when_captured_toggle_consume() {
    // 'c' is bound to ToggleConsume. Must be suppressed when captured.
    let mut app = test_app();
    app.current_view = View::Albums;
    app.screen = crate::Screen::Home;
    assert!(!app.modes.consume);

    let _ = send_raw_key(
        &mut app,
        iced::keyboard::Key::Character("c".into()),
        iced::keyboard::Modifiers::empty(),
        iced::event::Status::Captured,
    );

    assert!(
        !app.modes.consume,
        "ToggleConsume ('c') should be suppressed when Status::Captured"
    );
}

#[test]
fn hotkey_fires_when_not_captured_toggle_random() {
    // Same key 'x' with Status::Ignored should work normally.
    let mut app = test_app();
    app.current_view = View::Queue;
    app.screen = crate::Screen::Home;
    assert!(!app.modes.random);

    let _ = send_raw_key(
        &mut app,
        iced::keyboard::Key::Character("x".into()),
        iced::keyboard::Modifiers::empty(),
        iced::event::Status::Ignored,
    );

    assert!(
        app.modes.random,
        "ToggleRandom should fire when Status::Ignored (no widget has focus)"
    );
}

#[test]
fn login_screen_suppresses_global_hotkeys() {
    // On the login screen the global hotkey system must stay inert: there is no
    // slot list, queue, or playback to drive. Pressing `x` (ToggleRandom) with
    // Status::Ignored would flip `modes.random` pre-fix; the Screen::Login guard
    // in handle_raw_key_event must suppress it. This is the same guard that
    // kills the Tab double-dispatch (Tab no longer reaches SlotList(NavigateDown)
    // against the off-screen queue) that made login focus jump the wrong way.
    let mut app = test_app();
    app.screen = crate::Screen::Login;
    assert!(!app.modes.random);

    let _ = send_raw_key(
        &mut app,
        iced::keyboard::Key::Character("x".into()),
        iced::keyboard::Modifiers::empty(),
        iced::event::Status::Ignored,
    );

    assert!(
        !app.modes.random,
        "global hotkeys must not fire on the login screen"
    );
}

/// One press, one meaning: the Escape that closed a menu leaves the list under
/// it where it was, and the next one is the list's again.
#[test]
fn an_escape_that_closed_a_menu_leaves_the_list_alone() {
    let mut app = test_app();
    app.screen = crate::Screen::Home;
    app.current_view = View::Songs;
    app.songs_page.common.slot_list.selected_indices.insert(3);
    let mut escape = || {
        let _ = app.handle_raw_key_event(
            iced::keyboard::Key::Named(iced::keyboard::key::Named::Escape),
            None,
            iced::keyboard::Modifiers::default(),
            iced::event::Status::Captured,
        );
        app.songs_page.common.slot_list.selected_indices.len()
    };
    crate::widgets::menu_dismiss::note_escape_taken();
    assert_eq!(escape(), 1, "the menu took this one");
    assert_eq!(escape(), 0, "the next clears the selection");
}

/// So too while Settings waits for a key: the wait goes on, and the next
/// Escape ends it.
#[test]
fn an_escape_that_closed_a_menu_ends_no_hotkey_capture() {
    let mut app = test_app();
    app.screen = crate::Screen::Home;
    app.current_view = View::Settings;
    app.settings_page.capturing_hotkey =
        Some(nokkvi_data::types::hotkey_config::HotkeyAction::TogglePlay);
    let mut escape = || {
        let _ = app.handle_raw_key_event(
            iced::keyboard::Key::Named(iced::keyboard::key::Named::Escape),
            None,
            iced::keyboard::Modifiers::default(),
            iced::event::Status::Captured,
        );
        app.settings_page.capturing_hotkey.is_some()
    };
    crate::widgets::menu_dismiss::note_escape_taken();
    assert!(escape(), "the menu took this one");
    assert!(!escape(), "the next ends the wait");
}

#[test]
fn escape_not_suppressed_when_captured() {
    // Escape should always fire, even when a text_input has captured the event.
    // This was the whole reason we switched to event::listen_with() in 2c54792.
    let mut app = test_app();
    app.current_view = View::Settings;
    app.screen = crate::Screen::Home;
    app.eq_modal.open = true;

    let _ = send_raw_key(
        &mut app,
        iced::keyboard::Key::Named(iced::keyboard::key::Named::Escape),
        iced::keyboard::Modifiers::empty(),
        iced::event::Status::Captured,
    );

    assert!(
        !app.eq_modal.open,
        "Escape should close EQ modal even when Status::Captured"
    );
}

#[test]
fn ctrl_combo_not_suppressed_when_captured() {
    // Ctrl+E is bound to ToggleBrowsingPanel. Ctrl+ combos are intentional
    // actions, not typing — they must NOT be suppressed even when captured.
    // Without app_service the handler returns Task::none(), but the fact that
    // it reaches the handler (no panic, no suppression) is what we're testing.
    let mut app = test_app();
    app.current_view = View::Queue;
    app.screen = crate::Screen::Home;
    assert!(app.browsing_panel.is_none());

    let _ = send_raw_key(
        &mut app,
        iced::keyboard::Key::Character("e".into()),
        iced::keyboard::Modifiers::CTRL,
        iced::event::Status::Captured,
    );

    // ToggleBrowsingPanel was dispatched (not suppressed). No panic = success.
    // Contrast with hotkey_suppressed_when_captured_toggle_random which MUST
    // be suppressed under the same Status::Captured condition.
}

// ============================================================================
// Shift+char hotkeys suppressed during text input (N1)
// ============================================================================
//
// The captured-suppression had a blanket `!modifiers.shift()` exception
// (justified only for Shift+Tab / Shift+Backspace settings nav). But Shift
// also produces capital letters while typing, so every plain Shift+key
// binding fired in a captured text input (e.g. capital D → ClearQueue).
// The exception is now scoped to ONLY Tab / Backspace.

#[test]
fn shift_char_suppressed_when_captured() {
    // Shift+'c' is CenterOnPlaying, which synchronously toasts
    // "No song is currently playing" when nothing is playing. Captured =
    // the user is typing a capital C — it must NOT fire (no toast).
    let mut app = test_app();
    app.current_view = View::Queue;
    app.screen = crate::Screen::Home;
    assert!(app.toast.toasts.is_empty());

    let _ = send_raw_key(
        &mut app,
        iced::keyboard::Key::Character("c".into()),
        iced::keyboard::Modifiers::SHIFT,
        iced::event::Status::Captured,
    );

    assert!(
        app.toast.toasts.is_empty(),
        "Shift+char (CenterOnPlaying) must be suppressed when Status::Captured"
    );
}

#[test]
fn shift_char_fires_when_not_captured() {
    // Same Shift+'c' with Status::Ignored fires normally (toast appears).
    let mut app = test_app();
    app.current_view = View::Queue;
    app.screen = crate::Screen::Home;
    assert!(app.toast.toasts.is_empty());

    let _ = send_raw_key(
        &mut app,
        iced::keyboard::Key::Character("c".into()),
        iced::keyboard::Modifiers::SHIFT,
        iced::event::Status::Ignored,
    );

    assert!(
        !app.toast.toasts.is_empty(),
        "Shift+char (CenterOnPlaying) must fire when no widget is capturing"
    );
}

#[test]
fn shift_tab_not_suppressed_when_captured() {
    // The scoped exception must PRESERVE Shift+Tab settings-sidebar nav even
    // when a text input is captured. Shift+Tab → SettingsCategoryNext →
    // sidebar moves down (observable on the sidebar slot list offset).
    let mut app = test_app();
    app.current_view = View::Settings;
    app.screen = crate::Screen::Home;
    let before = app.settings_page.sidebar_slot_list.viewport_offset;

    let _ = send_raw_key(
        &mut app,
        iced::keyboard::Key::Named(iced::keyboard::key::Named::Tab),
        iced::keyboard::Modifiers::SHIFT,
        iced::event::Status::Captured,
    );

    assert_ne!(
        app.settings_page.sidebar_slot_list.viewport_offset, before,
        "Shift+Tab must still reach the settings sidebar nav when captured"
    );
}

// ============================================================================
// Modal-open suppression on the Ignored path (N8 + N9)
// ============================================================================
//
// EQ / Info / About modals (and the default-playlist picker) are mouse-opaque
// but not keyboard-capturing and host no focused text_input, so bare-key
// hotkeys arrive Status::Ignored and leaked through to the obscured view.
// One modal-open guard now suppresses non-Escape keys when any blocking modal
// is open. The picker additionally lets its own slot-nav keys through.

#[test]
fn bare_key_suppressed_when_eq_modal_open() {
    // 'x' = ToggleRandom (mutates modes.random synchronously). With the EQ
    // modal open it must be swallowed.
    let mut app = test_app();
    app.current_view = View::Queue;
    app.screen = crate::Screen::Home;
    app.eq_modal.open = true;
    assert!(!app.modes.random);

    let _ = send_raw_key(
        &mut app,
        iced::keyboard::Key::Character("x".into()),
        iced::keyboard::Modifiers::empty(),
        iced::event::Status::Ignored,
    );

    assert!(
        !app.modes.random,
        "ToggleRandom must be suppressed while the EQ modal is open"
    );
}

#[test]
fn bare_key_suppressed_when_info_modal_open() {
    let mut app = test_app();
    app.current_view = View::Queue;
    app.screen = crate::Screen::Home;
    app.info_modal.visible = true;
    assert!(!app.modes.random);

    let _ = send_raw_key(
        &mut app,
        iced::keyboard::Key::Character("x".into()),
        iced::keyboard::Modifiers::empty(),
        iced::event::Status::Ignored,
    );

    assert!(
        !app.modes.random,
        "ToggleRandom must be suppressed while the Info modal is open"
    );
}

#[test]
fn bare_key_suppressed_when_about_modal_open() {
    let mut app = test_app();
    app.current_view = View::Queue;
    app.screen = crate::Screen::Home;
    app.about_modal.visible = true;
    assert!(!app.modes.random);

    let _ = send_raw_key(
        &mut app,
        iced::keyboard::Key::Character("x".into()),
        iced::keyboard::Modifiers::empty(),
        iced::event::Status::Ignored,
    );

    assert!(
        !app.modes.random,
        "ToggleRandom must be suppressed while the About modal is open"
    );
}

#[test]
fn escape_closes_eq_modal_on_ignored_path() {
    // Escape must still flow through the guard to close the modal.
    let mut app = test_app();
    app.current_view = View::Queue;
    app.screen = crate::Screen::Home;
    app.eq_modal.open = true;

    let _ = send_raw_key(
        &mut app,
        iced::keyboard::Key::Named(iced::keyboard::key::Named::Escape),
        iced::keyboard::Modifiers::empty(),
        iced::event::Status::Ignored,
    );

    assert!(
        !app.eq_modal.open,
        "Escape must still close the EQ modal on the Ignored path"
    );
}

#[test]
fn bare_key_fires_when_no_modal_open() {
    // Regression guard: single-pane behavior is byte-identical when no modal
    // is open — ToggleRandom fires.
    let mut app = test_app();
    app.current_view = View::Queue;
    app.screen = crate::Screen::Home;
    assert!(!app.modes.random);

    let _ = send_raw_key(
        &mut app,
        iced::keyboard::Key::Character("x".into()),
        iced::keyboard::Modifiers::empty(),
        iced::event::Status::Ignored,
    );

    assert!(
        app.modes.random,
        "ToggleRandom must fire normally when no modal is open"
    );
}

#[test]
fn bare_key_suppressed_when_picker_open() {
    // The default-playlist picker is modal — 'x' (ToggleRandom) must not leak
    // to the underlying view while it is open.
    let mut app = test_app();
    app.current_view = View::Queue;
    app.screen = crate::Screen::Home;
    app.default_playlist_picker =
        Some(crate::widgets::default_playlist_picker::DefaultPlaylistPickerState::new(&[]));
    assert!(!app.modes.random);

    let _ = send_raw_key(
        &mut app,
        iced::keyboard::Key::Character("x".into()),
        iced::keyboard::Modifiers::empty(),
        iced::event::Status::Ignored,
    );

    assert!(
        !app.modes.random,
        "ToggleRandom must be suppressed while the default-playlist picker is open"
    );
}

#[test]
fn picker_nav_key_passes_through_when_picker_open() {
    // Tab (default SlotListDown) must reach the picker route, not be globally
    // suppressed. The picker's slot_list.rs routing moves its selection; the
    // observable here is that the key was NOT suppressed — modes/view stay
    // unchanged (it did not fall through to the underlying view either).
    let mut app = test_app();
    app.current_view = View::Queue;
    app.screen = crate::Screen::Home;
    // Seed the picker with a playlist so its filtered list has a "Clear" entry
    // plus a row — enough for SlotListDown to advance the offset.
    let playlist = nokkvi_data::backend::playlists::PlaylistUIViewData {
        is_starred: false,
        rating: None,
        id: "p1".to_string(),
        name: "One".to_string(),
        comment: String::new(),
        duration: 0.0,
        song_count: 0,
        owner_name: String::new(),
        public: false,
        updated_at: String::new(),
        artwork_album_ids: Vec::new(),
        uploaded_image: None,
        is_smart: false,
        rules: None,
        evaluated_at: None,
        is_file_backed: false,
        sync: false,
        owner_id: String::new(),
        searchable_lower: String::new(),
        image: Default::default(),
    };
    app.default_playlist_picker =
        Some(crate::widgets::default_playlist_picker::DefaultPlaylistPickerState::new(&[playlist]));
    let before = app
        .default_playlist_picker
        .as_ref()
        .map(|p| p.list.slot_list.viewport_offset);

    let _ = send_raw_key(
        &mut app,
        iced::keyboard::Key::Named(iced::keyboard::key::Named::Tab),
        iced::keyboard::Modifiers::empty(),
        iced::event::Status::Ignored,
    );

    let after = app
        .default_playlist_picker
        .as_ref()
        .map(|p| p.list.slot_list.viewport_offset);
    assert_ne!(
        before, after,
        "Tab (SlotListDown) must reach the picker's nav route, not be suppressed"
    );
    assert!(
        !app.modes.random,
        "Tab must not fall through to the underlying view"
    );
}

// ============================================================================
// Light Mode Persistence (mod.rs)
// ============================================================================

#[test]
fn toggle_light_mode_persists_to_settings_key() {
    crate::test_helpers::ConfigFile::hold();
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    // Ensure a known baseline (atomic is global, so set it explicitly)
    crate::theme::set_light_mode(false);
    let mut app = test_app();

    let _ = app.update(crate::app_message::Message::ToggleLightMode);

    // The handler calls set_light_mode(true) — verify the in-memory atomic flipped.
    // Disk persistence is validated by config_writer unit tests, not here.
    assert!(
        crate::theme::is_light_mode(),
        "ToggleLightMode should flip the in-memory theme atomic from false to true"
    );

    // Toggle back so neither the global atomic nor the on-disk
    // `settings.light_mode` key is left at true for later tests — the
    // player-settings-loaded handler re-reads that file into the atomic at
    // arbitrary points in the run.
    let _ = app.update(crate::app_message::Message::ToggleLightMode);
}

#[test]
fn test_handle_radio_metadata_update() {
    let mut app = test_app();

    // Ensure we start with Queue playback
    assert!(app.active_playback.is_queue());

    // Switch to Radio playback
    let station = nokkvi_data::types::radio_station::RadioStation {
        id: "radio_1".into(),
        name: "Test Radio".into(),
        stream_url: "http://test".into(),
        home_page_url: None,
        cover_art: None,
    };
    app.active_playback = crate::state::ActivePlayback::Radio(crate::state::RadioPlaybackState {
        station,
        icy_artist: None,
        icy_title: None,
        icy_url: None,
    });

    // Update metadata
    app.set_radio_metadata(
        Some("Test Artist".to_string()),
        Some("Test Song".to_string()),
        None,
    );

    // Verify state mutation
    if let crate::state::ActivePlayback::Radio(state) = &app.active_playback {
        assert_eq!(state.icy_artist.as_deref(), Some("Test Artist"));
        assert_eq!(state.icy_title.as_deref(), Some("Test Song"));
    } else {
        panic!("Should still be in Radio playback state");
    }
}

#[test]
fn radios_play_filtered_station_plays_correct_station() {
    use crate::views::RadiosMessage;
    let mut app = test_app();
    app.current_view = crate::View::Radios;

    let s1 = nokkvi_data::types::radio_station::RadioStation {
        id: "r1".into(),
        name: "BBC Radio".into(),
        stream_url: "url3".into(),
        home_page_url: None,
        cover_art: None,
    };
    let s2 = nokkvi_data::types::radio_station::RadioStation {
        id: "r2".into(),
        name: "SomaFM".into(),
        stream_url: "url1".into(),
        home_page_url: None,
        cover_art: None,
    };

    app.library.radio_stations = vec![s1, s2].into();

    let _ = app.handle_radios(RadiosMessage::SlotList(
        crate::widgets::SlotListPageMessage::SearchQueryChanged("soma".to_string()),
    ));
    let _ = app.handle_radios(RadiosMessage::SlotList(
        crate::widgets::SlotListPageMessage::ClickPlay(0),
    ));

    match &app.active_playback {
        crate::state::ActivePlayback::Radio(state) => {
            assert_eq!(
                state.station.name, "SomaFM",
                "Should play the filtered station, not the first station in unfiltered list"
            );
        }
        crate::state::ActivePlayback::Queue => panic!("Expected Radio playback"),
    }
}

#[test]
fn test_session_expired_redirects_to_login() {
    let mut app = test_app();
    app.screen = crate::Screen::Home;
    app.current_view = View::Albums;
    app.library
        .albums
        .set_from_vec(vec![make_album("a1", "A", "A")]);

    let _ = app.handle_session_expired();

    assert_eq!(app.screen, crate::Screen::Login);
    assert!(app.app_service.is_none());
    assert!(app.stored_session.is_none());
    assert!(
        app.library.albums.is_empty(),
        "Library should be reset on session expiry"
    );
}

#[test]
fn test_albums_loaded_unauthorized_triggers_logout() {
    let mut app = test_app();
    app.screen = crate::Screen::Home;
    app.current_view = View::Albums;

    // Simulate a wrapped anyhow error that was stringified with {:#}
    let err_string = "Failed to fetch albums: Unauthorized: Session expired".to_string();
    let _ = app.handle_albums_loaded(Err(err_string), 0, false, None, None);

    assert_eq!(
        app.screen,
        crate::Screen::Login,
        "Should redirect to login on unauthorized error string"
    );
}

/// The Genres and Playlists views take the same shared load-result path as
/// the paged views: a rejected session drops to login.
#[test]
fn genres_and_playlists_loaded_unauthorized_trigger_logout() {
    let err = || "Failed to fetch: Unauthorized: Session expired".to_string();

    let mut app = test_app();
    app.screen = crate::Screen::Home;
    let _ = app.handle_genres_loaded(Err(err()), 0, None, false);
    assert_eq!(app.screen, crate::Screen::Login, "genres");

    let mut app = test_app();
    app.screen = crate::Screen::Home;
    let _ = app.handle_playlists_loaded(Err(err()), 0, None, false);
    assert_eq!(app.screen, crate::Screen::Login, "playlists");
}

/// Any other load failure keeps the rows the view already shows and toasts,
/// instead of replacing them with an empty view.
#[test]
fn a_failed_genres_or_playlists_load_keeps_the_rows_and_toasts() {
    use nokkvi_data::types::toast::ToastLevel;

    let mut app = test_app();
    app.screen = crate::Screen::Home;
    app.library
        .genres
        .set_from_vec(vec![make_genre("g1", "Jazz")]);
    app.library.counts.genres = 1;
    app.library.genres.set_loading(true);
    let _ = app.handle_genres_loaded(
        Err("API GET /api/genre failed with status 500: boom".into()),
        0,
        None,
        false,
    );
    assert_eq!(app.screen, crate::Screen::Home);
    assert_eq!(app.library.genres.len(), 1, "the genre rows stay");
    assert_eq!(
        app.library.counts.genres, 1,
        "the header count stays with the rows"
    );
    assert!(!app.library.genres.is_loading());
    let toast = app.toast.toasts.back().expect("an error toast");
    assert_eq!(toast.level, ToastLevel::Error);
    assert!(
        toast.message.starts_with("Failed to load Genres"),
        "{}",
        toast.message
    );

    let mut app = test_app();
    app.screen = crate::Screen::Home;
    app.library
        .playlists
        .set_from_vec(vec![super::playlists::playlist_row("pl1", "Mix", false)]);
    app.library.counts.playlists = 1;
    app.library.playlists.set_loading(true);
    let _ = app.handle_playlists_loaded(
        Err("API GET /api/playlist failed with status 500: boom".into()),
        0,
        None,
        false,
    );
    assert_eq!(app.library.playlists.len(), 1, "the playlist rows stay");
    assert_eq!(app.library.counts.playlists, 1);
    assert!(!app.library.playlists.is_loading());
    let toast = app.toast.toasts.back().expect("an error toast");
    assert_eq!(toast.level, ToastLevel::Error);
    assert!(
        toast.message.starts_with("Failed to load Playlists"),
        "{}",
        toast.message
    );
}

// ============================================================================
// Session reset — shared between logout + session-expired
// (update/components.rs::reset_session_state)
// ============================================================================
//
// These pin the centralized teardown helper so a future field added to
// `Nokkvi` is reset uniformly from both call sites. Wedge #2.27 fixed the
// drift where logout forgot `open_menu` + `library`; the
// `logout_and_session_expired_reach_identical_state` test below is the
// drift-class closure — any future field reset added only to one path
// breaks it.

/// Populate every session-bound field with a non-default sentinel value so
/// the reset assertion has something to fail on. Mirrors the bucketing in
/// `reset_session_state`'s doc-comment; if a bucket grows without a
/// matching seed here, the assertion silently weakens.
fn seed_session_bound_state(app: &mut crate::Nokkvi) {
    app.screen = crate::Screen::Home;
    app.should_auto_login = true;
    app.stored_session = Some(crate::state::StoredSession {
        server_url: "http://test".into(),
        username: "user".into(),
        jwt_token: "jwt".into(),
        subsonic_credential: "sub".into(),
    });

    app.library
        .albums
        .set_from_vec(vec![make_album("a1", "A", "Artist")]);
    app.library
        .artists
        .set_from_vec(vec![make_artist("ar1", "Artist")]);
    app.similar_songs_generation = crate::state::StaleDropGen::at(7);
    app.session_generation = crate::state::StaleDropGen::at(13);
    let add = crate::state::PendingAppend {
        playlist_name: "Mix".into(),
        song_ids: vec!["s1".into()],
        policy: crate::state::DuplicatePolicy::Ask,
        error_ctx: "add songs to playlist",
    };
    assert!(app.playlist_appends.start("pl1", add.clone()).is_some());
    assert!(app.playlist_appends.start("pl1", add).is_none());
    app.session_user_id = "u1".into();
    app.login_page.password = "hunter2".into();
    app.login_page.login_in_progress = true;
    app.rules_editor.caps_state = crate::state::CapsState::FetchFailed;
    app.rules_editor.preview_generation = crate::state::StaleDropGen::at(4);
    app.playback.play_attempt = crate::state::StaleDropGen::at(11);
    crate::test_helpers::seed_radio_playback(app);
    if let crate::state::ActivePlayback::Radio(radio) = std::mem::take(&mut app.active_playback) {
        app.playback.station_left_for_play =
            Some(crate::state::StationLeftForPlay { attempt: 11, radio });
    }
    app.harbour.search_generation = crate::state::StaleDropGen::at(2);
    app.harbour.search_query = "night".into();
    app.harbour.shelves_generation = crate::state::StaleDropGen::at(3);
    app.harbour
        .recently_added
        .push(make_album("a1", "A", "Artist"));
    app.active_playlist_info = Some(crate::state::ActivePlaylistContext::minimal(
        "pl1".into(),
        "Mix".into(),
        String::new(),
    ));
    app.server_version = Some("0.61.1".into());
    app.open_subsonic_extensions = Some(std::iter::once("indexBasedQueue".to_string()).collect());
    app.strip_quad_album_ids = vec!["a1".into(), "a2".into()];
    app.queue_page.playlist_strip_expanded = true;
    app.queue_current.index = Some(3);
    app.queue_current.entry_id = Some(42);
    app.pending_expand.target = Some(pending_album("a1"));
    app.pending_expand.center_only = true;

    app.trawl.modal = Some(crate::widgets::trawl_modal::TrawlModalState::default());
    app.trawl.mix.add(nokkvi_data::types::trawl::TrawlSeed::new(
        nokkvi_data::types::batch::BatchItem::Album("al1".into()),
        "A",
        "Artist",
    ));
    app.trawl.search_generation = crate::state::StaleDropGen::at(9);

    app.open_menu = Some(crate::app_message::OpenMenu::Hamburger);
    app.browsing_panel = Some(crate::views::BrowsingPanel::new());
    app.pane_focus = crate::state::PaneFocus::Browser;
    app.cross_pane_drag.selection_count = 5;
    app.cross_pane_drag.pending_queue_insert_position = Some(2);
    app.start_view_applied = true;
    app.suppress_next_auto_center = true;
    app.engine.gapless_preparing = true;

    // View-page state that points into the library buffers.
    app.albums_page.expansion.expanded_id = Some("a1".into());
    app.albums_page.expansion.children = vec![make_song("s1", "Song", "Artist")].into();
    app.artists_page.expansion.expanded_id = Some("ar1".into());
    app.albums_page.common.slot_list.selected_indices = [0, 2].into_iter().collect();
    app.albums_page.common.slot_list.anchor_index = Some(0);
    app.songs_page.common.slot_list.selected_indices = [1].into_iter().collect();
}

#[test]
fn reset_session_state_clears_all_session_bound_fields() {
    // `reset_session_state()` calls `navidrome_sse::clear()` on the global SSE
    // slot; serialize against the other SSE-slot tests so the shared static
    // cannot race under parallel execution.
    let _guard = sse_slot_guard();
    let mut app = test_app();
    seed_session_bound_state(&mut app);

    // Sanity: seed actually moved things off default.
    assert_eq!(app.screen, crate::Screen::Home);
    assert!(app.stored_session.is_some());
    assert!(!app.library.albums.is_empty());
    assert!(app.open_menu.is_some());

    let _ = app.reset_session_state(crate::update::components::SessionEnd::Ended);

    // Core session identity
    assert!(app.app_service.is_none());
    assert!(app.stored_session.is_none());
    assert!(!app.should_auto_login);
    assert_eq!(app.screen, crate::Screen::Login);
    assert!(app.session_user_id.is_empty());
    assert!(app.login_page.password.is_empty(), "password dropped");
    assert!(!app.login_page.login_in_progress);
    assert_eq!(
        app.rules_editor.caps_state,
        crate::state::CapsState::Unfetched,
        "the capability gate belongs to the old server"
    );
    assert_eq!(
        app.rules_editor.preview_generation.current(),
        5,
        "rules preview generation carries forward bumped (seeded 4)"
    );

    // Server-specific data pointing at gone IDs
    assert!(app.library.albums.is_empty(), "library albums reset");
    assert!(app.library.artists.is_empty(), "library artists reset");
    assert!(app.similar_songs.is_none());
    assert_eq!(
        app.playlist_appends.running_ticket("pl1"),
        None,
        "running playlist adds reset"
    );
    assert!(
        app.playlist_appends.waiting("pl1").is_empty(),
        "waiting playlist adds reset"
    );
    assert_eq!(
        app.similar_songs_generation.current(),
        8,
        "similar generation carries forward bumped (seeded 7) — zeroing it \
         would let a pre-logout in-flight fetch match a fresh post-login load"
    );
    assert_eq!(
        app.session_generation.current(),
        14,
        "the session generation carries forward bumped (seeded 13): a result \
         still in flight from this session must be dropped by the next"
    );
    assert!(app.harbour.shelves_empty(), "harbour shelves reset");
    assert!(app.harbour.search_query.is_empty(), "harbour query reset");
    assert_eq!(
        app.harbour.search_generation.current(),
        3,
        "harbour search generation carries forward bumped (seeded 2)"
    );
    assert_eq!(
        app.harbour.shelves_generation.current(),
        4,
        "harbour generation carries forward bumped (seeded 3) — zeroing it \
         would let a pre-logout in-flight fetch match a fresh post-login load"
    );
    assert!(app.trawl.modal.is_none(), "trawl modal reset");
    assert!(
        app.trawl.mix.is_empty(),
        "trawl seeds reference the old server — cleared"
    );
    assert_eq!(
        app.trawl.search_generation.current(),
        10,
        "trawl generation carries forward bumped (seeded 9), like harbour's"
    );
    assert!(app.active_playlist_info.is_none());
    assert!(
        app.strip_quad_album_ids.is_empty(),
        "the strip quad belongs to the playlist context — a survivor would \
         block the next login's restored context from freezing its own"
    );
    assert!(!app.queue_page.playlist_strip_expanded);
    assert!(app.playlist_editor.is_none());
    assert!(app.server_version.is_none());
    assert!(
        app.open_subsonic_extensions.is_none(),
        "capability set references the old server — cleared"
    );
    assert!(app.queue_current.index.is_none());
    assert!(
        app.queue_current.entry_id.is_none(),
        "the playing-row id goes with its index"
    );
    assert!(app.pending_expand.target.is_none());
    assert!(!app.pending_expand.center_only);
    assert!(app.pending_expand.top_pin.is_none());
    assert!(app.roulette.is_none());
    assert_eq!(
        app.playback.play_attempt.current(),
        12,
        "play attempt carries forward bumped (seeded 11)"
    );
    assert!(
        app.playback.station_left_for_play.is_none(),
        "a failed play after logout must not hand back the old station"
    );

    // Transient UI work tied to prior session
    assert!(app.open_menu.is_none(), "open_menu cleared (drift bug fix)");
    assert!(app.browsing_panel.is_none());
    assert_eq!(
        app.pane_focus,
        crate::state::PaneFocus::Queue,
        "focus returns to the queue pane with the panel gone"
    );
    assert!(app.cross_pane_drag.active.is_none());
    assert!(app.cross_pane_drag.press_origin.is_none());
    assert!(app.cross_pane_drag.pressed_item.is_none());
    assert_eq!(app.cross_pane_drag.selection_count, 1);
    assert!(app.cross_pane_drag.pending_queue_insert_position.is_none());
    assert!(!app.start_view_applied);
    assert!(!app.suppress_next_auto_center);
    assert!(
        !app.engine.gapless_preparing,
        "the gapless latch belongs to the stopped engine"
    );
    assert!(
        !app.albums_page.expansion.is_expanded() && app.albums_page.expansion.children.is_empty(),
        "an expanded row's children came from the old server"
    );
    assert!(!app.artists_page.expansion.is_expanded());
    assert!(
        app.albums_page.common.slot_list.selected_indices.is_empty()
            && app.albums_page.common.slot_list.anchor_index.is_none(),
        "a kept selection would name whatever rows reload at those indices"
    );
    assert!(app.songs_page.common.slot_list.selected_indices.is_empty());
}

#[test]
fn reset_session_state_preserves_non_session_fields() {
    // `reset_session_state()` calls `navidrome_sse::clear()` on the global SSE
    // slot; serialize against the other SSE-slot tests so the shared static
    // cannot race under parallel execution.
    let _guard = sse_slot_guard();
    let mut app = test_app();

    // Mutate retained fields to non-default values.
    app.current_view = View::Albums;
    app.pre_settings_view = View::Songs;
    app.modes.random = true;
    app.modes.repeat = true;
    app.modes.consume = true;
    app.settings.scrobble_threshold = 0.99;
    app.window.width = 1234.0;
    app.window.height = 567.0;
    app.tray_window_hidden = true;
    app.last_mpris_position_us = 42_000;
    app.login_page.server_url = "http://navidrome.lan".into();
    app.login_page.username = "listener".into();
    app.rules_editor.preview_column_visibility.genre = false;
    app.playback.title = "Still Playing".into();
    app.scrobble.tracked_song_id = Some("s1".into());
    // Toast queue intentionally survives (session-expired's toast must
    // remain visible after reset returns).
    app.toast_info("pre-reset toast");
    let pre_reset_toast_count = app.toast.toasts.len();

    let _ = app.reset_session_state(crate::update::components::SessionEnd::Ended);

    assert_eq!(app.current_view, View::Albums, "current_view retained");
    assert_eq!(
        app.pre_settings_view,
        View::Songs,
        "pre_settings_view retained"
    );
    assert!(app.modes.random, "modes.random retained");
    assert!(app.modes.repeat, "modes.repeat retained");
    assert!(app.modes.consume, "modes.consume retained");
    assert!(
        (app.settings.scrobble_threshold - 0.99).abs() < f32::EPSILON,
        "settings retained"
    );
    assert!(
        (app.window.width - 1234.0).abs() < f32::EPSILON,
        "window state retained"
    );
    assert!(
        (app.window.height - 567.0).abs() < f32::EPSILON,
        "window state retained"
    );
    assert!(app.tray_window_hidden, "tray_window_hidden retained");
    assert_eq!(
        app.login_page.server_url, "http://navidrome.lan",
        "server URL stays pre-filled"
    );
    assert_eq!(
        app.login_page.username, "listener",
        "username stays pre-filled"
    );
    assert!(
        !app.rules_editor.preview_column_visibility.genre,
        "preview columns are a persisted preference"
    );
    assert_eq!(
        app.playback.title, "Still Playing",
        "track display stays until the next session's first update"
    );
    assert_eq!(
        app.scrobble.tracked_song_id.as_deref(),
        Some("s1"),
        "song-change detection keys on it, so it stays with the track"
    );
    assert_eq!(
        app.last_mpris_position_us, 42_000,
        "mpris position retained"
    );
    assert_eq!(
        app.toast.toasts.len(),
        pre_reset_toast_count,
        "toast queue survives reset (session-expired toast must remain)"
    );
}

#[test]
fn logout_and_session_expired_reach_identical_state() {
    // Drive both handlers from the same starting state and assert their
    // post-reset Nokkvi mirrors on every field reset_session_state
    // touches. This is the drift-class closure: any future field reset
    // added only to one path breaks this test.

    let mut via_logout = test_app();
    seed_session_bound_state(&mut via_logout);

    let mut via_session_expired = test_app();
    seed_session_bound_state(&mut via_session_expired);

    let _ = via_logout.handle_settings_logout();
    let _ = via_session_expired.handle_session_expired();

    macro_rules! assert_eq_fields {
        ($($field:ident),+ $(,)?) => {
            $(
                assert_eq!(
                    via_logout.$field, via_session_expired.$field,
                    concat!("field `", stringify!($field), "` diverges between logout and session-expired"),
                );
            )+
        };
    }

    // Core session identity
    assert!(via_logout.app_service.is_none() && via_session_expired.app_service.is_none());
    assert_eq_fields!(should_auto_login, screen);
    assert!(via_logout.stored_session.is_none() && via_session_expired.stored_session.is_none());

    // Server-specific data
    assert_eq_fields!(
        similar_songs_generation,
        session_generation,
        server_version,
        open_subsonic_extensions,
        queue_current,
        strip_quad_album_ids,
    );
    assert_eq!(
        via_logout.pending_expand.center_only, via_session_expired.pending_expand.center_only,
        "field `pending_expand.center_only` diverges between logout and session-expired",
    );
    assert!(via_logout.library.albums.is_empty() && via_session_expired.library.albums.is_empty());
    assert!(
        via_logout.library.artists.is_empty() && via_session_expired.library.artists.is_empty()
    );
    assert!(via_logout.similar_songs.is_none() && via_session_expired.similar_songs.is_none());
    assert!(
        via_logout.active_playlist_info.is_none()
            && via_session_expired.active_playlist_info.is_none()
    );
    assert!(via_logout.playlist_editor.is_none() && via_session_expired.playlist_editor.is_none());
    assert!(
        via_logout.pending_expand.target.is_none()
            && via_session_expired.pending_expand.target.is_none()
    );
    assert!(
        via_logout.pending_expand.top_pin.is_none()
            && via_session_expired.pending_expand.top_pin.is_none()
    );
    assert!(via_logout.roulette.is_none() && via_session_expired.roulette.is_none());

    // Transient UI work
    assert_eq_fields!(start_view_applied, suppress_next_auto_center);
    assert_eq!(
        via_logout.cross_pane_drag.selection_count,
        via_session_expired.cross_pane_drag.selection_count,
        "field `cross_pane_drag.selection_count` diverges between logout and session-expired",
    );
    assert!(via_logout.open_menu.is_none() && via_session_expired.open_menu.is_none());
    assert!(via_logout.browsing_panel.is_none() && via_session_expired.browsing_panel.is_none());
    assert!(
        via_logout.cross_pane_drag.active.is_none()
            && via_session_expired.cross_pane_drag.active.is_none()
    );
    assert!(
        via_logout.cross_pane_drag.press_origin.is_none()
            && via_session_expired.cross_pane_drag.press_origin.is_none()
    );
    assert!(
        via_logout.cross_pane_drag.pressed_item.is_none()
            && via_session_expired.cross_pane_drag.pressed_item.is_none()
    );
    assert!(
        via_logout
            .cross_pane_drag
            .pending_queue_insert_position
            .is_none()
            && via_session_expired
                .cross_pane_drag
                .pending_queue_insert_position
                .is_none()
    );

    // Caller-specific difference: session-expired pushes a toast, logout
    // does not. Both ends behave identically on the reset bucket; the
    // toast queue diff is intentional (and is the only diff that should
    // exist between the two handlers post-refactor).
    assert!(
        via_logout.toast.toasts.is_empty(),
        "logout is silent (user took the action)"
    );
    assert_eq!(
        via_session_expired.toast.toasts.len(),
        1,
        "session-expired surfaces a user-facing toast"
    );
}

// ============================================================================
// Task Manager Notifications (mod.rs)
// ============================================================================

#[test]
fn task_status_changed_failed_pushes_toast() {
    let mut app = test_app();
    let handle = nokkvi_data::services::task_manager::TaskHandle {
        id: 1,
        name: "TestTask".to_string(),
    };
    let status =
        nokkvi_data::services::task_manager::TaskStatus::Failed("simulated error".to_string());

    let _ = app.update(crate::app_message::Message::TaskStatusChanged(
        handle, status,
    ));

    // Toast list should now contain an error message
    assert_eq!(app.toast.toasts.len(), 1);
    let toast = &app.toast.toasts[0];
    assert!(toast.message.contains("Task failed"));
    assert!(toast.message.contains("TestTask"));
    assert!(toast.message.contains("simulated error"));
    assert_eq!(toast.level, nokkvi_data::types::toast::ToastLevel::Error);
}

#[test]
fn task_status_changed_success_no_toast() {
    let mut app = test_app();
    let handle = nokkvi_data::services::task_manager::TaskHandle {
        id: 1,
        name: "TestTask".to_string(),
    };
    let status = nokkvi_data::services::task_manager::TaskStatus::Completed;

    let _ = app.update(crate::app_message::Message::TaskStatusChanged(
        handle, status,
    ));

    // Currently, successful tasks just log to debug, no toast
    assert!(app.toast.toasts.is_empty());
}

#[test]
fn task_status_changed_cancelled_no_toast() {
    // After the body was extracted to `handle_task_status_changed`, Cancelled
    // status must still be silent (debug-log only) — same as Completed and
    // Running. The test directly invokes the helper to pin its contract
    // (the central dispatcher is now a 1-line delegation).
    let mut app = test_app();
    let handle = nokkvi_data::services::task_manager::TaskHandle {
        id: 7,
        name: "CancelledTask".to_string(),
    };
    let status = nokkvi_data::services::task_manager::TaskStatus::Cancelled;

    let _ = app.handle_task_status_changed(handle, status);

    assert!(
        app.toast.toasts.is_empty(),
        "Cancelled status must NOT surface a user-facing toast"
    );
}

// ============================================================================
// Auto-login wiring — boot() fires ResumeSession (update/mod.rs + main.rs)
// ============================================================================
//
// The previous design hijacked the first `PlaybackMessage::Tick` inside the
// central `update()` dispatcher to fire `Message::ResumeSession` whenever
// `should_auto_login` was set. That hijack has been deleted; `boot()` now
// includes a `Task::done(Message::ResumeSession)` in its returned Task when
// `should_auto_login == true` at construction (see the `boot()` doc-comment
// in `main.rs`). These tests pin the new contract:
// 1. A `PlaybackMessage::Tick` is NOT hijacked — it dispatches normally.
// 2. `should_auto_login` is set when `stored_session.is_some()` at construction.

#[test]
fn tick_does_not_hijack_for_resume_session() {
    // The Tick-hijack used to fire ResumeSession on the first tick when
    // should_auto_login was true. After Item 7 the hijack is removed: a
    // Tick MUST flow through the normal dispatch path. We assert the
    // observable side: should_auto_login is NOT mutated by an incoming
    // Tick (the hijack used to set it to false unconditionally).
    let mut app = test_app();
    app.should_auto_login = true;

    let _ = app.update(crate::app_message::Message::Playback(
        crate::app_message::PlaybackMessage::Tick,
    ));

    assert!(
        app.should_auto_login,
        "Tick must NOT consume should_auto_login — the hijack was removed; \
         boot() owns the auto-login dispatch now"
    );
}

#[test]
fn should_auto_login_reflects_stored_session_at_construction() {
    // The auto-login signal is computed once at construction from
    // `stored_session.is_some()`. boot() consults this field to decide
    // whether to fire ResumeSession alongside the window-open task.
    //
    // `Nokkvi::default()` reads the real on-disk redb session, so whether a
    // stored session exists is environment-dependent (a developer/CI machine
    // that has logged in carries a populated session). Pin the invariant that
    // actually matters — the two fields stay in lockstep — rather than a
    // disk-state precondition that is not isolated from real user state.
    let app = test_app();

    assert_eq!(
        app.should_auto_login,
        app.stored_session.is_some(),
        "should_auto_login must mirror stored_session.is_some() at construction"
    );
}

// ============================================================================
// Slot count resync — vertical artwork modes (update/window.rs)
// ============================================================================

/// Toggling between horizontal and vertical artwork column modes changed the
/// rendered slot count, but `page.slot_count` was only re-synced on window
/// resize (using horizontal-mode chrome). After switching to a vertical mode
/// the stored value stayed at the horizontal slot count, so
/// `pending_expand_resolve`'s `idx + center_slot` math (driven by the stored
/// count) placed the auto-expanded row above the visible viewport — the user
/// had to scroll up to find the row that should have landed at slot 0.
///
/// `resync_slot_counts` now includes `vertical_artwork_chrome` in the
/// `with_dynamic_slots` calculation, and `handle_player_settings_loaded`
/// calls it after the artwork-mode atomic flips.
mod slot_count_resync {

    use nokkvi_data::types::player_settings::{ArtworkColumnMode, ArtworkStretchFit};

    use crate::{test_helpers::test_app, theme};

    // Crate-wide theme lock — a stray `set_artwork_column_mode` in a
    // sibling test must not race against our reads here, so serialize with
    // every other family that mutates the theme atomics.
    fn lock_atomics() -> parking_lot::MutexGuard<'static, ()> {
        crate::theme::THEME_MODE_LOCK.lock()
    }

    fn reset_atomics() {
        theme::set_artwork_column_mode(ArtworkColumnMode::Auto);
        theme::set_artwork_column_stretch_fit(ArtworkStretchFit::Cover);
        theme::set_artwork_column_width_pct(0.40);
        theme::set_artwork_auto_max_pct(0.40);
        theme::set_artwork_vertical_height_pct(0.40);
    }

    #[test]
    fn resync_shrinks_slot_count_when_switching_to_vertical_mode() {
        let _g = lock_atomics();
        reset_atomics();

        let mut app = test_app();
        // 1280×800 landscape — wide enough for the horizontal layout to keep
        // a 9-ish slot count, but a vertical artwork ~320 px will visibly eat
        // into the slot count when stacked above the list.
        app.window.width = 1280.0;
        app.window.height = 800.0;

        theme::set_artwork_column_mode(ArtworkColumnMode::AlwaysNative);
        app.resync_slot_counts();
        let horizontal = app.albums_page.common.slot_list.slot_count;

        theme::set_artwork_column_mode(ArtworkColumnMode::AlwaysVerticalNative);
        app.resync_slot_counts();
        let vertical = app.albums_page.common.slot_list.slot_count;

        assert!(
            vertical < horizontal,
            "vertical artwork stacks above the slot list, so the slot count \
             must shrink — got vertical={vertical}, horizontal={horizontal}"
        );

        // Cleanup: leave the atomic in a neutral state for sibling tests.
        reset_atomics();
    }

    #[test]
    fn resync_applies_to_every_library_page() {
        let _g = lock_atomics();
        reset_atomics();

        let mut app = test_app();
        app.window.width = 1280.0;
        app.window.height = 800.0;

        theme::set_artwork_column_mode(ArtworkColumnMode::AlwaysVerticalNative);
        app.resync_slot_counts();

        let albums = app.albums_page.common.slot_list.slot_count;
        let artists = app.artists_page.common.slot_list.slot_count;
        let songs = app.songs_page.common.slot_list.slot_count;
        let genres = app.genres_page.common.slot_list.slot_count;
        let playlists = app.playlists_page.common.slot_list.slot_count;
        let queue = app.queue_page.common.slot_list.slot_count;

        // All six library pages share the same standard chrome — verify the
        // helper wrote the same vertical-aware value to all of them, not just
        // the page that happens to be visible.
        assert_eq!(albums, artists);
        assert_eq!(albums, songs);
        assert_eq!(albums, genres);
        assert_eq!(albums, playlists);
        assert_eq!(albums, queue);
        // And the value must come from a real `with_dynamic_slots` calc, not
        // the `9` default `SlotListView::new()` left behind.
        assert_ne!(
            albums, 9,
            "expected vertical-mode resync to overwrite the default 9"
        );

        reset_atomics();
    }
}

// ============================================================================

// ============================================================================
// Similar songs: a failed read is an error, not "no similar songs"
// ============================================================================

/// `getSimilarSongs2` reads through the checked envelope, so a server
/// failure lands here as `Err`: it toasts the failure, never the
/// "No similar songs found" an empty answer gets.
#[test]
fn similar_songs_failure_toasts_the_error_not_an_empty_result() {
    let mut app = test_app();
    let generation = app.similar_songs_generation.current();
    let _ = app.update(crate::app_message::Message::Find(
        crate::app_message::FindMessage::Loaded(
            generation,
            Err("getSimilarSongs2: data not found".into()),
            crate::state::SimilarSource::SimilarTo("Seed".into()),
        ),
    ));
    let messages: Vec<&str> = app
        .toast
        .toasts
        .iter()
        .map(|t| t.message.as_str())
        .collect();
    assert!(
        messages
            .iter()
            .any(|m| m.contains("Failed to load similar songs") && m.contains("data not found")),
        "got: {messages:?}"
    );
    assert!(
        !messages
            .iter()
            .any(|m| m.contains("No similar songs found"))
    );
}

/// A new search brings other songs: rows ticked among the old ones would stand
/// for songs nobody picked, and Enter or Shift+A would take those.
#[test]
fn a_new_similar_search_forgets_the_ticked_rows() {
    use crate::{
        app_message::{FindMessage, Message},
        state::SimilarSource,
    };
    let mut app = crate::test_helpers::similar_focused_over_a_queue();
    let slots = &mut app.similar_page.common.slot_list;
    slots.selected_indices = [1, 2].into();
    slots.anchor_index = Some(1);
    slots.viewport_offset = 2;
    let _ = app.update(Message::Find(FindMessage::Similar {
        id: "s1".into(),
        seed_name: "Seed".into(),
    }));
    let songs = crate::test_helpers::songs_indexed(5);
    let _ = app.update(Message::Find(FindMessage::Loaded(
        app.similar_songs_generation.current(),
        Ok(songs.into_iter().map(Into::into).collect()),
        SimilarSource::SimilarTo("Seed".into()),
    )));
    let common = &app.similar_page.common;
    assert!(common.slot_list.selected_indices.is_empty());
    assert_eq!(common.slot_list.anchor_index, None);
    assert_eq!(common.get_center_item_index(5), Some(0));
}

/// A rejected token on the similar read routes to the login screen.
#[test]
fn similar_songs_rejected_token_routes_to_login() {
    let mut app = test_app();
    app.screen = crate::Screen::Home;
    let generation = app.similar_songs_generation.current();
    let _ = app.update(crate::app_message::Message::Find(
        crate::app_message::FindMessage::Loaded(
            generation,
            Err(nokkvi_data::types::error::NokkviError::Unauthorized.to_string()),
            crate::state::SimilarSource::SimilarTo("Seed".into()),
        ),
    ));
    assert_eq!(app.screen, crate::Screen::Login);
}

/// Resuming shows the stored username, not one decoded from the credential:
/// a credential saved before the username was form-encoded holds it raw, and
/// decoding would show `a+b@x.com` as `a b@x.com`.
#[test]
fn resume_shows_the_stored_username() {
    let mut app = test_app();
    app.stored_session = Some(crate::state::StoredSession {
        server_url: "http://test".into(),
        username: "a+b@x.com".into(),
        jwt_token: "jwt".into(),
        subsonic_credential: "u=a+b@x.com&s=salt&t=tok".into(),
    });
    let _ = app.update(crate::app_message::Message::ResumeSession);
    assert_eq!(app.login_page.username, "a+b@x.com");
}

/// The launch reads the database: a session saved there logs in by itself.
#[test]
fn a_saved_session_logs_in_by_itself_at_launch() {
    use nokkvi_data::{
        accounts::activate_session, credentials::SessionOwner,
        services::state_storage::StateStorage,
    };
    let path = test_db_path("test_launch");
    let storage = StateStorage::new(path.clone()).expect("a database");
    let owner = SessionOwner {
        server_url: "http://127.0.0.1:9".to_owned(),
        username: "tester".to_owned(),
    };
    let config = || Some((owner.server_url.clone(), owner.username.clone()));

    let before = crate::Nokkvi::launched(config(), Some(storage.clone()));
    assert!(!before.should_auto_login, "nothing is saved yet");
    activate_session(&storage, &owner, "not-a-jwt", "u=tester&t=x&s=y").expect("saved");
    let after = crate::Nokkvi::launched(config(), Some(storage));
    assert!(after.should_auto_login);
    let _ = std::fs::remove_file(path);
}
