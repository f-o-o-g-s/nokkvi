//! `Placed`: the card's parts, each in the box the geometry gives it
//! ([`Seats`]).
//!
//! The tall card and the wide one hold the same parts in the same order and
//! differ only in the boxes. As rows of rows they would be two trees, and iced
//! keeps a widget's state by its place in the tree: a title halfway through
//! its scroll, or a held volume slider, would start over as a window widens
//! past the step.

use iced::{
    Element, Event, Length, Rectangle, Size, Theme, Vector,
    advanced::{
        Layout, Shell, Widget, layout, mouse, overlay, renderer,
        widget::{Operation, Tree},
    },
};

/// Parts laid out in fixed boxes inside `size`. Where two overlap, the later
/// one is on top and takes the pointer, as in a `Stack`; every part sees every
/// event, as in a `Row`, and none draws a layer of its own.
pub(super) struct Placed<'a, Message> {
    size: Size,
    boxes: Vec<Rectangle>,
    parts: Vec<Element<'a, Message>>,
}

impl<'a, Message> Placed<'a, Message> {
    pub(super) fn new(
        size: Size,
        parts: impl IntoIterator<Item = (Rectangle, Element<'a, Message>)>,
    ) -> Self {
        let (boxes, parts) = parts.into_iter().unzip();
        Self { size, boxes, parts }
    }
}

impl<Message> iced::advanced::widget::Meta for Placed<'_, Message> {}

impl<Message> Widget<Message, Theme, iced::Renderer> for Placed<'_, Message> {
    fn diff(&mut self, tree: &mut Tree) {
        tree.diff_children(&mut self.parts);
    }

    fn size(&self) -> Size<Length> {
        Size::new(
            Length::Fixed(self.size.width),
            Length::Fixed(self.size.height),
        )
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &iced::Renderer, limits: &layout::Limits) {
        for ((part, at), tree) in self
            .parts
            .iter_mut()
            .zip(&self.boxes)
            .zip(&mut tree.children)
        {
            let room = layout::Limits::new(Size::ZERO, at.size());
            part.layout(tree, renderer, &room);
            tree.translation = Vector::new(at.x, at.y);
        }
        tree.size = layout::atomic(limits, self.size.width, self.size.height);
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout,
        viewport: &Rectangle,
        renderer: &iced::Renderer,
        operation: &mut dyn Operation,
    ) {
        operation.container(None, layout.bounds(), viewport);
        operation.traverse(&mut |operation| {
            for (part, (layout, tree)) in self
                .parts
                .iter_mut()
                .zip(layout.iter_mut(&mut tree.children))
            {
                part.operate(tree, layout, viewport, renderer, operation);
            }
        });
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout,
        mut cursor: mouse::Cursor,
        renderer: &iced::Renderer,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        for (part, (layout, tree)) in self
            .parts
            .iter_mut()
            .zip(layout.iter_mut(&mut tree.children))
            .rev()
        {
            part.update(tree, event, layout, cursor, renderer, shell, viewport);
            if !cursor.is_levitating()
                && part.mouse_interaction(tree, layout, cursor, viewport, renderer)
                    != mouse::Interaction::None
            {
                cursor = cursor.levitate();
            }
        }
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        self.parts
            .iter()
            .zip(layout.iter(&tree.children))
            .rev()
            .map(|(part, (layout, tree))| {
                part.mouse_interaction(tree, layout, cursor, viewport, renderer)
            })
            .find(|&interaction| interaction != mouse::Interaction::None)
            .unwrap_or_default()
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut iced::Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        for (part, (layout, tree)) in self.parts.iter().zip(layout.iter(&tree.children)) {
            if layout.bounds().intersects(viewport) {
                part.draw(tree, renderer, theme, style, layout, cursor, viewport);
            }
        }
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout,
        renderer: &iced::Renderer,
        viewport: &Rectangle,
        translation: Vector,
        window: Size,
    ) -> Vec<overlay::Element<'b, Message, Theme, iced::Renderer>> {
        overlay::from_children(
            &mut self.parts,
            tree,
            layout,
            renderer,
            viewport,
            translation,
            window,
        )
    }
}
