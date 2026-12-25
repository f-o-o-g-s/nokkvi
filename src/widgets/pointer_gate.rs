//! `PointerGate`: hand the pointer to a child only while it is live and the
//! pointer is inside the gate's own bounds (a drag the child took while live
//! keeps it to the release). The player bar lifted over a
//! cover (Over the Cover) sits in a window-level layer and slides out of its
//! host when it hides; `OverflowPin` forwards every event and only the
//! drawing is scissored, so without a gate a hidden or half-slid bar would
//! still take clicks, hovers and wheels over the cover and the pane below,
//! and a hidden one's own frames (a marquee, the seek bar's glide) would
//! redraw the window for nothing on screen.
//!
//! A drag begun beside the child keeps its pointer the other way round: the
//! layers beneath go on seeing it over the child, to the release. iced's
//! `Stack` hides the pointer from them wherever a layer above claims it, so
//! a pane's divider pulled down onto the Now Playing card stopped there.

use iced::{
    Event, Length, Rectangle, Size, Vector,
    advanced::{
        Layout, Shell, Widget, layout, mouse, overlay, renderer,
        widget::{Operation, Tree, tree},
    },
};

/// Wraps a child that sees the pointer only while `live` and inside the
/// gate's bounds. Everywhere else the child gets every event with no cursor,
/// so a release still ends a drag, while nothing in it can be pressed,
/// hovered or scrolled, and the gate reports no interaction, so the layers
/// beneath keep the pointer. One exception: a left press the child took
/// while live keeps the real pointer until its release ([`State`]), so a
/// seek or volume drag that leaves the bar or the card follows the hand as
/// on the docked bar, instead of freezing at the gate's edge. A left press
/// that was not the child's (it took none and claimed no pointer there) is
/// another's drag: the child sees no cursor and claims none until it is over,
/// so the layers beneath keep it. While live, a
/// wheel over the child (anywhere it reports an interaction) stops there.
/// While not live, the frames the child asks for are dropped, as iced's
/// `hover` drops an invisible layer's: the card's marquee kept the window
/// redrawing 60 times a second behind a slid-away card. The slide itself
/// runs on the app's frames (`lifted_bar_in_motion`).
pub(crate) struct PointerGate<W> {
    content: W,
    live: bool,
}

impl<W> PointerGate<W> {
    pub(crate) fn new(content: W, live: bool) -> Self {
        Self { content, live }
    }

    /// The cursor the child sees.
    fn cursor(&self, layout: Layout, cursor: mouse::Cursor) -> mouse::Cursor {
        if self.live && cursor.is_over(layout.bounds()) {
            cursor
        } else {
            mouse::Cursor::Unavailable
        }
    }
}

/// Whose the left press held right now is. Cleared at every press before the
/// press is handed on, so a release the gate never saw arms nothing past the
/// next press; the window losing its focus ends any.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum Held {
    /// None is held, or a layer above the gate has it.
    #[default]
    No,
    /// The child's: it captured the press while the gate was live and the
    /// pointer inside.
    Child,
    /// Another's: a pane's divider, a scrollbar, a row on its way.
    Other,
    /// [`Self::Other`], let go by the event in hand. That release is still
    /// the other's, and `Stack` asks for the gate's claim after it.
    OtherLetGo,
}

#[derive(Debug, Default)]
struct State {
    held: Held,
}

fn held(tree: &Tree) -> Held {
    tree.state.downcast_ref::<State>().held
}

fn hold(tree: &mut Tree, held: Held) {
    tree.state.downcast_mut::<State>().held = held;
}

impl<W> PointerGate<W> {
    /// The cursor the child sees, a held drag counted.
    fn cursor_in(&self, tree: &Tree, layout: Layout, cursor: mouse::Cursor) -> mouse::Cursor {
        match held(tree) {
            Held::Child => cursor,
            Held::Other | Held::OtherLetGo => mouse::Cursor::Unavailable,
            Held::No => self.cursor(layout, cursor),
        }
    }
}

impl<W> iced::advanced::widget::Meta for PointerGate<W> {}

