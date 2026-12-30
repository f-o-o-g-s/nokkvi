//! Shared overlay-menu dismissal handling
//!
//! The four overlay menus (`hamburger_menu`, `player_modes_menu`,
//! `context_menu`, `checkbox_dropdown` — the library-selector popover reuses
//! the latter) all dismiss the same way: Escape closes with the event
//! captured, and a press outside the menu closes WITHOUT capturing. This
//! module centralizes those two actions; each overlay supplies its own
//! outside-press predicate because they differ in what counts as outside
//! (cursor-unavailable semantics, trigger-rect exemption).
//!
//! The no-capture rule on outside presses is load-bearing: a different
//! menu's trigger may be under the cursor, and iced dispatches overlays
//! before the widget tree, so the trigger's open emit arrives after this
//! close and wins (the root `SetOpenMenu` handler simply replaces the
//! value), achieving the "click another menu's trigger to switch" UX. For a
//! click in genuinely empty space, only the close emits and the menu
//! disappears next frame. Capturing here would silently break the switch
//! behavior.

use std::cell::Cell;

use iced::{Event, advanced::Shell, keyboard, mouse, touch};

thread_local! {
    /// Whether an open menu closed on an Escape the key handler has not seen
    /// yet. Widgets and the update loop share the UI thread.
    static ESCAPE_TAKEN: Cell<bool> = const { Cell::new(false) };
}

/// An open menu closed on this Escape: the key handler leaves the press alone.
pub(crate) fn note_escape_taken() {
    ESCAPE_TAKEN.set(true);
}

/// Whether the Escape now in the key handler closed a menu, asked once per
/// press. nokkvi hears every key whether a widget captured it or not
/// (`Message::RawKeyEvent`), and its message lands after the widget's update.
pub(crate) fn take_escape() -> bool {
    ESCAPE_TAKEN.replace(false)
}

/// Handle the two shared dismissal gestures for an overlay menu.
///
/// - **Escape**: publishes `close()`, captures the event, and requests a
///   redraw — consumed so it can't leak into hosted children or ancestors —
///   and tells the key handler, which hears captured keys too
///   ([`take_escape`]), so the list under the menu keeps its place.
/// - **Outside press** (`outside_press()` returns `true`): publishes
///   `close()` and requests a redraw, deliberately WITHOUT capturing (see
///   the module docs for why capturing would break trigger switching).
///
/// Returns `true` when the event was handled; callers `return` immediately.
pub(crate) fn handle_dismiss<Message>(
    event: &Event,
    shell: &mut Shell<'_, Message>,
    outside_press: impl FnOnce() -> bool,
    close: impl FnOnce() -> Message,
) -> bool {
    if escape_pressed(event) {
        note_escape_taken();
        shell.publish(close());
        shell.capture_event();
        shell.request_redraw();
        true
    } else if outside_press() {
        shell.publish(close());
        shell.request_redraw();
        true
    } else {
        false
    }
}

/// `true` when the event is a press of Escape.
pub(crate) fn escape_pressed(event: &Event) -> bool {
    matches!(
        event,
        Event::Keyboard(keyboard::Event::KeyPressed {
            key: keyboard::Key::Named(keyboard::key::Named::Escape),
            ..
        })
    )
}

/// `true` when the event begins a press — any mouse button or a touch
/// press. Used by every overlay's outside-press predicate.
pub(crate) fn press_began(event: &Event) -> bool {
    matches!(
        event,
        Event::Mouse(mouse::Event::ButtonPressed(_))
            | Event::Touch(touch::Event::FingerPressed { .. })
    )
}

/// The wheel stops at an open menu, `over` which the pointer is. The menu's
/// `mouse_interaction` keeps presses and hover from what it covers, but iced's
/// `scrollable` takes the wheel under any overlay that leaves it uncaptured.
/// Called after the menu's own content had the event.
pub(crate) fn keep_wheel<Message>(event: &Event, over: bool, shell: &mut Shell<'_, Message>) {
    if over && matches!(event, Event::Mouse(mouse::Event::WheelScrolled { .. })) {
        shell.capture_event();
    }
}

#[cfg(test)]
mod tests {
    use iced::{Point, advanced::shell::Bus, keyboard::key};

    use super::*;

    #[derive(Debug, Clone, PartialEq, Eq)]
    struct Close;

    fn escape_event() -> Event {
        Event::Keyboard(keyboard::Event::KeyPressed {
            key: keyboard::Key::Named(key::Named::Escape),
            modified_key: keyboard::Key::Named(key::Named::Escape),
            physical_key: key::Physical::Code(key::Code::Escape),
            location: keyboard::Location::Standard,
            modifiers: keyboard::Modifiers::default(),
            text: None,
            repeat: false,
        })
    }

    fn left_press() -> Event {
        Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
    }

