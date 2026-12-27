//! A command's conditions belong to the command (`update/needs.rs`): every
//! surface that sends one (an IPC verb, MPRIS, the tray, a key) meets the
//! same conditions, checked once.

use iced::Task;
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
        assert!(!app.theater.active, "{verb}");
    }
}

/// The MPRIS commands that act on playback, which nobody can hear before a
/// login. `Raise` (the window) works logged out.
fn mpris_playback_events() -> Vec<crate::services::mpris::MprisEvent> {
    use crate::services::mpris::MprisEvent as E;
    vec![
        E::PlayPause,
        E::Play,
        E::Pause,
        E::Stop,
        E::Next,
        E::Previous,
        E::Seek(5_000_000),
        E::SetPosition {
            track_id: "/org/mpris/MediaPlayer2/Track/x".into(),
            position_us: 0,
        },
        E::SetVolume(0.2),
        E::SetLoopStatus(mpris_server::LoopStatus::Track),
        E::SetShuffle(true),
    ]
}

/// What a playback command visibly changes: the transport flags, the
/// volume, the modes and the toasts.
fn playback_marks(app: &Nokkvi) -> (bool, bool, u32, bool, bool, usize) {
    (
        app.playback.playing,
        app.playback.paused,
        (app.settings.volume * 1000.0).round() as u32,
        app.modes.random,
        app.modes.repeat,
        app.toast.toasts.len(),
    )
}

/// On the login screen a desktop widget's Play toasted "Queue is empty" over
/// the login form, Pause left the bar paused with nothing loaded, and a
/// volume change moved the setting while its save was dropped.
#[test]
fn mpris_playback_commands_before_a_login_do_nothing() {
    for event in mpris_playback_events() {
        let mut app = test_app();
        assert_eq!(event.needs(), crate::update::needs::Needs::Session);
        let label = format!("{event:?}");
        let before = playback_marks(&app);
        drop(app.handle_mpris(event));
        assert_eq!(playback_marks(&app), before, "{label} acted logged out");
    }
}

/// Signed in, the same commands reach their handlers.
#[test]
fn mpris_playback_commands_in_a_session_still_act() {
    use crate::services::mpris::MprisEvent as E;
    for event in [
        E::PlayPause,
        E::Play,
        E::Pause,
        E::SetVolume(0.2),
        E::SetLoopStatus(mpris_server::LoopStatus::Track),
        E::SetShuffle(true),
    ] {
        let mut app = home_app();
        let label = format!("{event:?}");
        let before = playback_marks(&app);
        drop(app.handle_mpris(event));
        assert_ne!(playback_marks(&app), before, "{label} did nothing");
    }
}

#[test]
fn the_tray_plays_nothing_before_a_login() {
    use crate::services::tray::TrayEvent as E;
    for event in [E::PlayPause, E::Next, E::Previous] {
        assert_eq!(event.needs(), crate::update::needs::Needs::Session);
        let label = format!("{event:?}");
        let mut app = test_app();
        drop(app.handle_tray(event));
        assert!(
            app.toast.toasts.is_empty(),
            "{label}: {:?}",
            app.toast.toasts
        );
    }
    // Signed in, Play/Pause on an empty queue says so.
    let mut app = home_app();
    drop(app.handle_tray(E::PlayPause));
    assert_eq!(app.toast.toasts.len(), 1);
}

/// Private Mode and the window answer on the login screen too.
#[test]
fn the_tray_and_mpris_window_commands_work_logged_out() {
    let mut app = test_app();
    let private = app.private_mode.is_on();
    drop(app.handle_tray(crate::services::tray::TrayEvent::TogglePrivateMode));
    assert_ne!(app.private_mode.is_on(), private, "Private Mode toggles");

    let mut app = test_app();
    app.tray_window_hidden = true;
    app.main_window_id = None;
    drop(app.handle_mpris(crate::services::mpris::MprisEvent::Raise));
    assert!(
        !app.tray_window_hidden,
        "Raise reopens the window logged out"
    );
    assert_eq!(app.main_window_id, None, "the new id comes with the window");
}

// ----------------------------------------------------------------------------
// A held key repeats only where repeating is the point
// ----------------------------------------------------------------------------

fn key_event(
    key: iced::keyboard::Key,
    modifiers: iced::keyboard::Modifiers,
    repeat: bool,
) -> Message {
    Message::RawKeyEvent(
        key,
        None,
        modifiers,
        iced::event::Status::Ignored,
        repeat,
        None,
    )
}

fn char_key(c: &str) -> iced::keyboard::Key {
    iced::keyboard::Key::Character(c.into())
}

