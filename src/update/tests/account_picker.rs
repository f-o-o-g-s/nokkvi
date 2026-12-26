//! Tests for the account switcher (`update/account_picker.rs`): the
//! hamburger's "Switch Account…" opens a picker over the saved accounts.
//! They assert the state a handler leaves behind; what a switch, an add and
//! a removal then do is `update/tests/accounts.rs`'s.

use nokkvi_data::{
    accounts::{SavedAccount, SavedSessionState},
    credentials::SessionOwner,
    types::hotkey_config::HotkeyAction,
};

use super::sse_slot_guard;
use crate::{
    Nokkvi, Screen,
    app_message::{AccountsMessage, Message, OpenMenu, SlotListMessage},
    state::REMOVE_ACCOUNT_NOTE,
    test_helpers::*,
    update::{components::SessionEnd, modals::ActiveModal},
    widgets::{
        PlayerBarMessage,
        account_picker::{AccountEntry, AccountPickerMessage},
        text_input_dialog::{TextInputDialogAction, TextInputDialogMessage},
    },
};

const LOCAL: &str = "http://localhost:4533";
const DEMO: &str = "https://demo.navidrome.org";

fn owner(server_url: &str, username: &str) -> SessionOwner {
    SessionOwner {
        server_url: server_url.to_owned(),
        username: username.to_owned(),
    }
}

fn account(server_url: &str, username: &str, session: SavedSessionState) -> SavedAccount {
    SavedAccount {
        server_url: server_url.to_owned(),
        username: username.to_owned(),
        session,
    }
}

fn entry(server_url: &str, username: &str) -> AccountEntry {
    AccountEntry::Account(owner(server_url, username))
}

/// Three saved accounts, as storage lists them.
fn saved() -> Vec<SavedAccount> {
    vec![
        account(DEMO, "demo", SavedSessionState::None),
        account(LOCAL, "foogs", SavedSessionState::Until(i64::MAX)),
        account(LOCAL, "alice", SavedSessionState::Until(i64::MAX)),
    ]
}

/// On the home screen as `foogs`, the second of the three.
fn app() -> Nokkvi {
    let mut app = test_app();
    let _ = app.handle_accounts(AccountsMessage::Loaded(saved()));
    app.screen = Screen::Home;
    app.accounts.active = Some(owner(LOCAL, "foogs"));
    app.login_page.server_url = LOCAL.to_owned();
    app.login_page.username = "foogs".to_owned();
    app
}

fn send(app: &mut Nokkvi, msg: AccountPickerMessage) {
    let _ = app.handle_account_picker(msg);
}

fn rows(app: &Nokkvi) -> Vec<AccountEntry> {
    app.accounts
        .picker
        .as_ref()
        .expect("the switcher is open")
        .list
        .filtered
        .clone()
}

fn centered(app: &Nokkvi) -> Option<AccountEntry> {
    app.accounts
        .picker
        .as_ref()
        .and_then(|picker| picker.list.centered().cloned())
}

fn index_of(app: &Nokkvi, row: &AccountEntry) -> usize {
    rows(app)
        .iter()
        .position(|r| r == row)
        .expect("the row is listed")
}

// ----------------------------------------------------------------------------
// Opening
// ----------------------------------------------------------------------------

#[test]
fn opening_lists_the_accounts_in_order_then_add_and_centres_the_current_one() {
    let mut app = app();

    send(&mut app, AccountPickerMessage::Open);

    assert_eq!(
        rows(&app),
        [
            entry(DEMO, "demo"),
            entry(LOCAL, "foogs"),
            entry(LOCAL, "alice"),
            AccountEntry::AddAccount,
        ]
    );
    assert_eq!(centered(&app), Some(entry(LOCAL, "foogs")));
    assert_eq!(app.top_modal(), Some(ActiveModal::AccountPicker));
}

