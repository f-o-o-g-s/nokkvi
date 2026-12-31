//! Tests for saved accounts: switching, adding and removing
//! (`update/accounts.rs`). They assert the state a handler leaves behind;
//! the storage half is tested in `nokkvi_data::accounts`.

use nokkvi_data::{
    accounts::{SavedAccount, SavedSessionState},
    credentials::SessionOwner,
};

use super::sse_slot_guard;
use crate::{
    Screen,
    app_message::{AccountsMessage, LoginFailure, Message},
    test_helpers::*,
    update::components::SessionEnd,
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

/// An app with two saved accounts: `foogs` on the local server with a
/// session good for years, and `demo` whose session is gone.
fn app_with_accounts() -> crate::Nokkvi {
    let mut app = test_app();
    let _ = app.handle_accounts(AccountsMessage::Loaded(vec![
        account(LOCAL, "foogs", SavedSessionState::Until(i64::MAX)),
        account(DEMO, "demo", SavedSessionState::None),
    ]));
    app
}

/// The same app, logged in as `who` (no backend: the handlers under test
/// only read the screen and the active account).
fn logged_in_as(who: &SessionOwner) -> crate::Nokkvi {
    let mut app = app_with_accounts();
    app.screen = Screen::Home;
    app.accounts.active = Some(who.clone());
    app.login_page.server_url.clone_from(&who.server_url);
    app.login_page.username.clone_from(&who.username);
    app
}

#[test]
fn loaded_replaces_the_list_and_reads_the_clock() {
    let mut app = test_app();
    app.accounts.as_of = 0;

    let _ = app.handle_accounts(AccountsMessage::Loaded(vec![account(
        LOCAL,
        "foogs",
        SavedSessionState::None,
    )]));

    assert_eq!(app.accounts.list.len(), 1);
    assert!(app.accounts.as_of > 0, "the tags are judged against now");
}

/// From the login screen, an account with a saved session starts resuming:
/// the form names it and is busy, so nothing else can be submitted.
#[test]
fn switching_on_the_login_screen_starts_a_resume() {
    let mut app = app_with_accounts();
    app.login_page.server_url = DEMO.to_owned();
    app.login_page.username = "demo".to_owned();
    app.login_page.password = "half-typed".to_owned();

    let _ = app.handle_accounts(AccountsMessage::Switch(owner(LOCAL, "foogs")));

    assert_eq!(app.screen, Screen::Login);
    assert!(app.login_page.login_in_progress);
    assert_eq!(app.login_page.server_url, LOCAL);
    assert_eq!(app.login_page.username, "foogs");
    assert!(app.login_page.password.is_empty());
}

/// An account without a saved session lands on the form, filled in, for its
/// password. Nothing is in flight.
#[test]
fn switching_to_an_account_without_a_session_asks_for_its_password() {
    let mut app = app_with_accounts();
    app.login_page.password = "someone else's".to_owned();

    let _ = app.handle_accounts(AccountsMessage::Switch(owner(DEMO, "demo")));

    assert!(!app.login_page.login_in_progress);
    assert_eq!(app.login_page.server_url, DEMO);
    assert_eq!(app.login_page.username, "demo");
    assert!(app.login_page.password.is_empty());
    assert!(
        app.toast.toasts.is_empty(),
        "the row already said so on the login screen"
    );
}

/// A saved JWT past its own expiry is the same as no session: asking the
/// server would only be refused.
#[test]
fn an_expired_saved_session_asks_for_the_password_up_front() {
    let mut app = test_app();
    let _ = app.handle_accounts(AccountsMessage::Loaded(vec![account(
        LOCAL,
        "foogs",
        SavedSessionState::Until(1),
    )]));

    let _ = app.handle_accounts(AccountsMessage::Switch(owner(LOCAL, "foogs")));

    assert!(!app.login_page.login_in_progress);
    assert_eq!(app.login_page.username, "foogs");
}

/// The account is named the way storage keys it: URL normalized, username
/// case-insensitive.
#[test]
fn a_switch_finds_the_account_however_it_is_spelled() {
    let mut app = app_with_accounts();

    let _ = app.handle_accounts(AccountsMessage::Switch(owner(
        "HTTP://LocalHost:4533/",
        "Foogs",
    )));

    assert!(app.login_page.login_in_progress);
    assert_eq!(app.login_page.server_url, LOCAL, "as the list spells it");
}

/// Switching from a running session ends it (the screen, the active account)
/// and leaves the form busy with the resume of the account switched to.
#[test]
fn switching_from_a_session_tears_it_down_and_resumes_the_other() {
    let _guard = sse_slot_guard();
    let mut app = logged_in_as(&owner(DEMO, "demo"));
    let generation = app.session_generation.current();

    let _ = app.handle_accounts(AccountsMessage::Switch(owner(LOCAL, "foogs")));

    assert_eq!(app.screen, Screen::Login);
    assert_eq!(app.accounts.active, None);
    assert!(app.login_page.login_in_progress);
    assert_eq!(app.login_page.server_url, LOCAL);
    assert_eq!(app.login_page.username, "foogs");
    assert!(
        !app.session_generation.accepts(generation),
        "results from the session left behind are dropped"
    );
    assert_eq!(app.accounts.list.len(), 2, "the saved list stays");
}

/// From a session, an account that needs its password: the home screen gives
/// way to the form, and a toast says why.
#[test]
fn switching_from_a_session_to_an_account_without_one_says_why() {
    let _guard = sse_slot_guard();
    let mut app = logged_in_as(&owner(LOCAL, "foogs"));

    let _ = app.handle_accounts(AccountsMessage::Switch(owner(DEMO, "demo")));

    assert_eq!(app.screen, Screen::Login);
    assert!(!app.login_page.login_in_progress);
    assert_eq!(app.login_page.server_url, DEMO);
    assert_eq!(app.login_page.username, "demo");
    assert_eq!(app.toast.toasts.len(), 1);
    assert!(
        app.toast.toasts[0]
            .message
            .contains("demo@demo.navidrome.org")
    );
}

#[test]
fn switching_to_the_account_in_use_does_nothing() {
    let mut app = logged_in_as(&owner(LOCAL, "foogs"));

    let _ = app.handle_accounts(AccountsMessage::Switch(owner(LOCAL, "FOOGS")));

    assert_eq!(app.screen, Screen::Home);
    assert!(app.accounts.active.is_some());
    assert!(!app.login_page.login_in_progress);
}

/// One login, resume or switch at a time.
#[test]
fn a_switch_while_a_login_runs_is_ignored() {
    let mut app = app_with_accounts();
    app.login_page.server_url = DEMO.to_owned();
    app.login_page.username = "demo".to_owned();
    app.login_page.login_in_progress = true;

    let _ = app.handle_accounts(AccountsMessage::Switch(owner(LOCAL, "foogs")));

    assert_eq!(app.login_page.server_url, DEMO, "the form is not touched");
    assert_eq!(app.login_page.username, "demo");
}

#[test]
fn switching_to_an_account_that_is_not_saved_warns() {
    let mut app = app_with_accounts();

    let _ = app.handle_accounts(AccountsMessage::Switch(owner(LOCAL, "nobody")));

    assert!(!app.login_page.login_in_progress);
    assert_eq!(app.toast.toasts.len(), 1);
}

/// The resume a switch chains behind its teardown only starts from the login
/// screen: a stray one must not start a second session under a running one.
#[test]
fn a_resume_under_a_running_session_is_ignored() {
    let mut app = logged_in_as(&owner(LOCAL, "foogs"));

    let _ = app.handle_accounts(AccountsMessage::ResumeSaved(owner(DEMO, "demo")));

    assert_eq!(app.screen, Screen::Home);
    assert!(!app.login_page.login_in_progress);
    assert_eq!(app.login_page.server_url, LOCAL);
}

#[test]
fn the_chained_resume_marks_the_form_busy_for_its_account() {
    let mut app = app_with_accounts();

    let _ = app.handle_accounts(AccountsMessage::ResumeSaved(owner(LOCAL, "foogs")));

    assert!(app.login_page.login_in_progress);
    assert_eq!(app.login_page.username, "foogs");
}

/// Add account from a session: the session ends (parked by the teardown) and
/// the form is empty, with nothing in flight.
#[test]
fn add_account_leaves_the_session_for_an_empty_form() {
    let _guard = sse_slot_guard();
    let mut app = logged_in_as(&owner(LOCAL, "foogs"));

    let _ = app.handle_accounts(AccountsMessage::AddAccount);

    assert_eq!(app.screen, Screen::Login);
    assert_eq!(app.accounts.active, None);
    assert!(app.login_page.server_url.is_empty());
    assert!(app.login_page.username.is_empty());
    assert!(app.login_page.password.is_empty());
    assert!(!app.login_page.login_in_progress);
}

#[test]
fn add_account_on_the_login_screen_empties_the_form() {
    let mut app = app_with_accounts();
    app.login_page.username = "foogs".to_owned();
    app.login_page.password = "typed".to_owned();

    let _ = app.handle_accounts(AccountsMessage::AddAccount);

    assert!(app.login_page.server_url.is_empty());
    assert!(app.login_page.username.is_empty());
    assert!(app.login_page.password.is_empty());
}

/// The account in use is never removed from under its session.
#[test]
fn removing_the_account_in_use_is_refused() {
    let mut app = logged_in_as(&owner(LOCAL, "foogs"));

    let _ = app.handle_accounts(AccountsMessage::Remove(owner(LOCAL, "foogs")));

    assert_eq!(app.accounts.list.len(), 2);
    assert_eq!(app.toast.toasts.len(), 1);
    assert_eq!(app.screen, Screen::Home);
}

/// nokkvi's own play record goes with the account it is of, and with no other.
#[test]
fn removing_an_account_deletes_its_play_record() {
    use nokkvi_data::{
        services::{play_record_store::PlayRecordStore, queue::slots::QueueOwner},
        types::play_record::{Heard, PlayRow, RecordWrite},
    };

    let mut session = crate::test_session::Session::start();
    let storage = session.shell.storage().session_view();
    let record = |who: &SessionOwner| {
        let key = QueueOwner::new(&who.server_url, &who.username);
        PlayRecordStore::new(storage.session_view(), &key)
    };
    let (listener, demo) = (owner(LOCAL, "listener"), owner(DEMO, "demo"));
    let put = RecordWrite::Put(PlayRow {
        started_ms: 1,
        what: Heard::Radio {
            station: "Station".to_owned(),
        },
        seconds: 9,
        left_at: 0,
        ended: None,
    });
    for who in [&listener, &demo] {
        record(who).apply(std::slice::from_ref(&put)).unwrap();
    }
    session.app.cached_storage = Some(storage.session_view());
    let _ = session
        .app
        .handle_accounts(AccountsMessage::Loaded(vec![account(
            DEMO,
            "demo",
            SavedSessionState::None,
        )]));

    let sent = session.run(|app| app.handle_accounts(AccountsMessage::Remove(demo.clone())));

    assert!(
        matches!(sent[..], [Message::Accounts(AccountsMessage::Loaded(_))]),
        "{sent:?}"
    );
    assert_eq!(record(&demo).rows().unwrap().len(), 0);
    assert_eq!(record(&listener).rows().unwrap().len(), 1);
}

#[test]
fn a_failed_account_write_is_toasted() {
    let mut app = app_with_accounts();

    let _ = app.handle_accounts(AccountsMessage::Failed("disk full".to_owned()));

    assert_eq!(app.toast.toasts.len(), 1);
    assert!(app.toast.toasts[0].message.contains("disk full"));
}

/// Logout and session expiry clear which account is in use and keep the
/// saved list: it is not one server's.
#[test]
fn a_session_teardown_keeps_the_saved_accounts() {
    for end in [SessionEnd::Ended, SessionEnd::Parked] {
        let _guard = sse_slot_guard();
        let mut app = logged_in_as(&owner(LOCAL, "foogs"));

        let _ = app.reset_session_state(end);

        assert_eq!(app.accounts.active, None);
        assert_eq!(app.accounts.list.len(), 2);
    }
}

/// The account in use never reads "password needed", whatever its stored
/// JWT says: the session is running.
#[test]
fn the_account_in_use_never_needs_its_password() {
    let mut app = test_app();
    let _ = app.handle_accounts(AccountsMessage::Loaded(vec![account(
        LOCAL,
        "foogs",
        SavedSessionState::Until(1),
    )]));
    let foogs = app.accounts.list[0].clone();
    assert!(app.accounts.needs_password(&foogs));

    app.accounts.active = Some(owner(LOCAL, "foogs"));

    assert!(app.accounts.is_active(&foogs));
    assert!(!app.accounts.needs_password(&foogs));
}

/// A switch whose account had no session left by the time the resume read
/// storage: the form takes the password, no longer busy.
#[test]
fn a_resume_that_finds_no_session_frees_the_form() {
    let mut app = app_with_accounts();
    let _ = app.handle_accounts(AccountsMessage::Switch(owner(LOCAL, "foogs")));
    assert!(app.login_page.login_in_progress);

    let _ = app.update(Message::LoginResult(Box::new(Err(
        LoginFailure::PasswordNeeded,
    ))));

    assert!(!app.login_page.login_in_progress);
    assert_eq!(app.login_page.username, "foogs", "still filled in");
    assert_eq!(app.screen, Screen::Login);
}

/// A switch whose saved session the server refused: the same form, and the
/// account the user came from is untouched in the list.
#[test]
fn a_refused_switch_lands_on_the_form_for_that_account() {
    let _guard = sse_slot_guard();
    let mut app = logged_in_as(&owner(DEMO, "demo"));
    let _ = app.handle_accounts(AccountsMessage::Switch(owner(LOCAL, "foogs")));

    let _ = app.update(Message::LoginResult(Box::new(Err(
        LoginFailure::SessionEnded,
    ))));

    assert_eq!(app.screen, Screen::Login);
    assert!(!app.login_page.login_in_progress);
    assert_eq!(app.login_page.server_url, LOCAL);
    assert_eq!(app.login_page.username, "foogs");
    assert_eq!(app.accounts.list.len(), 2);
}

/// What every surface draws: the account in use is tagged current, one
/// without a usable session "password needed", a ready one nothing.
#[test]
fn rows_tag_each_account_once() {
    use crate::state::{CURRENT_ACCOUNT_TAG, PASSWORD_NEEDED_TAG};

    let mut app = test_app();
    let _ = app.handle_accounts(AccountsMessage::Loaded(vec![
        account(LOCAL, "foogs", SavedSessionState::Until(i64::MAX)),
        account(DEMO, "demo", SavedSessionState::None),
        account(LOCAL, "guest", SavedSessionState::Until(i64::MAX)),
    ]));
    app.accounts.active = Some(owner(LOCAL, "guest"));

    let tags: Vec<_> = app.accounts.rows().map(|row| row.tag()).collect();

    assert_eq!(
        tags,
        vec![None, Some(PASSWORD_NEEDED_TAG), Some(CURRENT_ACCOUNT_TAG)]
    );
}

/// Whatever starts the next session waits for the teardown of the one
/// before. A logout, Add account… or a switch to an account that needs its
/// password leaves the login form free at once, while the old session is
/// still stopping its engine and has not parked or retired its storage: a
/// login beside that would run two sessions at once.
#[tokio::test]
async fn the_next_session_waits_for_the_teardown_of_the_one_before() {
    use futures::FutureExt as _;

    let _guard = sse_slot_guard();
    let (mut app, db_path) = super::library::test_app_with_shell().await;
    app.screen = Screen::Home;
    assert!(
        app.accounts.teardown_finished().now_or_never().is_some(),
        "nothing to wait for before any session ended"
    );

    let teardown = app.reset_session_state(SessionEnd::Ended);

    assert_eq!(app.screen, Screen::Login, "the form is up and free");
    assert!(!app.login_page.login_in_progress);
    assert!(
        app.accounts.teardown_finished().now_or_never().is_none(),
        "a login started now holds until the old session is down"
    );

    // The teardown's future ends (here: dropped with its task).
    drop(teardown);

    assert!(app.accounts.teardown_finished().now_or_never().is_some());
    let _ = std::fs::remove_file(db_path);
}

/// The tokens of the account left behind are parked, not cleared: a switch
/// back asks for no password.
#[test]
fn a_switch_keeps_the_session_it_leaves() {
    use nokkvi_data::accounts::{activate_session, saved_session};
    let _guard = sse_slot_guard();
    let mut session = crate::test_session::Session::start();
    let here = owner(&session.server.base_url, "tester");
    let there = owner("http://127.0.0.1:9", "other");
    let storage = session.shell.storage().session_view();
    activate_session(&storage, &here, "not-a-jwt", "u=tester&t=x&s=y").expect("saved");
    session.send(Message::Accounts(AccountsMessage::Loaded(vec![
        account(&here.server_url, "tester", SavedSessionState::Unknown),
        account(&there.server_url, "other", SavedSessionState::None),
    ])));
    session.app.accounts.active = Some(here.clone());

    session.send(Message::Accounts(AccountsMessage::Switch(there)));

    assert_eq!(session.app.screen, Screen::Login, "precondition: it left");
    let kept = saved_session(&storage, &here).expect("the database reads");
    assert!(kept.is_some(), "tester's session is gone");
}

/// What a sign-in or a resume asks the server, in order, and how it ends:
/// a server of the test's own, a database that holds `saved` for "ann".
mod signing_in {
    use nokkvi_data::{
        accounts::{activate_session, saved_session},
        backend::app_service::AppService,
        services::{
            api::test_server::{ScriptedServer, extensions, subsonic_failed, subsonic_ok},
            state_storage::StateStorage,
        },
    };

    use super::owner;
    use crate::{
        app_message::{LoginFailure, Message},
        state::StoredSession,
        test_session::Session,
        views::LoginMessage,
    };

    /// How the server takes the session a launch resumes.
    #[derive(Clone, Copy, PartialEq, Eq, Debug)]
    enum Takes {
        Both,
        /// The JWT died with a password change.
        NoToken,
        /// The `/rest` credential did.
        NoCredential,
    }

    async fn server_that(takes: Takes) -> ScriptedServer {
        ScriptedServer::start(move |request| match request.path.as_str() {
            "/auth/login" => (
                200,
                r#"{"id":"u1","token":"new-jwt","subsonicSalt":"salt","subsonicToken":"tok"}"#
                    .to_owned(),
            ),
            path if path.starts_with("/api/") && takes == Takes::NoToken => (401, "{}".to_owned()),
            "/rest/ping" if takes == Takes::NoCredential => {
                (200, subsonic_failed(40, "Wrong username or password"))
            }
            path if path.starts_with("/rest/") => (200, subsonic_ok("")),
            _ => (200, "{}".to_owned()),
        })
        .await
    }

    /// The requests of the steps a session is checked with, in order.
    fn steps(server: &ScriptedServer) -> Vec<String> {
        let requests = server.requests().into_iter().map(|request| request.path);
        requests
            .filter(|path| {
                [
                    "/auth/login",
                    "/api/keepalive/keepalive",
                    "/rest/ping",
                    "/rest/getPlayQueueByIndex",
                ]
                .contains(&path.as_str())
            })
            .collect()
    }

    /// A sign-in or a resume starts a backend of its own, on the config.toml
    /// every test shares.
    fn session_to_sign_in() -> Session {
        crate::test_helpers::ConfigFile::hold();
        Session::start()
    }

    /// Resume ann's saved session: the server, how it ended, and whether the
    /// session is still saved.
    fn resumed(takes: Takes) -> (Vec<String>, usize, Result<(), LoginFailure>, bool) {
        let mut session = session_to_sign_in();
        let server = session.ask(async |_| server_that(takes).await);
        let storage: StateStorage = session.shell.storage().session_view();
        let ann = owner(&server.base_url, "ann");
        let credential = "u=ann&t=x&s=y";
        activate_session(&storage, &ann, "old-jwt", credential).expect("saved");
        session.app.cached_storage = Some(storage.session_view());
        session.app.stored_session = Some(StoredSession {
            server_url: server.base_url.clone(),
            username: "ann".into(),
            jwt_token: "old-jwt".into(),
            subsonic_credential: credential.into(),
        });

        let ended = ended(session.send(Message::ResumeSession));

        let kept = saved_session(&storage, &ann)
            .expect("the database reads")
            .is_some();
        let rest = server.requests().into_iter();
        let rest = rest.filter(|request| request.path.starts_with("/rest/"));
        (steps(&server), rest.count(), ended, kept)
    }

    fn ended(sent: Vec<Message>) -> Result<(), LoginFailure> {
        let result = sent.into_iter().find_map(|message| match message {
            Message::LoginResult(result) => Some(result.map(|_| ())),
            _ => None,
        });
        result.expect("the login ends")
    }

    /// A good session is checked by its token first and by its credential
    /// second, both before anything else asks the server.
    #[test]
    fn a_resume_checks_the_token_and_then_the_credential() {
        let (steps, _, ended, kept) = resumed(Takes::Both);
        assert!(ended.is_ok(), "{ended:?}");
        assert_eq!(steps[..2], ["/api/keepalive/keepalive", "/rest/ping"]);
        assert!(kept);
    }

    /// After a password change every `/rest` request is a failed sign-in and
    /// a few of them lock the account out (#14). The dead token shows it
    /// first, at no cost: not one `/rest` request goes out.
    #[test]
    fn a_resume_with_a_dead_token_sends_no_failed_sign_in() {
        let (steps, rest, ended, kept) = resumed(Takes::NoToken);
        assert!(
            matches!(ended, Err(LoginFailure::SessionEnded)),
            "{ended:?}"
        );
        assert_eq!(steps, ["/api/keepalive/keepalive"]);
        assert_eq!(rest, 0, "a failed sign-in each");
        assert!(!kept, "the dead session is not tried again");
    }

    /// A dead credential costs one failed sign-in, not a home screen of them.
    #[test]
    fn a_resume_with_a_dead_credential_stops_at_the_first_no() {
        let (_, rest, ended, kept) = resumed(Takes::NoCredential);
        assert!(
            matches!(ended, Err(LoginFailure::SessionEnded)),
            "{ended:?}"
        );
        assert_eq!(rest, 1);
        assert!(!kept);
    }

    /// A password sign-in: the password once, the credential it got checked,
    /// and the session saved for the next launch.
    #[test]
    fn a_password_sign_in_is_checked_and_saved() {
        let mut session = session_to_sign_in();
        let server = session.ask(async |_| server_that(Takes::Both).await);
        let storage = session.shell.storage().session_view();
        session.app.cached_storage = Some(storage.session_view());
        let form = &mut session.app.login_page;
        form.server_url.clone_from(&server.base_url);
        form.username = "ann".into();
        form.password = "secret".into();

        let ended = ended(session.send(Message::Login(LoginMessage::LoginPressed)));

        assert!(ended.is_ok(), "{ended:?}");
        assert_eq!(steps(&server)[..2], ["/auth/login", "/rest/ping"]);
        let asked = server.requests();
        assert_eq!(asked[0].json()["username"], "ann");
        assert_eq!(asked[0].json()["password"], "secret");
        let saved = saved_session(&storage, &owner(&server.base_url, "ann"))
            .expect("the database reads")
            .expect("saved for the next launch");
        assert_eq!(saved.jwt_token, "new-jwt");
        assert_eq!(saved.subsonic_credential, "u=ann&s=salt&t=tok");
    }

    /// Type `username`'s password into the form of the login screen, press
    /// Login, and take over the backend it signs in, as the root would.
    fn sign_in(session: &mut Session, server: &ScriptedServer, username: &str) -> AppService {
        let form = &mut session.app.login_page;
        form.login_in_progress = false;
        form.server_url.clone_from(&server.base_url);
        form.username = username.into();
        form.password = "secret".into();
        let sent = session.send(Message::Login(LoginMessage::LoginPressed));
        let signed_in = sent.into_iter().find_map(|message| match message {
            Message::LoginResult(result) => Some(result.map(|success| success.shell)),
            _ => None,
        });
        signed_in.expect("the login ends").expect("signed in")
    }

    /// A Navidrome that takes API keys, for ann. Its token names her, or
    /// nokkvi would register no key with it.
    async fn server_with_keys() -> ScriptedServer {
        const ANNS_TOKEN: &str = "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiJhbm4iLCJ1aWQiOiJ1MSJ9.sig";
        ScriptedServer::start(|request| match request.path.as_str() {
            "/auth/login" => {
                let session = serde_json::json!({
                    "id": "u1", "token": ANNS_TOKEN,
                    "subsonicSalt": "salt", "subsonicToken": "tok",
                });
                (200, session.to_string())
            }
            "/rest/getOpenSubsonicExtensions" => (200, extensions(&["apiKeyAuthentication"])),
            "/api/player" if request.method == "POST" => (200, r#"{"id":"p1"}"#.to_owned()),
            "/api/player" => (200, "[]".to_owned()),
            "/rest/tokenInfo" => (200, subsonic_ok(r#""tokenInfo":{"username":"ann"}"#)),
            path if path.starts_with("/rest/") => (200, subsonic_ok("")),
            _ => (200, "{}".to_owned()),
        })
        .await
    }

    /// The session is checked with the API key the sign-in just got. The
    /// password's own pair can be under the server's failed-login lockout (a
    /// dead session's last requests trip it), so a check with that one first
    /// would sit it out, or be one more failed sign-in.
    #[test]
    fn a_password_sign_in_is_checked_with_its_new_api_key() {
        let mut session = session_to_sign_in();
        let server = session.ask(async |_| server_with_keys().await);
        let storage = session.shell.storage().session_view();
        session.app.cached_storage = Some(storage.session_view());

        sign_in(&mut session, &server, "ann");

        let asked = server.requests();
        let at = |path: &str| asked.iter().position(|request| request.path == path);
        let checked = at("/rest/ping").expect("the session is checked");
        assert!(at("/rest/tokenInfo") < Some(checked), "after the key step");
        let pings = asked.iter().filter(|request| request.path == "/rest/ping");
        for ping in pings {
            assert!(ping.param("apiKey").is_some(), "with the key: {ping:?}");
            assert_eq!(ping.param("t"), None, "not with the pair: {ping:?}");
        }
        let saved = saved_session(&storage, &owner(&server.base_url, "ann"))
            .expect("the database reads")
            .expect("saved for the next launch");
        assert!(saved.subsonic_credential.starts_with("apiKey="));
    }

    /// The queue on disk is the last session's. A sign-in to another account
    /// must not show it, nor lose it: it is back with its own.
    #[test]
    fn each_account_signs_in_to_its_own_queue() {
        let mut session = session_to_sign_in();
        let server = session.ask(async |_| server_that(Takes::Both).await);
        session.app.cached_storage = Some(session.shell.storage().session_view());
        let queued = |session: &Session, shell: &AppService| -> Vec<String> {
            let rows = session.ask(async |_| shell.queue().rows().await);
            rows.into_iter().map(|row| row.id).collect()
        };

        let ann = sign_in(&mut session, &server, "ann");
        session.ask(async |_| {
            let _ = ann.queue().set_queue(songs(["s0", "s1"]), Some(0)).await;
            // Her session ends, which writes what it left unsaved.
            let budget = std::time::Duration::from_secs(5);
            ann.task_manager().shutdown_all(budget).await;
        });

        let bob = sign_in(&mut session, &server, "bob");
        assert_eq!(queued(&session, &bob), [""; 0], "ann's songs are not his");
        let ann = sign_in(&mut session, &server, "ann");
        assert_eq!(queued(&session, &ann), ["s0", "s1"]);
    }

    fn songs(ids: [&str; 2]) -> Vec<nokkvi_data::types::song::Song> {
        let song = |id| {
            serde_json::from_value(serde_json::json!({
                "id": id, "title": id, "artist": "A", "album": "B", "albumId": "a", "duration": 1,
            }))
            .expect("a song")
        };
        ids.map(song).into()
    }
}
