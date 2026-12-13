//! A command's conditions belong to the command (`update/needs.rs`): every
//! surface that sends one (an IPC verb, MPRIS, the tray, a key) meets the
//! same conditions, checked once.

use nokkvi_ipc::{IpcRequest, IpcResponse, PROTOCOL_VERSION};
use serde_json::{Value, json};
use tokio::sync::oneshot;

use crate::{
    Nokkvi,
    app_message::Message,
    services::ipc::{IpcIncoming, IpcResponder},
    test_helpers::{home_app, test_app},
    update::ipc::KNOWN_COMMANDS,
};

/// The verbs that act with nobody logged in: reads of what the app holds,
/// the window, Private Mode and the saved accounts.
const LOGGED_OUT_VERBS: &[&str] = &[
    "ping",
    "status",
    "private",
    "now-playing",
    "show",
    "accounts",
    "switch-account",
];

/// A valid argument for each verb that takes one, so a refusal is about the
/// session and never about a missing argument.
fn args_for(verb: &str) -> Value {
    match verb {
        "seek" => json!({ "position": "+5" }),
        "volume" => json!({ "value": "0.5" }),
        "switch-view" => json!({ "view": "albums" }),
        "layout" => json!({ "layout": "show" }),
        "focus-pane" => json!({ "direction": "left" }),
        "pane-tab" => json!({ "direction": "next" }),
        "rate" => json!({ "delta": "+1" }),
        "zoom" => json!({ "step": "in" }),
        "preset" => json!({ "action": "next" }),
        "switch-account" => json!({ "account": "nobody@nowhere.invalid" }),
        _ => Value::Null,
    }
}

fn drive(app: &mut Nokkvi, verb: &str) -> IpcResponse {
    let (tx, rx) = oneshot::channel::<IpcResponse>();
    let incoming = IpcIncoming {
        request: IpcRequest {
            protocol_version: PROTOCOL_VERSION,
            request_id: 1,
            command: verb.to_string(),
            args: args_for(verb),
        },
        responder: IpcResponder::new(tx),
    };
    drop(app.update(Message::Ipc(Box::new(incoming))));
    rx.blocking_recv()
        .unwrap_or_else(|_| panic!("{verb}: the responder must fire"))
}

fn refused_for(resp: &IpcResponse, reason: &str) -> bool {
    resp.error
        .as_ref()
        .is_some_and(|error| error.code == "unavailable" && error.message.ends_with(reason))
}

/// On the login screen `shell_task` drops a verb's work, so a verb that
/// needs a session must say so instead of answering success: `next`
/// answered `{"ok":true}`, `autoplay` flipped and echoed, `clear-queue` and
/// `volume` echoed work that was never sent.
#[test]
fn every_verb_needs_a_session_unless_it_works_logged_out() {
    let mut wrong = Vec::new();
    for verb in KNOWN_COMMANDS {
        let mut app = test_app();
        assert_eq!(app.screen, crate::Screen::Login);
        let resp = drive(&mut app, verb);
        let refused = refused_for(&resp, "needs a signed-in session");
        let logged_out = LOGGED_OUT_VERBS.contains(verb);
        if refused == logged_out {
            wrong.push(format!(
                "{verb}: {}",
                if logged_out {
                    "refused, but it works logged out"
                } else {
                    "acted with nobody logged in"
                }
            ));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// A refused verb changes nothing: no setting, no toast, no transport flag.
#[test]
fn a_verb_refused_before_a_login_changes_nothing() {
    let mut app = test_app();
    let autoplay = app.settings.autoplay_enabled;
    let volume = app.settings.volume;
    for verb in [
        "autoplay",
        "volume",
        "pause",
        "play",
        "play-pause",
        "clear-queue",
    ] {
        let resp = drive(&mut app, verb);
        assert!(resp.error.is_some(), "{verb}: answered {:?}", resp.data);
    }
    assert_eq!(app.settings.autoplay_enabled, autoplay);
    assert!((app.settings.volume - volume).abs() < f32::EPSILON);
    assert!(!app.playback.paused && !app.playback.playing);
    assert!(app.toast.toasts.is_empty(), "{:?}", app.toast.toasts);
}

/// Signed in with the window closed to the tray, a verb about what the
/// window draws refuses, and every other verb is not refused for it.
#[test]
fn a_window_verb_needs_an_open_window() {
    for verb in KNOWN_COMMANDS {
        let mut app = home_app();
        app.main_window_id = None;
        let resp = drive(&mut app, verb);
        let refused = refused_for(&resp, "needs an open window");
        assert_eq!(refused, *verb == "theater", "{verb}: {resp:?}");
    }
}
