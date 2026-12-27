---
paths:
  - "src/widgets/**/*.rs"
  - "src/views/**/*.rs"
  - "src/test_helpers.rs"
---

# Click Tests: What a Widget Sends

That a click lands on the right row says nothing about what it sends. `Hand` (`src/test_helpers.rs`, its doc comment is the reference) puts a pointer on one widget and returns the messages a press sends. Use it for whatever has something to press.

**Where it stops.** `Hand` starts at a pointer on a widget and ends at the message the widget sends. `ready` and `Session` (tests-handlers.md) start at a message handed to `update` and end at what the handler sends on or asks the server. A whole click is two tests that meet at that message.

`Hand::new(&renderer, widget, (w, h))`: `(w, h)` is the room the widget gets and the window its menus open in. Every call starts on the widget as first drawn, and an open menu gets the press before the widget.

| call | presses |
|---|---|
| `click_on("Delete")` | the text that reads so |
| `click()` | the widget's middle (one lone icon) |
| `across(None)` / `down(None)` | every 6 px along the line through its middle; returns all that was sent in that order, a repeat left out |
| `across(Some("2"))` / `down(Some("1K"))` | the same line, through a text |
| `drag(from, to)`, `gesture(&[(event, at), ..])` | a drag, or any other mouse events (the wheel) |

## Three to copy

Each runs in its widget's `mod tests`.

```rust
/// Buttons with words (`text_input_dialog.rs`).
#[tokio::test]
async fn the_dialogs_buttons_do_what_they_say() {
    let renderer = crate::test_helpers::software_renderer().await;
    let state = opened(|s| s.open_delete_confirmation("pl1".into(), "Road Trip".into(), false));
    let dialog = text_input_dialog_overlay(&state).expect("an open dialog");
    let mut hand = crate::test_helpers::Hand::new(&renderer, dialog, (800.0, 600.0));
    for (says, sends) in [("Delete", "[Submit]"), ("Cancel", "[Cancel]")] {
        let sent = hand.click_on(says);
        assert_eq!(format!("{sent:?}"), sends, "{says}");
    }
}

/// A row of icons, with no text to find (`slot_list.rs`).
#[tokio::test]
async fn each_star_of_a_row_rates_what_it_stands_for() {
    let renderer = software_renderer().await;
    let style = SlotListSlotStyle::for_slot(false, false, false, false, false, 1.0, 0);
    let stars = slot_list_star_rating(2, 14.0, style, None, Some(|star| star));
    let sent = Hand::new(&renderer, stars, (200.0, 14.0)).across(None);
    assert_eq!(sent, [1, 2, 3, 4, 5]);
}

/// An open menu, top to bottom (`player_modes_menu.rs`).
#[tokio::test]
async fn a_click_on_a_row_toggles_its_mode_and_closes_the_menu() {
    let renderer = crate::test_helpers::software_renderer().await;
    let rows = vec![make_item("a", false), make_item("b", true)];
    let menu =
        PlayerModesMenu::new(rows, |open| format!("open {open}"), true).prefer_below(true);
    let mut hand = crate::test_helpers::Hand::new(&renderer, menu, (300.0, 300.0));
    let sent = hand.down(None).join(", ");
    assert!(sent.contains("a, open false, b, open false"), "{sent}");
}
```

- Set the look the test is about (`theme::set_strip_merged_mode(true)`), with no lock and nothing to put back.
- Find places through `Hand`, never by adding up the widget's own pixels: a copy of the sum breaks with the sum.
- The message type needs `Debug`. Without `PartialEq` compare `format!("{sent:?}")`, so a failure shows what was sent.
- A message that changes along the line (a volume, a seek) is compared by its order: `is_sorted`.

## What it cannot reach

- What is only drawn (a colour, a tick, a filled heart): `picture`, which draws the widget without its open menu, so build the menu's own element.
- The words a widget shows: `header_row::shown::texts`. A `MarqueeText`, a hand-drawn text and an open menu tell it nothing.
- Tooltips, the pointer's shape, and frames a widget asks for (`answer` and the shell's `redraw_request`).
- Anything off the line you press: a second row of controls needs its own line, and two neighbours that send the same message count as one.
- What the app does with the message.
