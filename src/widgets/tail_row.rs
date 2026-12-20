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
//! buttons' room and keeps the count. Such a middle needs little room while
//! it rests (the search field is its magnifier until it is used), so the
//! resting row keeps the tail down to that `idle_middle`: a count that showed
//! only once the search was focused read as if the focus had changed it.
//!
//! [`TailRow::at_end`] keeps the lead and the middle against the tail, with
//! the row's spare room before them: the tools on the line the toolbar shares
//! with the navigation's tabs. The middle is then only as wide as it needs to
//! be, resting or in use, and the lead moves over for it.
//!
//! [`TailRow::short_tail`] gives the tail a shorter form (the count without
//! its duration) that takes its place on a row with no room for the whole.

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
/// The tail's shorter form, when the row has one.
const SHORT_TAIL: usize = 3;

/// Layout width used to measure the lead's and the tail's natural widths.
const MEASURE_WIDTH: f32 = 100_000.0;

/// See the module docs.
pub(crate) struct TailRow<W> {
    /// `[lead, middle, tail]`, then the short tail when the row has one.
    children: Vec<W>,
    min_middle: f32,
    /// Set by [`Self::lead_yields`].
    yielding: Option<Yielding>,
    /// Set by [`Self::at_end`].
    ending: Option<Ending>,
}

/// When the lead gives way to a middle in use.
#[derive(Debug, Clone, Copy)]
struct Yielding {
    /// The width a middle in use keeps before the lead goes.
    roomy_middle: f32,
    /// The width a resting middle keeps before the tail goes.
    idle_middle: f32,
    /// Whether the caller's state says the middle is in use (the search
    /// field holds a query). Focus inside the middle counts as well, read
    /// off the widget tree.
    filled: bool,
}

/// A row that keeps its parts at its end ([`TailRow::at_end`]).
#[derive(Debug, Clone, Copy)]
struct Ending {
    /// The widest the middle gets in use.
    used: f32,
    /// The room before the parts of a resting row that the tail gives way for.
    open: f32,
}

/// What the row remembers between layouts.
#[derive(Debug, Clone, Copy, Default)]
struct State {
    /// Whether something in the middle holds the keyboard focus, as of the
    /// last event. A change relays the row out.
    middle_focused: bool,
    /// On a row that keeps its parts at its end, the widest the whole tail
    /// has been since its middle came into use; 0 while the middle rests.
    tail_held: f32,
    /// The parts the last layout left out.
    lead_hidden: bool,
    tail: TailForm,
}

/// Which form of the tail a row shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum TailForm {
    #[default]
    Whole,
    Short,
    Hidden,
}

impl<W> TailRow<W> {
    /// `lead`, then `middle` over what is left, then `tail` while the middle
    /// keeps `min_middle`.
    pub(crate) fn new(lead: W, middle: W, tail: W, min_middle: f32) -> Self {
        Self {
            children: vec![lead, middle, tail],
            min_middle,
            yielding: None,
            ending: None,
        }
    }

    /// Keep the parts at the row's end, its spare room before them. A middle
    /// that rests takes its idle width ([`Self::lead_yields`]; none without
    /// one), and one in use up to `used`, which moves the lead over. A middle
    /// the lead gave way to takes the whole row, as it does otherwise. At rest
    /// the tail gives way before less than `open` is left before the parts.
    pub(crate) fn at_end(mut self, used: f32, open: f32) -> Self {
        self.ending = Some(Ending { used, open });
        self
    }

    /// While the middle is in use (`filled`, or something in it holds the
    /// keyboard focus) and would be narrower than `roomy_middle` beside the
    /// lead and the tail, leave the lead out and give the middle its room.
    /// The tail stays while the middle keeps its minimum. While the middle
    /// rests it needs only `idle_middle` for the tail to stay.
    pub(crate) fn lead_yields(mut self, roomy_middle: f32, idle_middle: f32, filled: bool) -> Self {
        self.yielding = Some(Yielding {
            roomy_middle,
            idle_middle,
            filled,
        });
        self
    }

