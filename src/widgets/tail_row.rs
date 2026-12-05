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
//!
//! [`TailRow::lead_yields`] adds the other direction for a middle in use (it
//! holds the keyboard focus, or the caller says it is filled): the lead then
//! gives way first, and comes back once the middle is idle. The Compact
//! toolbar uses it in a narrow pane, where a search in progress takes the
//! buttons' room and keeps the count.

use iced::{
    Event, Length, Rectangle, Size, Vector,
    advanced::{
        Layout, Shell, Widget, layout, mouse, overlay, renderer,
        widget::{Id, Operation, Tree, operation::Focusable, tree},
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
    /// Set by [`Self::lead_yields`].
    yielding: Option<Yielding>,
}

/// When the lead gives way to a middle in use.
#[derive(Debug, Clone, Copy)]
struct Yielding {
    /// The width a middle in use keeps before the lead goes.
    roomy_middle: f32,
    /// Whether the caller's state says the middle is in use (the search
    /// field holds a query). Focus inside the middle counts as well, read
    /// off the widget tree.
    filled: bool,
}

/// What the row remembers between layouts.
#[derive(Debug, Clone, Copy, Default)]
struct State {
    /// Whether something in the middle holds the keyboard focus, as of the
    /// last event. A change relays the row out.
    middle_focused: bool,
    /// The parts the last layout left out.
    lead_hidden: bool,
    tail_hidden: bool,
}

impl<W> TailRow<W> {
    /// `lead`, then `middle` over what is left, then `tail` while the middle
    /// keeps `min_middle`.
    pub(crate) fn new(lead: W, middle: W, tail: W, min_middle: f32) -> Self {
        Self {
            children: vec![lead, middle, tail],
            min_middle,
            yielding: None,
        }
    }

    /// While the middle is in use (`filled`, or something in it holds the
    /// keyboard focus) and would be narrower than `roomy_middle` beside the
    /// lead and the tail, leave the lead out and give the middle its room.
    /// The tail stays while the middle keeps its minimum.
    pub(crate) fn lead_yields(mut self, roomy_middle: f32, filled: bool) -> Self {
        self.yielding = Some(Yielding {
            roomy_middle,
            filled,
        });
        self
    }
}

/// Where the three parts go in a row `available` wide: whether the lead
/// shows, the middle's x and width, and the tail's x when it shows.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Split {
    lead: bool,
    middle_x: f32,
    middle: f32,
    tail_x: Option<f32>,
}

/// `roomy_middle` is `Some` while the middle is in use and the lead may give
/// way to it: the width under which it does.
fn split(
    available: f32,
    lead: f32,
    tail: f32,
    min_middle: f32,
    roomy_middle: Option<f32>,
) -> Split {
    let rest = (available - lead).max(0.0);
    if roomy_middle.is_some_and(|roomy| rest - tail < roomy) {
        // In use and cramped: the lead goes first, then the tail.
        return if available - tail >= min_middle {
            Split {
                lead: false,
                middle_x: 0.0,
                middle: available - tail,
                tail_x: Some(available - tail),
            }
        } else {
            Split {
                lead: false,
                middle_x: 0.0,
                middle: available.max(0.0),
                tail_x: None,
            }
        };
    }
    if rest - tail >= min_middle {
        Split {
            lead: true,
            middle_x: lead,
            middle: rest - tail,
            tail_x: Some(available - tail),
        }
    } else {
        Split {
            lead: true,
            middle_x: lead,
            middle: rest,
            tail_x: None,
        }
    }
}

/// Whether the child at `index` is on show. The middle always is: it stays
/// mounted and reachable (it holds the search input a key focuses) even on a
/// row with no room left for it.
fn shows(index: usize, state: &State) -> bool {
    match index {
        LEAD => !state.lead_hidden,
        TAIL => !state.tail_hidden,
        _ => true,
    }
}

/// Reads whether anything it visits holds the keyboard focus.
struct FocusProbe {
    focused: bool,
}

impl Operation for FocusProbe {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
        operate(self);
    }

    fn focusable(&mut self, _id: Option<&Id>, _bounds: Rectangle, state: &mut dyn Focusable) {
        self.focused |= state.is_focused();
    }
}

impl<W> iced::advanced::widget::Meta for TailRow<W> {}

