//! Dispatcher for IPC requests routed in via [`Message::Ipc`].
//!
//! # Where the macro lives
//!
//! `define_commands!` (below) sits here, in the iced UI crate, even though
//! `~/nokkvi-new-feats.md` §14C originally placed it under
//! `nokkvi-ipc/src/commands.rs`. The macro inputs include
//! `Message::Playback(PlaybackMessage::NextTrack)`-style references that name
//! types from this crate's `Message` enum, so a `nokkvi-ipc`-resident macro
//! would either need heavy parameterization or would force `nokkvi-ipc` to
//! depend on iced — breaking the [`nokkvi_ipc`] structural invariant.
//!
//! The wire-protocol envelope types (`IpcRequest` / `IpcResponse`)
//! that *are* the cross-crate contract live in `nokkvi-ipc::protocol` where
//! they belong. The dispatch macro is an internal convenience and can move
//! later if the shape evolves (e.g. once `nokkvi-ipc` learns about a
//! `Dispatch` trait callers can implement).
//!
//! # How it dispatches
//!
//! Each command row maps to one of five arm shapes. Every success carries a
//! JSON `data` payload so a verb can never succeed silently (the MPD "no
//! command is silent" discipline): mutating verbs echo their resulting state,
//! the rest send `{"ok": true}`.
//!
//! - `respond (<payload>)` — synchronous reply with a const JSON payload (no
//!   app access). The responder is filled in and `Task::none()` is returned.
//!   Used by `ping`'s `"pong"`.
//! - `dispatch (<Message>)` — fire-and-forget. The responder gets an
//!   `{"ok": true}` acknowledgement and the message is queued via
//!   [`Task::done`] for the normal update loop. Use this for verbs whose
//!   result is genuinely async at dispatch time (e.g. `next`/`previous` — the
//!   new track lands later) and whose side-effects belong on the regular
//!   pipeline.
//! - `act (<closure>)` — closure receives `&mut Nokkvi`, returns
//!   `Result<(Task<Message>, serde_json::Value), (&'static str, String)>`. On
//!   `Ok((task, data))` the responder gets `data` and the task is returned; on
//!   `Err((code, message))` the responder gets an error response and
//!   `Task::none()`. Use this for verbs that need direct app-state access and
//!   take no named arg — including the toggle/transport verbs, which call the
//!   real handler and then read the resulting state back into `data` (the
//!   `PlaybackMessage` arms are 1:1 handler wrappers, so calling the handler
//!   directly loses no side-effects).
//! - `act_str (<arg_name>, <closure>)` — `act` with an auto-extracted text
//!   arg. Closure receives `&mut Nokkvi` and `&str` and returns the same
//!   `(Task, data)` result, so it can echo the resulting value and gate on
//!   app state (e.g. `seek` rejects radio playback). Missing-arg returns
//!   `invalid_args` before the closure runs; a JSON number is read by its
//!   decimal text, so raw-socket clients and older CLIs keep working.
//!   **Use this** whenever a verb takes a single named arg — it (a) keeps the
//!   closure focused, (b) lets the macro publish the CLI arg name, which
//!   prevents the macro/CLI-parser drift class that plagued earlier designs,
//!   and (c) leaves the `+`/`-` prefix intact for relative values.
//!
//! ## Decision rule (which arm shape to pick)
//!
//! 1. **No args, result genuinely async at dispatch time** → `dispatch`
//!    (acks `{"ok": true}`).
//! 2. **No args, const compute-and-return payload (no app access)** →
//!    `respond`.
//! 3. **Single arg, needs `&mut Nokkvi`** → `act_str`. The closure gets the
//!    arg's text and owns parsing, which is what lets a verb accept a
//!    `+`/`-` prefix for a relative value.
//! 4. **No args but needs `&mut Nokkvi` (gate-bypass / app-state read /
//!    resulting-state echo)** → `act` with `|app|`.
//! 5. **Multiple args or a complex arg shape** → `act` with manual extraction
//!    from `incoming.request.args`. Document the arg names in the verb's
//!    catalog entry; the CLI side will need a matching `build_ipc_cli_args`
//!    arm (drift risk — minimize this case).
//!
//! Per-row arg groups are parenthesized so the macro can capture them as a
//! single token tree (`:tt`) and re-destructure them in the inner @arm
//! rules — `:expr` metavars can't be re-matched after forwarding.
//!
//! Unknown verbs return a structured `unknown_command` error response.
//!
//! # What a verb needs
//!
//! Every row carries a required `needs` token, and there is no default:
//!
//! - `none`: works on the login screen too (`ping`, `status`, `private`,
//!   `now-playing`, `show`, `accounts`, `switch-account`);
//! - `session`: signed in (every other verb): with nobody logged in
//!   `shell_task` drops the work, and a verb that went ahead answered success
//!   for work never sent;
//! - `window`: signed in with the window open, not closed to the tray
//!   (`theater`).
//!
//! The macro checks it once, before the verb's body runs, through
//! `Nokkvi::unmet` (`update/needs.rs`, the check MPRIS and the tray make
//! too). A verb whose needs are not met answers `unavailable` with
//! `"<verb> needs a signed-in session"` or `"<verb> needs an open window"`.
//!
//! # Single source of truth for CLI arg routing
//!
//! Alongside `KNOWN_COMMANDS`, the macro emits `CLI_ARGS` — a const slice
//! of `(verb, Option<(arg_name, CliArgType)>)` pairs. `main.rs`'s
//! [`crate::build_ipc_cli_args`] looks up the verb in `CLI_ARGS` to decide
//! how to wrap the positional CLI string before forwarding. That eliminates
//! the per-verb match arms a previous design relied on, and with them the
//! drift risk of "added a new verb to the macro, forgot to register its
//! CLI arg name."
//!
//! # Verb catalog
//!
//! Every success carries a JSON `data` payload — the `data column` below is the
//! exact shape the CLI prints (compact JSON; a bare `respond` string prints
//! unquoted). Mutating verbs echo their resulting (optimistic) state; `status`
//! reports ground-truth.
//!
//! | Verb          | Arm shape | `data` on success / notes                      |
//! |---------------|-----------|------------------------------------------------|
//! | `ping`        | respond   | `"pong"` (bare string).                        |
//! | `status`      | act       | `{state,title,artist,station,album,position,`  |
//! |               |           | `duration,volume,random,repeat,consume,`       |
//! |               |           | `autoplay,private,theater,player,bar,bar_host,`|
//! |               |           | `visualizer,preset,codec,bitrate,sample_rate,` |
//! |               |           | `delivery,origin,seekable,seek_kind,account}`  |
//! |               |           | — pure read. Seven describe the stream that    |
//! |               |           | plays: decoded codec (null with nothing open), |
//! |               |           | the decoder's live kbps (0 until a packet; a   |
//! |               |           | reopen starts it over), `delivery` `sized` /   |
//! |               |           | `unsized` / `live` (null), `origin` `file` /   |
//! |               |           | `transcode` / `unknown`, `seek_kind` `range` / |
//! |               |           | `reopen` / `none`. `account` is the account in |
//! |               |           | use as `user@host`, null logged out.           |
//! | `next`        | dispatch  | `{"ok":true}`; `NextTrack` (new track async).  |
//! | `previous`    | dispatch  | `{"ok":true}`; `PrevTrack` (new track async).  |
//! | `play`        | act       | `{"state":…}`; calls `handle_play`.            |
//! | `pause`       | act       | `{"state":"paused"}`; calls `handle_pause`.    |
//! | `play-pause`  | act       | `{"state":…}`; calls `handle_toggle_play`.     |
//! | `stop`        | act       | `{"state":"stopped"}`; calls `handle_stop`.    |
//! | `seek`        | act_str   | `{"position":N}` absolute, or `{"offset":±N}`  |
//! |               |           | relative; arg `position` (seconds). `"+N"`/    |
//! |               |           | `"-N"` seeks relative to the current position, |
//! |               |           | `"N"` is absolute. `unavailable` during radio  |
//! |               |           | and on a live transcode the engine can't       |
//! |               |           | reopen at an offset.                           |
//! | `volume`      | act_str   | `{"volume":N}`; arg `value`. `"+N"`/`"-N"`     |
//! |               |           | (delta, clamped 0.0..=1.0) or `"N"` absolute  |
//! |               |           | (0.0..=1.0, rejected if out of range). Routes |
//! |               |           | through `VolumeCommitted` (bypasses throttle).|
//! | `shuffle`     | act       | `{"random":bool}`; calls `handle_toggle_random`.|
//! | `repeat`      | act       | `{"repeat":"off"\|"one"\|"queue"}`; cycles.     |
//! | `consume`     | act       | `{"consume":bool}`; calls `handle_toggle_consume`.|
//! | `autoplay`    | act       | `{"autoplay":bool}`; calls `handle_toggle_autoplay`.|
//! | `private`     | act       | `{"private":bool}`; `handle_toggle_private_mode`.|
//! | `clear-queue` | act       | `{"ok":true}`; `clear_queue_action()` (gate-free).|
//! |               |           | Acts in Theater Mode too (whole queue, no row). |
//! | `add-to-queue`| act       | `{"added":name\|null}`; enqueue the focused item|
//! |               |           | (Shift+A); `"Trawl mix"` under the Trawl modal; |
//! |               |           | null when nothing is added. ‡                  |
//! | `instant-mix` | act       | `{"building":bool}`; the row menus' Instant Mix |
//! |               |           | on the focused item (Ctrl+M); false with        |
//! |               |           | nothing to mix from or a build running. ‡       |
//! | `remove-from-queue` | act | `{"removed":name\|null}`; remove the centered    |
//! |               |           | queue song (Ctrl+D); `not_in_queue_view` error |
//! |               |           | outside the queue view. ‡                      |
//! | `switch-view` | act_str   | `{"view":name}`; arg `view`, any name that     |
//! |               |           | `switchable_view_names()` yields (`--help`     |
//! |               |           | lists them). Invalid → `invalid_args`.         |
//! | `layout`      | act_str   | `{layout,editing,active,focus,main,panes:[..]}`|
//! |               |           | arg `layout`: a built-in layout's key, a spec  |
//! |               |           | (`row(60, main, queue)`), `edit` (toggle the   |
//! |               |           | editor) or `show`. Each pane lists its panel,  |
//! |               |           | view, focus and window rectangle; `panes` is   |
//! |               |           | empty while one view fills the content area.   |
//! |               |           | `unavailable` on Login; a spec that can't be   |
//! |               |           | read → `invalid_args` with the reason.         |
//! | `focus-pane`  | act_str   | the `layout` reply; arg `direction`: `left`,   |
//! |               |           | `right`, `up`, `down` (the Ctrl+Arrow keys).   |
//! | `pane-tab`    | act_str   | the `layout` reply; arg `direction`: `next`,   |
//! |               |           | `prev` (Ctrl+Tab, Ctrl+Shift+Tab).             |
//! | `nav-up`      | act       | `{"ok":true}`; move focused list up (async). ‡ |
//! | `nav-down`    | act       | `{"ok":true}`; move focused list down (async).‡|
//! | `enter`       | act       | `{"ok":true}`; activate centered item. ‡       |
//! | `selection`   | act       | `{view,kind,name,artist,rating,starred}` of    |
//! |               |           | the centered item; `kind:null` if nothing      |
//! |               |           | rateable (a playlist or genre parent keeps its |
//! |               |           | `name`). Read.                                 |
//! | `love`        | act       | `{"loved":bool}`; toggle star on playing track.|
//! |               |           | `no_playing_track` error if nothing playing.   |
//! |               |           | `unavailable` during radio. `null` while the   |
//! |               |           | server is asked first (a song queued from      |
//! |               |           | Stats, the History or a mix whose marks aren't |
//! |               |           | read yet); how that ends is said in the window.|
//! | `rate`        | act_str   | `{"rating":0..5}`; arg `delta` `"+N"`/`"-N"`    |
//! |               |           | (delta, clamped 0..=5) or `"0".."5"` absolute. |
//! |               |           | Same playing-track rules as `love`, and `null` |
//! |               |           | as there for a delta.                          |
//! | `queue-push`  | act       | `{"dispatched":"push","tracks":N}`; save the    |
//! |               |           | queue to the server (async — failures toast).  |
//! |               |           | `unsupported` without indexBasedQueue;          |
//! |               |           | `unavailable` during radio; `empty_queue`.      |
//! | `queue-pull`  | act       | `{"dispatched":"pull"}`; restore the server's   |
//! |               |           | saved queue (cue, don't play). Same guards     |
//! |               |           | minus the empty-queue one.                     |
//! | `now-playing` | act       | `{state,title,artist,station}`; shows what     |
//! |               |           | plays as a desktop notification, whatever the  |
//! |               |           | settings and private mode say. Nulls and       |
//! |               |           | `stopped` when nothing plays; a station that   |
//! |               |           | names no track is `station` alone.             |
//! |               |           | `unavailable` without a notification service.  |
//! | `show`        | act       | `{"window":"opened"\|"already-open"\|"opening"}`;|
//! |               |           | reopen from the tray, flag an open window, or  |
//! |               |           | no-op while one is opening (`show_window`).    |
//! | `theater`     | act       | `{"theater":bool}`; toggle Theater Mode (the   |
//! |               |           | F11 entry point). `unavailable` on Login or    |
//! |               |           | while the window is closed to the tray.        |
//! | `zoom`        | act_str   | `{"scale":percent}`; arg `step`: `in`/`out`/   |
//! |               |           | `reset` (the zoom keys) or a percentage 50-200 |
//! |               |           | (`125` or `125%`). Toasts and saves like the   |
//! |               |           | keys. `unavailable` on Login; else             |
//! |               |           | `invalid_args`.                                |
//! | `preset`      | act_str   | `{"preset":on-screen\|null,"loading":name\|null,`|
//! |               |           | `"locked":bool}`; arg `action`: `next`/        |
//! |               |           | `previous`/`lock`/`unlock`/`favorite`/         |
//! |               |           | `unfavorite`/`hide` (MilkDrop). `unavailable`  |
//! |               |           | on Login, outside MilkDrop mode, when not      |
//! |               |           | playing on screen (next/previous), with no     |
//! |               |           | preset on screen, nothing eligible (next) or   |
//! |               |           | no history (previous); bad word →              |
//! |               |           | `invalid_args`.                                |
//! | `accounts`    | act       | `{current:label\|null,screen:"login"\|"home",`  |
//! |               |           | `busy,accounts:[{account,username,server,`     |
//! |               |           | `current,password_needed}]}`: the saved        |
//! |               |           | accounts in list order (`AccountsState::rows`, |
//! |               |           | judged against now). `busy` while a login,     |
//! |               |           | resume or switch runs. Never a token or a      |
//! |               |           | password. Login screen too.                    |
//! | `switch-account` | act_str | `{"account":label,"switch":"current"\|`       |
//! |               |           | `"resuming"\|"password-needed"}`; arg `account` |
//! |               |           | (`user@host` as `accounts` lists it, or        |
//! |               |           | `user@` + the full URL; split at the last `@`).|
//! |               |           | Sends `AccountsMessage::Switch` (the login     |
//! |               |           | screen's and the switcher's handler); the      |
//! |               |           | reply names what started, `accounts` reads     |
//! |               |           | the outcome. `invalid_args` (not user@server), |
//! |               |           | `not_found` (lists the saved ones),            |
//! |               |           | `ambiguous`, `busy` while a login runs.        |
//!
//! ‡ **Theater Mode.** These five verbs aim at the focused list, which Theater
//! Mode hides, so they follow their keys' `theater_key_policy` (all
//! `ExitOnly`): with no modal on top, the verb leaves theater and does NOT act,
//! and the reply is the verb's "nothing done" payload plus
//! `"theater":"exited"`: `{"ok":true,"theater":"exited"}` for the three
//! navigation verbs, `{"added":null,"theater":"exited"}` and
//! `{"removed":null,"theater":"exited"}` for the queue pair. Run the verb again
//! to act on the list that is now visible. A modal open over theater keeps
//! owning them, as it owns the keys: the navigation verbs reach the modal (the
//! MilkDrop picker) or do nothing, `add-to-queue` adds the Trawl mix, and
//! otherwise the queue pair replies with its null payload and theater stays.