/// The hamburger's entry closes the menu it was picked from and reads the
/// clock the "password needed" tags are judged against (a view is pure).
#[test]
fn opening_closes_the_open_menu_and_reads_the_clock() {
    let mut app = app();
    app.open_menu = Some(OpenMenu::Hamburger);
    app.accounts.as_of = 0;

    send(&mut app, AccountPickerMessage::Open);

    assert!(app.accounts.picker.is_some());
    assert_eq!(app.open_menu, None);
    assert!(app.accounts.as_of > 0);
}

#[test]
fn the_switcher_never_opens_on_the_login_screen() {
    let mut app = app();
    app.screen = Screen::Login;

    send(&mut app, AccountPickerMessage::Open);

    assert!(app.accounts.picker.is_none());
}

/// Every bar's hamburger reaches the same open: the top and side nav bars
/// through the root message, the player bar's (the None layout) in place.
#[test]
fn the_hamburger_entry_opens_the_switcher_from_every_bar() {
    let mut app = app();
    let _ = app.update(Message::AccountPicker(AccountPickerMessage::Open));
    assert!(app.accounts.picker.is_some(), "top / side nav bar");

    let mut app = self::app();
    let _ = app.handle_player_bar(PlayerBarMessage::SwitchAccount);
    assert!(app.accounts.picker.is_some(), "player bar");
}

/// Like About from the same menu: the switcher opens over Theater Mode,
/// which stays.
#[test]
fn opening_in_theater_keeps_theater() {
    let mut app = app();
    app.theater.active = true;

    let _ = app.handle_player_bar(PlayerBarMessage::SwitchAccount);

    assert!(app.accounts.picker.is_some());
    assert!(app.theater.active);
}

// ----------------------------------------------------------------------------
// Search
// ----------------------------------------------------------------------------

#[test]
fn search_matches_username_and_host_and_keeps_the_add_row() {
    let mut app = app();
    send(&mut app, AccountPickerMessage::Open);

    send(&mut app, AccountPickerMessage::SearchChanged("ALI".into()));
    assert_eq!(
        rows(&app),
        [entry(LOCAL, "alice"), AccountEntry::AddAccount],
        "by username, any case"
    );

    send(
        &mut app,
        AccountPickerMessage::SearchChanged("localhost".into()),
    );
    assert_eq!(
        rows(&app),
        [
            entry(LOCAL, "foogs"),
            entry(LOCAL, "alice"),
            AccountEntry::AddAccount
        ],
        "by host"
    );
    assert_eq!(
        centered(&app),
        Some(entry(LOCAL, "alice")),
        "the centered row still matches, so it stays centered"
    );

    send(
        &mut app,
        AccountPickerMessage::SearchChanged("nobody".into()),
    );
    assert_eq!(rows(&app), [AccountEntry::AddAccount]);
}

/// The host is matched as shown, without its scheme.
#[test]
fn search_does_not_match_the_scheme() {
    let mut app = app();
    send(&mut app, AccountPickerMessage::Open);

    send(
        &mut app,
        AccountPickerMessage::SearchChanged("https".into()),
    );

    assert_eq!(rows(&app), [AccountEntry::AddAccount]);
}

// ----------------------------------------------------------------------------
// Choosing
// ----------------------------------------------------------------------------

/// A click on another account closes the switcher and switches to it.
#[test]
fn choosing_another_account_closes_the_switcher_and_switches() {
    let _guard = sse_slot_guard();
    let mut app = app();
    send(&mut app, AccountPickerMessage::Open);
    let alice = index_of(&app, &entry(LOCAL, "alice"));

    send(&mut app, AccountPickerMessage::ClickItem(alice));

    assert!(app.accounts.picker.is_none());
    assert_eq!(app.screen, Screen::Login, "the session in use is parked");
    assert!(app.login_page.login_in_progress, "alice's session resumes");
    assert_eq!(app.login_page.username, "alice");
}

