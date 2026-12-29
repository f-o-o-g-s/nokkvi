//! Tests for session-bound state cleanup on logout / session-expired.
//!
//! Complements the bucket-coverage tests in `general.rs` by pinning the
//! NF7 leaks that motivated `reset_session_state` to also clear the
//! per-process artwork cache and the SSE connection registration:
//!
//! - **Artwork leak**: server-A's artwork stayed in `Nokkvi.artwork` after
//!   logout and was served for server-B's IDs after re-login when album IDs
//!   happened to overlap.
//! - **SSE leak**: the static `SSE_CONNECTION_INFO` slot retained the old
//!   `auth_gateway` + `server_url` across logout, so the SSE event loop
//!   kept retrying with stale credentials and got 401 forever until the
//!   new login overwrote the slot.

use super::sse_slot_guard;
use crate::test_helpers::*;

#[test]
fn reset_session_state_clears_stranded_within_list_drag() {
    // A logout (hotkey/IPC) mid-drag must not leave the queue's drag state set,
    // or the floating ghost + edge auto-scroll would resume on the next session.
    use crate::widgets::drag_column::EdgeZone;
    let _guard = sse_slot_guard();
    let mut app = test_app();

    app.queue_page.drag_source = Some(vec![42]);
    app.queue_page.drag_edge = EdgeZone::Bottom;
    app.queue_page.drag_cursor = Some(iced::Point::new(1.0, 2.0));

    let _ = app.reset_session_state(crate::update::components::SessionEnd::Ended);

    assert!(app.queue_page.drag_source.is_none());
    assert_eq!(app.queue_page.drag_edge, EdgeZone::None);
    assert!(app.queue_page.drag_cursor.is_none());
}

/// Build a throwaway `SseConnectionInfo` for the slot-state regression tests.
/// `AuthGateway::new()` is pure (no I/O / keyring) so this is cheap.
fn test_sse_info() -> crate::services::navidrome_sse::SseConnectionInfo {
    crate::services::navidrome_sse::SseConnectionInfo {
        server_url: "http://example.test".into(),
        auth_gateway: nokkvi_data::backend::auth::AuthGateway::new()
            .expect("AuthGateway::new is pure and cannot fail in tests"),
    }
}

#[test]
fn navidrome_sse_clear_actually_empties_slot() {
    use crate::services::navidrome_sse;

    let _guard = sse_slot_guard();

    // `SSE_CONNECTION_INFO` is a process-global static; isolate this test by
    // registering then clearing within the same body so cross-test order
    // cannot pollute the assertion.
    navidrome_sse::register(test_sse_info());
    assert!(
        navidrome_sse::slot_is_set(),
        "register must populate the slot"
    );

    navidrome_sse::clear();
    assert!(
        !navidrome_sse::slot_is_set(),
        "clear must EMPTY the slot — otherwise the SSE loop keeps reconnecting \
         against the stale server after logout"
    );
}

/// Tests run as parallel threads of one process and the SSE connection slot
/// is a process global: a test whose handler logs out, expires the session
/// or logs in must not reach into the slot a slot test is reading back.
/// Only the test that owns the slot moves it.
#[test]
fn another_tests_logout_or_login_leaves_an_owned_sse_slot_alone() {
    use crate::services::navidrome_sse;

    let _guard = sse_slot_guard();
    navidrome_sse::register(test_sse_info());

    // What another test's `reset_session_state` does, on its own thread.
    std::thread::spawn(navidrome_sse::clear)
        .join()
        .expect("the other test's thread");
    let after_their_logout = navidrome_sse::slot_is_set();

    navidrome_sse::clear();
    // What another test's `handle_login_result` does.
    std::thread::spawn(|| navidrome_sse::register(test_sse_info()))
        .join()
        .expect("the other test's thread");
    let after_their_login = navidrome_sse::slot_is_set();
    navidrome_sse::clear();

    assert!(after_their_logout, "their logout emptied our slot");
    assert!(!after_their_login, "their login filled our slot");
}

#[test]
fn navidrome_sse_register_never_silently_drops_under_contention() {
    use std::{thread, time::Duration};

    use crate::services::navidrome_sse;

    // Own the slot, so no other test's logout can empty it between this
    // test's `register()` and its `slot_is_set()` assertion. Plain
    // `std::thread` (not tokio) keeps this a synchronous test: the register
    // runs on this thread, which owns the slot.
    let _guard = sse_slot_guard();

    // Start from a known-empty slot.
    navidrome_sse::clear();

    // Hold the connection-slot lock for ~30ms on a background thread.
    let (held, is_held) = std::sync::mpsc::channel();
    let hold = thread::spawn(move || {
        navidrome_sse::hold_slot_lock_blocking(&held, Duration::from_millis(30));
    });
    is_held.recv().expect("the background thread has the lock");

    // Under the old `try_lock` shape this register would silently no-op while
    // the lock was held. The blocking `parking_lot::Mutex` makes it wait and
    // complete.
    navidrome_sse::register(test_sse_info());

    hold.join().expect("hold thread should join");

    assert!(
        navidrome_sse::slot_is_set(),
        "register must populate the slot even under lock contention"
    );

    // Leave the global slot clean for any subsequent test.
    navidrome_sse::clear();
}

