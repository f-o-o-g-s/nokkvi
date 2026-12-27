---
paths:
  - "src/update/{tests/**,tests_*.rs}"
  - "src/{test_session,test_helpers}.rs"
---

# Handler Tests: What a Handler Sends On

A handler answers with a `Task<Message>`. A test that writes `let _ = app.update(..)` drops it and passes on a handler that changes the label and does nothing else. The helpers are in `src/test_session.rs`; its top comment is the reference.

**Where one layer stops.** `Hand` (tests-widgets.md) starts at a pointer on a widget and ends at the message the widget sends. `ready` and `Session` start at a message handed to `update` and end at what the handler sends on or asks the server. A whole click is two tests that meet at that message.

| the handler... | use | assert on |
|---|---|---|
| sends the next message | `ready(task)` | the list of messages; `loaded(&sent)` for "which lists load" |
| asks the server or the player | `Session` + `send` | `asked("star")`, `streamed()`, `queued()`, `server.requests()` |
| saves a setting | `Session` + `send`, then `until` | `saved()` |
| makes the window fullscreen or gives it back | `asked_of_the_window(task)`, with `app.main_window_id` set first | `WindowAsk::ItsMode(id)`, `WindowAsk::ToBe(id, mode)` |
| only changes state | none of this | `app.…` |

**`ready(task)` stops at the first wait.** It lists what is there at once, from every part of a batch, and drops each piece of work where that first waits (a request, a timer, a file). A message that comes after an await is therefore missing, and an empty list doesn't prove the handler sends nothing. For what comes after a wait use `Session`, whose `send` runs the work to its end.

## Three to copy

```rust
/// A message sent on (`trawl_modal.rs`).
#[test]
fn a_played_mix_opens_the_queue() {
    let mut app = crate::test_helpers::home_app();
    let played = Message::TrawlModal(TrawlModalMessage::PlayMixPlayed);
    let sent = crate::test_session::ready(app.update(played));
    assert!(
        matches!(sent[..], [Message::Navigation(NavigationMessage::QueueAfterPlay)]),
        "{sent:?}"
    );
}

/// A request to the server (`star_rating.rs`, shortened).
#[test]
fn a_click_on_a_queue_rows_stars_reaches_the_server() {
    let mut session = crate::test_session::Session::start();
    session.queue(3, 0); // songs s0, s1, s2 on albums a0, a1, a2; s0 current
    session.send(Message::Queue(QueueMessage::ClickSetRating(2, 4)));
    let rated = session.asked("setRating");
    assert_eq!(rated[0].param("id").as_deref(), Some("s2"));
    assert_eq!(rated[0].param("rating").as_deref(), Some("4"));
}

/// A setting saved (`nav_tabs.rs`). Start from the value it has: a pick of
/// what is already there passes on a handler that saves nothing.
#[test]
fn a_dragged_tabs_new_place_is_saved() {
    let mut session = crate::test_session::Session::start();
    let was = session.saved().nav_tab_order;
    let item = session.app.nav_items()[0];
    session.send(Message::Navigation(NavigationMessage::MoveNavItem { item, to: 2 }));
    let now = session.app.settings.nav_tab_order.clone();
    assert_ne!(now, was, "precondition: it moved");
    session.until("the new order is saved", |s| s.saved().nav_tab_order == now);
}
```

## The rest of `Session`

- `run(|app| app.some_handler(..))` is `send` for a handler called by itself; one that returns nothing is `{ app.f(); Task::none() }`. `follow(message)` sends each answer too, for a CLI verb or a key that only names the message doing the work.
- `Session::answering(|request| (request.path == "/api/song").then(|| BODY.to_owned()))` gives JSON answers of your own; every other request gets "ok, nothing here".
- `ask(async |shell| ..)` asks the backend anything else. `session.app`, `session.shell` and `session.server` are open.
- Call handlers inside `send` or `run`, which have the runtime `shell_spawn` needs.
- Write `#[test]`: some handlers take the settings with `blocking_lock`, which panics inside `#[tokio::test]`.
- The root `update` adds work of its own, so ask a `Session`'s answers `sent.iter().any(..)`. With `ready` and no backend the exact list is fine.
- One `until` per thing saved, so the failure names it. It waits up to 10 s, then lists every request the server saw.

## Locks

The SSE slot first, then config.toml; the look needs none (code-standards.md). The reference is `ConfigFile` in `src/test_helpers.rs`.

- **config.toml**: `test_app_with_shell` holds the shared file to the test's end. A `Session` saves to a file of its own once started, but light mode, a picked theme, a sign-in and a resume still write the shared one: call `ConfigFile::hold()` ahead of the `Session`. The file goes back to what it was as the test ends.
- **A test that doesn't hold the file reads the defaults**: `load_light_mode_from_config` and `create_shared_config` return early there, so a test of what they read holds it.
- **SSE slot**: a test that reads the server-events slot back, or needs it steady, starts with `sse_slot_guard()`. Taken after config.toml it panics, because two tests with opposite orders would wait for each other forever.

## What it cannot reach

- **Sound**: `/rest/stream` is never served, so no test opens a sound device. "It plays s2" is the request for s2; crossfade, gapless and where a seek lands are the data crate's tests.
- **Focus, scroll, clipboard and window actions other than its mode** are left out of the answers.
- **Which button sends the message**: click it with `Hand`. What the whole window draws, and a pointer in it, is `Ui` (`test_helpers.rs`).
- **The media keys and the tray.** Desktop notifications are visible through `NotificationConnection::for_test()`.
