//! Draw a widget larger than it lays out.
//!
//! [`Scaled`] lays its child out in a space `1 / scale` the size of the room
//! it is given and draws it under a `scale` transformation, so the child
//! (text, icons, quads) fills that room at `scale` times its own size. The
//! cursor, the viewport and the child's overlays (a menu, a tooltip) go
//! through the same transformation, so a press lands on what is drawn and a
//! menu opens beside its trigger, drawn at the same scale.
//!
//! The child's space is the window's divided by `scale` (a pure scale about
//! the window's origin), which is what lets an overlay keep itself inside the
//! window: it is handed `window / scale`.
//!
//! Two users: the player bar in a pane of its own (`player_bar_pane`; every
//! size in the bar is a constant, and a tall pane left it a thin row in the
//! middle) and Theater Mode's Now Playing card.

use iced::{
    Event, Length, Point, Rectangle, Size, Transformation, Vector,
    advanced::{
        Layout, Shell, Widget, layout, mouse, overlay, renderer,
        widget::{Operation, Tree},
    },
};

/// Draws `content` at `scale` times its own size ([module docs](self)).
pub(crate) struct Scaled<W> {
    content: W,
    scale: f32,
}

impl<W> Scaled<W> {
    /// `scale` is how many times its own size the content is drawn; a
    /// value that is not a positive finite number draws it as it is.
    pub(crate) fn new(content: W, scale: f32) -> Self {
        Self {
            content,
            scale: clean_scale(scale),
        }
    }

    /// The child's layout: where `bounds` lies in the child's space.
    fn child_layout(&self, layout: Layout, tree: &Tree) -> Layout {
        let bounds = layout.bounds();
        Layout::new(tree.children[0].size).move_to(to_child(bounds.position(), self.scale))
    }

    fn inverse(&self) -> Transformation {
        Transformation::scale(1.0 / self.scale)
    }
}

/// `scale`, or 1 when it is not a positive finite number.
fn clean_scale(scale: f32) -> f32 {
    if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    }
}

/// A window position in the child's space.
fn to_child(point: Point, scale: f32) -> Point {
    Point::new(point.x / scale, point.y / scale)
}

impl<W> iced::advanced::widget::Meta for Scaled<W> {}

// `Message: 'static` (every nokkvi message is) is what lets `overlay` box
// the child's overlays in a wrapper: the trait's method cannot name the
// bound itself.
impl<W, Message, Theme, Renderer> Widget<Message, Theme, Renderer> for Scaled<W>
where
    W: Widget<Message, Theme, Renderer>,
    Message: 'static,
    Theme: 'static,
    Renderer: iced::advanced::Renderer + 'static,
{
    fn diff(&mut self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_mut(&mut self.content));
    }

    fn size(&self) -> Size<Length> {
        self.content.size()
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &Renderer, limits: &layout::Limits) {
        let inverse = 1.0 / self.scale;
        let child_limits = layout::Limits {
            min: Size::new(limits.min.width * inverse, limits.min.height * inverse),
            max: Size::new(limits.max.width * inverse, limits.max.height * inverse),
            compression: limits.compression,
            infinite: limits.infinite,
        };
        self.content
            .layout(&mut tree.children[0], renderer, &child_limits);
        // The child's place comes from this widget's own at draw time
        // (`child_layout`), never from a translation.
        tree.children[0].translation = Vector::ZERO;
        let child = tree.children[0].size;
        tree.size = Size::new(child.width * self.scale, child.height * self.scale);
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout,
        viewport: &Rectangle,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        let child_layout = self.child_layout(layout, tree);
        self.content.operate(
            &mut tree.children[0],
            child_layout,
            &(*viewport * self.inverse()),
            renderer,
            operation,
        );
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
        let child_layout = self.child_layout(layout, tree);
        let inverse = self.inverse();
        self.content.update(
            &mut tree.children[0],
            event,
            child_layout,
            cursor * inverse,
            renderer,
            shell,
            &(*viewport * inverse),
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
        let inverse = self.inverse();
        self.content.mouse_interaction(
            &tree.children[0],
            self.child_layout(layout, tree),
            cursor * inverse,
            &(*viewport * inverse),
            renderer,
        )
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
        let child_layout = self.child_layout(layout, tree);
        let inverse = self.inverse();
        renderer.with_transformation(Transformation::scale(self.scale), |renderer| {
            self.content.draw(
                &tree.children[0],
                renderer,
                theme,
                style,
                child_layout,
                cursor * inverse,
                &(*viewport * inverse),
            );
        });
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
        let child_layout = self.child_layout(layout, tree);
        let scale = self.scale;
        let inverse = self.inverse();
        self.content
            .overlay(
                &mut tree.children[0],
                child_layout,
                renderer,
                &(*viewport * inverse),
                translation * inverse,
                window * inverse,
            )
            .into_iter()
            .map(|inner| ScaledOverlay::wrap(inner, scale))
            .collect()
    }
}

