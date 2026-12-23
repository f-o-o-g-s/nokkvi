//! A wrapper that publishes a message when a press (a mouse button, a finger)
//! begins inside it, BEFORE its child sees the press.
//!
//! The pane layout focuses a pane on a press. `mouse_area` and
//! `pane_grid::on_click` both publish after their content, so the message the
//! pressed row or button sends would be handled while the keyboard still
//! names the pane focused before; handlers that read `current_view` (is this
//! the browsing panel's tab, which list steers the big panel) would then
//! answer for the wrong pane. Publishing first puts the focus change ahead of
//! it in the same batch. The press is never captured.

use iced::{
    Event, Length, Rectangle, Size, Vector,
    advanced::{
        Layout, Shell, Widget, layout, mouse, overlay, renderer,
        widget::{Operation, Tree},
    },
};

use crate::widgets::menu_dismiss::press_began;

/// See the module docs.
pub(crate) struct PressFirst<W, Message> {
    content: W,
    on_press: Option<Message>,
}

impl<W, Message> PressFirst<W, Message> {
    pub(crate) fn new(content: W, on_press: Message) -> Self {
        Self::maybe(content, Some(on_press))
    }

    /// One that publishes only while `on_press` is `Some`: a wrapper that is
    /// always there keeps its child's widget tree (a focused text field in
    /// it) when the press comes and goes.
    pub(crate) fn maybe(content: W, on_press: Option<Message>) -> Self {
        Self { content, on_press }
    }
}

impl<W, Message> iced::advanced::widget::Meta for PressFirst<W, Message> {}

impl<W, Message, Theme, Renderer> Widget<Message, Theme, Renderer> for PressFirst<W, Message>
where
    W: Widget<Message, Theme, Renderer>,
    Message: Clone,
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
        if let Some(on_press) = &self.on_press
            && press_began(event)
            && cursor.is_over(layout.bounds())
        {
            shell.publish(on_press.clone());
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

#[cfg(test)]
mod tests {
    #[tokio::test]
    async fn a_finger_focuses_a_pane_as_the_mouse_does() {
        use iced::Widget as _;

        use crate::test_helpers::{finger, press, send, software_renderer};
        let renderer = software_renderer().await;
        let size = iced::Size::new(80.0, 24.0);
        let pane = || -> iced::Element<'static, &'static str> {
            super::PressFirst::new(
                iced::widget::mouse_area(iced::widget::Space::new().width(80.0).height(24.0))
                    .on_press("row"),
                "focus",
            )
            .boxed()
        };
        let at = (10.0, 10.0);
        assert_eq!(press(&renderer, pane(), size, at).sent, ["focus", "row"]);
        let tap = finger(
            |id, position| iced::touch::Event::FingerPressed { id, position },
            at,
        );
        assert_eq!(
            send(&renderer, pane(), size, &tap, at).sent,
            ["focus", "row"]
        );
    }
}