/// Holding Space flipped play / pause on every repeat (~25 a second), and
/// holding `x` flipped Shuffle with a server commit each time.
#[test]
fn a_held_toggle_acts_once() {
    let space = || iced::keyboard::Key::Named(iced::keyboard::key::Named::Space);
    let mut app = home_app();
    app.playback.playing = true;
    drop(app.update(key_event(
        space(),
        iced::keyboard::Modifiers::empty(),
        false,
    )));
    assert!(app.playback.paused, "the press pauses");
    for _ in 0..3 {
        drop(app.update(key_event(space(), iced::keyboard::Modifiers::empty(), true)));
    }
    assert!(app.playback.paused, "its repeats leave it paused");

    let mut app = home_app();
    drop(app.update(key_event(
        char_key("x"),
        iced::keyboard::Modifiers::empty(),
        false,
    )));
    assert!(app.modes.random);
    drop(app.update(key_event(
        char_key("x"),
        iced::keyboard::Modifiers::empty(),
        true,
    )));
    assert!(app.modes.random, "a repeat does not flip Shuffle back");
}

/// Holding Shift+L starred and unstarred the focused row with a server call
/// per repeat.
#[test]
fn a_held_star_key_stars_once() {
    let mut app = home_app();
    app.current_view = crate::View::Songs;
    app.library
        .songs
        .set_from_vec(vec![crate::test_helpers::make_song("s1", "One", "A")]);
    let star = |repeat| key_event(char_key("L"), iced::keyboard::Modifiers::SHIFT, repeat);
    drop(app.update(star(false)));
    let toasts: Vec<String> = app.toast.toasts.iter().map(|t| t.message.clone()).collect();
    assert!(
        toasts.last().is_some_and(|t| t.starts_with("★ Starred")),
        "the press stars: {toasts:?}"
    );
    drop(app.update(star(true)));
    assert_eq!(
        app.toast.toasts.len(),
        toasts.len(),
        "a repeat does not unstar"
    );
}

/// The keys whose repeats are the point keep them: the zoom here.
#[test]
fn a_held_zoom_key_keeps_stepping() {
    let mut app = home_app();
    let zoom_in = |repeat| key_event(char_key("="), iced::keyboard::Modifiers::CTRL, repeat);
    drop(app.update(zoom_in(false)));
    let after_press = app.ui_scale();
    drop(app.update(zoom_in(true)));
    assert!(app.ui_scale() > after_press, "a repeat zooms again");
}

/// Every action, against the list of those a held key repeats: moving
/// through something step by step. Everything else acts once per press.
#[test]
fn only_the_stepping_actions_repeat_while_held() {
    use std::collections::HashSet;

    use nokkvi_data::types::hotkey_config::HotkeyAction as A;
    let repeating: HashSet<A> = A::ALL
        .iter()
        .chain(A::RESERVED)
        .copied()
        .filter(|action| crate::hotkeys::repeats_while_held(*action))
        .collect();
    let stepping: HashSet<A> = [
        A::SlotListUp,
        A::SlotListDown,
        A::SeekBackward,
        A::SeekForward,
        A::IncreaseRating,
        A::DecreaseRating,
        A::ZoomIn,
        A::ZoomInShifted,
        A::ZoomOut,
        A::MoveTrackUp,
        A::MoveTrackDown,
        A::EditUp,
        A::EditDown,
        A::SettingsCategoryNext,
        A::SettingsCategoryPrev,
    ]
    .into_iter()
    .collect();
    assert_eq!(repeating, stepping);
}

// ----------------------------------------------------------------------------
// Start from stopped: one rule on every control
// ----------------------------------------------------------------------------

/// Every control that starts playback from stopped: the player bar's Play,
/// Space and the media key (TogglePlay), MPRIS Play and PlayPause, the
/// `play` and `play-pause` verbs, and the tray's Play / Pause.
#[derive(Debug, Clone, Copy)]
enum Control {
    PlayButton,
    Toggle,
    MprisPlay,
    MprisPlayPause,
    VerbPlay,
    VerbPlayPause,
    TrayPlayPause,
}

const CONTROLS: [Control; 7] = [
    Control::PlayButton,
    Control::Toggle,
    Control::MprisPlay,
    Control::MprisPlayPause,
    Control::VerbPlay,
    Control::VerbPlayPause,
    Control::TrayPlayPause,
];

/// Press `control`, for what it asks the player.
fn pressed(app: &mut Nokkvi, control: Control) -> Task<Message> {
    use super::ipc::verb;
    use crate::{
        app_message::PlaybackMessage,
        services::{mpris::MprisEvent, tray::TrayEvent},
    };
    match control {
        Control::PlayButton => app.update(Message::Playback(PlaybackMessage::Play)),
        Control::Toggle => app.update(Message::Playback(PlaybackMessage::TogglePlay)),
        Control::MprisPlay => app.handle_mpris(MprisEvent::Play),
        Control::MprisPlayPause => app.handle_mpris(MprisEvent::PlayPause),
        Control::VerbPlay => app.update(verb("play", Value::Null)),
        Control::VerbPlayPause => app.update(verb("play-pause", Value::Null)),
        Control::TrayPlayPause => app.handle_tray(TrayEvent::PlayPause),
    }
}

