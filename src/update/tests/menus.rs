//! Tests for open-menu update handlers.

use crate::{View, test_helpers::*};

// ============================================================================
// Open-Menu Handler (menus.rs)
// ============================================================================

#[test]
fn set_open_menu_opens_when_none() {
    use crate::app_message::OpenMenu;

    let mut app = test_app();
    assert_eq!(app.open_menu, None);

    let _ = app.handle_set_open_menu(Some(OpenMenu::Hamburger));
    assert_eq!(app.open_menu, Some(OpenMenu::Hamburger));
}

#[test]
fn set_open_menu_replaces_existing_menu() {
    use crate::app_message::OpenMenu;

    let mut app = test_app();
    app.open_menu = Some(OpenMenu::Hamburger);

    let _ = app.handle_set_open_menu(Some(OpenMenu::PlayerModes));
    assert_eq!(app.open_menu, Some(OpenMenu::PlayerModes));
}

#[test]
fn set_open_menu_none_closes_any_open_menu() {
    use crate::app_message::OpenMenu;

    let mut app = test_app();
    app.open_menu = Some(OpenMenu::PlayerModes);

    let _ = app.handle_set_open_menu(None);
    assert_eq!(app.open_menu, None);
}

#[test]
fn set_open_menu_none_when_already_none_is_idempotent() {
    let mut app = test_app();
    assert_eq!(app.open_menu, None);

    let _ = app.handle_set_open_menu(None);
    assert_eq!(app.open_menu, None);
}

#[test]
fn switch_view_closes_open_menu() {
    use crate::app_message::OpenMenu;

    let mut app = test_app();
    app.open_menu = Some(OpenMenu::Hamburger);

    let _ = app.handle_switch_view(View::Albums);
    assert_eq!(
        app.open_menu, None,
        "navigating to a new view should close any open overlay menu"
    );
}

#[test]
fn window_resized_closes_open_menu() {
    use crate::app_message::OpenMenu;

    let mut app = test_app();
    app.open_menu = Some(OpenMenu::PlayerModes);

    let _ = app.handle_window_resized(1280.0, 720.0);
    assert_eq!(
        app.open_menu, None,
        "resizing the window invalidates anchored overlays — close them"
    );
}

/// A row of a toolbar's "more" menu that opens a menu of its own (the
/// columns, the server sync) opens it at the "more" button, and the "more"
/// menu's own close, sent right after the row's message, does not close it.
/// Any later close does, and an ordinary row closes the "more" menu.
#[test]
fn a_more_row_hands_its_menu_over() {
    use crate::app_message::OpenMenu;

    let mut app = test_app();
    let at = iced::Rectangle::new(iced::Point::new(500.0, 0.0), iced::Size::new(28.0, 37.0));
    let more = OpenMenu::ToolbarMore {
        view: View::Albums,
        trigger_bounds: at,
    };
    let columns = OpenMenu::CheckboxDropdown {
        view: View::Albums,
        trigger_bounds: at,
    };
    let _ = app.handle_set_open_menu(Some(more.clone()));
    let _ = app.handle_set_open_menu(Some(columns.clone()));
    let _ = app.handle_set_open_menu(None);
    assert_eq!(app.open_menu, Some(columns), "the row's menu stays open");
    let _ = app.handle_set_open_menu(None);
    assert_eq!(app.open_menu, None, "and closes like any menu");

    // A row that runs a command: its message, then the close.
    let _ = app.handle_set_open_menu(Some(more.clone()));
    let _ = app.handle_set_open_menu(None);
    assert_eq!(app.open_menu, None);

    // A menu opened elsewhere while "more" is up is no hand-over.
    let _ = app.handle_set_open_menu(Some(more));
    let _ = app.handle_set_open_menu(Some(OpenMenu::Hamburger));
    let _ = app.handle_set_open_menu(None);
    assert_eq!(app.open_menu, None);
}

/// A press on another menu's button closes the open menu and opens the other
/// in one batch: the close is done when it is handled, or it would land after
/// the open and shut that one too.
#[test]
fn a_pages_menu_closes_before_the_next_one_opens() {
    use crate::app_message::{Message, OpenMenu};
    let at = iced::Rectangle::new(iced::Point::ORIGIN, iced::Size::new(20.0, 20.0));
    for close in [
        Message::Queue(crate::views::QueueMessage::SetOpenMenu(None)),
        Message::PlayerBar(crate::widgets::PlayerBarMessage::SetOpenMenu(None)),
    ] {
        let mut app = crate::test_helpers::test_app();
        app.screen = crate::Screen::Home;
        app.open_menu = Some(OpenMenu::CheckboxDropdown {
            view: crate::View::Queue,
            trigger_bounds: at,
        });
        let said = format!("{close:?}");
        let _ = app.update(close);
        assert!(
            app.open_menu.is_none(),
            "{said}: still open, the close is yet to come"
        );
        let _ = app.update(Message::SetOpenMenu(Some(OpenMenu::Hamburger)));
        assert!(matches!(app.open_menu, Some(OpenMenu::Hamburger)));
    }
}