use iced::Task;
use nokkvi_data::{
    accounts::{FindAccountError, SavedAccount, SavedSessionState},
    types::{ItemKind, hotkey_config::HotkeyAction},
};
use nokkvi_ipc::IpcResponse;
use serde_json::json;

use crate::{
    Nokkvi, Screen, View,
    app_message::{AccountsMessage, Message, NavigationMessage, PlaybackMessage, SlotListMessage},
    services::ipc::IpcIncoming,
    update::{modals::ActiveModal, needs::Needs, theater::TheaterKeyPolicy},
};

/// Generate the IPC dispatcher plus three companion consts that
/// `main.rs`'s argv parser reads to stay drift-free:
///
/// - `KNOWN_COMMANDS: &[&str]` — every declared verb name.
/// - `CLI_ARGS: &[(&'static str, Option<&'static str>)]` — per verb, the CLI
///   arg-name (or `None` for no-arg verbs). Every arg-taking verb forwards
///   its positional verbatim as a JSON string; the server-side closure owns
///   parsing, which is what lets `seek`, `volume` and `rate` take a leading
///   `+`/`-`.
///
/// A row is `"verb" => <arm shape> (<args>), needs <none|session|window>,
/// help ("<arg usage>", "<help text>");`. See the module-level docs for the
/// five arm shapes, the decision rule and what `needs` means.
macro_rules! define_commands {
    (
        $( $verb:literal => $kind:ident $arg:tt, needs $needs:ident, help ($usage:literal, $help:literal) ; )+ $(,)?
    ) => {
        pub(crate) const KNOWN_COMMANDS: &[&str] = &[ $( $verb ),+ ];

        /// `--help`'s verb table: the verb, its argument as shown (`""` for
        /// none) and its help text, from the same row as the handler, so a
        /// new verb cannot miss the help. `verb_help` in `main.rs` renders
        /// it and generates `switch-view`'s line from the view names.
        pub(crate) const CLI_HELP: &[(&str, &str, &str)] = &[ $( ($verb, $usage, $help) ),+ ];

        pub(crate) const CLI_ARGS: &[(&'static str, Option<&'static str>)] = &[
            $( ($verb, define_commands!(@cli_arg $kind $arg)) ),+
        ];

        pub(crate) fn handle(app: &mut Nokkvi, incoming: IpcIncoming) -> Task<Message> {
            let request_id = incoming.request.request_id;
            match incoming.request.command.as_str() {
                $(
                    $verb => {
                        // The row's `needs`, checked once for every verb:
                        // with nobody logged in `shell_task` would drop the
                        // work and the reply claim it was done.
                        if let Some(unmet) = app.unmet(define_commands!(@needs $needs)) {
                            incoming.responder.send(IpcResponse::err(
                                request_id,
                                "unavailable",
                                format!("{} {}", $verb, unmet.reason()),
                            ));
                            return Task::none();
                        }
                        define_commands!(@arm $kind $arg, incoming, request_id, app)
                    }
                )+
                other => {
                    incoming.responder.send(IpcResponse::err(
                        request_id,
                        "unknown_command",
                        format!("unknown command: {other}"),
                    ));
                    Task::none()
                }
            }
        }
    };

    // ----- A row's `needs` token -----

    (@needs none)    => { Needs::Nothing };
    (@needs session) => { Needs::Session };
    (@needs window)  => { Needs::Window };

    // ----- Per-arm CLI arg metadata (consumed by the CLI_ARGS const) -----

    (@cli_arg respond ($payload:expr))                              => { None };
    (@cli_arg dispatch ($msg:expr))                                 => { None };
    (@cli_arg act ($closure:expr))                                  => { None };
    (@cli_arg act_str ($arg_name:literal, $closure:expr))           => { Some($arg_name) };

    // ----- Per-arm dispatch bodies -----

    (@arm respond ($payload:expr), $incoming:ident, $request_id:ident, $app:ident) => {{
        let _ = &$app;
        $incoming
            .responder
            .send(IpcResponse::ok($request_id, Some($payload)));
        Task::none()
    }};

    (@arm dispatch ($msg:expr), $incoming:ident, $request_id:ident, $app:ident) => {{
        let _ = &$app;
        // Fire-and-forget verbs whose result is genuinely async at dispatch
        // time (the new track lands later): acknowledge with a content-free
        // `{"ok": true}` so the shell never sees a silent success, then queue
        // the message for the normal update loop.
        $incoming
            .responder
            .send(IpcResponse::ok($request_id, Some(json!({ "ok": true }))));
        Task::done($msg)
    }};

    (@arm act ($closure:expr), $incoming:ident, $request_id:ident, $app:ident) => {{
        let result: Result<(Task<Message>, serde_json::Value), (&'static str, String)> =
            ($closure)($app);
        match result {
            Ok((task, data)) => {
                $incoming
                    .responder
                    .send(IpcResponse::ok($request_id, Some(data)));
                task
            }
            Err((code, message)) => {
                $incoming.responder.send(IpcResponse::err(
                    $request_id,
                    code,
                    message,
                ));
                Task::none()
            }
        }
    }};

    (@arm act_str ($arg_name:literal, $closure:expr), $incoming:ident, $request_id:ident, $app:ident) => {{
        let raw = $incoming.request.args.get($arg_name).and_then(arg_as_text);
        let Some(raw) = raw else {
            $incoming.responder.send(IpcResponse::err(
                $request_id,
                "invalid_args",
                format!("missing required arg: {}", $arg_name),
            ));
            return Task::none();
        };
        let result: Result<(Task<Message>, serde_json::Value), (&'static str, String)> =
            ($closure)($app, raw.as_ref());
        match result {
            Ok((task, data)) => {
                $incoming
                    .responder
                    .send(IpcResponse::ok($request_id, Some(data)));
                task
            }
            Err((code, message)) => {
                $incoming.responder.send(IpcResponse::err(
                    $request_id,
                    code,
                    message,
                ));
                Task::none()
            }
        }
    }};
}

/// Read an `act_str` arg as text: a JSON string verbatim, a JSON number by
/// its decimal text.
///
/// The number case is a compatibility shim, not a convenience. The CLI
/// forwards every positional as a string, but a raw-socket client or an older
/// `nokkvi` binary still sends `{"position": 30}` / `{"value": 0.6}`, and
/// those should keep working rather than reading as "missing required arg".
/// Booleans, nulls, arrays and objects are `None` — there is no honest text
/// for them.
fn arg_as_text(value: &serde_json::Value) -> Option<std::borrow::Cow<'_, str>> {
    match value {
        serde_json::Value::String(s) => Some(std::borrow::Cow::Borrowed(s)),
        serde_json::Value::Number(n) => Some(std::borrow::Cow::Owned(n.to_string())),
        _ => None,
    }
}

/// Map a CLI / wire view-name to the corresponding [`View`] variant. Accepts
/// the lowercase canonical names matching the CLI surface — derived from
/// [`View::ALL`] filtered through [`ipc_switchable`], so the parser and its
/// error listing track the enum automatically. Returns the list of supported
/// names in the error message so the caller (or curious user) can
/// self-correct.
pub(crate) fn parse_view_name(name: &str) -> Result<View, String> {
    let switchable = || View::ALL.iter().copied().filter(|v| ipc_switchable(*v));
    switchable().find(|v| view_name(*v) == name).ok_or_else(|| {
        let supported: Vec<&'static str> = switchable_view_names().collect();
        format!(
            "unknown view `{name}` (expected one of: {})",
            supported.join(", ")
        )
    })
}

/// The `switch-view` names in [`View::ALL`] order: the source for the
/// parser's error listing and the `--help` text, so neither can miss a view.
pub(crate) fn switchable_view_names() -> impl Iterator<Item = &'static str> {
    View::ALL
        .iter()
        .copied()
        .filter(|v| ipc_switchable(*v))
        .map(view_name)
}