impl<W, Message, Theme, Renderer> Widget<Message, Theme, Renderer> for PointerGate<W>
where
    W: Widget<Message, Theme, Renderer>,
    Renderer: iced::advanced::Renderer,
{
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::default())
    }

    fn diff(&mut self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_mut(&mut self.content));
    }

    fn size(&self) -> Size<Length> {
        self.content.size()
    }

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
        let (layout, tree) = only_mut(layout, tree);
        self.content
            .operate(tree, layout, viewport, renderer, operation);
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
        // A press starts afresh: a hold whose release never came (one the
        // window lost with its focus) hands this press no cursor.
        if held(tree) == Held::OtherLetGo
            || matches!(
                event,
                Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
            )
        {
            hold(tree, Held::No);
        }
        let gated = self.cursor_in(tree, layout, cursor);
        let captured = shell.is_event_captured();
        let redraw = shell.redraw_request();
        let (child_layout, child_tree) = only_mut(layout, tree);
        self.content.update(
            child_tree,
            event,
            child_layout,
            gated,
            renderer,
            shell,
            viewport,
        );
        if !self.live {
            Shell::replace_redraw_request(shell, redraw);
        }
        if self.live
            && !shell.is_event_captured()
            && matches!(event, Event::Mouse(mouse::Event::WheelScrolled { .. }))
            && self
                .content
                .mouse_interaction(child_tree, child_layout, gated, viewport, renderer)
                != mouse::Interaction::None
        {
            shell.capture_event();
        }
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                let took = !captured && shell.is_event_captured();
                let (child_layout, child_tree) = only_mut(layout, tree);
                let claims = self.content.mouse_interaction(
                    child_tree,
                    child_layout,
                    gated,
                    viewport,
                    renderer,
                ) != mouse::Interaction::None;
                let now = if self.live && cursor.is_over(layout.bounds()) && took {
                    Held::Child
                } else if captured || took || claims {
                    Held::No
                } else {
                    Held::Other
                };
                hold(tree, now);
            }
            // The release ends the hold; so does a focus loss, which is how a
            // release gets lost (a workspace key pressed with the button held
            // sends it elsewhere). The child's own release still ends its
            // drag, with no cursor, at its last move.
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))
            | Event::Touch(
                iced::touch::Event::FingerLifted { .. } | iced::touch::Event::FingerLost { .. },
            )
            | Event::Window(iced::window::Event::Unfocused) => {
                let now = match held(tree) {
                    Held::Other | Held::OtherLetGo => Held::OtherLetGo,
                    Held::No | Held::Child => Held::No,
                };
                hold(tree, now);
            }
            _ => {}
        }
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        if !self.live && held(tree) != Held::Child {
            return mouse::Interaction::None;
        }
        let gated = self.cursor_in(tree, layout, cursor);
        let (layout, tree) = only(layout, tree);
        self.content
            .mouse_interaction(tree, layout, gated, viewport, renderer)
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
        let gated = self.cursor_in(tree, layout, cursor);
        let (layout, tree) = only(layout, tree);
        self.content
            .draw(tree, renderer, theme, style, layout, gated, viewport);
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
        let (layout, tree) = only_mut(layout, tree);
        self.content
            .overlay(tree, layout, renderer, viewport, translation, window)
    }
}

/// The gated child's layout and state: the gate always holds exactly one.
fn only(layout: Layout, tree: &Tree) -> (Layout, &Tree) {
    layout
        .iter(&tree.children)
        .next()
        .expect("PointerGate always lays out exactly one child")
}

/// [`only`], mutably.
fn only_mut(layout: Layout, tree: &mut Tree) -> (Layout, &mut Tree) {
    layout
        .iter_mut(&mut tree.children)
        .next()
        .expect("PointerGate always lays out exactly one child")
}

#[cfg(test)]
mod tests {
    use iced::{
        Point, Theme,
        advanced::{
            shell::{Bus, Waker},
            widget::Meta,
        },
        window,
    };

    use super::*;

    /// A slider's stand-in: it fills the gate, takes a left press over it,
    /// asks for a frame at every event (as a marquee does), and says which
    /// cursor it saw.
    struct Probe;

    impl Meta for Probe {}

    impl Widget<Option<Point>, Theme, ()> for Probe {
        fn size(&self) -> Size<Length> {
            Size::new(Length::Fill, Length::Fill)
        }

        fn layout(&mut self, tree: &mut Tree, _renderer: &(), limits: &layout::Limits) {
            tree.size = limits.max;
        }

