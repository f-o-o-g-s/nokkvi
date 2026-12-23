//! A wrapper that gives iced's `pick_list` the manners of nokkvi's own menus
//! (`menu_dismiss`): Escape closes the open menu and goes no further.
//!
//! iced's `pick_list` has no Escape at all, so the key went past the open menu
//! to whatever is under it (a modal closed with its menu still wanted). It also
//! captures the press that closes it, so the button that press landed on
//! needed a second click. [`Dropdown::press_through`] lets the press on; a
//! picker inside a modal keeps iced's way, or a click on the backdrop to
//! close the menu would close the modal too.
//!
//! The content must be a `pick_list`, bare or inside a `HugLabel`: closing it
//! relies on how one answers a press without a cursor. It goes AROUND the
//! `HugLabel`, which keeps every cursor outside the label from its child.

use std::cell::Cell;

use iced::{
    Event, Length, Rectangle, Size, Vector,
    advanced::{
        Layout, Shell, Widget, layout, mouse, overlay, renderer,
        shell::Bus,
        widget::{Operation, Tree},
    },
};

use crate::widgets::menu_dismiss::{escape_pressed, press_began};

thread_local! {
    /// Whether an open menu closed on an Escape the key handler has not seen
    /// yet. Widgets and the update loop share the UI thread.
    static ESCAPE_TAKEN: Cell<bool> = const { Cell::new(false) };
}

/// Whether the Escape now in the key handler closed a menu, asked once per
/// press. nokkvi hears every key whether a widget captured it or not
/// (`Message::RawKeyEvent`), and its message lands after the widget's update.
pub(crate) fn take_escape() -> bool {
    ESCAPE_TAKEN.replace(false)
}

/// See the module docs.
pub(crate) struct Dropdown<W> {
    content: W,
    press_through: bool,
}

impl<W> Dropdown<W> {
    /// `pick_list` with Escape to close it.
    pub(crate) fn new(pick_list: W) -> Self {
        Self {
            content: pick_list,
            press_through: false,
        }
    }

    /// The press that closes the menu also does what it landed on, as with
    /// nokkvi's own menus.
    pub(crate) fn press_through(mut self) -> Self {
        self.press_through = true;
        self
    }
}

impl<W> iced::advanced::widget::Meta for Dropdown<W> {}

impl<W, Message, Theme, Renderer> Widget<Message, Theme, Renderer> for Dropdown<W>
where
    W: Widget<Message, Theme, Renderer>,
    Renderer: iced::advanced::Renderer,
{
    fn diff(&mut self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_mut(&mut self.content));
    }

    fn size(&self) -> Size<Length> {
        self.content.size()
    }

    // The child fills our bounds exactly (zero translation, same size), so it
    // shares our `Layout` everywhere below.
    fn layout(&mut self, tree: &mut Tree, renderer: &Renderer, limits: &layout::Limits) {
        self.content.layout(&mut tree.children[0], renderer, limits);
        tree.size = tree.children[0].size;
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout,
        viewport: &Rectangle,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        self.content
            .operate(&mut tree.children[0], layout, viewport, renderer, operation);
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        let escape = escape_pressed(event);
        let outside = self.press_through
            && press_began(event)
            // The cursor may be hidden from us (an ancestor keeps it to its
            // own bounds): that press is outside too. One on the menu never
            // comes this far.
            && !cursor.is_over(layout.bounds());
        if escape || outside {
            // A press with no cursor closes an open `pick_list` and does
            // nothing to a closed one. On a shell of its own, so its capture
            // can be read here and withheld from the event.
            let mut bus = Bus::new();
            let mut local = shell.local(&mut bus);
            self.content.update(
                &mut tree.children[0],
                &Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
                layout,
                mouse::Cursor::Unavailable,
                renderer,
                &mut local,
                viewport,
            );
            let closed = local.is_event_captured();
            for (message, receipt) in bus.drain() {
                shell.forward(message, receipt);
            }
            if closed {
                shell.request_redraw();
                if escape {
                    ESCAPE_TAKEN.set(true);
                    shell.capture_event();
                }
                return;
            }
        }
        self.content.update(
            &mut tree.children[0],
            event,
            layout,
            cursor,
            renderer,
            shell,
            viewport,
        );
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        self.content.draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            layout,
            cursor,
            viewport,
        );
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        self.content
            .mouse_interaction(&tree.children[0], layout, cursor, viewport, renderer)
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
        window: Size,
    ) -> Vec<overlay::Element<'b, Message, Theme, Renderer>> {
        self.content.overlay(
            &mut tree.children[0],
            layout,
            renderer,
            viewport,
            translation,
            window,
        )
    }
}

/// Say an open menu closed on Escape, for a test of the key handler.
#[cfg(test)]
pub(crate) fn note_escape_taken() {
    ESCAPE_TAKEN.set(true);
}

