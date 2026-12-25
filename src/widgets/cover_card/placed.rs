//! `Placed`: the card's parts, each in the box the geometry gives it
//! ([`Seats`](super::geometry::Seats)).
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
        widget::{Operation, Tree, tree},
    },
    touch,
};

/// Parts laid out in fixed boxes inside `size`. Where two overlap, the later
/// one is on top and takes the pointer, as in a `Stack`; every part sees every
/// event, as in a `Row`, and none draws a layer of its own. While the button is
/// held the pointer is every part's: a seek or a volume dragged over a button
/// goes on there, and lands where it is let go.
///
/// A part whose box has no width is [`away`]: this card has no room for it. It
/// is not drawn and the pointer is nowhere for it, but it stays in the tree
/// and hears the events, so a slider held as the card lost it still ends its
/// drag.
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

/// The left button (or a finger) went down on the card and is not up yet.
#[derive(Default)]
struct Held(bool);

/// Whether the card has no room for the part that stands in `at`.
fn away(at: &Rectangle) -> bool {
    at.width <= 0.0
}

impl<Message> iced::advanced::widget::Meta for Placed<'_, Message> {}

impl<Message> Widget<Message, Theme, iced::Renderer> for Placed<'_, Message> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<Held>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(Held::default())
    }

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
            // Laid out all the same, or a slider would measure itself against
            // nothing.
            let most = if away(at) { self.size } else { at.size() };
            let room = layout::Limits::new(Size::ZERO, most);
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
        let state = tree.state.downcast_mut::<Held>();
        let (pressed, let_go) = match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
            | Event::Touch(touch::Event::FingerPressed { .. }) => (true, false),
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))
            | Event::Touch(touch::Event::FingerLifted { .. } | touch::Event::FingerLost { .. }) => {
                (false, true)
            }
            _ => (false, false),
        };
        // The press itself is the top part's alone, and the release still the
        // held part's.
        let held = state.0 && !pressed;
        state.0 = (state.0 || pressed) && !let_go;
        for ((part, at), (layout, tree)) in self
            .parts
            .iter_mut()
            .zip(&self.boxes)
            .zip(layout.iter_mut(&mut tree.children))
            .rev()
        {
            if away(at) {
                let nowhere = mouse::Cursor::Unavailable;
                part.update(tree, event, layout, nowhere, renderer, shell, viewport);
                continue;
            }
            part.update(tree, event, layout, cursor, renderer, shell, viewport);
            if !held
                && !cursor.is_levitating()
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
            .zip(&self.boxes)
            .zip(layout.iter(&tree.children))
            .rev()
            .filter(|((_, at), _)| !away(at))
            .map(|((part, _), (layout, tree))| {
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
        for ((part, at), (layout, tree)) in self
            .parts
            .iter()
            .zip(&self.boxes)
            .zip(layout.iter(&tree.children))
        {
            if !away(at) && layout.bounds().intersects(viewport) {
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