/// A scrobble submission in flight at logout never gets its result: the
/// task's answer is dropped with the session (`Message::SessionScoped`). The
/// latches that gate one submission per track must be released, or the same
/// track resumed after re-login would never scrobble. The track identity
/// itself stays (it follows the now-playing track).
#[test]
fn reset_session_state_releases_the_scrobble_latches() {
    use crate::state::RadioScrobbleAction;

    let _guard = sse_slot_guard();
    let mut app = test_app();
    app.scrobble.tracked_song_id = Some("s1".into());
    app.scrobble.submission_in_flight = true;
    // A radio track whose submit was dispatched (the latch is set).
    let _ = app.radio_scrobble.observe("Artist", "Title", 100);
    assert!(matches!(
        app.radio_scrobble.tick(101, true, 1),
        RadioScrobbleAction::Scrobble { .. }
    ));
    assert!(
        matches!(
            app.radio_scrobble.tick(102, true, 1),
            RadioScrobbleAction::None
        ),
        "latched while the submit is in flight"
    );

    let _ = app.reset_session_state(crate::update::components::SessionEnd::Ended);

    assert_eq!(app.scrobble.tracked_song_id.as_deref(), Some("s1"));
    assert!(
        !app.scrobble.submission_in_flight,
        "the queue scrobble latch is released at logout"
    );
    assert!(
        matches!(
            app.radio_scrobble.tick(103, true, 1),
            RadioScrobbleAction::Scrobble { .. }
        ),
        "the radio latch is released at logout"
    );
}

/// A saved queue that couldn't be read starts empty, and the home screen says
/// so: the backend is built before the login is known to stand, so it can only
/// leave word.
#[tokio::test]
async fn a_login_says_what_saved_state_could_not_be_read() {
    let _guard = sse_slot_guard();
    let (mut app, db_path) = super::library::test_app_with_shell().await;
    let shell = app.app_service.take().expect("the shell just built");

    let _ = app.handle_login_result(Ok(crate::app_message::LoginSuccess {
        shell,
        resolved_url: "http://localhost:1".to_owned(),
        username: "me".to_owned(),
        user_id: String::new(),
        unreadable: vec!["Couldn't read the saved queue".to_owned()],
        config_notice: None,
    }));

    assert!(
        app.toast
            .toasts
            .iter()
            .any(|t| t.message.contains("saved queue")
                && t.level == nokkvi_data::types::toast::ToastLevel::Error),
        "toasts: {:?}",
        app.toast.toasts
    );

    crate::services::navidrome_sse::clear();
    drop(app);
    let _ = std::fs::remove_file(&db_path);
}

/// Every session reads config.toml again and finds the same bad value, so an
/// account switch brought its toast back: a launch says it once, and says
/// another one.
#[tokio::test]
async fn an_account_switch_repeats_no_word_about_config_toml() {
    let _guard = sse_slot_guard();
    let (mut app, db_path) = super::library::test_app_with_shell().await;
    let mut toasts_of_a_login = |notice: &str| {
        let shell = app.app_service.take().expect("the shell just built");
        app.toast.toasts.clear();
        let _ = app.handle_login_result(Ok(crate::app_message::LoginSuccess {
            shell,
            resolved_url: "http://localhost:1".to_owned(),
            username: "me".to_owned(),
            user_id: String::new(),
            unreadable: Vec::new(),
            config_notice: Some(notice.to_owned()),
        }));
        app.toast
            .toasts
            .iter()
            .filter(|t| t.message == notice)
            .count()
    };
    let told = ["bad scope", "bad scope", "bad bars"].map(&mut toasts_of_a_login);
    assert_eq!(told, [1, 0, 1]);

    crate::services::navidrome_sse::clear();
    drop(app);
    let _ = std::fs::remove_file(&db_path);
}

/// A config.toml that doesn't parse: the first login says what a hot reload
/// of the same file says, the line and all, and leaves the file as it is.
#[tokio::test]
async fn a_launch_on_a_broken_config_toml_says_what_a_reload_says() {
    use crate::app_message::{Message, ToastMessage};

    let _guard = sse_slot_guard();
    crate::test_helpers::ConfigFile::hold();
    let path = nokkvi_data::utils::paths::get_config_path().expect("the test's dirs");
    let broken = "server_url = \"http://localhost:1\"\nlight_mode = tru\n# mine\n";
    std::fs::write(&path, broken).expect("seed");
    let (mut app, db_path) = super::library::test_app_with_shell().await;
    let shell = app.app_service.take().expect("the shell just built");
    let settings = shell.settings().settings_manager();
    let config_notice = settings.lock().await.take_load_notice();
    let refused = shell.settings().reload_from_toml().await;
    let reload = crate::update::config::settings_reload_message(Err(
        refused.expect_err("the file doesn't parse")
    ));
    let Message::Toast(ToastMessage::Push(reload)) = reload else {
        panic!("a failed reload must toast, got {reload:?}");
    };

    let _ = app.handle_login_result(Ok(crate::app_message::LoginSuccess {
        shell,
        resolved_url: "http://localhost:1".to_owned(),
        username: "me".to_owned(),
        user_id: String::new(),
        unreadable: Vec::new(),
        config_notice,
    }));

    let told: Vec<_> = app.toast.toasts.iter().map(|t| &t.message).collect();
    assert!(reload.message.contains("line 2"), "{}", reload.message);
    assert!(told.contains(&&reload.message), "{told:?}");
    assert_eq!(std::fs::read_to_string(&path).expect("config.toml"), broken);

    crate::services::navidrome_sse::clear();
    drop(app);
    let _ = std::fs::remove_file(&db_path);
}

