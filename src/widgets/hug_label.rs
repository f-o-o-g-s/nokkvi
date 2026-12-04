//! `HugLabel`: show only as much of a control as its label needs.
//!
//! iced's `pick_list` sized to `Length::Shrink` is as wide as its widest
//! option, and its menu is exactly as wide as the control, so a control cut to
//! the selected label's width would open a menu too narrow for the other
//! labels. The Compact toolbar wants both: the sort name sitting right against
//! the direction arrow beside it, and a menu wide enough for every mode.
//!
//! `HugLabel` lays the control out at its natural width, reports the width of
//! a measuring twin of the label (plus the control's own inset on each side)
//! as its own, and draws the control through a clip layer that wide. The
//! control keeps its real layout, so its overlay (the menu) is as wide as it
//! would be unclipped. Pointer events reach the control only over the part on
//! show, so the cells the hidden part would cover stay their own.

use iced::{
    Event, Length, Rectangle, Size, Vector,
    advanced::{
        Layout, Shell, Widget, layout, mouse, overlay, renderer,
        widget::{Operation, Tree},
    },
};

/// Index of the measuring twin among the children.
const MEASURE: usize = 0;
/// Index of the control among the children.
const CONTROL: usize = 1;

/// A control shown only as wide as its label. See the module docs.
pub(crate) struct HugLabel<W> {
    /// `[measure, control]`: the label alone, laid out but never drawn, and
    /// the control that shows it.
    children: Vec<W>,
    /// The control's inset before its label.
    lead: f32,
    /// The room kept after the label.
    trail: f32,
}

impl<W> HugLabel<W> {
    /// `control` shown as wide as `measure` (the control's label, in the
    /// control's font and size) plus `lead` before it and `trail` after it.
    pub(crate) fn new(measure: W, control: W, lead: f32, trail: f32) -> Self {
        Self {
            children: vec![measure, control],
            lead,
            trail,
        }
    }
}

/// The width on show: the label with its insets, never wider than the control.
fn shown_width(label: f32, lead: f32, trail: f32, control: f32) -> f32 {
    (lead + label + trail).min(control)
}

/// The cursor as the control may see it: only while it is over the part on
/// show. Elsewhere the control is hidden and must neither light up nor take a
/// press meant for whatever is drawn there.
fn cursor_over(cursor: mouse::Cursor, shown: Rectangle) -> mouse::Cursor {
    if cursor.is_over(shown) {
        cursor
    } else {
        mouse::Cursor::Unavailable
    }
}

impl<W> iced::advanced::widget::Meta for HugLabel<W> {}

impl<W, Message, Theme, Renderer> Widget<Message, Theme, Renderer> for HugLabel<W>
where
    W: Widget<Message, Theme, Renderer>,
    Renderer: iced::advanced::Renderer,
{
    fn diff(&mut self, tree: &mut Tree) {
        tree.diff_children(&mut self.children);
    }

    fn size(&self) -> Size<Length> {
        Size {
            width: Length::Shrink,
            height: Length::Shrink,
        }
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &Renderer, limits: &layout::Limits) {
        // Both at their natural width: the twin so its width is the label's,
        // the control so its menu is as wide as it would be unclipped.
        let natural = layout::Limits::new(Size::ZERO, Size::new(f32::INFINITY, limits.max.height));
        for (child, tree) in self.children.iter_mut().zip(&mut tree.children) {
            child.layout(tree, renderer, &natural);
            tree.translation = Vector::ZERO;
        }
        let label = tree.children[MEASURE].size.width;
        let control = tree.children[CONTROL].size;
        tree.size = limits.resolve(
            Length::Shrink,
            Length::Shrink,
            Size::new(
                shown_width(label, self.lead, self.trail, control.width),
                control.height,
            ),
        );
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout,
        viewport: &Rectangle,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        if let Some((layout, tree)) = layout.iter_mut(&mut tree.children).nth(CONTROL) {
            self.children[CONTROL].operate(tree, layout, viewport, renderer, operation);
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
        let cursor = cursor_over(cursor, layout.bounds());
        if let Some((layout, tree)) = layout.iter_mut(&mut tree.children).nth(CONTROL) {
            self.children[CONTROL].update(tree, event, layout, cursor, renderer, shell, viewport);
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
        let cursor = cursor_over(cursor, layout.bounds());
        layout.iter(&tree.children).nth(CONTROL).map_or(
            mouse::Interaction::None,
            |(layout, tree)| {
                self.children[CONTROL].mouse_interaction(tree, layout, cursor, viewport, renderer)
            },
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
        let bounds = layout.bounds();
        let Some(clip) = bounds.intersection(viewport) else {
            return;
        };
        let cursor = cursor_over(cursor, bounds);
        if let Some((layout, tree)) = layout.iter(&tree.children).nth(CONTROL) {
            // A real clip layer: a narrowed viewport is only a culling hint.
            renderer.with_layer(clip, |renderer| {
                self.children[CONTROL].draw(tree, renderer, theme, style, layout, cursor, &clip);
            });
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
        // The control's own layout, so its menu takes the control's full
        // width, not the clipped one.
        match (
            self.children.get_mut(CONTROL),
            layout.iter_mut(&mut tree.children).nth(CONTROL),
        ) {
            (Some(control), Some((layout, tree))) => {
                control.overlay(tree, layout, renderer, viewport, translation, window)
            }
            _ => Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_width_on_show_is_the_label_with_its_insets() {
        assert!((shown_width(40.0, 8.0, 4.0, 130.0) - 52.0).abs() < f32::EPSILON);
    }

    #[test]
    fn a_label_as_wide_as_the_control_shows_the_whole_control() {
        // The widest option selected: nothing to hide.
        assert!((shown_width(110.0, 8.0, 20.0, 130.0) - 130.0).abs() < f32::EPSILON);
    }

    #[test]
    fn the_control_sees_the_cursor_only_over_the_part_on_show() {
        let shown = Rectangle::new(iced::Point::new(10.0, 0.0), Size::new(50.0, 24.0));
        let inside = mouse::Cursor::Available(iced::Point::new(30.0, 12.0));
        let hidden_part = mouse::Cursor::Available(iced::Point::new(90.0, 12.0));
        assert_eq!(cursor_over(inside, shown), inside);
        assert_eq!(cursor_over(hidden_part, shown), mouse::Cursor::Unavailable);
    }
}