/// Whether a [`View`] is a valid `switch-view` target. Exhaustive on
/// purpose — a new view must opt in (or out) here explicitly; an enumerated
/// `matches!` would silently return `false` for new variants.
const fn ipc_switchable(view: View) -> bool {
    match view {
        View::Albums
        | View::Queue
        | View::Songs
        | View::Artists
        | View::Genres
        | View::Playlists
        | View::Radios
        | View::History
        | View::Stats
        | View::Harbour
        | View::Settings => true,
        // Contextual destination — never a switch-view target.
        View::PlaylistEditor => false,
    }
}

/// Canonical lowercase name for a [`View`] — the inverse of [`parse_view_name`]
/// (plus `playlist-editor`, which has no nav tab and isn't a `switch-view`
/// target). Used by the `selection` verb to report the focused view and by
/// [`parse_view_name`] to derive the accepted-name list.
fn view_name(view: View) -> &'static str {
    match view {
        View::Albums => "albums",
        View::Queue => "queue",
        View::Songs => "songs",
        View::Artists => "artists",
        View::Genres => "genres",
        View::Playlists => "playlists",
        View::Radios => "radios",
        View::History => "history",
        View::Stats => "stats",
        View::Harbour => "harbour",
        View::Settings => "settings",
        View::PlaylistEditor => "playlist-editor",
    }
}

/// JSON snapshot of the focused list's centered item for the `selection` verb.
/// Reuses [`Nokkvi::center_item`] — the same resolver the rating/star
/// hotkeys and the `add-to-queue` reply use — so it's accurate across every
/// list view and follows the keyboard into the browsing pane: `view` is the
/// list it read (`similar` for the Similar tab, which has no `View`). Always
/// returns the same key set so scripts see a stable schema; a `null` `kind`
/// means nothing rateable is centered. A row nothing rates (a playlist or
/// genre parent, a Harbour row) still carries its `name`; with nothing
/// centered at all (empty list, Settings, the playlist editor) every value
/// but `view` is null.
fn selection_json(app: &Nokkvi) -> serde_json::Value {
    use crate::update::hotkeys::CenterItem;
    let view = app.current_target_view().map_or("similar", view_name);
    match app.center_item() {
        Some(CenterItem::Rateable(info)) => json!({
            "view": view,
            "kind": info.kind.to_string(),
            "name": info.name,
            "artist": info.artist,
            "rating": info.rating,
            "starred": info.starred,
        }),
        // What the row draws, if it does: the keys ask the server first.
        Some(CenterItem::Unread(item)) => json!({
            "view": view,
            "kind": item.kind.to_string(),
            "name": item.name,
            "artist": item.artist,
            "rating": item.drawn.map(|mark| mark.rating),
            "starred": item.drawn.map(|mark| mark.starred),
        }),
        Some(CenterItem::Named(name)) => json!({
            "view": view,
            "kind": null,
            "name": name,
            "artist": null,
            "rating": null,
            "starred": null,
        }),
        None => json!({
            "view": view,
            "kind": null,
            "name": null,
            "artist": null,
            "rating": null,
            "starred": null,
        }),
    }
}

