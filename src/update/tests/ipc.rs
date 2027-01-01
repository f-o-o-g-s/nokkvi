//! Tests for the IPC command dispatcher.
//!
//! These exercise `update::ipc::handle` synchronously against a synthesized
//! `IpcIncoming`. The socket transport, the iced subscription, and the
//! `Sipper` wrapping are all covered separately (`nokkvi-ipc/tests/round_trip.rs`
//! for the transport; iced owns the subscription path).

use nokkvi_ipc::{IpcRequest, IpcResponse, PROTOCOL_VERSION};
use serde_json::json;
use tokio::sync::oneshot;

use crate::{
    Nokkvi,
    app_message::Message,
    services::ipc::{IpcIncoming, IpcResponder},
    test_helpers::test_app,
};

fn make_incoming(command: &str) -> (IpcIncoming, oneshot::Receiver<IpcResponse>) {
    make_incoming_with_args(command, serde_json::Value::Null)
}

pub(super) fn make_incoming_with_args(
    command: &str,
    args: serde_json::Value,
) -> (IpcIncoming, oneshot::Receiver<IpcResponse>) {
    let (tx, rx) = oneshot::channel::<IpcResponse>();
    let request = IpcRequest {
        protocol_version: PROTOCOL_VERSION,
        request_id: 7,
        command: command.to_string(),
        args,
    };
    let incoming = IpcIncoming {
        request,
        responder: IpcResponder::new(tx),
    };
    (incoming, rx)
}

/// `nokkvi <command>` as the message the app gets, for a test of what the
/// verb does rather than of its reply.
pub(super) fn verb(command: &str, args: serde_json::Value) -> Message {
    Message::Ipc(Box::new(make_incoming_with_args(command, args).0))
}

fn drive_with_args(command: &str, args: serde_json::Value) -> IpcResponse {
    let mut app = home_app();
    let (incoming, rx) = make_incoming_with_args(command, args);

    let dispatched = app.update(Message::Ipc(Box::new(incoming)));
    drop(dispatched);

    rx.blocking_recv()
        .unwrap_or_else(|_| panic!("responder must fire for {command} command"))
}

/// Drive one verb through the dispatcher, signed in with a window open, and
/// return the response that the responder receives. Shared by every
/// fire-and-forget verb test.
fn drive(command: &str) -> IpcResponse {
    let mut app = home_app();
    drive_on(&mut app, command)
}

/// [`drive`] against a caller-prepared app, so a test can seed state before
/// the verb runs and assert on it afterwards.
pub(super) fn drive_on(app: &mut Nokkvi, command: &str) -> IpcResponse {
    let (incoming, rx) = make_incoming(command);

    let dispatched = app.update(Message::Ipc(Box::new(incoming)));
    drop(dispatched);

    rx.blocking_recv()
        .unwrap_or_else(|_| panic!("responder must fire for {command} command"))
}

#[test]
fn ping_command_yields_pong_payload() {
    let resp = drive("ping");
    assert_eq!(resp.request_id, 7);
    assert_eq!(resp.data, Some(json!("pong")));
    assert!(resp.error.is_none());
}

#[test]
fn every_verb_carries_a_data_payload_so_success_is_never_silent() {
    // The MPD "no command is silent" discipline: every successful verb must
    // return a non-null `data` payload so the CLI always prints something.
    // This pins that invariant across the whole no-arg set; the exact shapes
    // are asserted by the per-verb tests below.
    for verb in [
        "ping",
        "status",
        "next",
        "previous",
        "play",
        "pause",
        "play-pause",
        "stop",
        "shuffle",
        "repeat",
        "consume",
        "autoplay",
        "private",
        "clear-queue",
        "show",
        "accounts",
    ] {
        let resp = drive_on(&mut home_app(), verb);
        assert_eq!(resp.request_id, 7, "{verb}: request_id must echo");
        assert!(resp.error.is_none(), "{verb}: should not error");
        let data = resp
            .data
            .unwrap_or_else(|| panic!("{verb}: must carry data"));
        assert!(
            !data.is_null(),
            "{verb}: data must not be null (success is never silent)"
        );
    }
}

#[test]
fn async_result_verbs_acknowledge_with_ok_true() {
    // `next`/`previous` change the current track asynchronously, so there is no
    // resulting state to echo synchronously — they acknowledge with {"ok":true}.
    for verb in ["next", "previous"] {
        let resp = drive(verb);
        assert_eq!(resp.data, Some(json!({ "ok": true })), "{verb}");
        assert!(resp.error.is_none(), "{verb}");
    }
}

#[test]
fn consume_echoes_resulting_state() {
    // The app starts with consume off and a non-radio active_playback, so
    // the toggle flips it on and the response echoes the post-flip value.
    let resp = drive_on(&mut home_app(), "consume");
    assert_eq!(resp.data, Some(json!({ "consume": true })));
    assert!(resp.error.is_none());
}

#[test]
fn private_echoes_resulting_state() {
    let resp = drive("private");
    assert_eq!(resp.data, Some(json!({ "private": true })));
    assert!(resp.error.is_none());
}

#[test]
fn autoplay_echoes_resulting_state() {
    // test_app() starts with Autoplay off in queue mode, so the toggle turns
    // it on and the response echoes the post-flip value.
    let resp = drive("autoplay");
    assert_eq!(resp.data, Some(json!({ "autoplay": true })));
    assert!(resp.error.is_none());
}

#[test]
fn shuffle_echoes_resulting_random_state() {
    let resp = drive_on(&mut home_app(), "shuffle");
    assert_eq!(resp.data, Some(json!({ "random": true })));
    assert!(resp.error.is_none());
}

#[test]
fn repeat_echoes_resulting_mode_token() {
    // Cycle starts at off → one on the first toggle.
    let resp = drive_on(&mut home_app(), "repeat");
    assert_eq!(resp.data, Some(json!({ "repeat": "one" })));
    assert!(resp.error.is_none());
}

#[test]
fn pause_and_stop_echo_play_state() {
    // handle_pause sets paused synchronously; handle_stop clears both. These
    // are deterministic regardless of whether a track is loaded.
    assert_eq!(drive("pause").data, Some(json!({ "state": "paused" })));
    assert_eq!(drive("stop").data, Some(json!({ "state": "stopped" })));
}

#[test]
fn play_and_toggle_play_echo_a_state_key() {
    // With test_app()'s empty queue, the exact resulting state depends on the
    // cold-start path, so pin the shape (a "state" string, no error) rather
    // than the value.
    for verb in ["play", "play-pause"] {
        let resp = drive(verb);
        assert!(resp.error.is_none(), "{verb}");
        let data = resp
            .data
            .unwrap_or_else(|| panic!("{verb}: must carry data"));
        assert!(
            data.get("state").and_then(|v| v.as_str()).is_some(),
            "{verb}: data must carry a string `state` key, got {data}"
        );
    }
}

#[test]
fn add_to_queue_echoes_added_item_or_null() {
    // test_app()'s library is empty, so nothing is focused → the verb reports
    // `{"added": null}` (matching the in-app "No item selected" path) rather
    // than claiming an enqueue that didn't happen.
    let resp = drive("add-to-queue");
    assert_eq!(resp.data, Some(json!({ "added": null })));
    assert!(resp.error.is_none());
}

// ----------------------------------------------------------------------------
// selection / add-to-queue read the list the keyboard steers
// ----------------------------------------------------------------------------

#[test]
fn selection_under_similar_focus_reports_the_similar_row() {
    let mut app = crate::test_helpers::similar_focused_over_a_queue();

    let data = drive_on(&mut app, "selection").data.expect("a record");

    assert_eq!(data.get("name"), Some(&json!("Similar One")), "{data}");
    assert_eq!(data.get("view"), Some(&json!("similar")), "{data}");
}

#[test]
fn add_to_queue_under_similar_focus_names_the_similar_row() {
    // The add itself goes to the Similar tab (`current_view_page()`); the
    // reply named the queue row behind it.
    let mut app = crate::test_helpers::similar_focused_over_a_queue();

    let resp = drive_on(&mut app, "add-to-queue");

    assert_eq!(resp.data, Some(json!({ "added": "Similar One" })));
}

#[test]
fn add_to_queue_names_rows_nothing_rates() {
    // A playlist or genre parent and a Harbour row are enqueued by Shift+A
    // but have no star or rating, and the reply used to read `null` for them.
    use crate::test_helpers::{make_genre, make_playlist, seed_genres};

    let mut app = home_app();
    app.current_view = crate::View::Playlists;
    app.library
        .playlists
        .set_from_vec(vec![make_playlist("p1", "Road Trip")]);
    let resp = drive_on(&mut app, "add-to-queue");
    assert_eq!(resp.data, Some(json!({ "added": "Road Trip" })), "playlist");

    let mut app = home_app();
    app.current_view = crate::View::Genres;
    seed_genres(&mut app, vec![make_genre("g1", "Ambient")]);
    let resp = drive_on(&mut app, "add-to-queue");
    assert_eq!(resp.data, Some(json!({ "added": "Ambient" })), "genre");

    let mut app = home_app();
    app.current_view = crate::View::Harbour;
    app.settings.harbour_expandable_shelves = true;
    app.harbour.recently_added = vec![crate::test_helpers::make_album("a1", "Added", "Artist")];
    app.harbour_page
        .collapsed
        .remove(&crate::views::harbour::HarbourSectionId::RecentlyAdded);
    let rows = app.harbour_rows();
    let item = rows
        .iter()
        .position(|r| matches!(r, crate::views::harbour::HarbourRow::Item { .. }))
        .expect("the Recently Added item row");
    app.harbour_page
        .common
        .slot_list
        .set_selected(item, rows.len());
    let resp = drive_on(&mut app, "add-to-queue");
    assert_eq!(resp.data, Some(json!({ "added": "Added" })), "harbour item");

    // A one-press shelf (the default) names the shelf, as a Random row does.
    let mut app = home_app();
    app.current_view = crate::View::Harbour;
    app.harbour.recently_added = vec![crate::test_helpers::make_album("a1", "Added", "Artist")];
    let rows = app.harbour_rows();
    let shelf = rows
        .iter()
        .position(|r| {
            matches!(
                r,
                crate::views::harbour::HarbourRow::ShelfPlay {
                    id: crate::views::harbour::HarbourSectionId::RecentlyAdded,
                    ..
                }
            )
        })
        .expect("the one-press Recently Added row");
    app.harbour_page
        .common
        .slot_list
        .set_selected(shelf, rows.len());
    let resp = drive_on(&mut app, "add-to-queue");
    assert_eq!(
        resp.data,
        Some(json!({ "added": "Recently Added" })),
        "one-press shelf"
    );
}

#[test]
fn add_to_queue_under_trawl_names_the_mix_not_the_row_behind_it() {
    // Under the Trawl modal Shift+A adds the mix (`handle_add_to_queue`
    // routes it there), but the reply named the obscured view's centered
    // row, or null where that view adds nothing.
    use nokkvi_data::types::{batch::BatchItem, trawl::TrawlSeed};
    let mut app = home_app();
    app.current_view = crate::View::Songs;
    crate::test_helpers::seed_songs(
        &mut app,
        vec![crate::test_helpers::make_song("s1", "Song", "A")],
    );
    let _ = app.handle_trawl_modal(crate::widgets::trawl_modal::TrawlModalMessage::Open);
    app.trawl.mix.add(TrawlSeed::new(
        BatchItem::Album("a1".to_string()),
        "Seed Album",
        "Artist",
    ));

    let resp = drive_on(&mut app, "add-to-queue");

    assert_eq!(resp.data, Some(json!({ "added": "Trawl mix" })));
}

#[test]
fn add_to_queue_under_trawl_with_an_empty_crate_reports_null() {
    // An empty crate adds nothing (Shift+A only warns), whatever row the
    // view behind the modal has centered.
    let mut app = home_app();
    app.current_view = crate::View::Songs;
    crate::test_helpers::seed_songs(
        &mut app,
        vec![crate::test_helpers::make_song("s1", "Song", "A")],
    );
    let _ = app.handle_trawl_modal(crate::widgets::trawl_modal::TrawlModalMessage::Open);

    let resp = drive_on(&mut app, "add-to-queue");

    assert_eq!(resp.data, Some(json!({ "added": null })));
}