/// An overlay of a [`Scaled`] child: laid out in the child's space, drawn
/// and pressed through the same scale.
struct ScaledOverlay<'a, Message, Theme, Renderer> {
    inner: overlay::Element<'a, Message, Theme, Renderer>,
    scale: f32,
}

impl<'a, Message, Theme, Renderer> ScaledOverlay<'a, Message, Theme, Renderer>
where
    Message: 'a,
    Theme: 'a,
    Renderer: iced::advanced::Renderer + 'a,
{
    fn wrap(
        inner: overlay::Element<'a, Message, Theme, Renderer>,
        scale: f32,
    ) -> overlay::Element<'a, Message, Theme, Renderer> {
        overlay::Element::new(Box::new(Self { inner, scale }))
    }
}

impl<Message, Theme, Renderer> overlay::Overlay<Message, Theme, Renderer>
    for ScaledOverlay<'_, Message, Theme, Renderer>
where
    Renderer: iced::advanced::Renderer,
{
    fn draw(
        &self,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        cursor: mouse::Cursor,
    ) {
        let inverse = Transformation::scale(1.0 / self.scale);
        renderer.with_transformation(Transformation::scale(self.scale), |renderer| {
            self.inner
                .as_overlay()
                .draw(renderer, theme, style, cursor * inverse);
        });
    }

    fn operate(&mut self, renderer: &Renderer, operation: &mut dyn Operation) {
        self.inner.as_overlay_mut().operate(renderer, operation);
    }

    fn update(
        &mut self,
        event: &Event,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        shell: &mut Shell<'_, Message>,
    ) {
        let inverse = Transformation::scale(1.0 / self.scale);
        self.inner
            .as_overlay_mut()
            .update(event, cursor * inverse, renderer, shell);
    }

    fn mouse_interaction(&self, cursor: mouse::Cursor, renderer: &Renderer) -> mouse::Interaction {
        let inverse = Transformation::scale(1.0 / self.scale);
        self.inner
            .as_overlay()
            .mouse_interaction(cursor * inverse, renderer)
    }

    fn overlay<'a>(
        &'a mut self,
        renderer: &Renderer,
    ) -> Vec<overlay::Element<'a, Message, Theme, Renderer>> {
        let scale = self.scale;
        self.inner
            .as_overlay_mut()
            .overlay(renderer)
            .into_iter()
            .map(|inner| ScaledOverlay::wrap(inner, scale))
            .collect()
    }

    fn index(&self) -> f32 {
        self.inner.as_overlay().index()
    }
}

#[cfg(test)]
mod tests {
    use iced::{
        Theme,
        advanced::{
            shell::{Bus, Waker},
            widget::Meta,
        },
        window,
    };

    use super::*;

    #[test]
    fn a_scale_that_is_no_size_draws_the_content_as_it_is() {
        for scale in [0.0, -2.0, f32::NAN, f32::INFINITY] {
            assert_eq!(clean_scale(scale), 1.0, "{scale}");
        }
        assert_eq!(clean_scale(1.5), 1.5);
    }