/// Enter on the account in use (where the switcher opens) only closes it.
#[test]
fn enter_on_the_current_account_only_closes() {
    let mut app = app();
    send(&mut app, AccountPickerMessage::Open);

    let _ = app.handle_slot_list_message(SlotListMessage::ActivateCenter);

    assert!(app.accounts.picker.is_none());
    assert_eq!(app.screen, Screen::Home);
    assert_eq!(app.accounts.active, Some(owner(LOCAL, "foogs")));
    assert!(!app.login_page.login_in_progress);
}

/// The list keys and the bare arrows step the switcher, not the view behind.
#[test]
fn the_keys_step_the_switcher() {
    let mut app = app();
    send(&mut app, AccountPickerMessage::Open);

    let _ = app.handle_slot_list_message(SlotListMessage::NavigateDown);
    assert_eq!(centered(&app), Some(entry(LOCAL, "alice")));
    let _ = app.handle_slot_list_message(SlotListMessage::NavigateUp);
    assert_eq!(centered(&app), Some(entry(LOCAL, "foogs")));

    for action in [
        HotkeyAction::SlotListUp,
        HotkeyAction::SlotListDown,
        HotkeyAction::Activate,
        HotkeyAction::EditUp,
        HotkeyAction::EditDown,
    ] {
        assert!(
            ActiveModal::AccountPicker.takes_action(action),
            "{action:?}"
        );
    }
    assert!(!ActiveModal::AccountPicker.takes_action(HotkeyAction::TogglePlay));
}

#[test]
fn the_add_row_closes_and_adds_an_account() {
    let _guard = sse_slot_guard();
    let mut app = app();
    send(&mut app, AccountPickerMessage::Open);
    let add = index_of(&app, &AccountEntry::AddAccount);

    send(&mut app, AccountPickerMessage::ClickItem(add));

    assert!(app.accounts.picker.is_none());
    assert_eq!(app.screen, Screen::Login);
    assert!(app.login_page.username.is_empty(), "an empty form");
    assert!(!app.login_page.login_in_progress);
}

// ----------------------------------------------------------------------------
// Removing
// ----------------------------------------------------------------------------

/// The X asks first, over the switcher, with the shared note; nothing is
/// removed until the confirm, and Cancel leaves the switcher as it was.
#[test]
fn the_remove_control_asks_first_and_removes_nothing() {
    let mut app = app();
    send(&mut app, AccountPickerMessage::Open);

    send(
        &mut app,
        AccountPickerMessage::AskRemove(owner(DEMO, "demo")),
    );

    let dialog = &app.text_input_dialog;
    assert!(dialog.visible);
    assert!(dialog.confirmation_only);
    assert!(dialog.title.contains("demo@demo.navidrome.org"));
    assert_eq!(dialog.confirmation_message, REMOVE_ACCOUNT_NOTE);
    assert!(matches!(
        &dialog.action,
        Some(TextInputDialogAction::RemoveAccount(o)) if *o == owner(DEMO, "demo")
    ));
    assert_eq!(app.top_modal(), Some(ActiveModal::TextInputDialog));
    assert!(app.accounts.picker.is_some(), "the switcher stays under it");
    assert_eq!(app.accounts.list.len(), 3);
    assert!(app.toast.toasts.is_empty());

    let _ = app.handle_text_input_dialog(TextInputDialogMessage::Cancel);

    assert!(!app.text_input_dialog.visible);
    assert_eq!(app.top_modal(), Some(ActiveModal::AccountPicker));
    assert_eq!(rows(&app).len(), 4);
}

/// The confirm sends the removal (in a test build there is no database, so
/// the removal answers that it could not write).
#[test]
fn confirming_sends_the_removal() {
    let mut app = app();
    send(&mut app, AccountPickerMessage::Open);
    send(
        &mut app,
        AccountPickerMessage::AskRemove(owner(DEMO, "demo")),
    );

    let _ = app.handle_text_input_dialog(TextInputDialogMessage::Submit);

    assert!(!app.text_input_dialog.visible);
    assert!(app.accounts.picker.is_some());
    assert_eq!(app.toast.toasts.len(), 1);
    assert!(
        app.toast.toasts[0]
            .message
            .contains("Couldn't update the saved accounts"),
        "{}",
        app.toast.toasts[0].message
    );
}