    /// A shorter form of the tail, shown in its place on a row that has room
    /// for it and not for the whole tail.
    pub(crate) fn short_tail(mut self, short: W) -> Self {
        self.children.truncate(SHORT_TAIL);
        self.children.push(short);
        self
    }
}

/// Where the parts go in a row `available` wide: whether the lead shows, the
/// middle's x and width, and the tail's form and x.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Split {
    lead: bool,
    middle_x: f32,
    middle: f32,
    tail: TailForm,
    tail_x: f32,
}

/// `tail` is the whole tail's width and `short` its shorter form's. `floor`
/// is the least the middle keeps before the tail gives way, first to its short
/// form and then altogether. `roomy_middle` is `Some` while the middle is in
/// use and the lead may give way to it: the width under which it does.
fn split(
    available: f32,
    lead: f32,
    tail: f32,
    short: Option<f32>,
    floor: f32,
    roomy_middle: Option<f32>,
) -> Split {
    let rest = (available - lead).max(0.0);
    // In use and cramped: the lead goes first, then the tail.
    let lead_shows = !roomy_middle.is_some_and(|roomy| rest - tail < roomy);
    let (middle_x, room) = if lead_shows {
        (lead, rest)
    } else {
        (0.0, available.max(0.0))
    };
    let fits = |width: f32| room - width >= floor;
    let (form, width) = if fits(tail) {
        (TailForm::Whole, tail)
    } else {
        match short {
            Some(short) if fits(short) => (TailForm::Short, short),
            _ => (TailForm::Hidden, 0.0),
        }
    };
    Split {
        lead: lead_shows,
        middle_x,
        middle: room - width,
        tail: form,
        tail_x: available - width,
    }
}

/// Where the lead and the middle go in a row that keeps its parts at its end
/// ([`TailRow::at_end`]): the lead's x, the middle's, and the middle's width,
/// with `taken` the most it wants and `keep` the room it leaves before the
/// lead.
fn at_end(split: Split, taken: f32, keep: f32) -> (f32, f32, f32) {
    if !split.lead {
        return (0.0, split.middle_x, split.middle);
    }
    let width = (split.middle - keep).max(0.0).min(taken);
    let spare = split.middle - width;
    (spare, split.middle_x + spare, width)
}

/// The width the whole tail takes in a row whose parts keep to its end
/// ([`TailRow::at_end`]) as `natural` wide: while the middle is in use
/// (`holding`) the widest it has been since the use began (`held`), so a count
/// that narrows as a search is typed moves neither the tools nor the field
/// being typed in. At rest its own width.
fn held_tail(natural: f32, held: f32, holding: bool) -> f32 {
    if holding { natural.max(held) } else { natural }
}

/// The width a resting middle is laid out at in the `room` the row leaves it.
/// Under `min_middle` it cannot show itself whole (the search field's hover
/// would cut its placeholder mid-word), so it keeps to its `idle` width, the
/// magnifier alone, and the rest of its room stays empty.
fn resting_width(room: f32, idle: f32, min_middle: f32) -> f32 {
    if room < min_middle {
        room.min(idle)
    } else {
        room
    }
}

impl<W> TailRow<W> {
    /// The cut a row with neighbours after it ([`Self::at_end`]) makes at its
    /// own end while its parts are wider than it is; `None` while they fit.
    /// What stands after it is drawn clear and takes its own presses.
    fn cut(&self, tree: &Tree, bounds: Rectangle) -> Option<Rectangle> {
        self.ending?;
        let state = tree.state.downcast_ref::<State>();
        tree.children
            .iter()
            .enumerate()
            .filter(|(index, _)| shows(*index, state))
            .any(|(_, part)| part.translation.x + part.size.width > bounds.width + 0.5)
            .then_some(bounds)
    }

    /// Where the parts of a row with neighbours after it take the pointer:
    /// its own bounds, whether or not they are cut. A middle squeezed to
    /// nothing at the row's end still lays its field out at the field's own
    /// least width, past the row, where the press is a neighbour's.
    fn reach(&self, bounds: Rectangle) -> Option<Rectangle> {
        self.ending.map(|_| bounds)
    }
}