    #[test]
    fn the_childs_place_scales_back_onto_the_widgets() {
        let at = to_child(Point::new(300.0, 900.0), 1.5);
        assert_eq!(at, Point::new(200.0, 600.0));
        assert_eq!(at * Transformation::scale(1.5), Point::new(300.0, 900.0));
    }

    /// What the probe and its overlay were handed.
    #[derive(Debug, Clone, PartialEq)]
    enum Seen {
        /// A press over the probe: its bounds and the cursor, as it saw them.
        Pressed { bounds: Rectangle, cursor: Point },
        /// An event in the probe's overlay: the cursor it saw and the window
        /// it was told to stay inside.
        Overlay { cursor: Option<Point>, window: Size },
    }

    /// A bar: as wide as it is allowed, `HEIGHT` tall, with one overlay.
    struct Probe;

    const HEIGHT: f32 = 50.0;

    impl Meta for Probe {}

    impl Widget<Seen, Theme, ()> for Probe {
        fn size(&self) -> Size<Length> {
            Size::new(Length::Fill, Length::Fixed(HEIGHT))
        }

        fn layout(&mut self, tree: &mut Tree, _renderer: &(), limits: &layout::Limits) {
            tree.size = Size::new(limits.max.width, HEIGHT);
        }

        fn update(
            &mut self,
            _tree: &mut Tree,
            event: &Event,
            layout: Layout,
            cursor: mouse::Cursor,
            _renderer: &(),
            shell: &mut Shell<'_, Seen>,
            _viewport: &Rectangle,
        ) {
            if matches!(
                event,
                Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
            ) && let Some(at) = cursor.position_over(layout.bounds())
            {
                shell.publish(Seen::Pressed {
                    bounds: layout.bounds(),
                    cursor: at,
                });
            }
        }

        fn mouse_interaction(
            &self,
            _tree: &Tree,
            layout: Layout,
            cursor: mouse::Cursor,
            _viewport: &Rectangle,
            _renderer: &(),
        ) -> mouse::Interaction {
            if cursor.is_over(layout.bounds()) {
                mouse::Interaction::Pointer
            } else {
                mouse::Interaction::None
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

        fn overlay<'b>(
            &'b mut self,
            _tree: &'b mut Tree,
            _layout: Layout,
            _renderer: &(),
            _viewport: &Rectangle,
            _translation: Vector,
            window: Size,
        ) -> Vec<overlay::Element<'b, Seen, Theme, ()>> {
            vec![overlay::Element::new(Box::new(ProbeOverlay { window }))]
        }
    }

    struct ProbeOverlay {
        window: Size,
    }

    impl overlay::Overlay<Seen, Theme, ()> for ProbeOverlay {
        fn draw(
            &self,
            _renderer: &mut (),
            _theme: &Theme,
            _style: &renderer::Style,
            _cursor: mouse::Cursor,
        ) {
        }

        fn update(
            &mut self,
            _event: &Event,
            cursor: mouse::Cursor,
            _renderer: &(),
            shell: &mut Shell<'_, Seen>,
        ) {
            shell.publish(Seen::Overlay {
                cursor: cursor.position(),
                window: self.window,
            });
        }
    }

    /// A probe drawn at twice its size in a room 800 wide, placed at
    /// (100, 300): it lays out 400 wide and covers 800 by 100 on screen.
    struct Mounted {
        tree: Tree,
    }

    const SCALE: f32 = 2.0;
    const PLACE: Point = Point::new(100.0, 300.0);
    const WINDOW: Size = Size::new(1600.0, 900.0);

    impl Mounted {
        fn new() -> Self {
            let mut scaled = Scaled::new(Probe, SCALE);
            let mut tree = Tree::empty();
            Widget::<Seen, Theme, ()>::diff(&mut scaled, &mut tree);
            let limits = layout::Limits::new(Size::ZERO, Size::new(800.0, 600.0));
            Widget::<Seen, Theme, ()>::layout(&mut scaled, &mut tree, &(), &limits);
            Self { tree }
        }