#[test]
fn selection_names_rows_nothing_rates_with_a_null_kind() {
    // A playlist or genre parent has no star or rating, so `kind` stays
    // null, but the row still has a name (add-to-queue names it too).
    use crate::test_helpers::{make_genre, make_playlist, seed_genres};

    let mut app = home_app();
    app.current_view = crate::View::Playlists;
    app.library
        .playlists
        .set_from_vec(vec![make_playlist("p1", "Road Trip")]);
    let data = drive_on(&mut app, "selection").data.expect("a record");
    assert_eq!(
        data,
        json!({
            "view": "playlists",
            "kind": null,
            "name": "Road Trip",
            "artist": null,
            "rating": null,
            "starred": null,
        }),
        "playlist"
    );

    let mut app = home_app();
    app.current_view = crate::View::Genres;
    seed_genres(&mut app, vec![make_genre("g1", "Ambient")]);
    let data = drive_on(&mut app, "selection").data.expect("a record");
    assert_eq!(data.get("kind"), Some(&json!(null)), "genre: {data}");
    assert_eq!(data.get("name"), Some(&json!("Ambient")), "genre: {data}");
}

#[test]
fn add_to_queue_on_a_list_that_adds_nothing_reports_null() {
    // Radios never enqueue (Shift+A toasts "No item selected"), so `null`
    // is the honest reply there.
    let mut app = home_app();
    app.current_view = crate::View::Radios;
    app.library.radio_stations = vec![nokkvi_data::types::radio_station::RadioStation {
        id: "r1".into(),
        name: "Station".into(),
        stream_url: "http://example.invalid/stream".into(),
        home_page_url: None,
        cover_art: None,
    }]
    .into();

    let resp = drive_on(&mut app, "add-to-queue");

    assert_eq!(resp.data, Some(json!({ "added": null })));
}

#[test]
fn remove_from_queue_outside_queue_view_errors() {
    // Queue-gated: the centered item only has meaning in the queue view, so the
    // verb errors (rather than silently no-opping) when run elsewhere.
    let mut app = home_app();
    app.current_view = crate::View::Albums;
    let (incoming, rx) = make_incoming("remove-from-queue");

    let dispatched = app.update(Message::Ipc(Box::new(incoming)));
    drop(dispatched);

    let resp = rx.blocking_recv().expect("responder must fire");
    let err = resp.error.expect("must error outside the queue view");
    assert_eq!(err.code, "not_in_queue_view");
}

#[test]
fn remove_from_queue_in_empty_queue_reports_null() {
    // In the queue view with nothing centered (empty queue), it reports
    // `{"removed": null}` rather than claiming a removal.
    let mut app = home_app();
    app.current_view = crate::View::Queue;
    let (incoming, rx) = make_incoming("remove-from-queue");

    let dispatched = app.update(Message::Ipc(Box::new(incoming)));
    drop(dispatched);

    let resp = rx.blocking_recv().expect("responder must fire");
    assert!(resp.error.is_none());
    assert_eq!(resp.data, Some(json!({ "removed": null })));
}

#[test]
fn navigation_verbs_acknowledge_with_ok_true() {
    // nav-up/nav-down/enter route an existing SlotListMessage through the normal
    // loop (fire-and-forget); the move/activation is async, so they ack.
    for verb in ["nav-up", "nav-down", "enter"] {
        let resp = drive(verb);
        assert_eq!(resp.data, Some(json!({ "ok": true })), "{verb}");
        assert!(resp.error.is_none(), "{verb}");
    }
}

#[test]
fn selection_returns_a_stable_record_with_the_focused_view() {
    // Pure read of the centered item. test_app()'s library is empty, so nothing
    // is selectable → `kind` is null, but the key set (and `view`) is stable.
    let resp = drive("selection");
    assert!(resp.error.is_none());
    let data = resp.data.expect("selection must carry data");
    assert!(
        data.get("view").and_then(|v| v.as_str()).is_some(),
        "selection must report the focused view, got: {data}"
    );
    for key in ["kind", "name", "artist", "rating", "starred"] {
        assert!(
            data.get(key).is_some(),
            "selection must keep a stable schema (missing `{key}`): {data}"
        );
    }
    // Empty library → nothing centered.
    assert_eq!(data.get("kind"), Some(&serde_json::Value::Null));
}

#[test]
fn status_returns_a_full_state_snapshot() {
    let resp = drive("status");
    assert!(resp.error.is_none());
    let data = resp.data.expect("status must carry data");
    for key in [
        "state",
        "title",
        "artist",
        "album",
        "position",
        "duration",
        "volume",
        "random",
        "repeat",
        "consume",
        "autoplay",
        "private",
        "theater",
        "player",
        "bar",
        "bar_host",
        "visualizer",
        "preset",
        "codec",
        "bitrate",
        "sample_rate",
        "delivery",
        "origin",
        "seekable",
        "seek_kind",
        "account",
        "station",
    ] {
        assert!(
            data.get(key).is_some(),
            "status data missing `{key}` key: {data}"
        );
    }
    // status is a pure read — it must NOT mutate modes (consume stays off).
    assert_eq!(data.get("consume"), Some(&json!(false)));
    assert_eq!(data.get("autoplay"), Some(&json!(false)));
    assert_eq!(data.get("private"), Some(&json!(false)));
    assert_eq!(data.get("theater"), Some(&json!(false)));
    assert_eq!(data.get("player"), Some(&json!("bar")));
    assert_eq!(data.get("bar"), Some(&json!("docked")));
    assert_eq!(data.get("bar_host"), Some(&serde_json::Value::Null));
    assert_eq!(data.get("visualizer"), Some(&json!("bars")));
    assert_eq!(data.get("preset"), Some(&serde_json::Value::Null));
}

/// A forced logout (session expired, or the Logout entry) stops the engine,
/// but the tick that mirrors the engine's transport stands down without a
/// shell, so the snapshot used to say "playing" at a frozen position until
/// the next login.
#[test]
fn status_reports_stopped_after_a_forced_logout() {
    // `reset_session_state` clears the static SSE slot.
    let _sse = super::sse_slot_guard();
    let mut app = test_app();
    app.playback.playing = true;
    app.playback.paused = false;
    app.playback.position = 42;
    app.playback.title = "Frozen".to_string();

    drop(app.reset_session_state(crate::update::components::SessionEnd::Ended));

    let data = drive_on(&mut app, "status")
        .data
        .expect("status must carry data");
    assert_eq!(data.get("state"), Some(&json!("stopped")));
    assert_eq!(data.get("position"), Some(&json!(0)));
    // The track display stays, as after any stop.
    assert_eq!(data.get("title"), Some(&json!("Frozen")));
}

// ----------------------------------------------------------------------------
// theater — the same entry point as F11 (`Nokkvi::toggle_theater`)
// ----------------------------------------------------------------------------

fn home_app() -> Nokkvi {
    let mut app = test_app();
    app.screen = crate::Screen::Home;
    app.main_window_id = Some(iced::window::Id::unique());
    app
}

#[test]
fn theater_toggles_and_echoes_state() {
    let mut app = home_app();
    let first = drive_on(&mut app, "theater");
    assert!(first.error.is_none());
    assert_eq!(first.data, Some(json!({ "theater": true })));
    assert!(app.theater.active);

    let second = drive_on(&mut app, "theater");
    assert_eq!(second.data, Some(json!({ "theater": false })));
    assert!(!app.theater.active);
}

#[test]
fn theater_refuses_on_login_screen() {
    let resp = drive_on(&mut test_app(), "theater");
    assert!(resp.data.is_none());
    let err = resp.error.expect("login screen refuses theater");
    assert_eq!(err.code, "unavailable");
}

#[test]
fn status_reports_theater_mode() {
    let mut app = home_app();
    let _ = app.enter_theater();
    let resp = drive_on(&mut app, "status");
    assert_eq!(
        resp.data.as_ref().and_then(|d| d.get("theater")),
        Some(&json!(true))
    );
}

// ----------------------------------------------------------------------------
// The list verbs in Theater Mode mirror their keys (`theater_key_policy`)
// ----------------------------------------------------------------------------

/// A Queue view with songs, so the centered row is a real song: the verbs
/// below would have something on the hidden list to act on.
fn queue_app_with_songs() -> Nokkvi {
    let mut app = home_app();
    app.current_view = crate::View::Queue;
    app.library.queue_songs = (0..20)
        .map(|i| {
            crate::test_helpers::make_queue_song(&format!("s{i}"), &format!("T{i}"), "A", "Al")
        })
        .collect();
    app
}

#[test]
fn remove_from_queue_outside_theater_names_the_centered_song() {
    // Control for the theater test below: with theater off, the same app
    // reports a real removal, so a `null` there is not green by construction.
    let mut app = queue_app_with_songs();
    let resp = drive_on(&mut app, "remove-from-queue");
    let removed = resp.data.as_ref().and_then(|d| d.get("removed"));
    assert!(
        removed.is_some_and(|v| !v.is_null()),
        "control: the centered song is removed, got {:?}",
        resp.data
    );
}

#[test]
fn list_verbs_in_theater_leave_it_without_acting() {
    // Their keys (Tab / Backspace / Enter / Shift+A / Ctrl+D) are ExitOnly in
    // theater: they leave and are swallowed, because the list they aim at is
    // hidden. The verbs must do the same, and say so in the reply.
    for (verb, idle) in [
        ("nav-up", json!({ "ok": true })),
        ("nav-down", json!({ "ok": true })),
        ("enter", json!({ "ok": true })),
        ("add-to-queue", json!({ "added": null })),
        ("remove-from-queue", json!({ "removed": null })),
    ] {
        let mut app = queue_app_with_songs();
        let _ = app.enter_theater();
        assert!(app.theater.active);
        let queue_len = app.library.queue_songs.len();
        let toasts_before = app.toast.toasts.len();

        let resp = drive_on(&mut app, verb);

        assert!(resp.error.is_none(), "{verb}: {:?}", resp.error);
        let mut expected = idle;
        expected["theater"] = json!("exited");
        assert_eq!(resp.data, Some(expected), "{verb} reports the exit");
        assert!(!app.theater.active, "{verb} leaves theater");
        assert_eq!(
            app.library.queue_songs.len(),
            queue_len,
            "{verb} never edits the hidden queue"
        );
        assert_eq!(
            app.toast.toasts.len(),
            toasts_before,
            "{verb} does not act (no toast)"
        );
        assert_eq!(app.current_view, crate::View::Queue);
    }
}

#[test]
fn queue_verbs_under_a_modal_over_theater_do_nothing() {
    // The keyboard's modal gate swallows Shift+A and Ctrl+D under EQ (and the
    // MilkDrop picker, Info, About, a dialog), and theater stays put. The
    // verbs must not reach the hidden queue either.
    for (verb, idle) in [
        ("add-to-queue", json!({ "added": null })),
        ("remove-from-queue", json!({ "removed": null })),
    ] {
        let mut app = queue_app_with_songs();
        let _ = app.enter_theater();
        app.eq_modal.open = true;
        let queue_len = app.library.queue_songs.len();
        let toasts_before = app.toast.toasts.len();

        let resp = drive_on(&mut app, verb);

        assert_eq!(resp.data, Some(idle), "{verb}");
        assert!(app.theater.active, "{verb}: the modal keeps the key");
        assert_eq!(app.library.queue_songs.len(), queue_len, "{verb}");
        assert_eq!(app.toast.toasts.len(), toasts_before, "{verb}");
    }
}

#[test]
fn queue_verbs_under_a_modal_outside_theater_do_nothing() {
    // The modal gate swallows Shift+A and Ctrl+D under every modal but Trawl
    // whether or not theater is up, so the verbs must not reach the list
    // under the modal either.
    let open_eq = |app: &mut Nokkvi| app.eq_modal.open = true;
    let open_info = |app: &mut Nokkvi| app.info_modal.visible = true;
    for (modal, open) in [
        ("eq", &open_eq as &dyn Fn(&mut Nokkvi)),
        ("info", &open_info),
    ] {
        // A Songs view with a song centered: without the modal the verb
        // names it (control below).
        let mut app = home_app();
        app.current_view = crate::View::Songs;
        crate::test_helpers::seed_songs(
            &mut app,
            vec![crate::test_helpers::make_song("s1", "Song", "A")],
        );
        open(&mut app);
        let resp = drive_on(&mut app, "add-to-queue");
        assert_eq!(resp.data, Some(json!({ "added": null })), "{modal}");

        let mut app = queue_app_with_songs();
        open(&mut app);
        let queue_len = app.library.queue_songs.len();
        let toasts_before = app.toast.toasts.len();
        let resp = drive_on(&mut app, "remove-from-queue");
        assert_eq!(resp.data, Some(json!({ "removed": null })), "{modal}");
        assert_eq!(app.library.queue_songs.len(), queue_len, "{modal}");
        assert_eq!(app.toast.toasts.len(), toasts_before, "{modal}");
    }
}