impl<W, Message, Theme, Renderer> Widget<Message, Theme, Renderer> for TailRow<W>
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
        let focused = tree.state.downcast_ref::<State>().middle_focused;
        let roomy = self
            .yielding
            .filter(|yielding| yielding.filled || focused)
            .map(|yielding| yielding.roomy_middle);
        let Split {
            lead: lead_shows,
            middle_x,
            middle,
            tail_x,
        } = split(max.width, lead, tail, self.min_middle, roomy);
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
        // A part left out keeps its natural layout: it is neither drawn nor
        // reached. The tail's state is whole when it comes back; the lead
        // starts over (below).
        tree.children[LEAD].translation = Vector::new(0.0, centred(&tree.children[LEAD]));
        tree.children[MIDDLE].translation = Vector::new(middle_x, centred(&tree.children[MIDDLE]));
        tree.children[TAIL].translation =
            Vector::new(tail_x.unwrap_or(0.0), centred(&tree.children[TAIL]));
        let state = tree.state.downcast_mut::<State>();
        let lead_left = !lead_shows && !state.lead_hidden;
        state.lead_hidden = !lead_shows;
        state.tail_hidden = tail_x.is_none();
        // A lead that just gave its room up starts over: a dropdown of it
        // left open (the sort menu keeps its open flag in its widget state)
        // would otherwise vanish with it and come back open, with no press
        // able to reach it in between. Its layout is redone when it shows.
        if lead_left {
            let mut fresh = Tree::new(&self.children[LEAD]);
            fresh.diff(&mut self.children[LEAD]);
            tree.children[LEAD] = fresh;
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
        let state = *tree.state.downcast_ref::<State>();
        operation.container(None, layout.bounds(), viewport);
        operation.traverse(&mut |operation| {
            self.children
                .iter_mut()
                .zip(layout.iter_mut(&mut tree.children))
                .enumerate()
                .filter(|(index, _)| shows(*index, &state))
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
        let state = *tree.state.downcast_ref::<State>();
        for (index, (child, (layout, tree))) in self
            .children
            .iter_mut()
            .zip(layout.iter_mut(&mut tree.children))
            .enumerate()
        {
            if shows(index, &state) {
                child.update(tree, event, layout, cursor, renderer, shell, viewport);
            }
        }

        // Focus lives in the middle's own widget state (a click, a focus
        // task, a blur), so it is read back after every event; a change moves
        // the lead in or out.
        if self.yielding.is_some() {
            let mut probe = FocusProbe { focused: false };
            if let Some((layout, tree)) = layout.iter_mut(&mut tree.children).nth(MIDDLE) {
                self.children[MIDDLE].operate(tree, layout, viewport, renderer, &mut probe);
            }
            let state = tree.state.downcast_mut::<State>();
            if state.middle_focused != probe.focused {
                state.middle_focused = probe.focused;
                shell.invalidate_layout();
                shell.request_redraw();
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
        let state = tree.state.downcast_ref::<State>();
        self.children
            .iter()
            .zip(layout.iter(&tree.children))
            .enumerate()
            .filter(|(index, _)| shows(*index, state))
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
        let state = tree.state.downcast_ref::<State>();
        for (index, (child, (layout, tree))) in self
            .children
            .iter()
            .zip(layout.iter(&tree.children))
            .enumerate()
        {
            if shows(index, state) {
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
        let state = *tree.state.downcast_ref::<State>();
        self.children
            .iter_mut()
            .zip(layout.iter_mut(&mut tree.children))
            .enumerate()
            .filter(|(index, _)| shows(*index, &state))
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
            split(600.0, 200.0, 150.0, 96.0, None),
            Split {
                lead: true,
                middle_x: 200.0,
                middle: 250.0,
                tail_x: Some(450.0)
            }
        );
        // Exactly the minimum still shows the tail.
        assert_eq!(
            split(446.0, 200.0, 150.0, 96.0, None),
            Split {
                lead: true,
                middle_x: 200.0,
                middle: 96.0,
                tail_x: Some(296.0)
            }
        );
    }

    #[test]
    fn a_middle_about_to_starve_takes_the_tails_room() {
        assert_eq!(
            split(440.0, 200.0, 150.0, 96.0, None),
            Split {
                lead: true,
                middle_x: 200.0,
                middle: 240.0,
                tail_x: None
            }
        );
    }

    #[test]
    fn a_lead_wider_than_the_row_leaves_an_empty_middle_and_no_tail() {
        assert_eq!(
            split(180.0, 200.0, 150.0, 96.0, None),
            Split {
                lead: true,
                middle_x: 200.0,
                middle: 0.0,
                tail_x: None
            }
        );
    }

    #[test]
    fn a_middle_in_use_with_room_moves_nothing() {
        // 250 beside the lead and the tail is past the roomy 160.
        assert_eq!(
            split(600.0, 200.0, 150.0, 96.0, Some(160.0)),
            split(600.0, 200.0, 150.0, 96.0, None),
        );
    }

    #[test]
    fn a_cramped_middle_in_use_takes_the_leads_room_and_keeps_the_tail() {
        // Idle, this row drops the tail (the test above); in use, the lead.
        assert_eq!(
            split(440.0, 200.0, 150.0, 96.0, Some(160.0)),
            Split {
                lead: false,
                middle_x: 0.0,
                middle: 290.0,
                tail_x: Some(290.0)
            }
        );
        // A row with no room for the middle at all while idle.
        assert_eq!(
            split(260.0, 200.0, 80.0, 96.0, Some(160.0)),
            Split {
                lead: false,
                middle_x: 0.0,
                middle: 180.0,
                tail_x: Some(180.0)
            }
        );
    }

    #[test]
    fn a_middle_in_use_takes_the_tails_room_last() {
        assert_eq!(
            split(170.0, 200.0, 80.0, 96.0, Some(160.0)),
            Split {
                lead: false,
                middle_x: 0.0,
                middle: 170.0,
                tail_x: None
            }
        );
    }
}