/// A resume whose session check the server refused (a changed password)
/// leaves the login form ready for the new password: no home screen, no
/// error on the form, the username kept, a password typed while the check
/// ran kept too (the field has focus at launch), and the same toast a
/// session that expires mid-use shows (#14).
#[test]
fn a_refused_resume_leaves_a_ready_login_form() {
    let mut app = test_app();
    app.screen = crate::Screen::Login;
    app.login_page.username = "foogs".into();
    app.login_page.password = "new-passw".into();
    app.login_page.login_in_progress = true;

    let _ = app.update(crate::app_message::Message::LoginResult(Box::new(Err(
        crate::app_message::LoginFailure::SessionEnded,
    ))));

    assert_eq!(app.screen, crate::Screen::Login);
    assert!(app.app_service.is_none());
    assert!(!app.login_page.login_in_progress, "the form takes a login");
    assert!(app.login_page.error.is_none(), "{:?}", app.login_page.error);
    assert_eq!(app.login_page.username, "foogs");
    assert_eq!(app.login_page.password, "new-passw", "typing survives");
    assert!(
        app.toast
            .toasts
            .iter()
            .any(|t| t.message.contains("Session expired")),
        "the expiry is announced"
    );
}

/// A login waiting out the server's failed-login lockout says so on the form
/// until the login ends either way.
#[test]
fn the_lockout_wait_shows_until_the_login_ends() {
    use crate::app_message::{LoginFailure, LoginProgress, Message};

    let mut app = test_app();
    app.screen = crate::Screen::Login;
    app.login_page.login_in_progress = true;

    let _ = app.update(Message::LoginProgress(LoginProgress::WaitingOutLockout));
    assert!(app.login_page.waiting_out_lockout);

    let _ = app.update(Message::LoginResult(Box::new(Err(LoginFailure::Failed(
        "Navidrome is still pausing sign-ins".into(),
    )))));
    assert!(!app.login_page.waiting_out_lockout);
    assert!(!app.login_page.login_in_progress);
    assert!(app.login_page.error.is_some());
}

/// A report that outlives its login changes nothing on an idle form.
#[test]
fn a_late_lockout_report_leaves_an_idle_form_alone() {
    let mut app = test_app();
    app.screen = crate::Screen::Login;

    let _ = app.update(crate::app_message::Message::LoginProgress(
        crate::app_message::LoginProgress::WaitingOutLockout,
    ));

    assert!(!app.login_page.waiting_out_lockout);
}

/// A stream belongs to the session it was opened for: registering the next
/// session, or clearing the slot at logout, retires it. The read loop used to
/// notice neither, so after an account switch the previous account's stream
/// stayed connected (and the new one's was never opened) until the old
/// server dropped it.
#[test]
fn a_new_session_or_a_logout_retires_the_open_event_stream() {
    use crate::services::navidrome_sse;

    let _guard = sse_slot_guard();
    // The slot may be empty already: a logout clears it either way.
    navidrome_sse::clear();
    navidrome_sse::clear();

    navidrome_sse::register(test_sse_info());
    let opened_under = navidrome_sse::slot_generation();
    assert!(navidrome_sse::stream_is_current(opened_under));

    // An account switch: the slot is cleared, then names the next session.
    navidrome_sse::clear();
    assert!(
        !navidrome_sse::stream_is_current(opened_under),
        "a logout ends the stream"
    );
    navidrome_sse::register(test_sse_info());
    assert!(
        !navidrome_sse::stream_is_current(opened_under),
        "the next session does not inherit it"
    );
    let next = navidrome_sse::slot_generation();
    assert!(navidrome_sse::stream_is_current(next));

    navidrome_sse::clear();
}

/// The next account can use the same ids for other albums.
#[test]
fn a_logout_drops_the_covers() {
    let _guard = sse_slot_guard();
    let mut app = test_app();
    let cover = || iced::widget::image::Handle::from_bytes(vec![0u8]);
    app.artwork.album_art.put("a0".to_owned(), cover());
    app.artwork.large_artwork.put("a0".to_owned(), cover());
    app.artwork.loading_large_artwork = Some("a0".to_owned());
    let _ = app.reset_session_state(crate::update::components::SessionEnd::Ended);
    assert!(app.artwork.album_art.is_empty());
    assert!(app.artwork.large_artwork.is_empty());
    assert!(app.artwork.loading_large_artwork.is_none());
}