        fn layout(&self) -> Layout {
            Layout::new(self.tree.size).move_to(PLACE)
        }

        fn press(&mut self, at: Point) -> Vec<Seen> {
            static HEADLESS: window::Headless = window::Headless;
            let mut bus = Bus::new();
            let mut shell = Shell::new(&HEADLESS, Waker::noop(), &mut bus);
            let layout = self.layout();
            Scaled::new(Probe, SCALE).update(
                &mut self.tree,
                &Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
                layout,
                mouse::Cursor::Available(at),
                &(),
                &mut shell,
                &Rectangle::with_size(WINDOW),
            );
            bus.drain().map(|(seen, _)| seen).collect()
        }
    }

    #[test]
    fn the_child_lays_out_in_the_room_divided_by_the_scale() {
        let mounted = Mounted::new();
        assert_eq!(mounted.tree.children[0].size, Size::new(400.0, HEIGHT));
        // What the parent places: the child's size as drawn.
        assert_eq!(mounted.tree.size, Size::new(800.0, HEIGHT * SCALE));
    }

    #[test]
    fn a_press_lands_where_the_child_is_drawn() {
        let mut mounted = Mounted::new();
        // Inside the drawn bar (100..900 by 300..400): the child sees its own
        // bounds and the cursor, both in its own space.
        assert_eq!(
            mounted.press(Point::new(700.0, 380.0)),
            vec![Seen::Pressed {
                bounds: Rectangle::new(Point::new(50.0, 150.0), Size::new(400.0, HEIGHT)),
                cursor: Point::new(350.0, 190.0),
            }]
        );
        // The lower half of the drawn bar is past the child's unscaled
        // height: it still lands. Under the drawn bar nothing does.
        assert_eq!(mounted.press(Point::new(700.0, 395.0)).len(), 1);
        assert_eq!(mounted.press(Point::new(700.0, 405.0)), vec![]);
        assert_eq!(mounted.press(Point::new(950.0, 350.0)), vec![]);
    }

    #[test]
    fn the_cursor_shows_the_childs_interaction_over_the_drawn_bar() {
        let mounted = Mounted::new();
        let interaction = |at: Point| {
            Widget::<Seen, Theme, ()>::mouse_interaction(
                &Scaled::new(Probe, SCALE),
                &mounted.tree,
                mounted.layout(),
                mouse::Cursor::Available(at),
                &Rectangle::with_size(WINDOW),
                &(),
            )
        };
        assert_eq!(
            interaction(Point::new(880.0, 390.0)),
            mouse::Interaction::Pointer
        );
        assert_eq!(
            interaction(Point::new(880.0, 410.0)),
            mouse::Interaction::None
        );
    }

    #[test]
    fn an_overlay_gets_the_childs_cursor_and_the_window_in_the_childs_space() {
        static HEADLESS: window::Headless = window::Headless;
        let mut mounted = Mounted::new();
        let layout = mounted.layout();
        let mut scaled = Scaled::new(Probe, SCALE);
        let mut overlays = Widget::<Seen, Theme, ()>::overlay(
            &mut scaled,
            &mut mounted.tree,
            layout,
            &(),
            &Rectangle::with_size(WINDOW),
            Vector::ZERO,
            WINDOW,
        );
        assert_eq!(overlays.len(), 1);
        let mut bus = Bus::new();
        let mut shell = Shell::new(&HEADLESS, Waker::noop(), &mut bus);
        overlays[0].as_overlay_mut().update(
            &Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
            mouse::Cursor::Available(Point::new(700.0, 380.0)),
            &(),
            &mut shell,
        );
        drop(overlays);
        let seen: Vec<Seen> = bus.drain().map(|(seen, _)| seen).collect();
        assert_eq!(
            seen,
            vec![Seen::Overlay {
                cursor: Some(Point::new(350.0, 190.0)),
                window: Size::new(800.0, 450.0),
            }]
        );
    }
}
