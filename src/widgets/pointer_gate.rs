//! `PointerGate`: hand the pointer to a child only while it is live and the
//! pointer is inside the gate's own bounds. The player bar lifted over a
//! cover (Over the Cover) sits in a window-level layer and slides out of its
//! host when it hides; `OverflowPin` forwards every event and only the
//! drawing is scissored, so without a gate a hidden or half-slid bar would
//! still take clicks, hovers and wheels over the cover and the pane below.

use iced::{
    Event, Length, Rectangle, Size, Vector,
    advanced::{
        Layout, Shell, Widget, layout, mouse, overlay, renderer,
        widget::{Operation, Tree},
    },
};

/// Wraps a child that sees the pointer only while `live` and inside the
/// gate's bounds. Everywhere else the child gets every event with no cursor,
/// so a release still ends a drag and its own redraws keep coming, while
/// nothing in it can be pressed, hovered or scrolled, and the gate reports
/// no interaction, so the layers beneath keep the pointer. While live, a
/// wheel over the child (anywhere it reports an interaction) stops there.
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

impl<W> iced::advanced::widget::Meta for PointerGate<W> {}

impl<W, Message, Theme, Renderer> Widget<Message, Theme, Renderer> for PointerGate<W>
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
        let gated = self.cursor(layout, cursor);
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
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        if !self.live {
            return mouse::Interaction::None;
        }
        let gated = self.cursor(layout, cursor);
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
        let gated = self.cursor(layout, cursor);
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