#[test]
fn add_to_queue_without_a_modal_names_the_centered_song() {
    // Control for the modal test above.
    let mut app = home_app();
    app.current_view = crate::View::Songs;
    crate::test_helpers::seed_songs(
        &mut app,
        vec![crate::test_helpers::make_song("s1", "Song", "A")],
    );
    let resp = drive_on(&mut app, "add-to-queue");
    assert_eq!(resp.data, Some(json!({ "added": "Song" })));
}

#[test]
fn remove_from_queue_names_the_queue_song_while_the_panel_has_focus() {
    // The browsing panel's focus steers the rating keys, but Ctrl+D always
    // removes from the queue: the reply names the queue song it removed, not
    // the panel's focused album.
    let mut app = queue_app_with_songs();
    let mut panel = crate::views::BrowsingPanel::new();
    panel.active_view = crate::views::BrowsingView::Albums;
    app.browsing_panel = Some(panel);
    app.library
        .albums
        .set_from_vec(vec![crate::test_helpers::make_album(
            "a1",
            "Panel Album",
            "A",
        )]);
    app.pane_focus = crate::state::PaneFocus::Browser;
    let focused = app
        .queue_page
        .common
        .get_center_item_index(app.library.queue_songs.len())
        .expect("a focused queue row");
    let title = app.library.queue_songs[focused].title.clone();

    let resp = drive_on(&mut app, "remove-from-queue");
    assert_eq!(resp.data, Some(json!({ "removed": title })));
    assert!(
        !app.library.queue_songs.iter().any(|s| s.title == title),
        "that song was the one removed"
    );
}

#[test]
fn remove_from_queue_under_trawl_outside_theater_does_nothing() {
    // Trawl takes Shift+A (it adds the mix) but not Ctrl+D.
    let mut app = queue_app_with_songs();
    app.trawl.modal = Some(crate::widgets::trawl_modal::TrawlModalState::default());
    let resp = drive_on(&mut app, "remove-from-queue");
    assert_eq!(resp.data, Some(json!({ "removed": null })));
}

#[test]
fn list_verb_twins_are_exit_only() {
    // `key_gate_instead` handles only the ExitOnly class; a twin moved to
    // ExitThenPerform would need the verb to run after the exit.
    use nokkvi_data::types::hotkey_config::HotkeyAction as A;

    use crate::update::theater::{TheaterKeyPolicy, theater_key_policy};
    for twin in [
        A::SlotListUp,
        A::SlotListDown,
        A::Activate,
        A::AddToQueue,
        A::RemoveFromQueue,
        A::InstantMix,
    ] {
        assert_eq!(
            theater_key_policy(twin),
            TheaterKeyPolicy::ExitOnly,
            "{twin:?}"
        );
    }
}

#[test]
fn list_verbs_outside_theater_keep_their_replies() {
    let mut app = queue_app_with_songs();
    for verb in ["nav-up", "nav-down", "enter"] {
        let resp = drive_on(&mut app, verb);
        assert_eq!(resp.data, Some(json!({ "ok": true })), "{verb}");
    }
}

#[test]
fn clear_queue_keeps_acting_in_theater() {
    // Deliberately NOT mirrored: Shift+D is ExitOnly, but the verb acts on the
    // whole queue, so there is no hidden row it could hit by mistake.
    let mut app = queue_app_with_songs();
    let _ = app.enter_theater();
    let resp = drive_on(&mut app, "clear-queue");
    assert_eq!(resp.data, Some(json!({ "ok": true })));
    assert!(app.theater.active, "clear-queue stays in theater");
}

// ----------------------------------------------------------------------------
// show — the one "bring the window back" entry point (`Nokkvi::show_window`)
// ----------------------------------------------------------------------------

#[test]
fn show_reopens_a_tray_hidden_window() {
    // Closed to the tray: the surface is destroyed, so there is no id.
    let mut app = test_app();
    app.tray_window_hidden = true;
    app.main_window_id = None;

    let resp = drive_on(&mut app, "show");

    assert!(resp.error.is_none());
    assert_eq!(resp.data, Some(json!({ "window": "opened" })));
    // Flipped synchronously, so a second show before WindowOpened reads the
    // window as on its way instead of opening another one.
    assert!(!app.tray_window_hidden);
    assert_eq!(
        app.main_window_id, None,
        "the new id arrives later via WindowOpened"
    );
}

#[test]
fn show_on_an_open_window_reports_already_open() {
    let mut app = test_app();
    let id = iced::window::Id::unique();
    app.main_window_id = Some(id);

    let resp = drive_on(&mut app, "show");

    assert!(resp.error.is_none());
    assert_eq!(resp.data, Some(json!({ "window": "already-open" })));
    assert_eq!(app.main_window_id, Some(id), "the open window is kept");
    assert!(!app.tray_window_hidden);
}

#[test]
fn show_checks_the_window_id_before_the_hidden_flag() {
    // No known path yields a live id with the hidden flag set, but if one
    // ever does, the existing window wins: opening would leave two windows.
    let mut app = test_app();
    let id = iced::window::Id::unique();
    app.main_window_id = Some(id);
    app.tray_window_hidden = true;

    let resp = drive_on(&mut app, "show");

    assert_eq!(resp.data, Some(json!({ "window": "already-open" })));
    assert_eq!(app.main_window_id, Some(id));
    assert!(
        app.tray_window_hidden,
        "the already-open path mutates nothing"
    );
}

#[test]
fn show_during_the_boot_gap_is_a_no_op() {
    // test_app() mirrors the boot gap: no id yet and not hidden, because the
    // boot task's window has not reported WindowOpened. It is also logged out
    // with no app_service, so this pins that show never needs one.
    let mut app = test_app();

    let resp = drive_on(&mut app, "show");

    assert!(resp.error.is_none());
    assert_eq!(resp.data, Some(json!({ "window": "opening" })));
    assert!(!app.tray_window_hidden);
    assert_eq!(app.main_window_id, None);
}

#[test]
fn two_shows_back_to_back_open_one_window() {
    let mut app = test_app();
    app.tray_window_hidden = true;

    let first = drive_on(&mut app, "show");
    let second = drive_on(&mut app, "show");

    assert_eq!(first.data, Some(json!({ "window": "opened" })));
    assert_eq!(
        second.data,
        Some(json!({ "window": "opening" })),
        "the second show must not open another window"
    );
}

#[test]
fn unknown_command_yields_structured_error() {
    let resp = drive("bogus-verb");
    assert_eq!(resp.request_id, 7);
    assert!(resp.data.is_none());
    let err = resp.error.expect("error populated");
    assert_eq!(err.code, "unknown_command");
    assert!(err.message.contains("bogus-verb"));
}

/// Catalog tripwire — pins the exact set of verbs the macro publishes.
/// Adding a verb without updating this list (and the doc tables that
/// readers consult) becomes a compile-then-test failure rather than a
/// silent drift between the macro and its surrounding documentation.
#[test]
fn known_commands_lists_the_documented_phase0_through_phase2_set() {
    use std::collections::BTreeSet;

    let expected: BTreeSet<&str> = [
        // Phase 0
        "ping",
        // Query
        "status",
        // Phase 1
        "next",
        "previous",
        "play",
        "pause",
        "play-pause",
        "stop",
        "seek",
        "volume",
        "shuffle",
        "repeat",
        // Phase 2
        "consume",
        "autoplay",
        "private",
        "clear-queue",
        "add-to-queue",
        "instant-mix",
        "remove-from-queue",
        "switch-view",
        "layout",
        "focus-pane",
        "pane-tab",
        "love",
        "rate",
        // Server queue sync (OpenSubsonic indexBasedQueue)
        "queue-push",
        "queue-pull",
        // Navigation
        "nav-up",
        "nav-down",
        "enter",
        "selection",
        // Desktop notification
        "now-playing",
        // Window
        "show",
        // Layout
        "theater",
        "zoom",
        // Visualizer
        "preset",
        // Saved accounts
        "accounts",
        "switch-account",
    ]
    .into_iter()
    .collect();

    let actual: BTreeSet<&str> = crate::update::IPC_KNOWN_COMMANDS.iter().copied().collect();

    assert_eq!(
        actual, expected,
        "macro-generated KNOWN_COMMANDS drifted from the documented catalog \
         (extra/missing verbs are the symmetric difference of the two sets)"
    );
}

/// CLI arg routing is macro-driven via `IPC_CLI_ARGS`. Adding a verb that
/// takes an arg without using `act_str` would silently land it in
/// `IPC_CLI_ARGS` as `None`, so the CLI would forward `Value::Null` and the
/// server would always return `invalid_args`. This pins the exact set of
/// verbs the CLI knows how to wrap and which arg name it forwards, so a
/// future macro-row drift trips a test. Every arg-taking verb now forwards
/// its positional verbatim as a string — the server-side closure owns
/// parsing, which is what lets `seek`, `volume` and `rate` all take a
/// leading `+`/`-`.
#[test]
fn cli_args_const_lists_every_arg_taking_verb() {
    use std::collections::BTreeMap;

    let actual: BTreeMap<&str, &str> = crate::update::IPC_CLI_ARGS
        .iter()
        .filter_map(|(verb, spec)| spec.map(|arg| (*verb, arg)))
        .collect();

    let expected: BTreeMap<&str, &str> = [
        ("seek", "position"),
        ("volume", "value"),
        ("switch-view", "view"),
        ("layout", "layout"),
        ("focus-pane", "direction"),
        ("pane-tab", "direction"),
        ("rate", "delta"),
        ("preset", "action"),
        ("switch-account", "account"),
        ("zoom", "step"),
    ]
    .into_iter()
    .collect();

    assert_eq!(
        actual, expected,
        "macro-generated CLI_ARGS drifted from the documented arg-taking set"
    );
}

#[test]
fn seek_accepts_an_absolute_position_and_echoes_it() {
    let resp = drive_with_args("seek", json!({"position": "42.5"}));
    assert_eq!(resp.request_id, 7);
    assert_eq!(resp.data, Some(json!({ "position": 42.5 })));
    assert!(resp.error.is_none());
}

#[test]
fn seek_reads_a_json_number_by_its_decimal_text() {
    // A raw-socket client or an older CLI still sends `{"position": 30}`.
    // The act_str arm reads a JSON number by its decimal text so those keep
    // working, as an absolute seek.
    let resp = drive_with_args("seek", json!({"position": 30}));
    assert!(resp.error.is_none());
    assert_eq!(resp.data, Some(json!({ "position": 30.0 })));
}

#[test]
fn seek_accepts_relative_offsets_and_echoes_the_offset() {
    // Relative answers `{"offset": ±N}` — the honest "what was dispatched"
    // shape, because the landing point is not known synchronously (`status`
    // has it).
    let resp = drive_with_args("seek", json!({"position": "+10"}));
    assert!(resp.error.is_none());
    assert_eq!(resp.data, Some(json!({ "offset": 10.0 })));

    let resp = drive_with_args("seek", json!({"position": "-5"}));
    assert!(resp.error.is_none());
    assert_eq!(resp.data, Some(json!({ "offset": -5.0 })));
}

/// The reply alone: that no seek goes out is `state::seek`'s
/// `a_zero_relative_request_dispatches_nothing`.
#[test]
fn a_seek_by_a_zero_offset_is_no_error() {
    for raw in ["+0", "-0"] {
        let resp = drive_with_args("seek", json!({ "position": raw }));
        assert!(
            resp.error.is_none(),
            "{raw}: a zero offset is a no-op, not an error"
        );
        assert_eq!(resp.data, Some(json!({ "offset": 0.0 })));
    }
}

#[test]
fn seek_rejects_values_that_are_not_a_finite_number() {
    for raw in ["", "+", "-", "abc", "1:30", "nan", "inf", "-inf"] {
        let resp = drive_with_args("seek", json!({ "position": raw }));
        let err = resp
            .error
            .unwrap_or_else(|| panic!("{raw}: must be rejected"));
        assert_eq!(err.code, "invalid_args", "{raw}");
    }
}

#[test]
fn seek_during_radio_returns_unavailable_error_not_a_false_echo() {
    // handle_seek no-ops on radio playback, so the verb must surface an error
    // rather than echo a `{"position": …}` success that never happened.
    let mut app = home_app();
    app.active_playback = crate::state::ActivePlayback::Radio(crate::state::RadioPlaybackState {
        station: nokkvi_data::types::radio_station::RadioStation {
            id: "r".into(),
            name: "n".into(),
            stream_url: "u".into(),
            home_page_url: None,
            cover_art: None,
        },
        icy_artist: None,
        icy_title: None,
        icy_url: None,
    });
    let (incoming, rx) = make_incoming_with_args("seek", json!({"position": 42.0}));

    let dispatched = app.update(Message::Ipc(Box::new(incoming)));
    drop(dispatched);

    let resp = rx.blocking_recv().expect("responder must fire for seek");
    assert!(resp.data.is_none());
    let err = resp.error.expect("radio seek must error");
    assert_eq!(err.code, "unavailable");
}