    /// The page under an open menu (Settings, a Navigation pane's list) stays
    /// where it is while the wheel turns over the menu, and scrolls beside it.
    #[tokio::test]
    async fn the_wheel_over_an_open_menu_leaves_the_page_under_it_alone() {
        use iced::{
            Element, Length, Rectangle, Size, Widget as _,
            widget::{Space, scrollable, stack},
        };

        use crate::{
            app_message::OpenMenu,
            test_helpers::{Hand, software_renderer},
            widgets::{
                checkbox_dropdown::HeaderMenu,
                hamburger_menu::HamburgerMenu,
                player_modes_menu::{ModeMenuItem, ModeMenuRow, PlayerModesMenu},
                view_header::IconCell,
            },
        };

        let renderer = software_renderer().await;
        let modes = ["Shuffle", "Repeat", "Consume"].map(|name| {
            ModeMenuRow::Item(ModeMenuItem {
                label: name.to_string(),
                enabled: true,
                is_active: false,
                on_action: name.to_string(),
            })
        });
        let menus: [(&str, Element<'_, String>); 3] = [
            (
                "app menu",
                HamburgerMenu::new(|a| format!("{a:?}"), |o| format!("{o}"), true, false).boxed(),
            ),
            (
                "modes menu",
                PlayerModesMenu::new(modes.to_vec(), |o| format!("{o}"), true)
                    .prefer_below(true)
                    .boxed(),
            ),
            (
                "columns menu",
                HeaderMenu::columns(
                    vec![("Stars", "Stars", true), ("Album", "Album", false)],
                    str::to_string,
                    |trigger_bounds| OpenMenu::CheckboxDropdownPreview { trigger_bounds },
                    |menu| format!("{menu:?}"),
                    Some(Rectangle::with_size(Size::new(44.0, 50.0))),
                )
                .button(IconCell::full())
                .boxed(),
            ),
        ];
        let notch = mouse::Event::WheelScrolled {
            delta: mouse::ScrollDelta::Lines { x: 0.0, y: -3.0 },
        };
        for (name, menu) in menus {
            let page = scrollable(Space::new().width(Length::Fill).height(2000.0))
                .smooth_scroll(false)
                .width(Length::Fill)
                .height(Length::Fill)
                .on_scroll(|_| "scrolled".to_string());
            let mut hand = Hand::new(&renderer, stack![page, menu], (400.0, 600.0));
            // Down the window through the menu, and down it beside the menu.
            let mut quiet = |x: f32| {
                (0..600)
                    .step_by(3)
                    .map(|y| Point::new(x, y as f32 + 0.5))
                    .filter(|at| hand.gesture(&[(notch, *at)]).is_empty())
                    .count()
                    * 3
            };
            assert!(quiet(22.0) > 40, "{name}: the page scrolled under it");
            assert_eq!(quiet(390.0), 0, "{name}: beside it the page scrolls");
        }
    }

    /// Builds a throwaway `Shell` for exercising `handle_dismiss`. iced's
    /// `Shell::new` takes a window handle, a waker and the message `Bus`; a
    /// headless window and a no-op waker are inert here (the tests only
    /// assert on capture/messages).
    fn test_shell(bus: &mut Bus<Close>) -> Shell<'_, Close> {
        static WINDOW: iced::window::Headless = iced::window::Headless;
        Shell::new(
            &WINDOW,
            iced::advanced::graphics::core::shell::Waker::noop(),
            bus,
        )
    }

    /// The messages the shell published, in order.
    fn published(bus: &mut Bus<Close>) -> Vec<Close> {
        bus.drain().map(|(message, _receipt)| message).collect()
    }

    #[test]
    fn press_began_matches_mouse_and_touch_presses() {
        assert!(press_began(&left_press()));
        assert!(press_began(&Event::Mouse(mouse::Event::ButtonPressed(
            mouse::Button::Right
        ))));
        assert!(press_began(&Event::Touch(touch::Event::FingerPressed {
            id: touch::Finger(0),
            position: Point::ORIGIN,
        })));
    }

    #[test]
    fn press_began_ignores_non_press_events() {
        assert!(!press_began(&Event::Mouse(mouse::Event::ButtonReleased(
            mouse::Button::Left
        ))));
        assert!(!press_began(&Event::Mouse(mouse::Event::CursorMoved {
            position: Point::ORIGIN,
        })));
        assert!(!press_began(&Event::Mouse(mouse::Event::WheelScrolled {
            delta: mouse::ScrollDelta::Lines { x: 0.0, y: 1.0 },
        })));
    }

    /// Pins the load-bearing invariant: an outside press publishes exactly
    /// one close and does NOT capture, so the press can still reach another
    /// menu's trigger in the widget tree (click-to-switch UX).
    #[test]
    fn outside_press_closes_without_capturing() {
        let mut bus = Bus::new();
        let mut shell = test_shell(&mut bus);
        let event = left_press();

        let handled = handle_dismiss(&event, &mut shell, || true, || Close);

        assert!(handled);
        assert!(!take_escape());
        assert!(!shell.is_event_captured());
        assert_eq!(published(&mut bus), vec![Close]);
    }

    /// A press inside the menu, and the pointer moving anywhere.
    #[test]
    fn inside_press_is_not_handled() {
        let moved = Event::Mouse(mouse::Event::CursorMoved {
            position: Point::ORIGIN,
        });
        for event in [left_press(), moved] {
            let mut bus = Bus::new();
            let mut shell = test_shell(&mut bus);

            let handled = handle_dismiss(&event, &mut shell, || false, || Close);

            assert!(!handled, "{event:?}");
            assert!(!shell.is_event_captured(), "{event:?}");
            assert!(bus.is_empty(), "{event:?}");
        }
    }

    #[test]
    fn escape_closes_and_captures() {
        let mut bus = Bus::new();
        let mut shell = test_shell(&mut bus);
        let event = escape_event();

        let handled = handle_dismiss(&event, &mut shell, || false, || Close);

        assert!(handled);
        assert!(take_escape(), "the key handler hears of it");
        assert!(!take_escape(), "once");
        assert!(shell.is_event_captured());
        assert_eq!(published(&mut bus), vec![Close]);
    }
}