// VolumeCommitted bypasses the 500ms VolumeChanged throttle — discrete
// external commands (playerctl, IPC) must persist immediately so rapid
// presses don't silently drop on next launch. Mirrors the MPRIS SetVolume
// handler — the `MprisEvent::SetVolume` arm in src/update/mpris.rs::handle_mpris.
define_commands! {
    "ping"        => respond  (json!("pong")), needs none, help ("", "Probe the running instance over the IPC socket");
    // Read-only snapshot of transport + now-playing + modes. Pure read of
    // resident state (never a prediction), so it always reports ground truth.
    "status"      => act      (|app: &mut Nokkvi| Ok((Task::none(), status_json(app)))), needs none, help ("", "Print playback state, track, station, volume, modes, Theater Mode and account (JSON)");
    "next"        => dispatch (Message::Playback(PlaybackMessage::NextTrack)), needs session, help ("", "Skip to the next track in the queue");
    "previous"    => dispatch (Message::Playback(PlaybackMessage::PrevTrack)), needs session, help ("", "Return to the previous track in the queue");
    // Transport verbs call the real handler directly (the `PlaybackMessage`
    // arms in playback.rs are 1:1 wrappers, so no side-effects are lost) and
    // then read the post-handler play state back — the echoed value is exactly
    // what the player bar shows. pause/stop and the resume branches flip
    // `playback.playing`/`paused` synchronously; the cold-start branches of
    // play/play-pause start playback asynchronously and leave the flag at
    // "stopped" until the follow-up `Tick`, so those echo `{"state":"stopped"}`
    // until the async start reconciles — consistent with the UI either way.
    "play"        => act      (|app: &mut Nokkvi| {
        let task = app.handle_play();
        Ok((task, json!({ "state": app.playback.transport().ipc_token() })))
    }), needs session, help ("", "Start playback");
    "pause"       => act      (|app: &mut Nokkvi| {
        let task = app.handle_pause();
        Ok((task, json!({ "state": app.playback.transport().ipc_token() })))
    }), needs session, help ("", "Pause playback");
    "play-pause"  => act      (|app: &mut Nokkvi| {
        let task = app.handle_toggle_play();
        Ok((task, json!({ "state": app.playback.transport().ipc_token() })))
    }), needs session, help ("", "Toggle between play and pause");
    "stop"        => act      (|app: &mut Nokkvi| {
        let task = app.handle_stop();
        Ok((task, json!({ "state": app.playback.transport().ipc_token() })))
    }), needs session, help ("", "Stop playback");
    // The seek handlers no-op on radio and on a live transcode the engine
    // can't reopen at an offset (no seekable position), so guard here and
    // return an error rather than echoing a false success, in the toast's
    // words.
    //
    // Absolute answers `{"position": N}`; relative answers `{"offset": ±N}`,
    // the honest "what was dispatched" shape — the landing point is not known
    // synchronously (ask `status` for it).
    "seek"        => act_str ("position", |app: &mut Nokkvi, raw: &str| {
        if app.active_playback.is_radio() {
            return Err(("unavailable", "seek is not available during radio playback".to_string()));
        }
        if !app.seek_available() {
            return Err(("unavailable", app.playback.stream.seek_refusal().to_string()));
        }
        let request = parse_seek_arg(raw).map_err(|message| ("invalid_args", message))?;
        match request {
            crate::state::SeekRequest::Absolute(position) => {
                let task = app.handle_seek(position);
                Ok((task, json!({ "position": round_f32(position) })))
            }
            crate::state::SeekRequest::Relative(offset) => {
                let task = app.handle_seek_relative(offset);
                Ok((task, json!({ "offset": round_f32(offset) })))
            }
        }
    }), needs session, help ("<±N | N>", "Seek: ±N seconds relative, N absolute (float seconds)");
    "volume"      => act_str ("value", |app: &mut Nokkvi, raw: &str| {
        let current = app.settings.volume;
        let new = parse_volume_change(raw, current)
            .map_err(|message| ("invalid_args", message))?;
        let task = Task::done(Message::Playback(PlaybackMessage::VolumeCommitted(new)));
        Ok((task, json!({ "volume": round_f32(new) })))
    }), needs session, help ("<±N | N>", "Volume: ±N relative (clamped), N absolute in [0.0, 1.0]");
    // Toggle-only — matches WM-hotkey ergonomics. Each calls the real handler
    // (radio guard + optimistic flip + toast + async reconcile) and then reads
    // the post-flip mode back, so the echoed value is honest even on the radio
    // no-op (handler leaves the mode unchanged → we report the unchanged value).
    // Arg-taking variants (shuffle on/off, repeat off/one/queue) are deferred
    // until direct-setter PlaybackMessage variants exist. See §6 of new-feats.md.
    "shuffle"     => act      (|app: &mut Nokkvi| {
        let task = app.handle_toggle_random();
        Ok((task, json!({ "random": app.modes.random })))
    }), needs session, help ("", "Toggle shuffle (random) mode");
    "repeat"      => act      (|app: &mut Nokkvi| {
        let task = app.handle_toggle_repeat();
        Ok((task, json!({ "repeat": crate::state::repeat_token(app.modes.repeat_mode()) })))
    }), needs session, help ("", "Cycle repeat mode (off → one → queue)");
    "consume"     => act      (|app: &mut Nokkvi| {
        let task = app.handle_toggle_consume();
        Ok((task, json!({ "consume": app.modes.consume })))
    }), needs session, help ("", "Toggle consume mode (drop played tracks)");
    "autoplay"    => act      (|app: &mut Nokkvi| {
        let task = app.handle_toggle_autoplay();
        Ok((task, json!({ "autoplay": app.settings.autoplay_enabled })))
    }), needs session, help ("", "Toggle Autoplay (add similar songs when the queue runs low)");
    "private"     => act      (|app: &mut Nokkvi| {
        let task = app.handle_toggle_private_mode();
        Ok((task, json!({ "private": app.private_mode.is_on() })))
    }), needs none, help ("", "Toggle private mode (report nothing you play until it is off again)");
    // IPC bypasses handle_clear_queue's "not in queue view" gate — external
    // callers expect `nokkvi clear-queue` to clear from any view. The shared
    // clear_queue_action() lives in src/update/hotkeys/queue.rs.
    // Unlike its Shift+D key it is NOT routed through Theater Mode's key
    // policy: the key is ExitOnly because the in-window clear is gated on the
    // (hidden) queue view, but the verb clears the whole queue from anywhere
    // and aims at no row, so there is nothing hidden for it to hit by mistake.
    "clear-queue" => act      (|app: &mut Nokkvi| Ok((app.clear_queue_action(), json!({ "ok": true })))), needs session, help ("", "Empty the queue; a queue song stops, a radio station plays on");
    // Add the focused item (centered song/album/artist/genre/playlist) to the
    // queue — the in-app Shift+A hotkey. The echo is `add_to_queue_name()`,
    // which follows handle_add_to_queue's own routing: the Trawl mix under its
    // modal, else the centered row's name from the same pane-aware resolver
    // (a Similar row under browser focus, a playlist or genre parent, a
    // Harbour row), or null when nothing is added (an empty crate, or the
    // "No item selected" toast) or not yet: a row a list shows and has not
    // loaded is added once it is here. The actual enqueue and its toast run via
    // the real handler.
    "add-to-queue" => act      (|app: &mut Nokkvi| {
        if let Some(exited) =
            key_gate_instead(app, HotkeyAction::AddToQueue, json!({ "added": null }))
        {
            return Ok(exited);
        }
        let added = app.add_to_queue_name();
        let task = app.handle_add_to_queue();
        Ok((task, json!({ "added": added })))
    }), needs session, help ("", "Add the focused list item to the queue");
    // Build an Instant Mix like the focused item and play it: the in-app
    // Ctrl+M hotkey, which is the row menus' Instant Mix entry on the focused
    // row (the ticked rows when there are some, as one mix). The key gate
    // first, like its key: a modal swallows it, and in theater it leaves
    // theater without mixing a row of the hidden list. `building` says
    // whether THIS call started a build: false with nothing to mix from on
    // the focused row, or while an earlier mix is still being built. The mix
    // itself lands later, with a toast.
    "instant-mix" => act       (|app: &mut Nokkvi| {
        if let Some(exited) =
            key_gate_instead(app, HotkeyAction::InstantMix, json!({ "building": false }))
        {
            return Ok(exited);
        }
        let was_building = app.harbour.instant_mix_building;
        // The key's own way in, where a row that is not loaded yet waits.
        let key = Message::Hotkey(crate::app_message::HotkeyMessage::InstantMix);
        let task = (app.await_missing_row(&key)).unwrap_or_else(|| app.handle_instant_mix_hotkey());
        let building = !was_building && app.harbour.instant_mix_building;
        Ok((task, json!({ "building": building })))
    }), needs session, help ("", "Play a mix of songs like the focused list item");
    // Remove the focused queue song — the in-app Ctrl+D hotkey. Queue-gated:
    // the focused item only has meaning in the queue view, so this errors
    // elsewhere (unlike clear-queue, which is ungated because it needs no
    // selection). The reply names the row handle_remove_from_queue removes
    // (`queue_removal_name`, the first for a selection), the queue's even
    // while the browsing panel has the keyboard; null when the queue is empty.
    "remove-from-queue" => act (|app: &mut Nokkvi| {
        // The key gate first, like its key: a modal swallows Ctrl+D, and
        // in theater it leaves theater in any view.
        if let Some(exited) =
            key_gate_instead(app, HotkeyAction::RemoveFromQueue, json!({ "removed": null }))
        {
            return Ok(exited);
        }
        if app.current_view != View::Queue {
            return Err((
                "not_in_queue_view",
                "remove-from-queue only works in the queue view".to_string(),
            ));
        }
        let removed = app.queue_removal_name();
        let task = app.handle_remove_from_queue();
        Ok((task, json!({ "removed": removed })))
    }), needs session, help ("", "Remove the focused song, or the ticked rows, from the queue (queue view only)");
    // Switch the top-pane view. The `view` arg is required and validated
    // against the View enum before dispatch; the actual switch goes through
    // the normal NavigationMessage::SwitchView path so view-change side
    // effects (data loads, focus shifts) fire as usual. `raw` is already the
    // canonical lowercase name once parse_view_name accepts it, so echo it.
    "switch-view" => act_str ("view", |_app: &mut Nokkvi, raw: &str| {
        let view = parse_view_name(raw)
            .map_err(|message| ("invalid_args", message))?;
        let task = Task::done(Message::Navigation(NavigationMessage::SwitchView(view)));
        Ok((task, json!({ "view": raw })))
    }), needs session, help ("<v>", "Switch the top pane to <v>");
    // The pane layout. `show` reads it, `edit` toggles the layout editor, and
    // anything else is a built-in layout's key or a spec. The reply lists each
    // pane with its rectangle in window coordinates.
    "layout"      => act_str ("layout", |app: &mut Nokkvi, raw: &str| {
        let wanted = raw.trim();
        // `save <name>` keeps the layout on screen under a name, `delete
        // <name>` forgets one; a refused name is the caller's error.
        if let Some(name) = wanted.strip_prefix("save ") {
            let stored = app.save_layout_as(name).ok_or_else(|| {
                ("invalid_args", format!("can't save a layout as {:?}", name.trim()))
            })?;
            let mut reply = app.pane_layout_json();
            reply["saved_as"] = json!(stored);
            return Ok((Task::none(), reply));
        }
        if let Some(name) = wanted.strip_prefix("delete ") {
            if !app.delete_saved_layout(name) {
                return Err((
                    "invalid_args",
                    format!("no saved layout is named {:?}", name.trim()),
                ));
            }
            return Ok((Task::none(), app.pane_layout_json()));
        }
        // `rule <conditions>: <name>` adds a size rule (in place of one with
        // the same conditions); `rule clear <name>` drops that layout's.
        if let Some(rule) = wanted.strip_prefix("rule ") {
            let mut rules = app.layout_rules();
            let changed = match rule.trim().strip_prefix("clear ") {
                Some(name) => rules.clear(name),
                None => rules.put_entry(rule),
            };
            if !changed {
                return Err((
                    "invalid_args",
                    format!("not a layout rule, or no rule to clear: {:?}", rule.trim()),
                ));
            }
            app.store_layout_rules(&rules);
            let task = app.settle_auto_layout();
            return Ok((task, app.pane_layout_json()));
        }
        let task = match wanted {
            "show" | "list" => Task::none(),
            "edit" => app.handle_toggle_layout_editor(),
            wanted => {
                let layout = app
                    .layout_named(wanted)
                    .map_err(|error| ("invalid_args", error.to_string()))?;
                app.pick_pane_layout(&layout)
            }
        };
        Ok((task, app.pane_layout_json()))
    }), needs session, help ("<l>", "Set the pane layout: classic, gallery, queue-side,\nnow-playing-side, stack, columns, browser, stage or blank (one empty pane); the name of a\nlayout you saved (save <name> keeps the one on screen, delete <name>\nforgets one; rule 'w<=900: <name>' uses it at that window size, rule clear\n<name> stops); a spec like 'row(60, main, queue)',\nwhere tabs(lyrics, *now-playing, albums) puts panels in one pane as tabs and over(<pane>, player-bar), under(<pane>, nav) or\nright(<pane>, side-nav) docks a bar on a pane's edge (around the\nwhole spec: the window's edge), and now-playing:cover (or :lyrics,\n:visualizer; browsing-art too) says what a cover pane draws over its cover;\n'edit' opens the layout editor, 'show' prints the layout");
    // Move the keyboard to the pane next to the focused one (the Ctrl+Arrow keys).
    "focus-pane"  => act_str ("direction", |app: &mut Nokkvi, raw: &str| {
        use iced::widget::pane_grid::Direction;
        let direction = match raw.trim() {
            "left" => Direction::Left,
            "right" => Direction::Right,
            "up" => Direction::Up,
            "down" => Direction::Down,
            other => {
                return Err((
                    "invalid_args",
                    format!("unknown direction: {other} (left, right, up or down)"),
                ));
            }
        };
        let task = app.handle_layout(crate::app_message::LayoutMessage::FocusNeighbour(direction));
        Ok((task, app.pane_layout_json()))
    }), needs session, help ("<d>", "Move the keyboard to the pane left, right, up or down\nof the focused one (pane layouts)");
    // Step through the tabs of a pane that holds several panels (Ctrl+Tab).
    "pane-tab"    => act_str ("direction", |app: &mut Nokkvi, raw: &str| {
        let forward = match raw.trim() {
            "next" => true,
            "prev" | "previous" => false,
            other => {
                return Err((
                    "invalid_args",
                    format!("unknown direction: {other} (next or prev)"),
                ));
            }
        };
        let task = app.handle_layout(crate::app_message::LayoutMessage::CycleTab(forward));
        Ok((task, app.pane_layout_json()))
    }), needs session, help ("<d>", "Show the next or prev tab of a pane that holds several
panels (pane layouts)");
    // Slot-list navigation — the in-app Backspace/Tab/Enter hotkeys, exposed so
    // a WM keybind or script can drive the focused list without focusing the
    // window. Routed through Message::SlotList so the existing handler resolves
    // the focused pane/view and applies all guards (the top modal, roulette,
    // play gate): an open picker or Trawl takes the key, and under EQ, About,
    // Info or a dialog it does nothing, like the keyboard. The move is async (a further per-page message), so the resulting
    // center can't be echoed here — query `selection` to read where it landed.
    // In Theater Mode they leave theater instead, like their keys.
    "nav-up"      => act      (|app: &mut Nokkvi| {
        Ok(list_verb(app, HotkeyAction::SlotListUp, SlotListMessage::NavigateUp))
    }), needs session, help ("", "Move the focused list selection up (Backspace)");
    "nav-down"    => act      (|app: &mut Nokkvi| {
        Ok(list_verb(app, HotkeyAction::SlotListDown, SlotListMessage::NavigateDown))
    }), needs session, help ("", "Move the focused list selection down (Tab)");
    // Activate the centered item (Enter): plays in Queue/Songs, expands or
    // navigates in Albums/Artists/Genres/Playlists, edits a Settings row.
    "enter"       => act      (|app: &mut Nokkvi| {
        Ok(list_verb(app, HotkeyAction::Activate, SlotListMessage::ActivateCenter))
    }), needs session, help ("", "Activate the centered item (play/expand/edit)");
    // Read-only: the focused view's currently-centered item (or a null-valued
    // record when nothing is selectable — empty list, Settings, editor).
    "selection"   => act      (|app: &mut Nokkvi| Ok((Task::none(), selection_json(app)))), needs session, help ("", "Print the focused view's centered item (JSON)");
    // Toggle star on whatever's currently playing — the original seed's pain
    // ("rate from a WM hotkey without focusing the window"). Acts on
    // `Nokkvi::playing()` rather than the slot-list centered item the in-app
    // hotkey targets.
    // A logout keeps that id, which `needs session` turns away.
    "love"        => act      (|app: &mut Nokkvi| {
        let song_id = current_playing_song_id(app)?;
        if let Some(song) = playing_unread(app, &song_id) {
            let press = crate::state::MarkPress::Love { drawn: None };
            return Ok((app.press_mark(song, press), json!({ "loved": null })));
        }
        let starred = current_starred(app, &song_id);
        let loved = !starred;
        // Mirror the Shift+L hotkey's in-window toast (handle_toggle_star) so a
        // `nokkvi love` from a WM keybind gives the same visible feedback.
        let marker = if loved { "★ Starred" } else { "☆ Unstarred" };
        let label = format!("{marker}: {}", app.playback.title);
        app.toast_success(label);
        // Confirm the change with a desktop notification (opt-in), for when the
        // window is minimized / on another workspace. Acts on the playing
        // track, so its title/artist are the player-bar fields. The toggle
        // always flips the star state, so — unlike `rate` — there is no no-op
        // to guard against.
        app.notify_love_changed(&app.playback.title, &app.playback.artist, loved);
        let task = app.toggle_star_with_revert_task(song_id, ItemKind::Song, loved);
        Ok((task, json!({ "loved": loved })))
    }), needs session, help ("", "Toggle star on the currently-playing track");
    "rate"        => act_str ("delta", |app: &mut Nokkvi, raw: &str| {
        let song_id = current_playing_song_id(app)?;
        let current = current_rating(app, &song_id);
        let new_rating = parse_rating_change(raw, current)
            .map_err(|message| ("invalid_args", message))?;
        if let Some(steps) = rating_steps(raw)
            && let Some(song) = playing_unread(app, &song_id)
        {
            let press = crate::state::MarkPress::Rate { up: steps > 0 };
            let asks: Vec<_> = (0..steps.abs())
                .map(|_| app.press_mark(song.clone(), press))
                .collect();
            return Ok((Task::batch(asks), json!({ "rating": null })));
        }
        // Mirror the rating hotkey's in-window toast (handle_rating_change) so a
        // `nokkvi rate` from a WM keybind gives the same visible feedback. Acts
        // on the playing track, so its title/artist are the player-bar fields.
        let display_name = if app.playback.artist.is_empty() {
            app.playback.title.clone()
        } else {
            format!("{} - {}", app.playback.title, app.playback.artist)
        };
        app.toast_success(format!("⭐ Rated {display_name}: {new_rating}/5"));
        // Confirm the change with a desktop notification (opt-in). Unlike the
        // in-window toast, this only fires on a real transition: `rate` clamps,
        // so `nokkvi rate +1` at 5/5 (or `rate 3` while already 3) is a no-op
        // and must not push a "Rating updated" popup announcing no change.
        if new_rating as u32 != current {
            app.notify_rating_changed(&app.playback.title, &app.playback.artist, new_rating as u32);
        }
        let task = app.set_item_rating_task(song_id, ItemKind::Song, new_rating, current);
        Ok((task, json!({ "rating": new_rating })))
    }), needs session, help ("<±N | 0-5>", "Adjust playing track rating: delta (+1/-1) or 0..5");
    // Server queue sync (OpenSubsonic indexBasedQueue) — the queue header's
    // push/pull pair, exposed headless. Guarded exactly like the buttons
    // (capability + radio; the CLI has no hidden-button safety), and push
    // refuses an empty queue (an empty save CLEARS the server's stored copy).
    // The network round-trip is async, so success means "dispatched" — a
    // later failure surfaces via the in-window toast, same as the buttons.
    "queue-push"  => act      (|app: &mut Nokkvi| {
        guard_queue_sync(app)?;
        if app.library.queue_songs.is_empty() {
            return Err(("empty_queue", "queue is empty — nothing to push".to_string()));
        }
        if app.library.queue_loading_total().is_some() {
            return Err(("unavailable", "the queue is still loading".to_string()));
        }
        let tracks = app.library.queue_songs.len();
        let task = app.push_queue_task();
        Ok((task, json!({ "dispatched": "push", "tracks": tracks })))
    }), needs session, help ("", "Push the local queue to the server");
    "queue-pull"  => act      (|app: &mut Nokkvi| {
        guard_queue_sync(app)?;
        let task = app.pull_queue_task();
        Ok((task, json!({ "dispatched": "pull" })))
    }), needs session, help ("", "Replace the local queue with the server's");
    // Desktop notification: what plays, wherever the user is. Asked for, so it
    // answers with every notification setting off and in Private Mode. The
    // reply names what was sent to the desktop, not whether a daemon drew it.
    "now-playing" => act      (|app: &mut Nokkvi| {
        let Some((state, playing)) = app.show_now_playing() else {
            return Err(("unavailable", "desktop notifications are not available here".to_string()));
        };
        let (title, artist, station) =
            playing.map_or((None, None, None), crate::state::NowPlaying::names);
        Ok((Task::none(), json!({
            "state": state.ipc_token(),
            "title": title,
            "artist": artist,
            "station": station,
        })))
    }), needs none, help ("", "Show what's playing as a desktop notification with the cover");
    // Window: also the path MPRIS Raise and a bare second launch take.
    "show"        => act      (|app: &mut Nokkvi| {
        let (task, outcome) = app.show_window();
        Ok((task, json!({ "window": outcome.as_str() })))
    }), needs none, help ("", "Reopen the window from the tray, or flag it when already open");
    // Layout: the same entry point F11, the corner icon and the panel menu use.
    // `needs window`: closed to the tray, entering would greet the next window.
    "theater"     => act      (|app: &mut Nokkvi| {
        let task = app.toggle_theater();
        Ok((task, json!({ "theater": app.theater.active })))
    }), needs window, help ("", "Toggle Theater Mode (the now-playing layout, like F11)");
    // Visualizer: the MilkDrop preset controls the keys and panel menus use.
    // The zoom keys' handler: a step, or a percentage to draw at.
    "zoom"        => act_str ("step", |app: &mut Nokkvi, raw: &str| {
        let target = parse_zoom(raw, app.ui_scale()).map_err(|message| ("invalid_args", message))?;
        let task = app.zoom_to(target);
        Ok((task, json!({ "scale": nokkvi_data::types::player_settings::ui_scale_percent(app.ui_scale()) })))
    }), needs session, help ("<in|out|reset|N>", "Interface Scale: one zoom step in or out, back to\n100%, or N percent (50 to 200)");
    "preset"      => act_str ("action", |app: &mut Nokkvi, raw: &str| {
        let action = crate::update::milkdrop::PresetAction::parse(raw).ok_or_else(|| {
            (
                "invalid_args",
                format!(
                    "unknown preset action `{raw}`; expected one of: {}",
                    crate::update::milkdrop::PresetAction::WORDS.join(", ")
                ),
            )
        })?;
        app.milkdrop_ipc_control(action)
    }), needs session, help ("<action>", "MilkDrop: next, previous, lock, unlock, favorite,\nunfavorite or hide (MilkDrop visualizer mode only)");
    // Saved accounts, on the login screen and the home screen alike. The list
    // is the login screen's and the account switcher's (`AccountsState::rows`),
    // its "password needed" judged against now.
    "accounts"    => act      (|app: &mut Nokkvi| {
        app.accounts.refresh_clock();
        Ok((Task::none(), accounts_json(app)))
    }), needs none, help ("", "Print the saved accounts and the one in use (JSON)");
    // The switch a row click sends, through the same handler, so the verb
    // skips nothing the UI does. The reply names what was started; the
    // outcome lands later (`accounts` reads it).
    "switch-account" => act_str ("account", |app: &mut Nokkvi, raw: &str| switch_account(app, raw)), needs none, help ("<user@server>", "Switch to a saved account, named as `accounts` lists it");
}

/// The `zoom` verb's argument: `in` / `out` / `reset` (the keys' steps from
/// `current`), or a whole percentage from 50 to 200 (`125` or `125%`).
pub(crate) fn parse_zoom(raw: &str, current: f32) -> Result<f32, String> {
    use nokkvi_data::types::player_settings::{UI_SCALE_MAX, UI_SCALE_MIN, ZoomStep};
    let word = raw.trim().to_ascii_lowercase();
    let step = match word.as_str() {
        "in" => Some(ZoomStep::In),
        "out" => Some(ZoomStep::Out),
        "reset" => Some(ZoomStep::Reset),
        _ => None,
    };
    if let Some(step) = step {
        return Ok(step.apply(current));
    }
    let (min, max) = (
        (UI_SCALE_MIN * 100.0).round() as u32,
        (UI_SCALE_MAX * 100.0).round() as u32,
    );
    match word.trim_end_matches('%').trim().parse::<u32>() {
        Ok(percent) if (min..=max).contains(&percent) => Ok(percent as f32 / 100.0),
        _ => Err(format!(
            "unknown zoom `{raw}`; expected in, out, reset or a percentage from {min} to {max}"
        )),
    }
}

/// The `switch-account` verb: name the account the way `accounts` lists it
/// (`user@host`, or `user@` + the full URL when one host is saved over both
/// http and https), then switch to it with `AccountsMessage::Switch`.
///
/// Replies `{"account": label, "switch": "current"}` for the account in use
/// (nothing is sent), else `"resuming"` (its saved session is being resumed)
/// or `"password-needed"` (the login form is filled in for it), decided from
/// what its row shows before the handler runs. A form that waits for the user
/// brings back a window closed to the tray. Refuses while a login, resume
/// or switch runs (`busy`), which the handler would ignore without a word.
fn switch_account(
    app: &mut Nokkvi,
    raw: &str,
) -> Result<(Task<Message>, serde_json::Value), (&'static str, String)> {
    // The clock the handler judges "password needed" by, read first so the
    // reply names what the handler starts.
    app.accounts.refresh_clock();
    let account = nokkvi_data::accounts::find(&app.accounts.list, raw)
        .map_err(|error| find_account_error(&app.accounts.list, &error))?;
    let label = account.label();
    if app.accounts.is_active(account) {
        return Ok((
            Task::none(),
            json!({ "account": label, "switch": "current" }),
        ));
    }
    if app.login_page.login_in_progress {
        return Err(("busy", "a login or switch is already running".to_string()));
    }
    let started = if app.accounts.needs_password(account) {
        "password-needed"
    } else {
        "resuming"
    };
    let owner = account.owner();
    let task = app.handle_accounts(AccountsMessage::Switch(owner));
    Ok((task, json!({ "account": label, "switch": started })))
}

/// The error a `switch-account` name that fits no single account answers
/// with, in [`FindAccountError`]'s words; a name nobody has lists the ones
/// that are saved.
fn find_account_error(
    accounts: &[SavedAccount],
    error: &FindAccountError,
) -> (&'static str, String) {
    match error {
        FindAccountError::Malformed => ("invalid_args", error.to_string()),
        FindAccountError::NotFound => {
            let saved = if accounts.is_empty() {
                "no accounts are saved".to_owned()
            } else {
                let labels: Vec<String> = accounts.iter().map(SavedAccount::label).collect();
                format!("saved: {}", labels.join(", "))
            };
            ("not_found", format!("{error} ({saved})"))
        }
        FindAccountError::Ambiguous => ("ambiguous", error.to_string()),
    }
}

/// The `accounts` verb's record: the account in use, the screen, whether a
/// login, resume or switch is running, and every saved account in list
/// order. Server URL and username only: no token, credential or password.
fn accounts_json(app: &Nokkvi) -> serde_json::Value {
    let accounts: Vec<serde_json::Value> = app
        .accounts
        .rows()
        .map(|row| {
            json!({
                "account": row.account.label(),
                "username": row.account.username,
                "server": row.account.server_url,
                "current": row.current,
                "password_needed": row.needs_password,
            })
        })
        .collect();
    json!({
        "current": current_account_label(app),
        "screen": screen_token(app.screen),
        "busy": app.login_page.login_in_progress,
        "accounts": accounts,
    })
}

/// The account in use as `user@host` (`SavedAccount::label`), or `None`
/// without a session. A login reloads the saved list only after it lands, so
/// a brand-new account is in use a moment before it is listed: it is named
/// from the session's owner until then.
fn current_account_label(app: &Nokkvi) -> Option<String> {
    let active = app.accounts.active.as_ref()?;
    Some(app.accounts.find(active).map_or_else(
        || {
            SavedAccount {
                server_url: active.server_url.clone(),
                username: active.username.clone(),
                session: SavedSessionState::None,
            }
            .label()
        },
        SavedAccount::label,
    ))
}

/// `accounts`'s `screen`.
fn screen_token(screen: Screen) -> &'static str {
    match screen {
        Screen::Login => "login",
        Screen::Home => "home",
    }
}