#[test]
fn seek_missing_arg_returns_invalid_args_error() {
    let resp = drive_with_args("seek", json!({}));
    let err = resp.error.expect("missing arg must error");
    assert_eq!(err.code, "invalid_args");
    assert!(err.message.contains("position"));
}

#[test]
fn seek_wrong_arg_type_returns_invalid_args_error() {
    let resp = drive_with_args("seek", json!({"position": "thirty"}));
    let err = resp.error.expect("non-numeric arg must error");
    assert_eq!(err.code, "invalid_args");
    assert!(err.message.contains("must be a number"));
}

#[test]
fn seek_arg_that_is_neither_string_nor_number_returns_invalid_args_error() {
    let resp = drive_with_args("seek", json!({"position": true}));
    let err = resp.error.expect("a bool must error");
    assert_eq!(err.code, "invalid_args");
    assert!(err.message.contains("position"));
}

#[test]
fn volume_accepts_absolute_string_arg_and_echoes_committed_value() {
    let resp = drive_with_args("volume", json!({"value": "0.6"}));
    assert!(resp.error.is_none());
    assert_eq!(resp.data, Some(json!({ "volume": 0.6 })));
}

#[test]
fn volume_accepts_boundary_absolutes() {
    for v in ["0", "0.0", "1", "1.0"] {
        let resp = drive_with_args("volume", json!({"value": v}));
        assert!(resp.error.is_none(), "{v}: boundary absolute must accept");
    }
}

#[test]
fn volume_echoes_where_a_step_lands() {
    // Past either end a step stops at the end; it is no error.
    for (step, echoed) in [
        ("+0.05", 0.55),
        ("-0.05", 0.45),
        ("+0.6", 1.0),
        ("-0.6", 0.0),
        ("+0", 0.5),
        ("-0", 0.5),
    ] {
        let mut app = home_app();
        app.settings.volume = 0.5;
        let resp = drive_on_with_args(&mut app, "volume", json!({ "value": step }));
        assert!(resp.error.is_none(), "{step}: {:?}", resp.error);
        assert_eq!(resp.data, Some(json!({ "volume": echoed })), "{step}");
    }
}

#[test]
fn volume_missing_arg_returns_invalid_args_error() {
    let resp = drive_with_args("volume", json!({}));
    let err = resp.error.expect("missing arg must error");
    assert_eq!(err.code, "invalid_args");
    assert!(err.message.contains("value"));
}

#[test]
fn volume_reads_a_json_number_by_its_decimal_text() {
    // Changed on purpose alongside the seek verb: the act_str arm now reads a
    // JSON number by its decimal text, so a raw-socket client sending
    // `{"value": 0.6}` is honoured instead of getting "missing required arg".
    let resp = drive_with_args("volume", json!({"value": 0.6}));
    assert!(resp.error.is_none(), "a JSON number is read as its text");
    assert_eq!(resp.data, Some(json!({ "volume": 0.6 })));
}

#[test]
fn volume_unparseable_string_returns_invalid_args_error() {
    let resp = drive_with_args("volume", json!({"value": "loud"}));
    let err = resp.error.expect("non-numeric volume must error");
    assert_eq!(err.code, "invalid_args");
    assert!(err.message.contains("must be a number"));
}

#[test]
fn volume_rejects_absolute_out_of_range() {
    for v in ["1.5", "2"] {
        let resp = drive_with_args("volume", json!({"value": v}));
        let err = resp.error.expect("out-of-range absolute must error");
        assert_eq!(err.code, "invalid_args");
        assert!(err.message.contains("out of range"));
    }
}

#[test]
fn volume_rejects_empty_value() {
    let resp = drive_with_args("volume", json!({"value": ""}));
    let err = resp.error.expect("empty value must error");
    assert_eq!(err.code, "invalid_args");
}

#[test]
fn clear_queue_responds_ok_from_any_view() {
    // The key needs the Queue on screen, the verb does not. That the queue
    // empties is `the_clear_queue_verb_empties_the_queue_from_any_view`.
    for view in [crate::View::Queue, crate::View::Albums, crate::View::Radios] {
        let mut app = home_app();
        app.current_view = view;
        let resp = drive_on(&mut app, "clear-queue");
        assert_eq!(resp.request_id, 7);
        assert!(resp.error.is_none(), "{view:?}: {:?}", resp.error);
        assert_eq!(resp.data, Some(json!({ "ok": true })), "{view:?}");
    }
}

#[test]
fn switch_view_with_valid_view_name_responds_ok() {
    for view_name in [
        "albums",
        "queue",
        "songs",
        "artists",
        "genres",
        "playlists",
        "radios",
        "harbour",
        "settings",
    ] {
        let resp = drive_with_args("switch-view", json!({"view": view_name}));
        assert!(
            resp.error.is_none(),
            "{view_name}: should be a valid view target"
        );
        assert_eq!(
            resp.data,
            Some(json!({ "view": view_name })),
            "{view_name}: should echo the view name"
        );
    }
}

#[test]
fn switch_view_missing_view_arg_returns_invalid_args_error() {
    let resp = drive_with_args("switch-view", json!({}));
    let err = resp.error.expect("missing view arg must error");
    assert_eq!(err.code, "invalid_args");
    assert!(err.message.contains("view"));
}

#[test]
fn switch_view_unknown_view_returns_invalid_args_error_listing_options() {
    let resp = drive_with_args("switch-view", json!({"view": "favorites"}));
    let err = resp.error.expect("unknown view must error");
    assert_eq!(err.code, "invalid_args");
    // The error message lists the supported names so the caller can self-correct.
    assert!(err.message.contains("favorites"));
    assert!(err.message.contains("albums"));
    assert!(err.message.contains("settings"));
}

#[test]
fn switch_view_rejects_playlist_editor_name() {
    // `playlist-editor` is `view_name(View::PlaylistEditor)`, but the editor
    // is a contextual destination, never a `switch-view` target — pinned by
    // the `ipc_switchable` carve-out so the parser derivation from View::ALL
    // can't quietly make it switchable.
    let resp = drive_with_args("switch-view", json!({"view": "playlist-editor"}));
    let err = resp.error.expect("playlist-editor must be rejected");
    assert_eq!(err.code, "invalid_args");
    assert!(err.message.contains("playlist-editor"));
}

#[test]
fn love_with_no_playing_track_returns_no_playing_track_error() {
    // A fresh app has scrobble.tracked_song_id = None, so `love` should bail
    // with a structured error rather than dispatching anything.
    let resp = drive_on(&mut home_app(), "love");
    let err = resp.error.expect("no playing track → error");
    assert_eq!(err.code, "no_playing_track");
    assert!(err.message.contains("no track"));
}

#[test]
fn love_with_playing_track_responds_ok() {
    // Plant a song_id in the scrobble state so the playing-track resolver
    // sees something live. The actual API call goes through shell_task but
    // never executes (no AppService in test_app), and the optimistic local
    // toggle has nothing to find in the empty queue — both paths are no-ops
    // at the level we're pinning here (IPC responder fires ok with no data).
    let mut app = home_app();
    app.scrobble.tracked_song_id = Some("song-123".into());
    let (incoming, rx) = make_incoming("love");

    let dispatched = app.update(Message::Ipc(Box::new(incoming)));
    drop(dispatched);

    let resp = rx.blocking_recv().expect("responder must fire for love");
    assert_eq!(resp.request_id, 7);
    // Empty queue → current_starred falls back to false, so the optimistic
    // toggle targets `loved: true` and the response echoes it.
    assert_eq!(resp.data, Some(json!({ "loved": true })));
    assert!(resp.error.is_none());
}

#[test]
fn love_pushes_an_in_window_toast() {
    // IPC curation should surface the same in-window toast the Shift+L hotkey
    // shows, so a `nokkvi love` from a WM keybind gives visible feedback.
    let mut app = home_app();
    app.scrobble.tracked_song_id = Some("song-123".into());
    app.playback.title = "Below The Waterfall Room".into();
    let (incoming, rx) = make_incoming("love");

    let dispatched = app.update(Message::Ipc(Box::new(incoming)));
    drop(dispatched);
    rx.blocking_recv().expect("responder must fire for love");

    let toast = app
        .toast
        .toasts
        .iter()
        .find(|t| t.message.contains("Starred"))
        .expect("love should push a Starred/Unstarred toast");
    assert!(
        toast.message.contains("Below The Waterfall Room"),
        "toast should name the track, got: {}",
        toast.message
    );
    assert_eq!(toast.level, nokkvi_data::types::toast::ToastLevel::Success);
}

/// A logout keeps `scrobble.tracked_song_id` (the tracker compares against it
/// after the next login), so the song is still named with nobody logged in.
/// `love` answered `{"loved":true}` and toasted while nothing was sent.
#[test]
fn love_and_rate_after_a_logout_are_refused() {
    for (verb, args) in [("love", json!({})), ("rate", json!({"delta": "+1"}))] {
        let mut app = test_app();
        assert_eq!(app.screen, crate::Screen::Login);
        app.scrobble.tracked_song_id = Some("last-song".into());
        app.playback.title = "Last Song".into();

        let (incoming, rx) = make_incoming_with_args(verb, args);
        drop(app.update(Message::Ipc(Box::new(incoming))));
        let resp = rx.blocking_recv().expect("responder must fire");

        let err = resp
            .error
            .unwrap_or_else(|| panic!("{verb}: answered {:?}", resp.data));
        assert_eq!(err.code, "unavailable", "{verb}");
        assert!(
            app.toast.toasts.is_empty(),
            "{verb}: {:?}",
            app.toast.toasts
        );
    }
}

/// During radio playback `scrobble.tracked_song_id` still names the last
/// queue song, so `love` and `rate` must refuse instead of starring or rating
/// a track that isn't the one on air.
#[test]
fn love_and_rate_during_radio_return_unavailable() {
    for (verb, args) in [("love", json!({})), ("rate", json!({"delta": "+1"}))] {
        let mut app = home_app();
        app.scrobble.tracked_song_id = Some("last-queue-song".into());
        app.playback.title = "Chillhop Music".into();
        app.active_playback =
            crate::state::ActivePlayback::Radio(crate::state::RadioPlaybackState {
                station: nokkvi_data::types::radio_station::RadioStation {
                    id: "r".into(),
                    name: "n".into(),
                    stream_url: "u".into(),
                    home_page_url: None,
                    cover_art: None,
                },
                icy_artist: None,
                icy_title: None,
                icy_url: None,
            });
        let (incoming, rx) = make_incoming_with_args(verb, args);

        let dispatched = app.update(Message::Ipc(Box::new(incoming)));
        drop(dispatched);

        let resp = rx.blocking_recv().expect("responder must fire");
        let err = resp
            .error
            .unwrap_or_else(|| panic!("{verb} must error during radio"));
        assert_eq!(err.code, "unavailable", "{verb}");
        assert!(err.message.contains("radio"), "{verb}: {}", err.message);
        assert!(
            app.toast.toasts.is_empty(),
            "{verb} must not toast a change it refused"
        );
    }
}

#[test]
fn rate_with_no_playing_track_returns_no_playing_track_error() {
    let (incoming, rx) = make_incoming_with_args("rate", json!({"delta": "+1"}));
    drop(home_app().update(Message::Ipc(Box::new(incoming))));
    let resp = rx.blocking_recv().expect("responder must fire");
    let err = resp.error.expect("no playing track → error");
    assert_eq!(err.code, "no_playing_track");
}

#[test]
fn rate_missing_arg_returns_invalid_args_error() {
    // Even with a playing track, an absent delta arg should error before
    // reaching the playing-track resolver. (Order: arg check first.)
    let mut app = home_app();
    app.scrobble.tracked_song_id = Some("song-123".into());
    let (incoming, rx) = make_incoming_with_args("rate", json!({}));

    let dispatched = app.update(Message::Ipc(Box::new(incoming)));
    drop(dispatched);

    let resp = rx.blocking_recv().expect("responder must fire");
    let err = resp.error.expect("missing arg must error");
    assert_eq!(err.code, "invalid_args");
    assert!(err.message.contains("delta"));
}

fn drive_rate_with_song(delta: &str) -> IpcResponse {
    let mut app = home_app();
    app.scrobble.tracked_song_id = Some("song-123".into());
    let (incoming, rx) = make_incoming_with_args("rate", json!({"delta": delta}));

    let dispatched = app.update(Message::Ipc(Box::new(incoming)));
    drop(dispatched);

    rx.blocking_recv().expect("responder must fire for rate")
}

