//! Interface Scale (window zoom): the zoom keys, the setting's load, and the
//! window's logical size iced lays out at that scale.

use iced::keyboard::{Key, Modifiers};
use nokkvi_data::types::{
    hotkey_config::{HotkeyAction, HotkeyConfig, KeyCode},
    player_settings::{LivePlayerSettings, UI_SCALE_MAX, UI_SCALE_MIN, ZoomStep},
};

use crate::{
    app_message::{HotkeyMessage, Message},
    test_helpers::*,
};

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-4
}

#[test]
fn a_fresh_app_draws_at_the_designed_size() {
    let app = test_app();
    assert!(close(app.ui_scale(), 1.0), "got {}", app.ui_scale());
    assert!(close(app.scale_factor(iced::window::Id::unique()), 1.0));
}

#[test]
fn zoom_in_and_out_step_ten_percent() {
    let mut app = test_app();

    let _ = app.handle_zoom(ZoomStep::In);
    assert!(
        close(app.settings.ui_scale, 1.1),
        "got {}",
        app.settings.ui_scale
    );
    let _ = app.handle_zoom(ZoomStep::In);
    assert!(
        close(app.settings.ui_scale, 1.2),
        "got {}",
        app.settings.ui_scale
    );
    let _ = app.handle_zoom(ZoomStep::Out);
    let _ = app.handle_zoom(ZoomStep::Out);
    let _ = app.handle_zoom(ZoomStep::Out);
    assert!(
        close(app.settings.ui_scale, 0.9),
        "got {}",
        app.settings.ui_scale
    );
}

#[test]
fn reset_zoom_returns_to_one_hundred_percent() {
    let mut app = test_app();
    app.settings.ui_scale = 1.65;

    let _ = app.handle_zoom(ZoomStep::Reset);

    assert!(close(app.settings.ui_scale, 1.0));
}

#[test]
fn zoom_stops_at_both_ends() {
    let mut app = test_app();
    app.settings.ui_scale = UI_SCALE_MAX;
    let _ = app.handle_zoom(ZoomStep::In);
    assert!(close(app.settings.ui_scale, UI_SCALE_MAX));

    app.settings.ui_scale = UI_SCALE_MIN;
    let _ = app.handle_zoom(ZoomStep::Out);
    assert!(close(app.settings.ui_scale, UI_SCALE_MIN));
}

#[test]
fn zoom_toasts_the_new_percentage() {
    let mut app = test_app();

    let _ = app.handle_zoom(ZoomStep::In);

    let last = app.toast.toasts.back().expect("a zoom toast");
    assert_eq!(last.message, "Interface Scale: 110%");
}

/// iced lays the window out at its physical size over the combined scale, so
/// a zoom changes the logical size nokkvi sizes its rows and bars from. The
/// stored size follows in the same update, before iced's own `Resized`
/// arrives a frame later.
#[test]
fn zoom_rescales_the_stored_logical_window_size() {
    let mut app = test_app();
    app.window.width = 1100.0;
    app.window.height = 880.0;

    let _ = app.handle_zoom(ZoomStep::In);

    assert!(close(app.window.width, 1000.0), "got {}", app.window.width);
    assert!(close(app.window.height, 800.0), "got {}", app.window.height);

    let _ = app.handle_zoom(ZoomStep::Reset);

    assert!(close(app.window.width, 1100.0), "got {}", app.window.width);
    assert!(close(app.window.height, 880.0), "got {}", app.window.height);
}

#[test]
fn zoom_at_an_end_leaves_the_window_size_alone() {
    let mut app = test_app();
    app.settings.ui_scale = UI_SCALE_MAX;
    app.window.width = 700.0;
    app.window.height = 500.0;

    let _ = app.handle_zoom(ZoomStep::In);

    assert!(close(app.window.width, 700.0));
    assert!(close(app.window.height, 500.0));
}

/// The Settings slider and a hand edit of config.toml land through the
/// settings load: a changed factor rescales the stored window size there too.
#[test]
fn a_settings_load_with_a_new_scale_rescales_the_window() {
    // The load writes every theme atomic other tests read.
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = test_app();
    app.window.width = 1250.0;
    app.window.height = 1000.0;

    let _ = app.handle_player_settings_loaded(LivePlayerSettings {
        ui_scale: 1.25,
        ..LivePlayerSettings::default()
    });

    assert!(close(app.ui_scale(), 1.25));
    assert!(close(app.window.width, 1000.0), "got {}", app.window.width);
    assert!(close(app.window.height, 800.0), "got {}", app.window.height);
}