#[cfg(test)]
mod tests {
    use iced::{
        Element, Event, Point, Size, Widget as _,
        advanced::{
            Layout, Shell, Widget as _, mouse,
            shell::{Bus, Waker},
        },
        keyboard,
        widget::pick_list,
    };

    use super::Dropdown;
    use crate::test_helpers::{mount, software_renderer};

    const SIZE: Size = Size::new(120.0, 30.0);
    const ON_IT: Point = Point::new(10.0, 10.0);
    const OUTSIDE: Point = Point::new(400.0, 300.0);
    /// Where an ancestor hides the cursor from the picker.
    const HIDDEN: Point = Point::new(-1.0, -1.0);

    fn picker(press_through: bool) -> Element<'static, &'static str> {
        let list = pick_list(Some("a"), ["a", "b"], |option: &&str| (*option).to_owned())
            .on_select(|_| "select")
            .on_open("open")
            .on_close("close")
            .width(SIZE.width);
        let dropdown = Dropdown::new(list);
        if press_through {
            dropdown.press_through().boxed()
        } else {
            dropdown.boxed()
        }
    }

    fn click(button: mouse::Button) -> Event {
        Event::Mouse(mouse::Event::ButtonPressed(button))
    }

    fn escape() -> Event {
        let key = keyboard::Key::Named(keyboard::key::Named::Escape);
        Event::Keyboard(keyboard::Event::KeyPressed {
            key: key.clone(),
            modified_key: key,
            physical_key: keyboard::key::Physical::Code(keyboard::key::Code::Escape),
            location: keyboard::Location::Standard,
            modifiers: keyboard::Modifiers::default(),
            text: None,
            repeat: false,
        })
    }

    /// Sends the events in order to one picker: what each published, and
    /// whether it was captured.
    async fn answers(
        press_through: bool,
        events: &[(Event, Point)],
    ) -> Vec<(Vec<&'static str>, bool)> {
        static HEADLESS: iced::window::Headless = iced::window::Headless;
        let renderer = software_renderer().await;
        let mut element = picker(press_through);
        let mut tree = mount(&renderer, &mut element, SIZE);
        let viewport = iced::Rectangle::with_size(Size::new(800.0, 600.0));
        events
            .iter()
            .map(|(event, at)| {
                let mut bus = Bus::new();
                let mut shell = Shell::new(&HEADLESS, Waker::noop(), &mut bus);
                let size = tree.size;
                element.update(
                    &mut tree,
                    event,
                    Layout::new(size),
                    if *at == HIDDEN {
                        mouse::Cursor::Unavailable
                    } else {
                        mouse::Cursor::Available(*at)
                    },
                    &renderer,
                    &mut shell,
                    &viewport,
                );
                let captured = shell.is_event_captured();
                (bus.drain().map(|(message, _)| message).collect(), captured)
            })
            .collect()
    }

    #[tokio::test]
    async fn escape_closes_the_open_menu_and_goes_no_further() {
        for press_through in [false, true] {
            let sent = answers(
                press_through,
                &[
                    (escape(), ON_IT),
                    (click(mouse::Button::Left), ON_IT),
                    (escape(), ON_IT),
                    (escape(), ON_IT),
                ],
            )
            .await;
            assert_eq!(sent[0], (vec![], false), "closed: Escape is not its own");
            assert_eq!(sent[1], (vec!["open"], true));
            assert_eq!(sent[2], (vec!["close"], true));
            assert_eq!(sent[3], (vec![], false), "closed again");
            assert!(super::take_escape(), "the key handler hears of it");
            assert!(!super::take_escape(), "once");
        }
    }

    #[tokio::test]
    async fn a_press_outside_the_open_menu_closes_it_and_reaches_what_it_landed_on() {
        for (button, at) in [
            (mouse::Button::Left, OUTSIDE),
            (mouse::Button::Right, OUTSIDE),
            (mouse::Button::Left, HIDDEN),
        ] {
            let sent = answers(
                true,
                &[
                    (click(mouse::Button::Left), ON_IT),
                    (click(button), at),
                    (click(button), at),
                ],
            )
            .await;
            assert_eq!(sent[1], (vec!["close"], false));
            assert_eq!(sent[2], (vec![], false));
        }
    }

    #[tokio::test]
    async fn a_press_on_the_open_picker_only_closes_it() {
        let press = (click(mouse::Button::Left), ON_IT);
        let sent = answers(true, &[press.clone(), press]).await;
        assert_eq!(sent[1], (vec!["close"], true));
    }

    #[tokio::test]
    async fn a_picker_in_a_modal_keeps_the_press_that_closes_it() {
        let sent = answers(
            false,
            &[
                (click(mouse::Button::Left), ON_IT),
                (click(mouse::Button::Left), OUTSIDE),
            ],
        )
        .await;
        assert_eq!(sent[1], (vec!["close"], true));
    }
}
