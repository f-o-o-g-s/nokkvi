//! `TallTarget`: a control centred in a taller row, pressed over the row's
//! whole height.
//!
//! The Compact search field is a 20 px box. On the 38 px line it shares with
//! the tabs (One Strip) a press 9 px above or below the box fell beside it,
//! while every button on the line takes its full height. The wrapper hands
//! the control the pointer anywhere in the row, as if it were level with the
//! nearest part of the control; the control keeps its height and its look.

use iced::{
    Event, Length, Point, Rectangle, Size, Vector,
    advanced::{
        Layout, Shell, Widget, layout, mouse, overlay, renderer,
        widget::{Operation, Tree},
    },
};

/// See the module docs.
pub(crate) struct TallTarget<W> {
    control: W,
}

impl<W> TallTarget<W> {
    pub(crate) fn new(control: W) -> Self {
        Self { control }
    }
}

/// The pointer as the control sees it: level with the control while it is over
/// `row`, where it is otherwise.
fn level_with(cursor: mouse::Cursor, row: Rectangle, control: Rectangle) -> mouse::Cursor {
    /// How far inside the control's edge a pointer beyond it lands.
    const INSIDE: f32 = 0.5;
    match cursor {
        mouse::Cursor::Available(at) if row.contains(at) && control.height > 2.0 * INSIDE => {
            mouse::Cursor::Available(Point::new(
                at.x,
                at.y.clamp(control.y + INSIDE, control.y + control.height - INSIDE),
            ))
        }
        mouse::Cursor::Available(_)
        | mouse::Cursor::Levitating(_)
        | mouse::Cursor::Obstructed(_)
        | mouse::Cursor::Unavailable => cursor,
    }
}

impl<W> iced::advanced::widget::Meta for TallTarget<W> {}

impl<W, Message, Theme, Renderer> Widget<Message, Theme, Renderer> for TallTarget<W>
where
    W: Widget<Message, Theme, Renderer>,
    Renderer: iced::advanced::Renderer,
{
    fn diff(&mut self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_mut(&mut self.control));
    }

    fn size(&self) -> Size<Length> {
        Size {
            width: self.control.size().width,
            height: Length::Fill,
        }
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &Renderer, limits: &layout::Limits) {
        let child = &mut tree.children[0];
        self.control.layout(
            child,
            renderer,
            &layout::Limits::new(Size::new(limits.min.width, 0.0), limits.max),
        );
        let height = if limits.max.height.is_finite() {
            limits.max.height
        } else {
            child.size.height
        };
        child.translation = Vector::new(0.0, (height - child.size.height) / 2.0);
        tree.size = Size::new(child.size.width, height);
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout,
        viewport: &Rectangle,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        if let Some((layout, tree)) = layout.iter_mut(&mut tree.children).next() {
            self.control
                .operate(tree, layout, viewport, renderer, operation);
        }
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
        let row = layout.bounds();
        if let Some((layout, tree)) = layout.iter_mut(&mut tree.children).next() {
            let cursor = level_with(cursor, row, layout.bounds());
            self.control
                .update(tree, event, layout, cursor, renderer, shell, viewport);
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
        let row = layout.bounds();
        layout
            .iter(&tree.children)
            .next()
            .map_or(mouse::Interaction::None, |(layout, tree)| {
                let cursor = level_with(cursor, row, layout.bounds());
                self.control
                    .mouse_interaction(tree, layout, cursor, viewport, renderer)
            })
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
        let row = layout.bounds();
        if let Some((layout, tree)) = layout.iter(&tree.children).next() {
            let cursor = level_with(cursor, row, layout.bounds());
            self.control
                .draw(tree, renderer, theme, style, layout, cursor, viewport);
        }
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
        layout
            .iter_mut(&mut tree.children)
            .next()
            .map_or_else(Vec::new, |(layout, tree)| {
                self.control
                    .overlay(tree, layout, renderer, viewport, translation, window)
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROW: Rectangle = Rectangle {
        x: 100.0,
        y: 0.0,
        width: 60.0,
        height: 37.0,
    };
    const CONTROL: Rectangle = Rectangle {
        x: 100.0,
        y: 8.5,
        width: 60.0,
        height: 20.0,
    };

    #[test]
    fn the_whole_rows_height_is_the_controls() {
        for y in [0.0, 5.0, 18.0, 30.0, 36.9] {
            let at = mouse::Cursor::Available(Point::new(120.0, y));
            assert!(level_with(at, ROW, CONTROL).is_over(CONTROL), "y {y}");
        }
        // Inside the control it stays where it is.
        let at = mouse::Cursor::Available(Point::new(120.0, 18.0));
        assert_eq!(level_with(at, ROW, CONTROL), at);
    }

    #[test]
    fn beside_or_outside_the_row_the_pointer_is_its_own() {
        for point in [
            Point::new(90.0, 18.0),
            Point::new(170.0, 18.0),
            Point::new(120.0, 40.0),
        ] {
            let at = mouse::Cursor::Available(point);
            assert_eq!(level_with(at, ROW, CONTROL), at);
        }
        assert_eq!(
            level_with(mouse::Cursor::Unavailable, ROW, CONTROL),
            mouse::Cursor::Unavailable
        );
    }
}