/// `LivePlayerSettings::default()` derives 0.0 for the factor; it reads as
/// 100%, never as the smallest scale.
#[test]
fn an_unset_scale_reads_as_one_hundred_percent() {
    // The load writes every theme atomic other tests read.
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = test_app();
    app.window.width = 1200.0;
    app.window.height = 800.0;

    let _ = app.handle_player_settings_loaded(LivePlayerSettings::default());

    assert!(close(app.ui_scale(), 1.0));
    assert!(close(app.window.width, 1200.0));
    assert!(close(app.window.height, 800.0));
}

/// The setting's row reads the live factor as a percent slider.
#[test]
fn the_settings_row_shows_the_live_factor() {
    let mut app = test_app();
    let _ = app.handle_zoom(ZoomStep::In);

    let data = app.build_settings_view_data();

    assert!((data.interface.ui_scale - 1.1).abs() < 1e-4);
}

fn resolve(key: &str, modifiers: Modifiers) -> Option<HotkeyAction> {
    crate::hotkeys::resolve_action(
        &Key::Character(key.into()),
        None,
        modifiers,
        &HotkeyConfig::default(),
    )
}

#[test]
fn the_default_zoom_keys_resolve() {
    let ctrl = Modifiers::CTRL;
    let ctrl_shift = Modifiers::CTRL | Modifiers::SHIFT;
    assert_eq!(resolve("=", ctrl), Some(HotkeyAction::ZoomIn));
    // The numpad's `+`, and a layout whose own key types `+` unshifted.
    assert_eq!(resolve("+", ctrl), Some(HotkeyAction::ZoomIn));
    // "Ctrl and +" on a US keyboard.
    assert_eq!(resolve("=", ctrl_shift), Some(HotkeyAction::ZoomInShifted));
    assert_eq!(resolve("-", ctrl), Some(HotkeyAction::ZoomOut));
    assert_eq!(resolve("0", ctrl), Some(HotkeyAction::ZoomReset));
    // The bare keys keep their ratings and view.
    assert_eq!(
        resolve("=", Modifiers::empty()),
        Some(HotkeyAction::IncreaseRating)
    );
    assert_eq!(
        resolve("-", Modifiers::empty()),
        Some(HotkeyAction::DecreaseRating)
    );
}

#[test]
fn the_zoom_actions_send_their_steps() {
    let step = |action| match crate::hotkeys::action_to_message(action) {
        Message::Hotkey(HotkeyMessage::Zoom(step)) => Some(step),
        _ => None,
    };
    assert_eq!(step(HotkeyAction::ZoomIn), Some(ZoomStep::In));
    assert_eq!(step(HotkeyAction::ZoomInShifted), Some(ZoomStep::In));
    assert_eq!(step(HotkeyAction::ZoomOut), Some(ZoomStep::Out));
    assert_eq!(step(HotkeyAction::ZoomReset), Some(ZoomStep::Reset));
}

/// The zoom keys draw the whole window bigger or smaller and touch nothing
/// on it, so they work over every modal and in Theater Mode.
#[test]
fn zoom_keys_pass_every_modal_and_theater() {
    use crate::update::{
        modals::ActiveModal,
        theater::{TheaterKeyPolicy, theater_key_policy},
    };
    for action in [
        HotkeyAction::ZoomIn,
        HotkeyAction::ZoomInShifted,
        HotkeyAction::ZoomOut,
        HotkeyAction::ZoomReset,
    ] {
        for modal in ActiveModal::STACK {
            assert!(modal.takes_action(action), "{modal:?} swallows {action:?}");
        }
        assert_eq!(
            theater_key_policy(action),
            TheaterKeyPolicy::Passthrough,
            "{action:?}"
        );
    }
}

#[test]
fn the_zoom_reserved_chord_is_not_rebindable() {
    assert!(HotkeyAction::RESERVED.contains(&HotkeyAction::ZoomInShifted));
    assert!(HotkeyAction::ALL.contains(&HotkeyAction::ZoomIn));
    assert_eq!(
        HotkeyAction::ZoomIn.default_binding().key,
        KeyCode::Char('=')
    );
}