#[test]
fn rate_echoes_where_a_step_lands() {
    // Past either end a step stops at the end; it is no error.
    for (step, echoed) in [
        ("+1", 4),
        ("-1", 2),
        ("+2", 5),
        ("-2", 1),
        ("+3", 5),
        ("-4", 0),
        ("+0", 3),
        ("-0", 3),
    ] {
        let mut app = home_app();
        let mut song = crate::test_helpers::make_queue_song("song-123", "Title", "Artist", "Album");
        song.rating = Some(3);
        app.library.queue_songs = vec![song].into();
        app.scrobble.tracked_song_id = Some("song-123".into());
        let resp = drive_on_with_args(&mut app, "rate", json!({ "delta": step }));
        assert!(resp.error.is_none(), "{step}: {:?}", resp.error);
        assert_eq!(resp.data, Some(json!({ "rating": echoed })), "{step}");
    }
}

#[test]
fn rate_accepts_absolute_zero_through_five() {
    for abs in ["0", "1", "2", "3", "4", "5"] {
        let resp = drive_rate_with_song(abs);
        assert!(resp.error.is_none(), "{abs}: should accept");
    }
}

#[test]
fn rate_echoes_resulting_rating() {
    // Empty queue → current_rating falls back to 0, so an absolute "4" lands
    // at 4 and the response echoes it.
    let resp = drive_rate_with_song("4");
    assert_eq!(resp.data, Some(json!({ "rating": 4 })));
    assert!(resp.error.is_none());
}

#[test]
fn rate_pushes_an_in_window_toast() {
    // IPC rating should surface the same in-window toast the rating hotkey
    // shows, so a `nokkvi rate` from a WM keybind gives visible feedback.
    let mut app = home_app();
    app.scrobble.tracked_song_id = Some("song-123".into());
    app.playback.title = "Below The Waterfall Room".into();
    app.playback.artist = "Hello Meteor".into();
    let (incoming, rx) = make_incoming_with_args("rate", json!({"delta": "4"}));

    let dispatched = app.update(Message::Ipc(Box::new(incoming)));
    drop(dispatched);
    rx.blocking_recv().expect("responder must fire for rate");

    let toast = app
        .toast
        .toasts
        .iter()
        .find(|t| t.message.contains("Rated"))
        .expect("rate should push a Rated toast");
    assert!(
        toast.message.contains("4/5"),
        "toast should show the new rating, got: {}",
        toast.message
    );
    assert!(
        toast.message.contains("Below The Waterfall Room"),
        "toast should name the track, got: {}",
        toast.message
    );
    assert_eq!(toast.level, nokkvi_data::types::toast::ToastLevel::Success);
}

#[test]
fn rate_rejects_absolute_above_five() {
    let resp = drive_rate_with_song("7");
    let err = resp.error.expect("out-of-range absolute must error");
    assert_eq!(err.code, "invalid_args");
    assert!(err.message.contains("out of range"));
}

#[test]
fn rate_rejects_non_numeric_arg() {
    let resp = drive_rate_with_song("loud");
    let err = resp.error.expect("non-numeric must error");
    assert_eq!(err.code, "invalid_args");
}

#[test]
fn rate_rejects_empty_delta() {
    let resp = drive_rate_with_song("");
    let err = resp.error.expect("empty delta must error");
    assert_eq!(err.code, "invalid_args");
}

// ============================================================================
// Server queue sync — queue-push / queue-pull
// ============================================================================

/// Without the login-time capability probe confirming `indexBasedQueue`,
/// both verbs refuse with a structured error (the CLI has no hidden-button
/// safety, so the gate lives in the verb itself).
#[test]
fn queue_sync_verbs_without_capability_return_unsupported() {
    for verb in ["queue-push", "queue-pull"] {
        let resp = drive(verb);
        assert!(resp.data.is_none(), "{verb}: no data on guard failure");
        let err = resp.error.unwrap_or_else(|| panic!("{verb} must error"));
        assert_eq!(err.code, "unsupported", "{verb}");
    }
}

fn app_with_queue_sync_capability() -> crate::Nokkvi {
    let mut app = home_app();
    app.open_subsonic_extensions = Some(std::iter::once("indexBasedQueue".to_string()).collect());
    app
}

/// A push replaces the server's copy of the queue, so it waits for the
/// whole one, from the CLI as from the button.
#[test]
fn a_queue_still_loading_is_not_pushed() {
    let mut app = app_with_queue_sync_capability();
    app.library
        .queue_songs
        .push(crate::test_helpers::make_queue_song(
            "s1", "Song", "Artist", "Album",
        ));
    app.library.start_progressive_queue_load(500);

    let (incoming, rx) = make_incoming("queue-push");
    let _ = app.update(Message::Ipc(Box::new(incoming)));
    let resp = rx.blocking_recv().expect("responder must fire");
    let err = resp.error.expect("refused");
    assert_eq!(err.code, "unavailable");

    let _ = app.update(Message::Queue(crate::views::QueueMessage::PushQueue));
    let toast = app.toast.toasts.back().expect("said");
    assert!(toast.message.contains("still loading"), "{}", toast.message);
}

/// An empty queue push is refused — an empty save would CLEAR the server's
/// stored queue (owner default: block).
#[test]
fn queue_push_with_empty_queue_returns_empty_queue_error() {
    let mut app = app_with_queue_sync_capability();
    let (incoming, rx) = make_incoming("queue-push");

    let dispatched = app.update(Message::Ipc(Box::new(incoming)));
    drop(dispatched);

    let resp = rx.blocking_recv().expect("responder must fire");
    let err = resp.error.expect("empty push must error");
    assert_eq!(err.code, "empty_queue");
}

/// During radio playback both verbs refuse: the engine position is a stream
/// offset, and a pull would fight the radio engine mode.
#[test]
fn queue_sync_verbs_during_radio_return_unavailable() {
    for verb in ["queue-push", "queue-pull"] {
        let mut app = app_with_queue_sync_capability();
        app.active_playback =
            crate::state::ActivePlayback::Radio(crate::state::RadioPlaybackState {
                station: nokkvi_data::types::radio_station::RadioStation {
                    id: "r".into(),
                    name: "n".into(),
                    stream_url: "u".into(),
                    home_page_url: None,
                    cover_art: None,
                },
                icy_artist: None,
                icy_title: None,
                icy_url: None,
            });
        let (incoming, rx) = make_incoming(verb);

        let dispatched = app.update(Message::Ipc(Box::new(incoming)));
        drop(dispatched);

        let resp = rx.blocking_recv().expect("responder must fire");
        let err = resp
            .error
            .unwrap_or_else(|| panic!("{verb} must error during radio"));
        assert_eq!(err.code, "unavailable", "{verb}");
    }
}

/// With the capability confirmed and no radio, pull dispatches (the network
/// round-trip is async — the verb echoes "dispatched", not a result).
#[test]
fn queue_pull_with_capability_dispatches() {
    let mut app = app_with_queue_sync_capability();
    let (incoming, rx) = make_incoming("queue-pull");

    let dispatched = app.update(Message::Ipc(Box::new(incoming)));
    drop(dispatched);

    let resp = rx.blocking_recv().expect("responder must fire");
    assert!(resp.error.is_none(), "pull with capability must not error");
    assert_eq!(resp.data, Some(json!({ "dispatched": "pull" })));
}

/// The push happy path: capability confirmed, non-empty queue → the verb
/// dispatches and echoes the documented `{"dispatched":"push","tracks":N}`
/// payload (pins the guard ordering: capability passes AND queue non-empty).
#[test]
fn queue_push_with_capability_and_songs_dispatches() {
    let mut app = app_with_queue_sync_capability();
    app.library.queue_songs = vec![
        crate::test_helpers::make_queue_song("s1", "Song One", "Artist", "Album"),
        crate::test_helpers::make_queue_song("s2", "Song Two", "Artist", "Album"),
    ]
    .into();
    let (incoming, rx) = make_incoming("queue-push");

    let dispatched = app.update(Message::Ipc(Box::new(incoming)));
    drop(dispatched);

    let resp = rx.blocking_recv().expect("responder must fire");
    assert!(
        resp.error.is_none(),
        "push with capability + songs must not error"
    );
    assert_eq!(
        resp.data,
        Some(json!({ "dispatched": "push", "tracks": 2 }))
    );
}

// ----------------------------------------------------------------------------
// preset — MilkDrop preset controls (the same handler as the keys and menus)
// ----------------------------------------------------------------------------

fn drive_on_with_args(app: &mut Nokkvi, command: &str, args: serde_json::Value) -> IpcResponse {
    let (incoming, rx) = make_incoming_with_args(command, args);
    drop(app.update(Message::Ipc(Box::new(incoming))));
    rx.blocking_recv()
        .unwrap_or_else(|_| panic!("responder must fire for {command} command"))
}

/// A logged-in, playing window with MilkDrop on screen showing a bundled preset.
fn milkdrop_app() -> Nokkvi {
    use crate::widgets::visualizer::milkdrop::BUNDLED_MILKDROP_PRESETS;
    let mut app = home_app();
    app.current_view = crate::View::Queue;
    app.settings.visualization_mode =
        nokkvi_data::types::player_settings::VisualizationMode::Milkdrop;
    app.playback.playing = true;
    app.milkdrop.library = nokkvi_data::services::milkdrop_presets::PresetLibrary::new(
        BUNDLED_MILKDROP_PRESETS,
        std::path::Path::new("/nonexistent/nokkvi-ipc-tests"),
        nokkvi_data::services::milkdrop_presets::Curation::default(),
    );
    app.milkdrop.shared.mark_mounted();
    let (name, _) = BUNDLED_MILKDROP_PRESETS[0];
    app.milkdrop.current = Some(name.to_string());
    app.milkdrop.on_screen = Some(name.to_string());
    app
}

#[test]
fn preset_every_subcommand_answers_in_milkdrop_mode() {
    for action in [
        "next",
        "previous",
        "lock",
        "unlock",
        "favorite",
        "unfavorite",
        "hide",
    ] {
        let mut app = milkdrop_app();
        // Something to go back to, so `previous` has work to do.
        let (earlier, _) = crate::widgets::visualizer::milkdrop::BUNDLED_MILKDROP_PRESETS[1];
        app.milkdrop.history.push(earlier.to_string());
        let resp = drive_on_with_args(&mut app, "preset", json!({ "action": action }));
        let data = resp
            .data
            .unwrap_or_else(|| panic!("`preset {action}` must answer: {:?}", resp.error));
        assert!(data.get("preset").is_some(), "`preset {action}`: {data}");
        assert!(data.get("locked").is_some(), "`preset {action}`: {data}");
    }
}

#[test]
fn preset_lock_and_favorite_are_explicit_not_toggles() {
    let mut app = milkdrop_app();
    let name = app.milkdrop.on_screen.clone().expect("seeded");
    for _ in 0..2 {
        let resp = drive_on_with_args(&mut app, "preset", json!({ "action": "lock" }));
        assert_eq!(
            resp.data.and_then(|d| d.get("locked").cloned()),
            Some(json!(true))
        );
        let _ = drive_on_with_args(&mut app, "preset", json!({ "action": "favorite" }));
        assert!(app.milkdrop.library.is_favorite(&name));
    }
    let _ = drive_on_with_args(&mut app, "preset", json!({ "action": "unlock" }));
    assert!(!app.milkdrop.locked);
    let _ = drive_on_with_args(&mut app, "preset", json!({ "action": "unfavorite" }));
    assert!(!app.milkdrop.library.is_favorite(&name));
}

#[test]
fn preset_refuses_on_login_and_outside_milkdrop_mode() {
    // Everything but the session is there, so nothing else can refuse.
    let mut login = milkdrop_app();
    login.screen = crate::Screen::Login;
    let resp = drive_on_with_args(&mut login, "preset", json!({ "action": "lock" }));
    assert_eq!(resp.error.expect("login refuses").code, "unavailable");
    assert!(!login.milkdrop.locked);

    let mut app = home_app();
    let resp = drive_on_with_args(&mut app, "preset", json!({ "action": "next" }));
    let err = resp.error.expect("Bars mode refuses");
    assert_eq!(err.code, "unavailable");
    assert!(err.message.contains("MilkDrop"), "{}", err.message);
}

#[test]
fn preset_rejects_an_unknown_action_listing_the_words() {
    let mut app = milkdrop_app();
    let resp = drive_on_with_args(&mut app, "preset", json!({ "action": "sideways" }));
    let err = resp.error.expect("unknown word refused");
    assert_eq!(err.code, "invalid_args");
    assert!(err.message.contains("unfavorite"), "{}", err.message);
}