fn press(app: &mut Nokkvi, control: Control) {
    drop(pressed(app, control));
}

/// A stopped queue of three songs: the queue's song is row 0, and the
/// highlight is on row 2. `held` says whether the engine holds a source
/// (after a Stop) or nothing played this session.
fn stopped_queue(held: bool) -> Nokkvi {
    let mut app = home_app();
    app.library.queue_songs = (0..3)
        .map(|i| {
            let mut song =
                crate::test_helpers::make_queue_song(&format!("s{i}"), &format!("T{i}"), "A", "Al");
            song.entry_id = i;
            song
        })
        .collect();
    stop_over_row_2(&mut app, held);
    app
}

/// [`stopped_queue`] for an app that holds the three songs already.
fn stop_over_row_2(app: &mut Nokkvi, held: bool) {
    app.main_window_id = Some(iced::window::Id::unique());
    app.current_view = crate::View::Queue;
    app.scrobble.tracked_song_id = Some("s0".into());
    app.queue_current.entry_id = Some(app.library.queue_songs[0].entry_id);
    drop(
        app.update(Message::Queue(crate::views::QueueMessage::SlotList(
            crate::widgets::SlotListPageMessage::SetOffset(2, iced::keyboard::Modifiers::default()),
        ))),
    );
    assert_eq!(
        app.cold_start_entry_id(),
        Some(app.library.queue_songs[2].entry_id),
        "row 2 is highlighted"
    );
    app.playback.engine_loaded = held;
}

/// After Stop the Play button, `nokkvi play` and MPRIS Play started the
/// highlighted row, while Space, the tray and `play-pause` started the
/// stopped song again. Every control starts the stopped song (the owner's
/// call, 2026-12-12).
#[test]
fn after_stop_every_control_starts_the_stopped_song() {
    use crate::{views::QueueMessage, widgets::SlotListPageMessage};
    for control in CONTROLS {
        let mut session = crate::test_session::Session::start();
        session.queue(3, 0);
        let click = SlotListPageMessage::ClickPlay(0);
        session.send(Message::Queue(QueueMessage::SlotList(click)));
        assert_eq!(session.streamed(), ["s0"], "precondition: s0 played");
        let asked = session.asked("stream").len();
        stop_over_row_2(&mut session.app, true);

        session.run(|app| pressed(app, control));

        assert!(
            session.asked("stream").len() > asked,
            "{control:?} started nothing"
        );
        assert_eq!(
            session.streamed(),
            ["s0"],
            "{control:?} started the highlighted row instead of the stopped song"
        );
        let toasts = &session.app.toast.toasts;
        assert!(toasts.is_empty(), "{control:?}: {toasts:?}");
    }
}

/// With nothing played this session (the engine holds nothing) every
/// control starts the highlighted row, as the Play button did.
#[test]
fn with_nothing_played_every_control_starts_the_highlighted_row() {
    for control in CONTROLS {
        let mut app = stopped_queue(false);
        press(&mut app, control);
        assert!(
            app.suppress_next_auto_center,
            "{control:?} did not start the highlighted row"
        );
    }
}

/// After a station was stopped the Play button started a queue song while
/// radio mode stayed on (no `guard_play_action`). Every control starts the
/// station again.
#[test]
fn after_stopping_a_station_every_control_starts_it_again() {
    for control in CONTROLS {
        let mut app = stopped_queue(true);
        crate::test_helpers::seed_radio_playback(&mut app);
        press(&mut app, control);
        assert!(app.active_playback.is_radio(), "{control:?}");
        assert!(
            !app.suppress_next_auto_center,
            "{control:?} started a queue row"
        );
        assert!(
            app.toast.toasts.is_empty(),
            "{control:?}: {:?}",
            app.toast.toasts
        );
    }
}

/// A stopped station with an empty queue: Space and the tray said "Queue is
/// empty" instead of starting the station.
#[test]
fn a_stopped_station_starts_again_with_an_empty_queue() {
    for control in CONTROLS {
        let mut app = home_app();
        app.main_window_id = Some(iced::window::Id::unique());
        crate::test_helpers::seed_radio_playback(&mut app);
        app.playback.engine_loaded = true;
        press(&mut app, control);
        assert!(
            app.toast.toasts.is_empty(),
            "{control:?}: {:?}",
            app.toast.toasts
        );
    }
}

/// Nothing to start: every control says the queue is empty.
#[test]
fn with_an_empty_queue_every_control_says_so() {
    for control in CONTROLS {
        let mut app = home_app();
        app.main_window_id = Some(iced::window::Id::unique());
        press(&mut app, control);
        let toasts: Vec<&str> = app
            .toast
            .toasts
            .iter()
            .map(|t| t.message.as_str())
            .collect();
        assert_eq!(toasts, ["Queue is empty"], "{control:?}");
    }
}
