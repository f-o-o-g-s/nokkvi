//! Tests for the saved-account list on the login screen (`views/login.rs`):
//! a row press switches, the remove button asks first, and nothing answers
//! while a login, resume or switch is in flight. `handle_login` hands the
//! page's actions to `handle_accounts` (`update/accounts.rs`), whose own
//! behavior is tested in `tests/accounts.rs`.

use iced::{
    event::Event,
    keyboard::{self, key},
};
use nokkvi_data::{
    accounts::{SavedAccount, SavedSessionState},
    credentials::SessionOwner,
};

use crate::{
    app_message::AccountsMessage,
    state::PASSWORD_NEEDED_TAG,
    test_helpers::*,
    views::{LoginAction, LoginMessage, LoginPage},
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

/// The login screen with two saved accounts: `foogs` on the local server
/// with a session good for years, and `demo` whose session is gone.
fn app_with_accounts() -> crate::Nokkvi {
    let mut app = test_app();
    let _ = app.handle_accounts(AccountsMessage::Loaded(vec![
        account(LOCAL, "foogs", SavedSessionState::Until(i64::MAX)),
        account(DEMO, "demo", SavedSessionState::None),
    ]));
    app
}

fn escape() -> LoginMessage {
    LoginMessage::Event(Event::Keyboard(keyboard::Event::KeyPressed {
        key: keyboard::Key::Named(key::Named::Escape),
        modified_key: keyboard::Key::Named(key::Named::Escape),
        physical_key: key::Physical::Code(key::Code::Escape),
        location: keyboard::Location::Standard,
        modifiers: keyboard::Modifiers::default(),
        text: None,
        repeat: false,
    }))
}

/// Through root, the press is the core's switch: an account that needs its
/// password fills the form in, a ready one starts resuming.
#[test]
fn a_row_press_switches_to_that_account() {
    let mut app = app_with_accounts();
    app.login_page.password = "typed for someone else".to_owned();

    let _ = app.handle_login(LoginMessage::AccountPressed(owner(DEMO, "demo")));

    assert_eq!(app.login_page.server_url, DEMO);
    assert_eq!(app.login_page.username, "demo");
    assert!(app.login_page.password.is_empty());
    assert!(
        !app.login_page.login_in_progress,
        "it waits for the password"
    );

    let _ = app.handle_login(LoginMessage::AccountPressed(owner(LOCAL, "foogs")));

    assert_eq!(app.login_page.server_url, LOCAL);
    assert_eq!(app.login_page.username, "foogs");
    assert!(
        app.login_page.login_in_progress,
        "the saved session resumes"
    );
}

#[test]
fn the_remove_button_asks_first_and_removes_nothing() {
    let mut app = app_with_accounts();

    let _ = app.handle_login(LoginMessage::RemoveAccountPressed(owner(DEMO, "demo")));

    assert_eq!(app.login_page.remove_confirm, Some(owner(DEMO, "demo")));
    assert_eq!(app.accounts.list.len(), 2);
    assert!(app.toast.toasts.is_empty(), "nothing reached the store");
}

/// The confirm's Remove names the account the confirm was opened for, and
/// the confirm closes.
#[test]
fn the_confirms_remove_asks_for_that_account_to_go() {
    let mut page = LoginPage::default();
    let _ = page.update(LoginMessage::RemoveAccountPressed(owner(DEMO, "demo")));

    let (_task, action) = page.update(LoginMessage::RemoveConfirmed);

    match action {
        LoginAction::RemoveAccount(who) => assert_eq!(who, owner(DEMO, "demo")),
        other => panic!("expected a removal, got {other:?}"),
    }
    assert_eq!(page.remove_confirm, None);
}

/// Through root the removal reaches the core, which answers (a test build
/// has no database open, so it says it couldn't write).
#[test]
fn the_confirms_remove_reaches_the_store() {
    let mut app = app_with_accounts();
    let _ = app.handle_login(LoginMessage::RemoveAccountPressed(owner(DEMO, "demo")));

    let _ = app.handle_login(LoginMessage::RemoveConfirmed);

    assert_eq!(app.login_page.remove_confirm, None);
    assert_eq!(app.toast.toasts.len(), 1, "the core took the removal");
}

/// A Remove with no confirm open (a stale click) does nothing.
#[test]
fn a_remove_without_a_confirm_does_nothing() {
    let mut page = LoginPage::default();

    let (_task, action) = page.update(LoginMessage::RemoveConfirmed);

    assert!(matches!(action, LoginAction::None));
}

#[test]
fn cancel_and_escape_close_the_confirm() {
    for close in [LoginMessage::RemoveCancelled, escape()] {
        let mut app = app_with_accounts();
        let _ = app.handle_login(LoginMessage::RemoveAccountPressed(owner(DEMO, "demo")));

        let _ = app.handle_login(close);

        assert_eq!(app.login_page.remove_confirm, None);
        assert_eq!(app.accounts.list.len(), 2);
        assert!(app.toast.toasts.is_empty());
    }
}

/// While a login, resume or switch runs, the list is inert: a row press,
/// a remove button and the confirm's Remove all do nothing.
#[test]
fn presses_while_a_login_runs_do_nothing() {
    let mut app = app_with_accounts();
    app.login_page.server_url = LOCAL.to_owned();
    app.login_page.username = "foogs".to_owned();
    app.login_page.login_in_progress = true;

    let (_task, action) = app
        .login_page
        .update(LoginMessage::AccountPressed(owner(DEMO, "demo")));
    assert!(matches!(action, LoginAction::None));

    let _ = app.handle_login(LoginMessage::AccountPressed(owner(DEMO, "demo")));
    assert_eq!(app.login_page.username, "foogs", "the form is not touched");

    let _ = app.handle_login(LoginMessage::RemoveAccountPressed(owner(DEMO, "demo")));
    assert_eq!(app.login_page.remove_confirm, None);

    app.login_page.remove_confirm = Some(owner(DEMO, "demo"));
    let (_task, action) = app.login_page.update(LoginMessage::RemoveConfirmed);
    assert!(matches!(action, LoginAction::None));
    assert!(app.toast.toasts.is_empty());
}

/// A fresh session, a form filled in for an account and an empty form for a
/// new one each close the confirm.
#[test]
fn a_new_form_closes_the_confirm() {
    let clears: [fn(&mut LoginPage); 3] = [
        LoginPage::reset_for_session,
        |page| page.prefill_for_account(LOCAL, "foogs"),
        LoginPage::clear_for_new_account,
    ];
    for clear in clears {
        let mut page = LoginPage::default();
        let _ = page.update(LoginMessage::RemoveAccountPressed(owner(DEMO, "demo")));
        assert!(page.remove_confirm.is_some());

        clear(&mut page);

        assert_eq!(page.remove_confirm, None);
    }
}

/// A row press for another account goes through the switch's prefill, so
/// the confirm left open closes.
#[test]
fn switching_closes_the_confirm() {
    let mut app = app_with_accounts();
    let _ = app.handle_login(LoginMessage::RemoveAccountPressed(owner(DEMO, "demo")));

    let _ = app.handle_login(LoginMessage::AccountPressed(owner(LOCAL, "foogs")));

    assert_eq!(app.login_page.remove_confirm, None);
}

/// Starting a login moves on from the list: the confirm closes.
#[test]
fn starting_a_login_closes_the_confirm() {
    let mut app = app_with_accounts();
    let _ = app.handle_login(LoginMessage::RemoveAccountPressed(owner(DEMO, "demo")));
    app.login_page.server_url = LOCAL.to_owned();
    app.login_page.username = "guest".to_owned();
    app.login_page.password = "hunter2".to_owned();

    let (_task, action) = app.login_page.update(LoginMessage::LoginPressed);

    assert!(matches!(action, LoginAction::AttemptLogin { .. }));
    assert_eq!(app.login_page.remove_confirm, None);
}

/// The confirm closes when the account it names leaves the list (removed
/// from elsewhere: the account switcher, the CLI), and stays otherwise.
#[test]
fn the_confirm_follows_the_list() {
    let mut app = app_with_accounts();
    let _ = app.handle_login(LoginMessage::RemoveAccountPressed(owner(DEMO, "demo")));

    let _ = app.handle_accounts(AccountsMessage::Loaded(vec![
        account(LOCAL, "foogs", SavedSessionState::Until(i64::MAX)),
        account(DEMO, "Demo", SavedSessionState::None),
    ]));
    assert_eq!(
        app.login_page.remove_confirm,
        Some(owner(DEMO, "demo")),
        "still saved, however it is spelled"
    );

    let _ = app.handle_accounts(AccountsMessage::Loaded(vec![account(
        LOCAL,
        "foogs",
        SavedSessionState::Until(i64::MAX),
    )]));
    assert_eq!(app.login_page.remove_confirm, None);
}

/// The screen gets every saved account in list order, tagged the way every
/// surface tags it; on the login screen none is the current one.
#[test]
fn the_screen_gets_every_saved_account_with_its_tag() {
    let app = app_with_accounts();

    let data = app.login_view_data();
    let rows: Vec<_> = data
        .accounts
        .iter()
        .map(|row| (row.account.username.as_str(), row.tag()))
        .collect();

    assert_eq!(
        rows,
        vec![("foogs", None), ("demo", Some(PASSWORD_NEEDED_TAG))]
    );
}

/// The tags are judged against the clock read when the login screen comes
/// up, not the one read at launch.
#[test]
fn the_login_screen_reads_the_clock_when_it_comes_up() {
    let mut app = app_with_accounts();
    app.accounts.as_of = 0;

    let _ = app.handle_login(LoginMessage::FocusFirstField);

    assert!(app.accounts.as_of > 0);
}

/// The login screen as drawn: a saved account's row signs in as that account,
/// the button at its end removes that one, and Login logs in.
#[tokio::test]
async fn a_click_on_a_saved_account_is_for_that_account() {
    let renderer = software_renderer().await;
    let mut app = test_app();
    let ann = account("http://one.example", "ann", SavedSessionState::Unknown);
    let bob = account("http://two.example", "bob", SavedSessionState::Unknown);
    app.accounts.list = vec![ann, bob];
    let mut hand = Hand::new(
        &renderer,
        app.login_page.view(app.login_view_data()),
        (1400.0, 800.0),
    );

    for (name, server) in [("ann", "http://one.example"), ("bob", "http://two.example")] {
        let who = owner(server, name);
        // The row, the button in it, and the row again to its end.
        let sent = hand.across(Some(name));
        let expected = [
            LoginMessage::AccountPressed(who.clone()),
            LoginMessage::RemoveAccountPressed(who.clone()),
            LoginMessage::AccountPressed(who),
        ];
        assert_eq!(format!("{sent:?}"), format!("{expected:?}"));
    }
    assert_eq!(format!("{:?}", hand.click_on("Login")), "[LoginPressed]");
}
