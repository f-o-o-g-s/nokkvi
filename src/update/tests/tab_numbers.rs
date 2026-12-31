//! Number Keys Follow Tab Order: `1` to `7` by the tab's place, as raw key
//! presses through the whole dispatcher.

use iced::{
    event::Status,
    keyboard::{Key, Modifiers, key::Named},
};
use nokkvi_data::types::hotkey_config::{HotkeyAction, KeyCode, KeyCombo};

use crate::{
    Nokkvi, Screen, View,
    app_message::{Message, NavigationMessage},
    test_helpers::*,
    views::settings::SettingsTab,
    widgets::nav_bar::NavView,
};

/// The dragged order: Radios, Albums, Queue, Artists, Songs, Genres, Playlists.
const DRAGGED: [View; 7] = [
    View::Radios,
    View::Albums,
    View::Queue,
    View::Artists,
    View::Songs,
    View::Genres,
    View::Playlists,
];

/// On Home with the tabs in [`DRAGGED`] order, on a view no number opens.
fn app(follow: bool) -> Nokkvi {
    let mut app = test_app();
    app.screen = Screen::Home;
    app.current_view = View::Harbour;
    app.settings.nav_tab_order = ["radio", "albums", "queue"].map(str::to_string).to_vec();
    app.settings.number_keys_follow_tab_order = follow;
    app
}

fn press_with(app: &mut Nokkvi, c: &str, modifiers: Modifiers, status: Status) {
    let _ = app.handle_raw_key_event(Key::Character(c.into()), None, modifiers, status);
}

fn press(app: &mut Nokkvi, c: &str) {
    press_with(app, c, Modifiers::default(), Status::Ignored);
}

/// [`app`] with Queue on Shift+A, so `1` is bound to nothing.
fn app_with_one_free() -> Nokkvi {
    let mut app = app(true);
    let shift_a = KeyCombo {
        shift: true,
        ..bare('a')
    };
    app.hotkey_config
        .set_binding(HotkeyAction::SwitchToQueue, shift_a);
    app
}

fn bare(c: char) -> KeyCombo {
    KeyCombo::key(KeyCode::Char(c))
}

/// The numbers the tabs ship on: `8` is Harbour's.
const BOUND: [&str; 8] = ["1", "2", "3", "4", "5", "6", "7", "9"];

#[test]
fn off_by_default_and_each_number_keeps_its_view() {
    assert!(!test_app().settings.number_keys_follow_tab_order);
    for (key, view) in BOUND.into_iter().zip(NavView::ALL) {
        let mut app = app(false);
        press(&mut app, key);
        assert_eq!(app.current_view, View::from(view));
    }
}

#[test]
fn on_each_number_opens_the_tab_in_that_place() {
    for (n, view) in DRAGGED.into_iter().enumerate() {
        let mut app = app(true);
        press(&mut app, &(n + 1).to_string());
        assert_eq!(app.current_view, view, "{}", n + 1);
    }
}

#[test]
fn a_drag_and_a_reset_move_the_numbers_at_once() {
    let mut app = app(true);
    let _ = app.update(Message::Navigation(NavigationMessage::MoveNavItem {
        item: crate::widgets::nav_bar::NavFocus::Tab(NavView::Genres),
        to: 0,
    }));
    press(&mut app, "1");
    assert_eq!(app.current_view, View::Genres);

    app.handle_reset_nav_tab_order();
    press(&mut app, "1");
    assert_eq!(app.current_view, View::Queue);
}

#[test]
fn a_tab_on_a_custom_key_keeps_its_view_and_frees_its_number_for_the_place() {
    let mut app = app(true);
    let shift_a = KeyCombo {
        shift: true,
        ..bare('a')
    };
    app.hotkey_config
        .set_binding(HotkeyAction::SwitchToQueue, shift_a);

    press_with(&mut app, "A", Modifiers::SHIFT, Status::Ignored);
    assert_eq!(app.current_view, View::Queue);
    press(&mut app, "1");
    assert_eq!(app.current_view, View::Radios);
}

/// Radios, Queue and Stats hidden: the bars show Albums, Artists, Songs,
/// Genres, Playlists, History, and `1` to `6` open those.
fn app_hiding_three() -> Nokkvi {
    let mut app = app(true);
    app.settings.nav_hidden_items = ["radio", "queue", "stats"].map(str::to_string).to_vec();
    app
}

#[test]
fn with_tabs_hidden_the_numbers_open_the_tabs_that_show() {
    let shown = [
        View::Albums,
        View::Artists,
        View::Songs,
        View::Genres,
        View::Playlists,
        View::History,
    ];
    for (n, view) in shown.into_iter().enumerate() {
        let mut app = app_hiding_three();
        press(&mut app, &(n + 1).to_string());
        assert_eq!(app.current_view, view, "{}", n + 1);
    }
}

/// A number past the last tab on screen is a number with no tab: it keeps the view it is bound to, which a hidden tab's view still is.
#[test]
fn a_number_past_the_last_shown_tab_keeps_its_view() {
    let mut app = app_hiding_three();
    press(&mut app, "7");
    assert_eq!(app.current_view, View::Radios, "7 is bound to Radios");

    // Unbound, it does nothing, as another free key does.
    let mut app = app_hiding_three();
    let shift_a = KeyCombo {
        shift: true,
        ..bare('a')
    };
    app.hotkey_config
        .set_binding(HotkeyAction::SwitchToRadios, shift_a);
    press(&mut app, "7");
    assert_eq!(app.current_view, View::Harbour);
}