#[test]
fn status_reports_the_milkdrop_preset() {
    let mut app = milkdrop_app();
    let name = app.milkdrop.on_screen.clone();
    let resp = drive_on(&mut app, "status");
    let data = resp.data.expect("status data");
    assert_eq!(data.get("visualizer"), Some(&json!("milkdrop")));
    assert_eq!(data.get("preset"), Some(&json!(name)));
}

#[test]
fn preset_previous_and_next_refuse_when_there_is_nothing_to_show() {
    let mut app = milkdrop_app();
    let resp = drive_on_with_args(&mut app, "preset", json!({ "action": "previous" }));
    assert_eq!(
        resp.error.expect("empty history refuses").code,
        "unavailable"
    );

    let mut app = milkdrop_app();
    let names: Vec<String> = app
        .milkdrop
        .library
        .entries()
        .iter()
        .map(|e| e.name.clone())
        .collect();
    for name in &names {
        app.milkdrop.library.hide(name);
    }
    let resp = drive_on_with_args(&mut app, "preset", json!({ "action": "next" }));
    assert_eq!(
        resp.error.expect("nothing eligible refuses").code,
        "unavailable"
    );
}

#[test]
fn preset_answers_report_the_preset_on_screen_like_status() {
    let mut app = milkdrop_app();
    let shown = app.milkdrop.on_screen.clone();
    let resp = drive_on_with_args(&mut app, "preset", json!({ "action": "next" }));
    let data = resp.data.expect("next answers");
    assert_eq!(data.get("preset"), Some(&json!(shown)));
    assert!(data.get("loading").and_then(|v| v.as_str()).is_some());
}

#[test]
fn seek_on_a_live_transcode_returns_unavailable() {
    // A song the server transcodes on the fly can't seek; the verb says so
    // rather than echo a position the engine will never reach.
    let mut app = home_app();
    app.playback.seekable = false;
    for raw in ["42", "+10"] {
        let resp = drive_on_with_args(&mut app, "seek", json!({ "position": raw }));
        let err = resp
            .error
            .unwrap_or_else(|| panic!("{raw}: must be refused"));
        assert_eq!(err.code, "unavailable", "{raw}");
        assert!(resp.data.is_none(), "{raw}");
    }
}

/// The verb's refusal says why in the toast's words: a smaller copy nokkvi
/// asked for on a server that can't seek in one, or a format the server
/// chose on its own.
#[test]
fn a_refused_seek_says_why_in_the_toasts_words() {
    for (requested_transcode, why) in [
        (true, "Can't seek in a smaller copy on this server"),
        (
            false,
            "Can't seek: your server is choosing this song's format",
        ),
    ] {
        let mut app = home_app();
        app.playback.seekable = false;
        app.playback.stream.requested_transcode = requested_transcode;

        let resp = drive_on_with_args(&mut app, "seek", json!({ "position": "42" }));

        let err = resp.error.expect("refused");
        assert_eq!(err.code, "unavailable");
        assert_eq!(err.message, why, "requested: {requested_transcode}");
    }
}

#[test]
fn seek_on_a_transcode_the_engine_reopens_is_dispatched() {
    // With `transcodeOffset` the engine seeks a transcode nokkvi asked for
    // by reopening it at an offset, and reports it seekable: the verb seeks.
    let mut app = home_app();
    app.playback.seekable = true;
    app.playback.live_transcode = true;
    for (raw, key) in [("42", "position"), ("+10", "offset")] {
        let resp = drive_on_with_args(&mut app, "seek", json!({ "position": raw }));
        assert!(resp.error.is_none(), "{raw}: {:?}", resp.error);
        assert!(
            resp.data
                .as_ref()
                .is_some_and(|data| data.get(key).is_some()),
            "{raw}: {:?}",
            resp.data
        );
    }
}

/// Under the Trawl modal a verb does what its key would there: it acts only
/// where the key gate admits its twin (`ActiveModal::takes_action`), and each
/// verb's twin is admitted exactly when the verb acts. Walks every action, so
/// a new verb routed through `key_gate_instead` is held to the same rule.
#[test]
fn trawl_verbs_follow_the_key_gate() {
    use nokkvi_data::types::hotkey_config::HotkeyAction as A;

    use crate::update::{ipc::key_gate_instead, modals::ActiveModal};

    let mut app = home_app();
    let _ = app.handle_trawl_modal(crate::widgets::trawl_modal::TrawlModalMessage::Open);
    assert_eq!(app.top_modal(), Some(ActiveModal::Trawl));
    let verb_twins = [
        A::SlotListUp,
        A::SlotListDown,
        A::Activate,
        A::AddToQueue,
        A::RemoveFromQueue,
    ];
    for &action in A::ALL.iter().chain(A::RESERVED) {
        let verb_acts = key_gate_instead(&mut app, action, json!({})).is_none();
        let key_taken = ActiveModal::Trawl.takes_action(action);
        if verb_twins.contains(&action) {
            assert_eq!(verb_acts, key_taken, "{action:?}");
        } else {
            assert!(
                !verb_acts || key_taken,
                "{action:?} acts where its key can't"
            );
        }
    }
}

/// The `selection` record and the `add-to-queue` reply name the highlighted
/// row, the one Shift+A enqueues. A click under Stable Viewport highlights a
/// row off the viewport's centre, and a find-and-expand pins its target to the
/// top slot, where the arrow keys then walk it; both replies used to name the
/// viewport's centre instead (2026-10-16: the reply said "DJ Smokey" while the
/// queue got the pinned row three above it).
#[test]
fn selection_and_the_add_reply_name_the_highlighted_row() {
    use crate::{test_helpers::make_artist, views::ArtistsMessage, widgets::SlotListPageMessage};

    const ROWS: usize = 20;
    let artists: Vec<_> = (0..ROWS)
        .map(|i| make_artist(&format!("a{i}"), &format!("Artist {i}")))
        .collect();
    let slot = |app: &mut Nokkvi, msg: SlotListPageMessage| {
        let _ = app.update(Message::Artists(ArtistsMessage::SlotList(msg)));
    };
    let check = |app: &mut Nokkvi, row: usize, case: &str| {
        let name = format!("Artist {row}");
        let selection = drive_on(app, "selection").data;
        assert_eq!(
            selection.as_ref().and_then(|d| d.get("name")),
            Some(&json!(name)),
            "{case}: selection"
        );
        assert_eq!(
            app.artists_page.common.get_queue_target_indices(ROWS),
            vec![row],
            "{case}: Shift+A adds the highlighted row"
        );
        assert_eq!(
            drive_on(app, "add-to-queue").data,
            Some(json!({ "added": name })),
            "{case}: the add reply"
        );
    };

    // A click two rows below the viewport's centre.
    let mut app = home_app();
    app.current_view = crate::View::Artists;
    app.library.artists.set_from_vec(artists.clone());
    slot(&mut app, SlotListPageMessage::NavigateDown);
    let centre = app
        .artists_page
        .common
        .get_center_item_index(ROWS)
        .expect("a viewport centre");
    let clicked = centre + 2;
    slot(
        &mut app,
        SlotListPageMessage::SetOffset(clicked, iced::keyboard::Modifiers::default()),
    );
    check(&mut app, clicked, "click");

    // A find-and-expand pin on row 10 (the viewport sits below it, the
    // target in the top slot), walked up two rows by the arrow keys.
    let mut app = home_app();
    app.current_view = crate::View::Artists;
    app.library.artists.set_from_vec(artists);
    let list = &mut app.artists_page.common.slot_list;
    list.set_offset(13, ROWS);
    list.pin_selected(10, ROWS);
    slot(&mut app, SlotListPageMessage::NavigateUp);
    slot(&mut app, SlotListPageMessage::NavigateUp);
    let highlighted = app
        .artists_page
        .common
        .slot_list
        .selected_offset
        .expect("the pin walks with the viewport");
    assert_eq!(highlighted, 8);
    check(&mut app, highlighted, "pin");
}

// ----------------------------------------------------------------------------
// status — the stream that plays
// ----------------------------------------------------------------------------

/// The tick of a requested Opus transcode that seeks by reopening.
fn reopening_opus_tick() -> crate::app_message::PlaybackStateUpdate {
    use nokkvi_data::audio::{StreamDelivery, engine::SeekKind};
    crate::app_message::PlaybackStateUpdate {
        sample_rate: 48_000,
        seekable: true,
        live_transcode: true,
        stream_origin: crate::state::StreamOrigin::Transcode,
        stream_status: crate::state::StreamStatus {
            codec: Some("opus".to_owned()),
            live_bitrate: 131,
            delivery: Some(StreamDelivery::Unsized),
            seek_kind: SeekKind::Reopen,
            requested_transcode: true,
            ..crate::state::StreamStatus::default()
        },
        ..super::playback::make_playback_update()
    }
}

/// `status` names the stream that plays, beside the track: the decoded
/// codec, the decoder's live bitrate, the sample rate, how the bytes arrive,
/// whether it is the song's own file, and whether and how it seeks. The
/// live-test evidence reads these.
#[test]
fn status_reports_the_stream_that_plays() {
    let mut app = test_app();
    let _ = app.handle_playback_state_updated(reopening_opus_tick());

    let data = drive_on(&mut app, "status")
        .data
        .expect("status must carry data");

    assert_eq!(data.get("codec"), Some(&json!("opus")));
    assert_eq!(data.get("bitrate"), Some(&json!(131)));
    assert_eq!(data.get("sample_rate"), Some(&json!(48_000)));
    assert_eq!(data.get("delivery"), Some(&json!("unsized")));
    assert_eq!(data.get("origin"), Some(&json!("transcode")));
    assert_eq!(data.get("seekable"), Some(&json!(true)));
    assert_eq!(data.get("seek_kind"), Some(&json!("reopen")));
}

/// The song's own file, seeking within its bytes.
#[test]
fn status_reports_a_file_that_seeks_in_ranges() {
    use nokkvi_data::audio::{StreamDelivery, engine::SeekKind};
    let mut app = test_app();
    let _ = app.handle_playback_state_updated(crate::app_message::PlaybackStateUpdate {
        stream_status: crate::state::StreamStatus {
            codec: Some("flac".to_owned()),
            live_bitrate: 905,
            delivery: Some(StreamDelivery::Sized),
            seek_kind: SeekKind::Range,
            ..crate::state::StreamStatus::default()
        },
        ..super::playback::make_playback_update()
    });

    let data = drive_on(&mut app, "status").data.expect("data");

    assert_eq!(data.get("delivery"), Some(&json!("sized")));
    assert_eq!(data.get("origin"), Some(&json!("file")));
    assert_eq!(data.get("seek_kind"), Some(&json!("range")));
    assert_eq!(data.get("seekable"), Some(&json!(true)));
}

/// A transcode the server forced on its own can't seek: `seekable` false,
/// `seek_kind` "none".
#[test]
fn status_reports_a_transcode_that_cannot_seek() {
    use nokkvi_data::audio::{StreamDelivery, engine::SeekKind};
    let mut app = test_app();
    let _ = app.handle_playback_state_updated(crate::app_message::PlaybackStateUpdate {
        seekable: false,
        live_transcode: true,
        stream_origin: crate::state::StreamOrigin::Transcode,
        stream_status: crate::state::StreamStatus {
            codec: Some("mp3".to_owned()),
            delivery: Some(StreamDelivery::Unsized),
            seek_kind: SeekKind::None,
            ..crate::state::StreamStatus::default()
        },
        ..super::playback::make_playback_update()
    });

    let data = drive_on(&mut app, "status").data.expect("data");

    assert_eq!(data.get("seekable"), Some(&json!(false)));
    assert_eq!(data.get("seek_kind"), Some(&json!("none")));
}

/// With nothing loaded there is no stream to describe.
#[test]
fn status_with_nothing_loaded_names_no_stream() {
    let data = drive("status").data.expect("data");

    assert_eq!(data.get("codec"), Some(&serde_json::Value::Null));
    assert_eq!(data.get("bitrate"), Some(&json!(0)));
    assert_eq!(data.get("delivery"), Some(&serde_json::Value::Null));
    assert_eq!(data.get("origin"), Some(&json!("unknown")));
    assert_eq!(data.get("seekable"), Some(&json!(false)));
    assert_eq!(data.get("seek_kind"), Some(&json!("none")));
}