/// The key gate of `handle_raw_key_event`, applied to a verb whose keyboard
/// twin is `twin`. Returns the task and payload the verb answers with instead
/// of acting (`idle` is its "nothing done" payload), or `None` when the verb
/// should run as usual.
///
/// The modal on top owns the keyboard, in Theater Mode or not. The navigation
/// verbs then run, because their `SlotList` route hands them to the modal (or
/// drops them) exactly as the keys; Shift+A under Trawl adds the mix, which
/// `handle_add_to_queue` routes. Any other queue verb gets `idle`, as the
/// modal gate swallows its key, and theater stays.
///
/// With no modal, Theater Mode's key policy applies: while theater is active
/// an `ExitOnly` twin leaves theater and the verb does not act; the reply is
/// `idle` with `"theater":"exited"` added.
///
/// Every twin routed here (the five list verbs and `instant-mix`) is `ExitOnly`, which
/// `list_verb_twins_are_exit_only` pins. A twin reclassified to
/// `ExitThenPerform` would need the verb to run after the exit; revisit this
/// helper before relying on that class.
pub(super) fn key_gate_instead(
    app: &mut Nokkvi,
    twin: HotkeyAction,
    mut idle: serde_json::Value,
) -> Option<(Task<Message>, serde_json::Value)> {
    if let Some(modal) = app.top_modal() {
        let routed_to_modal = matches!(
            twin,
            HotkeyAction::SlotListUp | HotkeyAction::SlotListDown | HotkeyAction::Activate
        ) || (modal == ActiveModal::Trawl
            && crate::update::modals::TRAWL_TRAY_ACTIONS.contains(&twin));
        return (!routed_to_modal).then(|| (Task::none(), idle));
    }
    if !app.theater.active {
        // No pane shows the focused view (a layout without a main pane):
        // the verb does nothing, as its key does.
        let blind = crate::update::layout::needs_a_drawn_list(twin) && !app.keyboard_has_list();
        return blind.then(|| (Task::none(), idle));
    }
    match app.theater_key_policy_here(twin) {
        TheaterKeyPolicy::ExitOnly => {
            idle["theater"] = json!("exited");
            Some((app.exit_theater(), idle))
        }
        TheaterKeyPolicy::ExitThenPerform | TheaterKeyPolicy::Passthrough => None,
    }
}