#[test]
fn hiding_and_showing_a_tab_moves_the_numbers_at_once() {
    use crate::widgets::nav_bar::NavItem;

    let mut app = app(true);
    app.set_nav_item_hidden(NavItem::Tab(NavView::Radios), true);
    press(&mut app, "1");
    assert_eq!(app.current_view, View::Albums);

    app.set_nav_item_hidden(NavItem::Tab(NavView::Radios), false);
    press(&mut app, "1");
    assert_eq!(app.current_view, View::Radios);
}

#[test]
fn with_every_tab_hidden_each_number_keeps_its_view() {
    for (key, view) in BOUND.into_iter().zip(NavView::ALL) {
        let mut app = app(true);
        app.settings.nav_hidden_items = NavView::ALL.map(|v| v.key().to_string()).to_vec();
        press(&mut app, key);
        assert_eq!(app.current_view, View::from(view));
    }
}

/// With the setting off the numbers were never about places: hidden tabs
/// change nothing.
#[test]
fn off_hidden_tabs_leave_the_numbers_alone() {
    for (key, view) in BOUND.into_iter().zip(NavView::ALL) {
        let mut app = app(false);
        app.settings.nav_hidden_items = ["radio", "queue"].map(str::to_string).to_vec();
        press(&mut app, key);
        assert_eq!(app.current_view, View::from(view));
    }
}

#[test]
fn a_number_given_to_another_action_keeps_it() {
    let mut app = app(true);
    app.hotkey_config
        .set_binding(HotkeyAction::SwitchToArtists, bare('8'));
    app.hotkey_config
        .set_binding(HotkeyAction::SwitchToHarbour, bare('3'));
    app.current_view = View::Albums;

    press(&mut app, "3");
    assert_eq!(app.current_view, View::Harbour);
    press(&mut app, "8");
    assert_eq!(app.current_view, View::Artists);
}

#[test]
fn a_chord_on_a_number_is_not_the_number() {
    for modifiers in [
        Modifiers::SHIFT,
        Modifiers::CTRL,
        Modifiers::ALT,
        Modifiers::LOGO,
    ] {
        let mut app = app_with_one_free();
        press_with(&mut app, "1", modifiers, Status::Ignored);
        assert_eq!(app.current_view, View::Harbour, "{modifiers:?}");
    }
}

#[test]
fn a_number_typed_into_a_text_field_stays_there() {
    let mut app = app_with_one_free();
    press_with(&mut app, "1", Modifiers::default(), Status::Captured);
    assert_eq!(app.current_view, View::Harbour);
}

#[test]
fn a_modal_holds_the_numbers() {
    let mut app = app_with_one_free();
    app.eq_modal.open = true;
    press(&mut app, "1");
    assert_eq!(app.current_view, View::Harbour);
}

#[test]
fn theater_leaves_then_opens_the_place() {
    let mut app = app(true);
    let _ = app.handle_raw_key_event(
        Key::Named(Named::F11),
        None,
        Modifiers::default(),
        Status::Ignored,
    );
    assert!(app.theater.active);
    // Unbound: with no action of its own, theater would swallow the key.
    let shift_a = KeyCombo {
        shift: true,
        ..bare('a')
    };
    app.hotkey_config
        .set_binding(HotkeyAction::SwitchToQueue, shift_a);
    press(&mut app, "1");
    assert!(!app.theater.active);
    assert_eq!(app.current_view, View::Radios);
}

#[test]
fn loaded_settings_bring_the_toggle() {
    let _guard = crate::theme::THEME_MODE_LOCK.lock();
    let mut app = app(false);
    let _ = app.handle_player_settings_loaded(crate::app_message::LivePlayerSettings {
        nav_tab_order: app.settings.nav_tab_order.clone(),
        number_keys_follow_tab_order: true,
        ..Default::default()
    });
    press(&mut app, "1");
    assert_eq!(app.current_view, View::Radios);
}

/// Settings draws cached rows, so a drag with the Hotkeys tab on screen has
/// to rebuild the notes that name the tabs.
#[test]
fn a_drag_refreshes_the_hotkey_notes_on_screen() {
    let mut app = app(true);
    app.current_view = View::Settings;
    app.settings_page.active_category = SettingsTab::Hotkeys;
    app.settings_page.config_dirty = true;
    app.refresh_settings_entries_if_dirty();
    let note = |app: &Nokkvi| {
        app.settings_page
            .cached_entries
            .iter()
            .find_map(|entry| match entry {
                crate::views::settings::items::SettingsEntry::Item(item)
                    if item.key == "hotkey.switch_to_queue" =>
                {
                    item.subtitle.clone()
                }
                _ => None,
            })
            .expect("the Queue row")
    };
    assert!(note(&app).contains("1 opens Radios"), "{}", note(&app));

    let _ = app.update(Message::Navigation(NavigationMessage::MoveNavItem {
        item: crate::widgets::nav_bar::NavFocus::Tab(NavView::Genres),
        to: 0,
    }));
    assert!(note(&app).contains("1 opens Genres"), "{}", note(&app));
}

#[test]
fn two_tabs_on_one_number_open_the_place() {
    let mut app = app(true);
    app.hotkey_config
        .set_binding(HotkeyAction::SwitchToGenres, bare('1'));
    press(&mut app, "1");
    assert_eq!(app.current_view, View::Radios);
}