/// After Stop nothing plays, so there is no stream to describe: the
/// stopped track's codec, delivery and seek kind are not reported beside a
/// bitrate of 0. Paused, the stream is still there.
#[test]
fn status_after_stop_names_no_stream() {
    let mut app = test_app();
    let _ = app.handle_playback_state_updated(crate::app_message::PlaybackStateUpdate {
        playing: false,
        paused: false,
        ..reopening_opus_tick()
    });

    let data = drive_on(&mut app, "status").data.expect("data");

    assert_eq!(data.get("state"), Some(&json!("stopped")));
    assert_eq!(data.get("codec"), Some(&serde_json::Value::Null));
    assert_eq!(data.get("bitrate"), Some(&json!(0)));
    assert_eq!(data.get("sample_rate"), Some(&json!(0)));
    assert_eq!(data.get("delivery"), Some(&serde_json::Value::Null));
    assert_eq!(data.get("origin"), Some(&json!("unknown")));
    assert_eq!(data.get("seekable"), Some(&json!(false)));
    assert_eq!(data.get("seek_kind"), Some(&json!("none")));

    let _ = app.handle_playback_state_updated(crate::app_message::PlaybackStateUpdate {
        playing: false,
        paused: true,
        ..reopening_opus_tick()
    });
    let data = drive_on(&mut app, "status").data.expect("data");
    assert_eq!(data.get("state"), Some(&json!("paused")));
    assert_eq!(data.get("codec"), Some(&json!("opus")));
    assert_eq!(data.get("seek_kind"), Some(&json!("reopen")));
}

/// A tick on which the engine does not describe the song yet (a skip's
/// decoder building) keeps the origin the last tick found, as the badge
/// does.
#[test]
fn status_keeps_the_origin_through_a_pending_tick() {
    let mut app = test_app();
    let _ = app.handle_playback_state_updated(reopening_opus_tick());
    let _ = app.handle_playback_state_updated(crate::app_message::PlaybackStateUpdate {
        stream_origin: crate::state::StreamOrigin::Pending,
        ..reopening_opus_tick()
    });

    let data = drive_on(&mut app, "status").data.expect("data");

    assert_eq!(data.get("origin"), Some(&json!("transcode")));
}

// ----------------------------------------------------------------------------
// accounts / switch-account — the saved accounts, and the same switch the
// login screen and the account switcher send (`handle_accounts`)
// ----------------------------------------------------------------------------

const LOCAL: &str = "http://localhost:4533";
const DEMO: &str = "https://demo.navidrome.org";

fn saved_owner(server_url: &str, username: &str) -> nokkvi_data::credentials::SessionOwner {
    nokkvi_data::credentials::SessionOwner {
        server_url: server_url.to_owned(),
        username: username.to_owned(),
    }
}

fn saved_account(
    server_url: &str,
    username: &str,
    session: nokkvi_data::accounts::SavedSessionState,
) -> nokkvi_data::accounts::SavedAccount {
    nokkvi_data::accounts::SavedAccount {
        server_url: server_url.to_owned(),
        username: username.to_owned(),
        session,
    }
}

/// The login screen with three saved accounts: `foogs` and `guest` on the
/// local server with sessions good for years, and `demo` whose session is
/// gone. The form shows `demo`, as after a launch that logged it out.
fn app_with_saved_accounts() -> Nokkvi {
    use nokkvi_data::accounts::SavedSessionState;
    let mut app = test_app();
    drop(
        app.handle_accounts(crate::app_message::AccountsMessage::Loaded(vec![
            saved_account(LOCAL, "foogs", SavedSessionState::Until(i64::MAX)),
            saved_account(DEMO, "demo", SavedSessionState::None),
            saved_account(LOCAL, "guest", SavedSessionState::Until(i64::MAX)),
        ])),
    );
    app.login_page.server_url = DEMO.to_owned();
    app.login_page.username = "demo".to_owned();
    app
}

/// The same app on the home screen, logged in as `username` (no backend:
/// the verbs only read the screen and the active account).
fn logged_in_with_saved_accounts(server_url: &str, username: &str) -> Nokkvi {
    let mut app = app_with_saved_accounts();
    app.screen = crate::Screen::Home;
    app.main_window_id = Some(iced::window::Id::unique());
    app.accounts.active = Some(saved_owner(server_url, username));
    app.login_page.server_url = server_url.to_owned();
    app.login_page.username = username.to_owned();
    app
}

fn switch_account(app: &mut Nokkvi, account: &str) -> IpcResponse {
    drive_on_with_args(app, "switch-account", json!({ "account": account }))
}

/// What a refused `switch-account` must leave alone: the screen, the account
/// in use and the login form.
fn switch_state(app: &Nokkvi) -> (crate::Screen, bool, String, String, bool) {
    (
        app.screen,
        app.accounts.active.is_some(),
        app.login_page.server_url.clone(),
        app.login_page.username.clone(),
        app.login_page.login_in_progress,
    )
}

#[test]
fn accounts_on_a_fresh_app_lists_none() {
    let resp = drive_on(&mut test_app(), "accounts");

    assert!(resp.error.is_none());
    assert_eq!(
        resp.data,
        Some(json!({
            "current": null,
            "screen": "login",
            "busy": false,
            "accounts": [],
        }))
    );
}

/// The full record, so a key nobody meant to send (a token, a credential)
/// fails it: the server URL and the username are all an account shows.
#[test]
fn accounts_lists_every_saved_account_in_order_with_the_one_in_use() {
    let mut app = logged_in_with_saved_accounts(LOCAL, "guest");

    let data = drive_on(&mut app, "accounts").data.expect("a record");

    assert_eq!(
        data,
        json!({
            "current": "guest@localhost:4533",
            "screen": "home",
            "busy": false,
            "accounts": [
                {
                    "account": "foogs@localhost:4533",
                    "username": "foogs",
                    "server": LOCAL,
                    "current": false,
                    "password_needed": false,
                },
                {
                    "account": "demo@demo.navidrome.org",
                    "username": "demo",
                    "server": DEMO,
                    "current": false,
                    "password_needed": true,
                },
                {
                    "account": "guest@localhost:4533",
                    "username": "guest",
                    "server": LOCAL,
                    "current": true,
                    "password_needed": false,
                },
            ],
        })
    );
}

/// "password needed" is judged against now, not against whenever the list
/// last loaded: a saved JWT can run out while the app sits there.
#[test]
fn accounts_judges_password_needed_against_now() {
    use nokkvi_data::accounts::SavedSessionState;
    let mut app = test_app();
    drop(
        app.handle_accounts(crate::app_message::AccountsMessage::Loaded(vec![
            saved_account(LOCAL, "foogs", SavedSessionState::Until(1)),
        ])),
    );
    // As of the epoch the JWT (out at 1 s) was still good.
    app.accounts.as_of = 0;

    let data = drive_on(&mut app, "accounts").data.expect("a record");

    assert_eq!(
        data["accounts"][0]["password_needed"],
        json!(true),
        "{data}"
    );
}

#[test]
fn accounts_reports_busy_while_a_login_runs() {
    let mut app = app_with_saved_accounts();
    app.login_page.login_in_progress = true;

    let data = drive_on(&mut app, "accounts").data.expect("a record");

    assert_eq!(data["busy"], json!(true), "{data}");
    assert_eq!(data["screen"], json!("login"), "{data}");
}

/// A ready account from the login screen: the same resume a row click
/// starts, so the form is busy and names that account.
#[test]
fn switch_account_on_the_login_screen_resumes_a_ready_account() {
    let mut app = app_with_saved_accounts();

    let resp = switch_account(&mut app, "foogs@localhost:4533");

    assert!(resp.error.is_none(), "{:?}", resp.error);
    assert_eq!(
        resp.data,
        Some(json!({ "account": "foogs@localhost:4533", "switch": "resuming" }))
    );
    assert_eq!(app.screen, crate::Screen::Login);
    assert!(app.login_page.login_in_progress);
    assert_eq!(app.login_page.server_url, LOCAL);
    assert_eq!(app.login_page.username, "foogs");
}

/// An account whose session is gone lands on the form, filled in, for its
/// password. Nothing is in flight.
#[test]
fn switch_account_to_one_that_needs_its_password_fills_the_form() {
    let mut app = app_with_saved_accounts();
    app.login_page.server_url = LOCAL.to_owned();
    app.login_page.username = "foogs".to_owned();

    let resp = switch_account(&mut app, "demo@demo.navidrome.org");

    assert_eq!(
        resp.data,
        Some(json!({ "account": "demo@demo.navidrome.org", "switch": "password-needed" }))
    );
    assert!(!app.login_page.login_in_progress);
    assert_eq!(app.login_page.server_url, DEMO);
    assert_eq!(app.login_page.username, "demo");
}

/// With the window closed to the tray, a switch that ends at the login form
/// brings the window back: nobody could type the password. One that resumes
/// leaves it closed, until the server turns the saved session down.
#[test]
fn switch_account_from_the_tray_shows_a_form_that_waits_for_a_password() {
    use crate::app_message::LoginFailure;

    let closed = || {
        let mut app = logged_in_with_saved_accounts(LOCAL, "foogs");
        app.main_window_id = None;
        app.tray_window_hidden = true;
        app
    };

    let mut app = closed();
    let resp = switch_account(&mut app, "demo@demo.navidrome.org");
    let data = resp.data.expect("a record");
    assert_eq!(data["switch"], json!("password-needed"));
    assert_eq!(app.screen, crate::Screen::Login);
    assert!(!app.tray_window_hidden, "a window is opening");

    for failure in [
        LoginFailure::SessionEnded,
        LoginFailure::PasswordNeeded,
        LoginFailure::Failed("no answer".to_owned()),
    ] {
        let mut app = closed();
        let resp = switch_account(&mut app, "guest@localhost:4533");
        let data = resp.data.expect("a record");
        assert_eq!(data["switch"], json!("resuming"));
        assert!(app.tray_window_hidden, "nothing to type yet");

        let _ = app.handle_login_result(Err(failure.clone()));
        assert!(!app.tray_window_hidden, "{failure:?}");
    }

    // An open window stays the one there is.
    let mut app = logged_in_with_saved_accounts(LOCAL, "foogs");
    let id = app.main_window_id;
    drop(switch_account(&mut app, "demo@demo.navidrome.org"));
    assert_eq!(app.main_window_id, id);
}

/// The account in use is named however it is spelled, and the reply gives
/// the label `accounts` lists.
#[test]
fn switch_account_to_the_account_in_use_changes_nothing() {
    let mut app = logged_in_with_saved_accounts(LOCAL, "foogs");
    let before = switch_state(&app);

    let resp = switch_account(&mut app, "FOOGS@LocalHost:4533");

    assert_eq!(
        resp.data,
        Some(json!({ "account": "foogs@localhost:4533", "switch": "current" }))
    );
    assert_eq!(switch_state(&app), before);
    assert_eq!(app.screen, crate::Screen::Home);
}

#[test]
fn switch_account_to_an_unknown_name_lists_the_saved_ones() {
    let mut app = app_with_saved_accounts();
    let before = switch_state(&app);

    let resp = switch_account(&mut app, "nobody@localhost:4533");

    assert!(resp.data.is_none());
    let err = resp.error.expect("no such account");
    assert_eq!(err.code, "not_found");
    assert!(
        err.message.contains("no saved account by that name"),
        "{}",
        err.message
    );
    for label in [
        "foogs@localhost:4533",
        "demo@demo.navidrome.org",
        "guest@localhost:4533",
    ] {
        assert!(err.message.contains(label), "{label}: {}", err.message);
    }
    assert_eq!(switch_state(&app), before);
    assert!(app.toast.toasts.is_empty(), "the reply says it");
}

#[test]
fn switch_account_with_nothing_saved_says_so() {
    let mut app = test_app();

    let err = switch_account(&mut app, "foogs@localhost:4533")
        .error
        .expect("no such account");

    assert_eq!(err.code, "not_found");
    assert!(
        err.message.contains("no accounts are saved"),
        "{}",
        err.message
    );
}

#[test]
fn switch_account_to_a_name_that_is_not_user_at_server_is_invalid() {
    for raw in ["foogs", "@localhost:4533", "foogs@", ""] {
        let mut app = app_with_saved_accounts();
        let before = switch_state(&app);

        let resp = switch_account(&mut app, raw);

        let err = resp.error.expect("not an account name");
        assert_eq!(err.code, "invalid_args", "{raw:?}");
        assert!(
            err.message.contains("user@server"),
            "{raw:?}: {}",
            err.message
        );
        assert_eq!(switch_state(&app), before, "{raw:?}");
    }
}

#[test]
fn switch_account_without_an_account_arg_is_invalid() {
    let mut app = app_with_saved_accounts();

    let err = drive_on_with_args(&mut app, "switch-account", json!({}))
        .error
        .expect("the arg is required");

    assert_eq!(err.code, "invalid_args");
}

