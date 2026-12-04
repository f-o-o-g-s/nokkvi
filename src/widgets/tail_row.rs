//! `TailRow`: a one-line row whose tail gives way before its middle starves.
//!
//! Three children: a lead at its natural width, a middle that takes whatever
//! is left, and a tail at its natural width. The tail shows only while the
//! middle would keep at least `min_middle`; on a row too narrow for that the
//! tail is neither drawn nor hit-tested and the middle takes its room.
//!
//! iced's `Row` cannot say this: it measures every natural-width child first
//! and hands the flexible one the remainder, so a `Fill.min(..)` middle ends
//! up squeezed to a sliver beside a tail that kept its whole width. The
//! Compact toolbar's search field (the middle) is unusable below a few
//! characters, while the item count (the tail) is only information.

use iced::{
    Event, Length, Rectangle, Size, Vector,
    advanced::{
        Layout, Shell, Widget, layout, mouse, overlay, renderer,
        widget::{Operation, Tree},
    },
};

const LEAD: usize = 0;
const MIDDLE: usize = 1;
const TAIL: usize = 2;

/// Layout width used to measure the lead's and the tail's natural widths.
const MEASURE_WIDTH: f32 = 100_000.0;

/// See the module docs.
pub(crate) struct TailRow<W> {
    /// `[lead, middle, tail]`.
    children: Vec<W>,
    min_middle: f32,
}

impl<W> TailRow<W> {
    /// `lead`, then `middle` over what is left, then `tail` while the middle
    /// keeps `min_middle`.
    pub(crate) fn new(lead: W, middle: W, tail: W, min_middle: f32) -> Self {
        Self {
            children: vec![lead, middle, tail],
            min_middle,
        }
    }
}

/// Where the three parts go in a row `available` wide: the middle's width,
/// and the tail's x when it shows.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Split {
    middle: f32,
    tail_x: Option<f32>,
}

fn split(available: f32, lead: f32, tail: f32, min_middle: f32) -> Split {
    let rest = (available - lead).max(0.0);
    if rest - tail >= min_middle {
        Split {
            middle: rest - tail,
            tail_x: Some(available - tail),
        }
    } else {
        Split {
            middle: rest,
            tail_x: None,
        }
    }
}

/// Whether the child at `index` is on show. Only the tail is ever hidden; the
/// middle stays mounted and reachable (it holds the search input a key
/// focuses) even on a row with no room left for it.
fn shows(index: usize, tree: &Tree) -> bool {
    index != TAIL || tree.size.width > 0.0
}

impl<W> iced::advanced::widget::Meta for TailRow<W> {}

impl<W, Message, Theme, Renderer> Widget<Message, Theme, Renderer> for TailRow<W>
where
    W: Widget<Message, Theme, Renderer>,
    Renderer: iced::advanced::Renderer,
{
    fn diff(&mut self, tree: &mut Tree) {
        tree.diff_children(&mut self.children);
    }

    fn size(&self) -> Size<Length> {
        Size {
            width: Length::Fill,
            height: Length::Fill,
        }
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &Renderer, limits: &layout::Limits) {
        let max = limits.max;
        let natural = layout::Limits::new(Size::ZERO, Size::new(MEASURE_WIDTH, max.height));
        self.children[LEAD].layout(&mut tree.children[LEAD], renderer, &natural);
        self.children[TAIL].layout(&mut tree.children[TAIL], renderer, &natural);

        let lead = tree.children[LEAD].size.width;
        let tail = tree.children[TAIL].size.width;
        let Split { middle, tail_x } = split(max.width, lead, tail, self.min_middle);
        let exact = layout::Limits::new(Size::new(middle, 0.0), Size::new(middle, max.height));
        self.children[MIDDLE].layout(&mut tree.children[MIDDLE], renderer, &exact);

        let height = if max.height.is_finite() {
            max.height
        } else {
            tree.children
                .iter()
                .map(|child| child.size.height)
                .fold(0.0, f32::max)
        };
        let centred = |child: &Tree| (height - child.size.height) / 2.0;
        tree.children[LEAD].translation = Vector::new(0.0, centred(&tree.children[LEAD]));
        tree.children[MIDDLE].translation = Vector::new(lead, centred(&tree.children[MIDDLE]));
        match tail_x {
            Some(x) => {
                tree.children[TAIL].translation = Vector::new(x, centred(&tree.children[TAIL]));
            }
            None => {
                tree.children[TAIL].translation = Vector::ZERO;
                tree.children[TAIL].size = Size::ZERO;
            }
        }

        tree.size = limits.resolve(Length::Fill, Length::Fill, Size::new(max.width, height));
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout,
        viewport: &Rectangle,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        operation.container(None, layout.bounds(), viewport);
        operation.traverse(&mut |operation| {
            self.children
                .iter_mut()
                .zip(layout.iter_mut(&mut tree.children))
                .enumerate()
                .filter(|(index, (_, (_, tree)))| shows(*index, tree))
                .for_each(|(_, (child, (layout, tree)))| {
                    child.operate(tree, layout, viewport, renderer, operation);
                });
        });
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
        for (index, (child, (layout, tree))) in self
            .children
            .iter_mut()
            .zip(layout.iter_mut(&mut tree.children))
            .enumerate()
        {
            if shows(index, tree) {
                child.update(tree, event, layout, cursor, renderer, shell, viewport);
            }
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
        self.children
            .iter()
            .zip(layout.iter(&tree.children))
            .enumerate()
            .filter(|(index, (_, (_, tree)))| shows(*index, tree))
            .map(|(_, (child, (layout, tree)))| {
                child.mouse_interaction(tree, layout, cursor, viewport, renderer)
            })
            .find(|&interaction| interaction != mouse::Interaction::None)
            .unwrap_or_default()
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
        for (index, (child, (layout, tree))) in self
            .children
            .iter()
            .zip(layout.iter(&tree.children))
            .enumerate()
        {
            if shows(index, tree) {
                child.draw(tree, renderer, theme, style, layout, cursor, viewport);
            }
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
        self.children
            .iter_mut()
            .zip(layout.iter_mut(&mut tree.children))
            .enumerate()
            .filter(|(index, (_, (_, tree)))| shows(*index, tree))
            .flat_map(|(_, (child, (layout, tree)))| {
                child.overlay(tree, layout, renderer, viewport, translation, window)
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::{Split, split};

    #[test]
    fn the_tail_sits_at_the_far_end_while_the_middle_has_room() {
        assert_eq!(
            split(600.0, 200.0, 150.0, 96.0),
            Split {
                middle: 250.0,
                tail_x: Some(450.0)
            }
        );
        // Exactly the minimum still shows the tail.
        assert_eq!(
            split(446.0, 200.0, 150.0, 96.0),
            Split {
                middle: 96.0,
                tail_x: Some(296.0)
            }
        );
    }

    #[test]
    fn a_middle_about_to_starve_takes_the_tails_room() {
        assert_eq!(
            split(440.0, 200.0, 150.0, 96.0),
            Split {
                middle: 240.0,
                tail_x: None
            }
        );
    }

    #[test]
    fn a_lead_wider_than_the_row_leaves_an_empty_middle_and_no_tail() {
        assert_eq!(
            split(180.0, 200.0, 150.0, 96.0),
            Split {
                middle: 0.0,
                tail_x: None
            }
        );
    }
}