/// The cursor as the parts may see it in a row cut at `cut`.
fn cursor_within(cut: Option<Rectangle>, cursor: mouse::Cursor) -> mouse::Cursor {
    match cut {
        Some(cut) if !cursor.is_over(cut) => mouse::Cursor::Unavailable,
        Some(_) | None => cursor,
    }
}

/// Whether the child at `index` is on show. The middle always is: it stays
/// mounted and reachable (it holds the search input a key focuses) even on a
/// row with no room left for it.
fn shows(index: usize, state: &State) -> bool {
    match index {
        LEAD => !state.lead_hidden,
        TAIL => state.tail == TailForm::Whole,
        SHORT_TAIL => state.tail == TailForm::Short,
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

        let short = match (
            self.children.get_mut(SHORT_TAIL),
            tree.children.get_mut(SHORT_TAIL),
        ) {
            (Some(child), Some(tree)) => {
                child.layout(tree, renderer, &natural);
                Some(tree.size.width)
            }
            _ => None,
        };

        let lead = tree.children[LEAD].size.width;
        let focused = tree.state.downcast_ref::<State>().middle_focused;
        let in_use = self.yielding.filter(|yielding| yielding.filled || focused);
        let tail = {
            let state = tree.state.downcast_mut::<State>();
            let holding = self.ending.is_some() && in_use.is_some();
            let tail = held_tail(tree.children[TAIL].size.width, state.tail_held, holding);
            state.tail_held = if holding { tail } else { 0.0 };
            tail
        };
        // A resting middle that takes the lead's room once it is used needs
        // only its idle width for the tail to stay.
        let floor = match (self.yielding, in_use) {
            (Some(yielding), None) => yielding.idle_middle,
            _ => self.min_middle,
        };
        // And one that keeps its parts at its end, the stretch before them.
        let floor = match (self.ending, in_use) {
            (Some(ending), None) => floor + ending.open,
            _ => floor,
        };
        let parts = split(
            max.width,
            lead,
            tail,
            short,
            floor,
            // A middle in use at the end keeps the stretch before the parts
            // too: the lead gives way before less than that is left.
            in_use.map(|yielding| {
                yielding.roomy_middle + self.ending.map_or(0.0, |ending| ending.open)
            }),
        );
        let Split {
            lead: lead_shows,
            tail: tail_form,
            tail_x,
            ..
        } = parts;
        let resting = match in_use {
            Some(_) => None,
            None => self.yielding.map(|yielding| yielding.idle_middle),
        };
        let (lead_x, middle_x, middle) = match (self.ending, resting) {
            (Some(ending), _) if in_use.is_some() => at_end(parts, ending.used, ending.open),
            (Some(_), resting) => at_end(parts, resting.unwrap_or(0.0), 0.0),
            (None, Some(idle)) => (
                0.0,
                parts.middle_x,
                resting_width(parts.middle, idle, self.min_middle),
            ),
            (None, None) => (0.0, parts.middle_x, parts.middle),
        };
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
        // starts over (below). Both of the tail's forms end at the row's end,
        // a held one too: its spare room is before it.
        tree.children[LEAD].translation = Vector::new(lead_x, centred(&tree.children[LEAD]));
        tree.children[MIDDLE].translation = Vector::new(middle_x, centred(&tree.children[MIDDLE]));
        for form in tree.children.iter_mut().skip(TAIL) {
            let x = tail_x.max(max.width - form.size.width);
            form.translation = Vector::new(x, centred(form));
        }
        let state = tree.state.downcast_mut::<State>();
        let lead_left = !lead_shows && !state.lead_hidden;
        state.lead_hidden = !lead_shows;
        state.tail = tail_form;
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
        let cursor = cursor_within(self.reach(layout.bounds()), cursor);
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
        let cursor = cursor_within(self.reach(layout.bounds()), cursor);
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
        let cut = self.cut(tree, layout.bounds());
        let cursor = cursor_within(cut, cursor);
        for (index, (child, (layout, tree))) in self
            .children
            .iter()
            .zip(layout.iter(&tree.children))
            .enumerate()
        {
            if !shows(index, state) {
                continue;
            }
            match cut.and_then(|cut| cut.intersection(viewport)) {
                // A real layer: a narrowed viewport is only a culling hint,
                // and an icon's drawing ignores it.
                Some(clip) => renderer.with_layer(clip, |renderer| {
                    child.draw(tree, renderer, theme, style, layout, cursor, &clip);
                }),
                None => child.draw(tree, renderer, theme, style, layout, cursor, viewport),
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
    use super::{Split, TailForm, at_end, held_tail, resting_width, split};

    /// A row with the lead on show.
    fn led(middle_x: f32, middle: f32, tail: TailForm, tail_x: f32) -> Split {
        Split {
            lead: true,
            middle_x,
            middle,
            tail,
            tail_x,
        }
    }

    /// A row whose lead gave way to a middle in use.
    fn yielded(middle: f32, tail: TailForm, tail_x: f32) -> Split {
        Split {
            lead: false,
            middle_x: 0.0,
            middle,
            tail,
            tail_x,
        }
    }

    #[test]
    fn the_tail_sits_at_the_far_end_while_the_middle_has_room() {
        assert_eq!(
            split(600.0, 200.0, 150.0, None, 96.0, None),
            led(200.0, 250.0, TailForm::Whole, 450.0)
        );
        // Exactly the minimum still shows the tail.
        assert_eq!(
            split(446.0, 200.0, 150.0, None, 96.0, None),
            led(200.0, 96.0, TailForm::Whole, 296.0)
        );
    }

    #[test]
    fn parts_at_the_rows_end_leave_the_spare_room_before_them() {
        // 600 wide, a 200 lead and a 150 tail: 250 between them.
        let resting = split(600.0, 200.0, 150.0, None, 36.0, None);
        assert_eq!(at_end(resting, 36.0, 0.0), (214.0, 414.0, 36.0));
        // In use the middle grows towards the spare room; its end stays.
        let used = split(600.0, 200.0, 150.0, None, 96.0, Some(160.0));
        assert_eq!(at_end(used, 240.0, 0.0), (10.0, 210.0, 240.0));
        // With less than it wants it takes what there is.
        assert_eq!(at_end(used, 400.0, 0.0), (0.0, 200.0, 250.0));
        // ... less the stretch it keeps before the lead.
        assert_eq!(at_end(used, 400.0, 40.0), (40.0, 240.0, 210.0));
        assert_eq!(at_end(used, 240.0, 40.0), (40.0, 240.0, 210.0));
        // With the lead out of its way it has the row.
        let alone = split(300.0, 200.0, 80.0, None, 96.0, Some(160.0));
        assert_eq!(at_end(alone, 240.0, 40.0), (0.0, 0.0, 220.0));
        // A lead wider than the row starts at its edge.
        let over = split(180.0, 200.0, 150.0, None, 36.0, None);
        assert_eq!(at_end(over, 36.0, 0.0), (0.0, 200.0, 0.0));
    }

    #[test]
    fn a_count_narrowing_under_a_search_in_use_moves_no_part() {
        // "9 · 12h 20m" became "0 albums" with a letter typed: the field and
        // the tools before it moved 20 px right under the caret.
        let held = held_tail(96.0, 0.0, true);
        assert_eq!(held, 96.0);
        let held = held_tail(76.0, held, true);
        assert_eq!(held, 96.0);
        // A wider count still takes its room.
        assert_eq!(held_tail(120.0, held, true), 120.0);
        // At rest the count is its own width again.
        assert_eq!(held_tail(76.0, held, false), 76.0);
        // So the middle's end stays where it was: at the end of the row,
        // less the held tail.
        let typed = split(600.0, 200.0, held, None, 36.0, Some(160.0));
        let before = split(600.0, 200.0, 96.0, None, 36.0, Some(160.0));
        assert_eq!(
            at_end(typed, 240.0, 40.0).1 + at_end(typed, 240.0, 40.0).2,
            at_end(before, 240.0, 40.0).1 + at_end(before, 240.0, 40.0).2
        );
    }

    #[test]
    fn a_middle_about_to_starve_takes_the_tails_room() {
        assert_eq!(
            split(440.0, 200.0, 150.0, None, 96.0, None),
            led(200.0, 240.0, TailForm::Hidden, 440.0)
        );
    }

    #[test]
    fn a_lead_wider_than_the_row_leaves_an_empty_middle_and_no_tail() {
        assert_eq!(
            split(180.0, 200.0, 150.0, None, 96.0, None),
            led(200.0, 0.0, TailForm::Hidden, 180.0)
        );
    }

    #[test]
    fn a_middle_in_use_with_room_moves_nothing() {
        // 250 beside the lead and the tail is past the roomy 160.
        assert_eq!(
            split(600.0, 200.0, 150.0, None, 96.0, Some(160.0)),
            split(600.0, 200.0, 150.0, None, 96.0, None),
        );
    }

    #[test]
    fn a_cramped_middle_in_use_takes_the_leads_room_and_keeps_the_tail() {
        assert_eq!(
            split(440.0, 200.0, 150.0, None, 96.0, Some(160.0)),
            yielded(290.0, TailForm::Whole, 290.0)
        );
        // A row with no room for the middle at all while idle.
        assert_eq!(
            split(260.0, 200.0, 80.0, None, 96.0, Some(160.0)),
            yielded(180.0, TailForm::Whole, 180.0)
        );
    }

    #[test]
    fn a_middle_in_use_takes_the_tails_room_last() {
        assert_eq!(
            split(170.0, 200.0, 80.0, None, 96.0, Some(160.0)),
            yielded(170.0, TailForm::Hidden, 170.0)
        );
    }

    #[test]
    fn a_resting_middle_keeps_the_tail_down_to_its_idle_width() {
        // The strip that showed its count only once the search was focused:
        // 440 wide, controls 156, count 209. Resting, the field needs only
        // its magnifier (32), so the count stays; in use it takes the
        // controls' room and the count is where it was.
        assert_eq!(
            split(440.0, 156.0, 209.0, None, 32.0, None),
            led(156.0, 75.0, TailForm::Whole, 231.0)
        );
        assert_eq!(
            split(440.0, 156.0, 209.0, None, 96.0, Some(160.0)),
            yielded(231.0, TailForm::Whole, 231.0)
        );
    }

    #[test]
    fn a_resting_middle_short_of_its_minimum_keeps_to_its_idle_width() {
        // 75 beside the count: the field would draw a cut placeholder under
        // the pointer, so it is its magnifier.
        assert!((resting_width(75.0, 32.0, 96.0) - 32.0).abs() < f32::EPSILON);
        // With its minimum or more it takes the room.
        assert!((resting_width(96.0, 32.0, 96.0) - 96.0).abs() < f32::EPSILON);
        assert!((resting_width(240.0, 32.0, 96.0) - 240.0).abs() < f32::EPSILON);
        // A row with less than the idle width gives what it has.
        assert!((resting_width(15.0, 32.0, 96.0) - 15.0).abs() < f32::EPSILON);
    }

    #[test]
    fn the_short_tail_stands_in_on_a_row_too_narrow_for_the_whole() {
        // 380 wide: the whole count would leave the resting field 15.
        assert_eq!(
            split(380.0, 156.0, 209.0, Some(149.0), 32.0, None),
            led(156.0, 75.0, TailForm::Short, 231.0)
        );
        // The whole tail wins wherever it fits.
        assert_eq!(
            split(397.0, 156.0, 209.0, Some(149.0), 32.0, None),
            led(156.0, 32.0, TailForm::Whole, 188.0)
        );
        // In use, with the lead gone: whole, then short, then none.
        assert_eq!(
            split(380.0, 156.0, 209.0, Some(149.0), 96.0, Some(160.0)),
            yielded(171.0, TailForm::Whole, 171.0)
        );
        assert_eq!(
            split(290.0, 156.0, 209.0, Some(149.0), 96.0, Some(160.0)),
            yielded(141.0, TailForm::Short, 141.0)
        );
        assert_eq!(
            split(240.0, 156.0, 209.0, Some(149.0), 96.0, Some(160.0)),
            yielded(240.0, TailForm::Hidden, 240.0)
        );
        // Resting with no room for either form.
        assert_eq!(
            split(330.0, 156.0, 209.0, Some(149.0), 32.0, None),
            led(156.0, 174.0, TailForm::Hidden, 330.0)
        );
    }
}