        fn update(
            &mut self,
            _tree: &mut Tree,
            event: &Event,
            layout: Layout,
            cursor: mouse::Cursor,
            _renderer: &(),
            shell: &mut Shell<'_, Option<Point>>,
            _viewport: &Rectangle,
        ) {
            shell.publish(cursor.position());
            shell.request_redraw();
            if matches!(
                event,
                Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
            ) && cursor.is_over(layout.bounds())
            {
                shell.capture_event();
            }
        }

        fn draw(
            &self,
            _tree: &Tree,
            _renderer: &mut (),
            _theme: &Theme,
            _style: &renderer::Style,
            _layout: Layout,
            _cursor: mouse::Cursor,
            _viewport: &Rectangle,
        ) {
        }
    }

    /// The gate's box on screen, a point inside it and one below it.
    const SIZE: Size = Size::new(200.0, 50.0);
    const PLACE: Point = Point::new(100.0, 100.0);
    const INSIDE: Point = Point::new(150.0, 120.0);
    const OUTSIDE: Point = Point::new(150.0, 400.0);

    /// A gate over a probe, its tree kept from event to event as the runtime
    /// keeps it while each view builds the gate anew.
    struct Mounted {
        tree: Tree,
    }

    impl Mounted {
        fn new() -> Self {
            let mut gate = PointerGate::new(Probe, true);
            let mut tree = Tree::new::<Option<Point>, Theme, ()>(&gate);
            tree.diff::<Option<Point>, Theme, ()>(&mut gate);
            let limits = layout::Limits::new(Size::ZERO, SIZE);
            Widget::<Option<Point>, Theme, ()>::layout(&mut gate, &mut tree, &(), &limits);
            Self { tree }
        }

        /// `event`, the pointer at `at`, through a gate `live` or not: the
        /// cursor the probe saw and the frame the shell is left asking for.
        fn send(
            &mut self,
            live: bool,
            event: &Event,
            at: Point,
        ) -> (Vec<Option<Point>>, window::RedrawRequest) {
            self.send_after(false, live, event, at)
        }

        /// [`Self::send`], with the event already taken (`taken`) by a layer
        /// above the gate.
        fn send_after(
            &mut self,
            taken: bool,
            live: bool,
            event: &Event,
            at: Point,
        ) -> (Vec<Option<Point>>, window::RedrawRequest) {
            static HEADLESS: window::Headless = window::Headless;
            let mut bus = Bus::new();
            let mut shell = Shell::new(&HEADLESS, Waker::noop(), &mut bus);
            if taken {
                shell.capture_event();
            }
            let layout = Layout::new(self.tree.size).move_to(PLACE);
            PointerGate::new(Probe, live).update(
                &mut self.tree,
                event,
                layout,
                mouse::Cursor::Available(at),
                &(),
                &mut shell,
                &Rectangle::with_size(Size::new(1600.0, 900.0)),
            );
            let redraw = shell.redraw_request();
            (bus.drain().map(|(seen, _)| seen).collect(), redraw)
        }
    }

    fn moved(to: Point) -> Event {
        Event::Mouse(mouse::Event::CursorMoved { position: to })
    }

    /// Hidden, the child still gets its events, with no cursor, and the frame
    /// it asks for is dropped (the slid-away card's marquee redrew the window
    /// 60 times a second); shown, it sees the pointer and its frame goes
    /// through.
    #[test]
    fn a_hidden_childs_frames_are_dropped() {
        let mut mounted = Mounted::new();
        assert_eq!(
            mounted.send(false, &moved(INSIDE), INSIDE),
            (vec![None], window::RedrawRequest::Wait)
        );
        assert_eq!(
            mounted.send(true, &moved(INSIDE), INSIDE),
            (vec![Some(INSIDE)], window::RedrawRequest::NextFrame)
        );
        assert_eq!(
            mounted.send(true, &moved(OUTSIDE), OUTSIDE),
            (vec![None], window::RedrawRequest::NextFrame)
        );
    }

    fn press() -> Event {
        Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
    }