/// The three navigation verbs: the key gate first, then the slot-list
/// message the key would send, through the normal update loop
/// (async, so the reply is the content-free `{"ok":true}`).
fn list_verb(
    app: &mut Nokkvi,
    twin: HotkeyAction,
    msg: SlotListMessage,
) -> (Task<Message>, serde_json::Value) {
    key_gate_instead(app, twin, json!({ "ok": true }))
        .unwrap_or_else(|| (Task::done(Message::SlotList(msg)), json!({ "ok": true })))
}

/// Shared guard for the queue-sync verbs: the server must advertise the
/// `indexBasedQueue` extension and radio must be inactive — mirrors the
/// header buttons' visibility gate (during radio the engine position is a
/// stream offset, and a pull would fight the radio engine mode).
fn guard_queue_sync(app: &Nokkvi) -> Result<(), (&'static str, String)> {
    if !app.supports_index_based_queue() {
        return Err((
            "unsupported",
            "server does not advertise the indexBasedQueue extension".to_string(),
        ));
    }
    if app.active_playback.is_radio() {
        return Err((
            "unavailable",
            "queue sync is not available during radio playback".to_string(),
        ));
    }
    Ok(())
}

/// Resolve the song id of whatever's currently playing, returning the
/// `no_playing_track` IPC error when nothing's loaded and `unavailable`
/// during radio playback. Used by every
/// playing-track-scoped verb (`love`, `rate`, future `current` queries).
fn current_playing_song_id(app: &Nokkvi) -> Result<String, (&'static str, String)> {
    match app.playing() {
        crate::update::components::Playing::Song(song) => Ok(song.song_id.to_owned()),
        // A station has no library track to star or rate.
        crate::update::components::Playing::Station(_) => Err((
            "unavailable",
            "love and rate are not available during radio playback".to_string(),
        )),
        crate::update::components::Playing::Nothing => {
            Err(("no_playing_track", "no track is currently playing".into()))
        }
    }
}

