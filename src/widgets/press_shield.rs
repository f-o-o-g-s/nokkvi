//! Holds back the second click of a double click whose first click moved
//! everything in the window.
//!
//! An Interface Scale let go in Settings rescales the window under a pointer
//! that has not moved, and the second click opened a dialog, changed another
//! setting or pressed a tab: whatever the rescale had put there. So for a double
//! click's time after it, a press anywhere in the page is taken here, by a
//! layer above all of it.
//!
//! The clock is read when a press comes, so the hold ends by itself: no message
//! or frame is needed for it. nokkvi hears every press, taken by a widget or
//! not, and [`take_held_back`] tells it which were none.

use std::{cell::Cell, time::Instant};

use iced::{
    Event, Length, Rectangle, Size,
    advanced::{
        Layout, Shell, Widget, layout, mouse, renderer,
        widget::{Meta, Tree},
    },
    touch,
};

thread_local! {
    /// Left presses held back whose `CrossPaneDragMessage::Pressed` has not
    /// come yet. Widgets and the update loop share the UI thread. A count,
    /// since the window can rescale for longer than a click takes and two
    /// clicks then come at once.
    static HELD_BACK: Cell<u32> = const { Cell::new(0) };
}

/// Whether the left press now in the update loop was held back, asked once per
/// press.
pub(crate) fn take_held_back() -> bool {
    let presses = HELD_BACK.get();
    HELD_BACK.set(presses.saturating_sub(1));
    presses > 0
}

/// A layer that draws nothing and takes a left press or a finger's up to and
/// including `until`. Everything else passes it.
pub(crate) struct PressShield {
    until: Option<Instant>,
}

impl PressShield {
    pub(crate) fn new(until: Option<Instant>) -> Self {
        Self { until }
    }
}

impl Meta for PressShield {}

impl<Message, Theme, Renderer> Widget<Message, Theme, Renderer> for PressShield
where
    Renderer: iced::advanced::Renderer,
{
    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fill)
    }

    fn layout(&mut self, tree: &mut Tree, _renderer: &Renderer, limits: &layout::Limits) {
        tree.size = layout::atomic(limits, Length::Fill, Length::Fill);
    }

    fn update(
        &mut self,
        _tree: &mut Tree,
        event: &Event,
        _layout: Layout,
        _cursor: mouse::Cursor,
        _renderer: &Renderer,
        shell: &mut Shell<'_, Message>,
        _viewport: &Rectangle,
    ) {
        let left = matches!(
            event,
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
        );
        let finger = matches!(event, Event::Touch(touch::Event::FingerPressed { .. }));
        if !(left || finger) || self.until.is_none_or(|until| Instant::now() > until) {
            return;
        }
        // A finger's press comes with no `CrossPaneDragMessage::Pressed`.
        if left {
            HELD_BACK.set(HELD_BACK.get() + 1);
        }
        shell.capture_event();
    }

    fn draw(
        &self,
        _tree: &Tree,
        _renderer: &mut Renderer,
        _theme: &Theme,
        _style: &renderer::Style,
        _layout: Layout,
        _cursor: mouse::Cursor,
        _viewport: &Rectangle,
    ) {
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use iced::{Element, Event, Widget as _, mouse, touch};

    use super::*;
    use crate::test_helpers::{Pressed, finger, press, send, software_renderer};

    const SIZE: Size = Size::new(80.0, 24.0);
    const AT: (f32, f32) = (10.0, 10.0);

    /// A page that answers any press with "page", under a shield.
    fn page(until: Option<Instant>) -> Element<'static, &'static str> {
        let under = iced::widget::mouse_area(iced::widget::Space::new().width(80.0).height(24.0))
            .on_press("page")
            .on_right_press("menu");
        iced::widget::Stack::new()
            .push(under.boxed())
            .push(PressShield::new(until).boxed())
            .boxed()
    }

    /// [`page`], the shield up for longer than a test takes.
    fn shielded() -> Element<'static, &'static str> {
        page(Some(Instant::now() + Duration::from_secs(60)))
    }

    #[tokio::test]
    async fn a_press_is_held_back_until_its_time_is_over() {
        let renderer = software_renderer().await;
        let over = Some(Instant::now() - Duration::from_millis(1));
        let tap = finger(
            |id, position| touch::Event::FingerPressed { id, position },
            AT,
        );
        let taken = |pressed: &Pressed<&str>| pressed.sent.is_empty() && pressed.captured;

        assert!(taken(&press(&renderer, shielded(), SIZE, AT)));
        assert!(taken(&send(&renderer, shielded(), SIZE, &tap, AT)));
        for passes in [None, over] {
            assert_eq!(press(&renderer, page(passes), SIZE, AT).sent, ["page"]);
            let tapped = send(&renderer, page(passes), SIZE, &tap, AT);
            assert_eq!(tapped.sent, ["page"]);
        }
    }

    /// The page is drawn once with the shield up and may not be drawn again
    /// for a while: the time is over all the same.
    #[tokio::test]
    async fn the_clock_is_read_when_the_press_comes() {
        let renderer = software_renderer().await;
        let drawn = page(Some(Instant::now() + Duration::from_millis(5)));
        std::thread::sleep(Duration::from_millis(10));
        assert_eq!(press(&renderer, drawn, SIZE, AT).sent, ["page"]);
    }

    /// Right clicks, releases, moves and the wheel are no second click.
    #[tokio::test]
    async fn only_a_press_is_held_back() {
        let renderer = software_renderer().await;
        for event in [
            mouse::Event::ButtonPressed(mouse::Button::Right),
            mouse::Event::ButtonReleased(mouse::Button::Left),
            mouse::Event::CursorMoved {
                position: AT.into(),
            },
            mouse::Event::WheelScrolled {
                delta: mouse::ScrollDelta::Lines { x: 0.0, y: 1.0 },
            },
        ] {
            let event = Event::Mouse(event);
            let through = send(&renderer, shielded(), SIZE, &event, AT);
            let bare = send(&renderer, page(None), SIZE, &event, AT);
            assert_eq!(
                (through.sent, through.captured),
                (bare.sent, bare.captured),
                "{event:?}"
            );
        }
    }

    /// Each left press held back is told once, and no other.
    #[tokio::test]
    async fn the_app_is_told_of_each_press_held_back() {
        let renderer = software_renderer().await;
        let tap = finger(
            |id, position| touch::Event::FingerPressed { id, position },
            AT,
        );
        assert!(!take_held_back());
        let _ = send(&renderer, shielded(), SIZE, &tap, AT);
        let _ = press(&renderer, page(None), SIZE, AT);
        assert!(!take_held_back(), "a finger's, or one let through");
        for _ in 0..2 {
            let _ = press(&renderer, shielded(), SIZE, AT);
        }
        assert_eq!(
            [take_held_back(), take_held_back(), take_held_back()],
            [true, true, false]
        );
    }
}