    fn release() -> Event {
        Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))
    }

    /// A press the child took while shown keeps the real pointer until the
    /// release, so a seek or volume drag past the gate's edge follows the
    /// hand (it froze there); hidden mid-drag, the release still lands where
    /// the hand is. After it, outside is no one's again.
    #[test]
    fn a_drag_the_child_took_follows_the_pointer_past_the_edge() {
        let mut mounted = Mounted::new();
        let _ = mounted.send(true, &press(), INSIDE);
        assert_eq!(
            mounted.send(true, &moved(OUTSIDE), OUTSIDE).0,
            [Some(OUTSIDE)]
        );
        assert_eq!(mounted.send(false, &release(), OUTSIDE).0, [Some(OUTSIDE)]);
        assert_eq!(mounted.send(true, &moved(OUTSIDE), OUTSIDE).0, [None]);
    }

    /// A press the gate never handed over arms nothing: one while hidden, one
    /// outside its bounds, one a layer above the gate took. Every press sets
    /// the hold again, so one while hidden ends a hold whose release never
    /// came.
    #[test]
    fn a_press_the_child_never_took_holds_nothing() {
        let mut mounted = Mounted::new();
        let _ = mounted.send(false, &press(), INSIDE);
        assert_eq!(mounted.send(true, &moved(OUTSIDE), OUTSIDE).0, [None]);
        let _ = mounted.send(true, &press(), OUTSIDE);
        assert_eq!(mounted.send(true, &moved(OUTSIDE), OUTSIDE).0, [None]);
        let _ = mounted.send_after(true, true, &press(), INSIDE);
        assert_eq!(mounted.send(true, &moved(OUTSIDE), OUTSIDE).0, [None]);
        // Held, then a press while hidden with no release between.
        let _ = mounted.send(true, &press(), INSIDE);
        let _ = mounted.send(false, &press(), INSIDE);
        assert_eq!(mounted.send(true, &moved(OUTSIDE), OUTSIDE).0, [None]);
    }

    /// A drag begun beside the child is another's: over the child it sees no
    /// cursor, the release included, and has it back with the next move.
    #[test]
    fn a_drag_begun_beside_the_child_stays_anothers_over_it() {
        let mut mounted = Mounted::new();
        for let_go in [
            release(),
            Event::Window(window::Event::Unfocused),
            Event::Touch(iced::touch::Event::FingerLost {
                id: iced::touch::Finger(0),
                position: INSIDE,
            }),
        ] {
            let _ = mounted.send(true, &press(), OUTSIDE);
            assert_eq!(mounted.send(true, &moved(INSIDE), INSIDE).0, [None]);
            assert_eq!(mounted.send(true, &let_go, INSIDE).0, [None], "{let_go:?}");
            assert_eq!(held(&mounted.tree), Held::OtherLetGo, "{let_go:?}");
            assert_eq!(
                mounted.send(true, &moved(INSIDE), INSIDE).0,
                [Some(INSIDE)],
                "{let_go:?}"
            );
        }
        // One that a layer above took is no drag of the layers beneath.
        let _ = mounted.send_after(true, true, &press(), OUTSIDE);
        assert_eq!(mounted.send(true, &moved(INSIDE), INSIDE).0, [Some(INSIDE)]);
    }

    /// A release the gate never saw (a workspace key pressed with the button
    /// held: the window loses its focus and the release goes elsewhere)
    /// leaves no hold behind: the focus loss ends it, and the next press
    /// reaches a hidden child with no cursor whatever came before it.
    #[test]
    fn a_lost_release_hands_a_hidden_child_nothing() {
        let mut mounted = Mounted::new();
        let _ = mounted.send(true, &press(), INSIDE);
        let _ = mounted.send(false, &Event::Window(window::Event::Unfocused), INSIDE);
        assert_eq!(mounted.send(false, &moved(INSIDE), INSIDE).0, [None]);
        let wheel = Event::Mouse(mouse::Event::WheelScrolled {
            delta: mouse::ScrollDelta::Lines { x: 0.0, y: 1.0 },
        });
        assert_eq!(mounted.send(false, &wheel, INSIDE).0, [None]);
        // Held again, with no focus loss: the next press, hidden, sees no
        // cursor either.
        let _ = mounted.send(true, &press(), INSIDE);
        assert_eq!(mounted.send(false, &press(), INSIDE).0, [None]);
    }

    /// A lifted finger ends the hold as the button's release does.
    #[test]
    fn a_lifted_finger_ends_the_hold() {
        let mut mounted = Mounted::new();
        let _ = mounted.send(true, &press(), INSIDE);
        let lifted = Event::Touch(iced::touch::Event::FingerLifted {
            id: iced::touch::Finger(0),
            position: OUTSIDE,
        });
        let _ = mounted.send(true, &lifted, OUTSIDE);
        assert_eq!(mounted.send(true, &moved(OUTSIDE), OUTSIDE).0, [None]);
    }
}