/// Best-effort lookup of the currently-known starred state for a song id,
/// using the queue snapshot. Falls back to `false` when the song isn't in
/// the queue (rare edge case — e.g. server-side race during track change);
/// the API call still goes through, and the optimistic UI update gets
/// reverted on failure either way.
fn current_starred(app: &Nokkvi, song_id: &str) -> bool {
    app.library
        .queue_songs
        .iter()
        .find(|s| s.id == song_id)
        .is_some_and(|s| s.starred)
}

/// The playing song where its queue row's love and rating are an old copy's:
/// a verb that counts on from them asks the server first, as the keys do, and
/// answers `null` for where that ends.
fn playing_unread(app: &Nokkvi, song_id: &str) -> Option<crate::state::UnreadItem> {
    let is_unread = app.marks.is_unread_in_queue(song_id);
    let mut rows = app.library.queue_songs.iter().filter(|_| is_unread);
    let row = rows.find(|row| row.id == song_id)?;
    Some(crate::state::UnreadItem::queued(row, false))
}

/// The steps of a `rate` argument that is one (`+1`), no more than there are
/// stars.
fn rating_steps(raw: &str) -> Option<i32> {
    let raw = raw.trim();
    let steps = raw
        .starts_with(['+', '-'])
        .then(|| raw.parse::<i32>().ok())?;
    steps.map(|steps| steps.clamp(-5, 5))
}