/// One host over http and https: the bare host names both, the full URL
/// names one.
#[test]
fn switch_account_to_an_ambiguous_name_asks_for_the_full_url() {
    use nokkvi_data::accounts::SavedSessionState;
    let mut app = test_app();
    drop(
        app.handle_accounts(crate::app_message::AccountsMessage::Loaded(vec![
            saved_account(LOCAL, "foogs", SavedSessionState::Until(i64::MAX)),
            saved_account(
                "https://localhost:4533",
                "foogs",
                SavedSessionState::Until(i64::MAX),
            ),
        ])),
    );
    let before = switch_state(&app);

    let err = switch_account(&mut app, "foogs@localhost:4533")
        .error
        .expect("two accounts answer to it");

    assert_eq!(err.code, "ambiguous");
    assert!(err.message.contains("full URL"), "{}", err.message);
    assert_eq!(switch_state(&app), before);

    let resp = switch_account(&mut app, "foogs@https://localhost:4533");

    assert_eq!(
        resp.data,
        Some(json!({ "account": "foogs@localhost:4533", "switch": "resuming" }))
    );
    assert_eq!(app.login_page.server_url, "https://localhost:4533");
}

/// One login, resume or switch at a time, as the login screen's rows.
#[test]
fn switch_account_while_a_login_runs_is_busy() {
    let mut app = app_with_saved_accounts();
    app.login_page.login_in_progress = true;
    let before = switch_state(&app);

    let err = switch_account(&mut app, "foogs@localhost:4533")
        .error
        .expect("a login is running");

    assert_eq!(err.code, "busy");
    assert_eq!(switch_state(&app), before, "the form is not touched");
}

/// A username can hold an `@`; a host cannot, so the name splits at the
/// last one. The CLI forwards the positional untouched.
#[test]
fn switch_account_takes_a_username_that_holds_an_at() {
    use nokkvi_data::accounts::SavedSessionState;
    assert_eq!(
        crate::build_ipc_cli_args("switch-account", Some("me@home@localhost:4533")),
        json!({ "account": "me@home@localhost:4533" })
    );
    let mut app = test_app();
    drop(
        app.handle_accounts(crate::app_message::AccountsMessage::Loaded(vec![
            saved_account(LOCAL, "me@home", SavedSessionState::Until(i64::MAX)),
        ])),
    );

    let resp = switch_account(&mut app, "me@home@localhost:4533");

    assert_eq!(
        resp.data,
        Some(json!({ "account": "me@home@localhost:4533", "switch": "resuming" }))
    );
    assert_eq!(app.login_page.username, "me@home");
}

/// From the home screen the switch ends the running session the way the
/// switcher's does (the screen, the account in use, the session's late
/// results) and starts the other account's resume.
#[test]
fn switch_account_from_the_home_screen_tears_the_session_down() {
    // `reset_session_state` clears the static SSE slot.
    let _sse = super::sse_slot_guard();
    let mut app = logged_in_with_saved_accounts(DEMO, "demo");
    let generation = app.session_generation.current();

    let resp = switch_account(&mut app, "foogs@localhost:4533");

    assert_eq!(
        resp.data,
        Some(json!({ "account": "foogs@localhost:4533", "switch": "resuming" }))
    );
    assert_eq!(app.screen, crate::Screen::Login);
    assert_eq!(app.accounts.active, None);
    assert!(app.login_page.login_in_progress);
    assert_eq!(app.login_page.username, "foogs");
    assert!(!app.session_generation.accepts(generation));
}

/// From the home screen to an account that needs its password: the session
/// ends, and the handler's toast says why the login form is back.
#[test]
fn switch_account_from_the_home_screen_to_a_password_needed_one() {
    let _sse = super::sse_slot_guard();
    let mut app = logged_in_with_saved_accounts(LOCAL, "foogs");

    let resp = switch_account(&mut app, "demo@demo.navidrome.org");

    assert_eq!(
        resp.data,
        Some(json!({ "account": "demo@demo.navidrome.org", "switch": "password-needed" }))
    );
    assert_eq!(app.screen, crate::Screen::Login);
    assert_eq!(app.accounts.active, None);
    assert!(!app.login_page.login_in_progress);
    assert_eq!(app.login_page.server_url, DEMO);
    assert_eq!(app.toast.toasts.len(), 1);
}

/// After a switch the next `accounts` reads what it started.
#[test]
fn accounts_after_a_switch_reports_it_running() {
    let _sse = super::sse_slot_guard();
    let mut app = logged_in_with_saved_accounts(DEMO, "demo");
    drop(switch_account(&mut app, "foogs@localhost:4533"));

    let data = drive_on(&mut app, "accounts").data.expect("a record");

    assert_eq!(data["current"], json!(null), "{data}");
    assert_eq!(data["screen"], json!("login"), "{data}");
    assert_eq!(data["busy"], json!(true), "{data}");
}

#[test]
fn status_names_the_account_in_use() {
    let data = drive("status").data.expect("data");
    assert_eq!(data.get("account"), Some(&json!(null)), "logged out");

    let mut app = logged_in_with_saved_accounts(LOCAL, "guest");
    let data = drive_on(&mut app, "status").data.expect("data");
    assert_eq!(data.get("account"), Some(&json!("guest@localhost:4533")));
}

/// A login reloads the saved list after it lands, so a brand-new account is
/// in use a moment before it is listed. Its status names it all the same.
#[test]
fn status_names_an_account_in_use_before_the_list_has_it() {
    let mut app = home_app();
    app.accounts.active = Some(saved_owner("https://music.example.com/navidrome/", "new"));

    let data = drive_on(&mut app, "status").data.expect("data");

    assert_eq!(
        data.get("account"),
        Some(&json!("new@music.example.com/navidrome"))
    );
    let data = drive_on(&mut app, "accounts").data.expect("a record");
    assert_eq!(data["current"], json!("new@music.example.com/navidrome"));
}

// ============================================================================
// zoom (the Interface Scale)
// ============================================================================

#[test]
fn zoom_steps_and_sets_the_interface_scale() {
    let mut app = home_app();

    let resp = drive_on_with_args(&mut app, "zoom", serde_json::json!({ "step": "in" }));
    assert!(resp.error.is_none(), "{resp:?}");
    assert_eq!(resp.data, Some(serde_json::json!({ "scale": 110 })));

    let resp = drive_on_with_args(&mut app, "zoom", serde_json::json!({ "step": "150%" }));
    assert_eq!(resp.data, Some(serde_json::json!({ "scale": 150 })));
    assert!((app.settings.ui_scale - 1.5).abs() < 1e-4);

    let resp = drive_on_with_args(&mut app, "zoom", serde_json::json!({ "step": "reset" }));
    assert_eq!(resp.data, Some(serde_json::json!({ "scale": 100 })));
}

#[test]
fn zoom_refuses_a_bad_step_and_the_login_screen() {
    let mut app = home_app();
    for bad in ["sideways", "300", "49", ""] {
        let resp = drive_on_with_args(&mut app, "zoom", serde_json::json!({ "step": bad }));
        assert_eq!(
            resp.error.as_ref().map(|e| e.code.as_str()),
            Some("invalid_args"),
            "{bad:?}: {resp:?}"
        );
    }
    assert!((app.ui_scale() - 1.0).abs() < 1e-4);

    let mut login = test_app();
    let resp = drive_on_with_args(&mut login, "zoom", serde_json::json!({ "step": "in" }));
    assert_eq!(
        resp.error.as_ref().map(|e| e.code.as_str()),
        Some("unavailable")
    );
}

/// A station playing with the stream's ICY artist and title; the tick has put
/// the station's name in the title and left the artist blank.
fn app_on_a_station(icy_artist: Option<&str>, icy_title: Option<&str>) -> Nokkvi {
    let mut app = test_app();
    app.scrobble.tracked_song_id = Some("q1".into());
    app.active_playback = crate::state::ActivePlayback::Radio(crate::state::RadioPlaybackState {
        station: nokkvi_data::types::radio_station::RadioStation {
            id: "r1".into(),
            name: "Night FM".into(),
            stream_url: "http://example.invalid/stream".into(),
            home_page_url: None,
            cover_art: None,
        },
        icy_artist: icy_artist.map(str::to_owned),
        icy_title: icy_title.map(str::to_owned),
        icy_url: None,
    });
    app.playback.title = "Night FM".into();
    app.playback.artist = String::new();
    app
}

/// `status` names a station's track as MPRIS does, and the station apart.
#[test]
fn status_on_a_station_names_the_streams_track_and_the_station() {
    let mut app = app_on_a_station(Some("Stream Artist"), Some("Stream Title"));

    let data = drive_on(&mut app, "status").data.expect("data");

    assert_eq!(data.get("title"), Some(&json!("Stream Title")));
    assert_eq!(data.get("artist"), Some(&json!("Stream Artist")));
    assert_eq!(data.get("station"), Some(&json!("Night FM")));
}

#[test]
fn status_on_a_station_naming_no_track_gives_its_name_as_the_title() {
    let mut app = app_on_a_station(None, None);

    let data = drive_on(&mut app, "status").data.expect("data");

    assert_eq!(data.get("title"), Some(&json!("Night FM")));
    assert_eq!(data.get("artist"), Some(&json!("")));
    assert_eq!(data.get("station"), Some(&json!("Night FM")));
}

#[test]
fn status_for_a_queue_song_names_no_station() {
    let mut app = test_app();
    app.scrobble.tracked_song_id = Some("q1".into());
    app.playback.title = "Queued".into();
    app.playback.artist = "Queue Artist".into();

    let data = drive_on(&mut app, "status").data.expect("data");

    assert_eq!(data.get("title"), Some(&json!("Queued")));
    assert_eq!(data.get("artist"), Some(&json!("Queue Artist")));
    assert_eq!(data.get("station"), Some(&serde_json::Value::Null));
}

/// The verbs that only name a message, and the message.
#[test]
fn a_verb_sends_the_message_it_is_named_for() {
    use crate::{
        View,
        app_message::{NavigationMessage, PlaybackMessage, SlotListMessage},
        test_session::ready,
    };

    let sent = |command, args| ready(home_app().update(verb(command, args)));
    let none = serde_json::Value::Null;

    let next = sent("next", none.clone());
    assert!(
        matches!(next[..], [Message::Playback(PlaybackMessage::NextTrack)]),
        "{next:?}"
    );
    let previous = sent("previous", none.clone());
    assert!(
        matches!(
            previous[..],
            [Message::Playback(PlaybackMessage::PrevTrack)]
        ),
        "{previous:?}"
    );
    let up = sent("nav-up", none.clone());
    assert!(
        matches!(up[..], [Message::SlotList(SlotListMessage::NavigateUp)]),
        "{up:?}"
    );
    let down = sent("nav-down", none);
    assert!(
        matches!(down[..], [Message::SlotList(SlotListMessage::NavigateDown)]),
        "{down:?}"
    );
    for (name, view) in [("queue", View::Queue), ("artists", View::Artists)] {
        let switch = sent("switch-view", json!({ "view": name }));
        assert!(
            matches!(switch[..], [Message::Navigation(NavigationMessage::SwitchView(to))] if to == view),
            "{name}: {switch:?}"
        );
    }
}

#[test]
fn volume_with_a_sign_is_a_step_from_the_volume_now() {
    use crate::{app_message::PlaybackMessage, test_session::ready};

    for (step, expected) in [("+0.05", 0.55), ("-0.05", 0.45), ("0.05", 0.05)] {
        let mut app = home_app();
        app.settings.volume = 0.5;
        let sent = ready(app.update(verb("volume", json!({ "value": step }))));
        let [Message::Playback(PlaybackMessage::VolumeCommitted(volume))] = sent[..] else {
            panic!("{step}: {sent:?}");
        };
        assert!((volume - expected).abs() < 0.001, "{step}: {volume}");
    }
}

#[test]
fn rate_with_a_sign_is_a_step_from_the_rating_now() {
    use crate::test_session::Session;

    for (step, expected) in [("+1", "4"), ("-1", "2"), ("1", "1")] {
        let mut session = Session::start();
        session.queue(1, 0);
        session.app.scrobble.tracked_song_id = Some("s0".to_owned());
        let mut rows = Vec::clone(&session.app.library.queue_songs);
        rows[0].rating = Some(3);
        session.app.library.queue_songs = rows.into();
        session.send(verb("rate", json!({ "delta": step })));
        let rated = session.asked("setRating");
        assert_eq!(rated.len(), 1, "{step}");
        assert_eq!(rated[0].param("id").as_deref(), Some("s0"), "{step}");
        assert_eq!(
            rated[0].param("rating").as_deref(),
            Some(expected),
            "{step}"
        );
    }
}

/// The key needs the Queue on screen; the verb does not.
#[test]
fn the_clear_queue_verb_empties_the_queue_from_any_view() {
    let mut session = crate::test_session::Session::start();
    session.queue(3, 0);
    session.app.current_view = crate::View::Albums;
    session.follow(verb("clear-queue", serde_json::Value::Null));
    session.until("the queue is empty", |s| s.queued().is_empty());
}