/// The account in use has no X, and asking anyway opens nothing.
#[test]
fn the_account_in_use_is_never_offered_for_removal() {
    let mut app = app();
    send(&mut app, AccountPickerMessage::Open);

    send(
        &mut app,
        AccountPickerMessage::AskRemove(owner(LOCAL, "foogs")),
    );

    assert!(!app.text_input_dialog.visible);
}

/// The list reloads after a removal: the row goes, the switcher stays open
/// with its search and centered row.
#[test]
fn a_reload_without_an_account_drops_its_row() {
    let mut app = app();
    send(&mut app, AccountPickerMessage::Open);
    // `g`: foogs, and demo by its host (navidrome.org).
    send(&mut app, AccountPickerMessage::SearchChanged("g".into()));
    assert_eq!(
        rows(&app),
        [
            entry(DEMO, "demo"),
            entry(LOCAL, "foogs"),
            AccountEntry::AddAccount
        ]
    );

    let mut list = saved();
    list.remove(0);
    let _ = app.handle_accounts(AccountsMessage::Loaded(list));

    assert_eq!(
        rows(&app),
        [entry(LOCAL, "foogs"), AccountEntry::AddAccount]
    );
    assert_eq!(centered(&app), Some(entry(LOCAL, "foogs")));
    let picker = app.accounts.picker.as_ref().expect("still open");
    assert_eq!(picker.list.search_query, "g");
}

#[test]
fn a_reload_with_the_switcher_closed_leaves_it_closed() {
    let mut app = app();

    let _ = app.handle_accounts(AccountsMessage::Loaded(saved()));

    assert!(app.accounts.picker.is_none());
}

// ----------------------------------------------------------------------------
// Closing
// ----------------------------------------------------------------------------

#[test]
fn escape_closes_the_switcher() {
    let mut app = app();
    send(&mut app, AccountPickerMessage::Open);

    let _ = app.update(Message::RawKeyEvent(
        iced::keyboard::Key::Named(iced::keyboard::key::Named::Escape),
        None,
        iced::keyboard::Modifiers::empty(),
        iced::event::Status::Ignored,
        false,
        None,
    ));

    assert!(app.accounts.picker.is_none());
    assert_eq!(app.screen, Screen::Home);
}

#[test]
fn logout_discards_the_switcher() {
    for end in [SessionEnd::Ended, SessionEnd::Parked] {
        let _guard = sse_slot_guard();
        let mut app = app();
        send(&mut app, AccountPickerMessage::Open);

        let _ = app.reset_session_state(end);

        assert!(app.accounts.picker.is_none(), "{end:?}");
    }
}

/// The Switch Account key (Shift+U by default) opens the switcher the way
/// the hamburger entry does, and passes through Theater Mode like the other
/// modal keys.
#[test]
fn the_switch_account_key_opens_the_switcher() {
    use nokkvi_data::types::hotkey_config::{HotkeyAction, HotkeyConfig, KeyCode};

    use crate::update::theater::{TheaterKeyPolicy, theater_key_policy};

    assert_eq!(
        HotkeyConfig::default().lookup(&KeyCode::Char('u'), true, false, false),
        Some(HotkeyAction::SwitchAccount)
    );
    assert_eq!(
        theater_key_policy(HotkeyAction::SwitchAccount),
        TheaterKeyPolicy::Passthrough
    );

    let mut app = app();
    let _ = app.update(crate::hotkeys::action_to_message(
        HotkeyAction::SwitchAccount,
    ));

    assert!(app.accounts.picker.is_some());
}