/// Best-effort lookup of the current rating (0–5) for a song id from the
/// queue snapshot. Falls back to `0` when the song isn't in the queue.
fn current_rating(app: &Nokkvi, song_id: &str) -> u32 {
    app.library
        .queue_songs
        .iter()
        .find(|s| s.id == song_id)
        .and_then(|s| s.rating)
        .unwrap_or(0)
}

/// Round an `f32` to 3 decimal places (as `f64`) for clean JSON echoes. An
/// `f32` promoted straight to `f64` serializes its full binary tail
/// (`0.6f32` → `0.6000000238…`); volumes (0.0..=1.0) and seek positions
/// (seconds) only need 0.001 fidelity, so round before echoing.
fn round_f32(v: f32) -> f64 {
    (f64::from(v) * 1000.0).round() / 1000.0
}

/// Flat JSON snapshot for the `status` query verb: now-playing track, transport
/// state, volume, and the three playback modes — all read synchronously from
/// resident app state. Unlike the toggle verbs' optimistic echo, this reports
/// ground-truth current state and never predicts.
fn status_json(app: &Nokkvi) -> serde_json::Value {
    // After Stop nothing plays: the tick still carries the stopped track's
    // stream, which is no stream to describe.
    let transport = app.playback.transport();
    let stopped = crate::state::StreamStatus::default();
    let (stream, sample_rate) = match transport {
        crate::state::TransportState::Playing | crate::state::TransportState::Paused => {
            (&app.playback.stream, app.playback.sample_rate)
        }
        crate::state::TransportState::Stopped => (&stopped, 0),
    };
    // What plays, named as MPRIS names it: a station's stream track (its
    // name where the stream names none), with the station beside it.
    let text = app.playing_text();
    json!({
        "state": transport.ipc_token(),
        "title": text.title,
        "artist": text.artist,
        "station": app.playing().station().map(|radio| &radio.station.name),
        "album": app.playback.album,
        "position": app.playback.position,
        "duration": app.playback.duration,
        "volume": round_f32(app.settings.volume),
        "random": app.modes.random,
        "repeat": crate::state::repeat_token(app.modes.repeat_mode()),
        "consume": app.modes.consume,
        "autoplay": app.settings.autoplay_enabled,
        "private": app.private_mode.is_on(),
        "theater": app.theater.active,
        // What the player is (`card`, `bar`, `mini-player`): the pane's that
        // holds it, or the Player Style.
        "player": app.player_style().to_string(),
        // Over the Cover: where the player is (`docked`, `over-cover`) and,
        // over a cover, which one.
        "bar": app.bar_place().status_word(),
        "bar_host": match app.bar_place() {
            crate::update::bar_over_cover::BarPlace::OverCover(host) => Some(host.status_word()),
            crate::update::bar_over_cover::BarPlace::Docked => None,
        },
        "visualizer": app.settings.visualization_mode.to_string(),
        "preset": app.milkdrop.on_screen,
        // The stream that plays (the queue's track, or a station).
        "codec": stream.codec,
        "bitrate": stream.live_bitrate,
        "sample_rate": sample_rate,
        "delivery": stream.delivery.map(delivery_token),
        "origin": origin_token(stream.origin),
        "seekable": app.seek_available()
            && stream.seek_kind != nokkvi_data::audio::engine::SeekKind::None,
        "seek_kind": seek_kind_token(stream.seek_kind),
        // Which account the status belongs to (`user@host`), null logged out.
        "account": current_account_label(app),
    })
}

/// `status`'s `delivery`: how the bytes arrive.
fn delivery_token(delivery: nokkvi_data::audio::StreamDelivery) -> &'static str {
    match delivery {
        nokkvi_data::audio::StreamDelivery::Sized => "sized",
        nokkvi_data::audio::StreamDelivery::Unsized => "unsized",
        nokkvi_data::audio::StreamDelivery::Live => "live",
    }
}

/// `status`'s `origin`: the song's own file, something the server made from
/// it, or not known (a station, nothing loaded).
fn origin_token(origin: crate::state::StreamOrigin) -> &'static str {
    match origin {
        crate::state::StreamOrigin::OriginalFile => "file",
        crate::state::StreamOrigin::Transcode => "transcode",
        // A pending verdict never lands in the status (the tick keeps the
        // last one), and an unknown one is just that.
        crate::state::StreamOrigin::Unknown | crate::state::StreamOrigin::Pending => "unknown",
    }
}

/// `status`'s `seek_kind`: how a seek moves.
fn seek_kind_token(kind: nokkvi_data::audio::engine::SeekKind) -> &'static str {
    match kind {
        nokkvi_data::audio::engine::SeekKind::Range => "range",
        nokkvi_data::audio::engine::SeekKind::Reopen => "reopen",
        nokkvi_data::audio::engine::SeekKind::None => "none",
    }
}

/// Parse a seek-arg string into a [`SeekRequest`](crate::state::SeekRequest).
/// Two accepted shapes, matching `volume` and `rate`:
///
/// - **Relative**: `"+N"` / `"-N"` — move N seconds from wherever the engine
///   is. `"+0"` / `"-0"` are no-ops by construction. Past the end ends the
///   track (the engine clamps), past the start parks at 0:00.
/// - **Absolute**: `"N"` — seek to N seconds from the start.
///
/// Non-finite values are rejected rather than clamped: `nan` and `inf` are
/// typos, not intents, and the engine would silently turn them into 0 or the
/// end of the track.
fn parse_seek_arg(raw: &str) -> Result<crate::state::SeekRequest, String> {
    let raw = raw.trim();
    if raw.is_empty() {
        return Err("seek arg `position` must not be empty".into());
    }
    let parsed = raw.parse::<f32>().map_err(|_| {
        format!(
            "seek arg `position` `{raw}` must be a number of seconds, optionally \
             ±-prefixed for a relative offset"
        )
    })?;
    if !parsed.is_finite() {
        return Err(format!(
            "seek arg `position` `{raw}` must be a finite number"
        ));
    }
    let first = raw.as_bytes()[0];
    Ok(if first == b'+' || first == b'-' {
        crate::state::SeekRequest::Relative(parsed)
    } else {
        crate::state::SeekRequest::Absolute(parsed)
    })
}

/// Parse a volume-arg string into a final 0.0..=1.0 value. Two accepted shapes:
///
/// - **Delta**: `"+N"` / `"-N"` (e.g. `"+0.05"`, `"-0.1"`) — added to the
///   current volume, then clamped to the 0.0..=1.0 range. Delta clamps
///   silently rather than erroring so repeated `volume +0.05` keypresses at
///   the ceiling are a no-op instead of a stream of errors.
/// - **Absolute**: `"N"` (e.g. `"0.5"`) — replaces the current volume.
///   Out-of-range absolutes (e.g. `"1.5"`) error rather than clamp, so a
///   typo doesn't silently produce a different volume than asked.
fn parse_volume_change(raw: &str, current: f32) -> Result<f32, String> {
    let raw = raw.trim();
    if raw.is_empty() {
        return Err("volume arg `value` must not be empty".into());
    }

    let first = raw.as_bytes()[0];
    if first == b'+' || first == b'-' {
        let delta = raw.parse::<f32>().map_err(|_| {
            format!(
                "volume arg `value` `{raw}` must be a number, optionally \
                 ±-prefixed for delta"
            )
        })?;
        Ok((current + delta).clamp(0.0, 1.0))
    } else {
        let abs = raw.parse::<f32>().map_err(|_| {
            format!(
                "volume arg `value` `{raw}` must be a number, optionally \
                 ±-prefixed for delta"
            )
        })?;
        if !(0.0..=1.0).contains(&abs) {
            return Err(format!("absolute volume `{abs}` out of range (0.0..=1.0)"));
        }
        Ok(abs)
    }
}

/// Parse a rate-arg string into a final 0..=5 rating. Two accepted shapes:
///
/// - **Delta**: `"+N"` / `"-N"` — added to the current rating, clamped to
///   the 0..=5 range. `"+0"` and `"-0"` are no-ops by construction.
/// - **Absolute**: `"0"`–`"5"` — replaces the current rating outright.
///   Out-of-range absolute values (e.g. `"7"`) error rather than clamp,
///   so a typo doesn't silently produce a different rating than asked.
fn parse_rating_change(raw: &str, current: u32) -> Result<usize, String> {
    let raw = raw.trim();
    if raw.is_empty() {
        return Err("rate arg `delta` must not be empty".into());
    }

    let first = raw.as_bytes()[0];
    if first == b'+' || first == b'-' {
        let delta = raw
            .parse::<i32>()
            .map_err(|_| format!("rate arg `delta` `{raw}` must be ±integer or 0..=5"))?;
        let new = (current as i32 + delta).clamp(0, 5);
        Ok(new as usize)
    } else {
        let abs = raw
            .parse::<u32>()
            .map_err(|_| format!("rate arg `delta` `{raw}` must be ±integer or 0..=5"))?;
        if abs > 5 {
            return Err(format!("absolute rating `{abs}` out of range (0..=5)"));
        }
        Ok(abs as usize)
    }
}
