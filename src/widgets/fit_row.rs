//! `FitRow`: a single-line row whose first child always shows and whose
//! later children show only while they fit whole.
//!
//! A slot-list title is followed by small tags (a release type, an album
//! version). The title must never give way to them: in a narrow pane a tag
//! that no longer fits beside the full title is left out entirely, never
//! squeezed, wrapped or cut in half. A plain `Row` can't do that, because it
//! hands each child whatever width is left and draws it regardless.
//!
//! A one-line row ends in its artist instead, which may be cut:
//! [`FitRow::rest`] takes the room the title leaves, and a title too long to
//! leave it any ends early for it ([`FitRow::lead_least`]).

use iced::{
    Event, Length, Rectangle, Size, Vector,
    advanced::{
        Layout, Shell, Widget, layout, mouse, overlay, renderer,
        widget::{Operation, Tree},
    },
};

/// A row that lays its first child out at full width (so its own ellipsis
/// still works), then places each later child after it at its natural width
/// while there is room. The first child that doesn't fit, and every one after
/// it, is hidden: not drawn, not hit-tested.
pub(crate) struct FitRow<W> {
    children: Vec<W>,
    spacing: f32,
    /// The second child always shows too ([`Self::keep`]).
    keeps_second: bool,
    /// The last child takes the room left ([`Self::rest`]).
    rest: Option<Rest>,
}

/// How the child that takes the room left stands in it.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Rest {
    /// The least room it may be cut to.
    least: f32,
    /// The gap before it.
    gap: f32,
    /// It outstays the children that show while they fit
    /// ([`FitRow::rest_first`]).
    first: bool,
    /// What the lead may be cut to for it ([`FitRow::lead_least`]).
    lead_least: Option<f32>,
}

impl<W> FitRow<W> {
    /// A row leading with `lead`, the child that always shows.
    pub(crate) fn new(lead: W) -> Self {
        Self {
            children: vec![lead],
            spacing: 0.0,
            keeps_second: false,
            rest: None,
        }
    }

    /// Add the child that stands right after the lead and always shows: the
    /// lead ends early for it. Comes before every [`Self::push`].
    pub(crate) fn keep(mut self, child: W) -> Self {
        debug_assert_eq!(self.children.len(), 1, "kept right after the lead");
        self.children.push(child);
        self.keeps_second = true;
        self
    }

    /// Add a child that shows only while it fits whole after the ones before.
    pub(crate) fn push(mut self, child: W) -> Self {
        self.children.push(child);
        self
    }

    /// Add the last child, which takes the room the others leave, `gap` px
    /// after them: whole where it fits, cut by its own ellipsis down to
    /// `least` px, and left out where even that is not to be had.
    pub(crate) fn rest(mut self, child: W, least: f32, gap: f32) -> Self {
        self.children.push(child);
        self.rest = Some(Rest {
            least,
            gap,
            first: false,
            lead_least: None,
        });
        self
    }

    /// Let a lead that leaves the [`Self::rest`] no room end early for it, in
    /// its own ellipsis, but never under `least` px: there the rest goes. Of a
    /// lead with pushed children showing after it nothing is cut.
    pub(crate) fn lead_least(mut self, least: Option<f32>) -> Self {
        if let Some(rest) = &mut self.rest {
            rest.lead_least = least;
        }
        self
    }

    /// Let the pushed children leave before the [`Self::rest`] does: they show
    /// only where it still gets its least room after them.
    pub(crate) fn rest_first(mut self) -> Self {
        if let Some(rest) = &mut self.rest {
            rest.first = true;
        }
        self
    }

    /// The gap between neighbours.
    pub(crate) fn spacing(mut self, spacing: f32) -> Self {
        self.spacing = spacing;
        self
    }
}

/// The width a later child is measured in: far wider than any row, and
/// finite so no layout arithmetic downstream meets an infinity.
const MEASURE_WIDTH: f32 = 100_000.0;

/// Where each child goes: `Some(x)` for a child that shows, `None` for one
/// that is hidden. `widths[0]` is the lead's laid-out width (already capped
/// at the row's); the rest are natural widths, to end within `available`.
fn placements(widths: &[f32], spacing: f32, available: f32) -> Vec<Option<f32>> {
    let mut next_x = 0.0;
    let mut hidden = false;
    widths
        .iter()
        .enumerate()
        .map(|(i, width)| {
            if i == 0 {
                next_x = *width;
                return Some(0.0);
            }
            let x = next_x + spacing;
            // Half a pixel of slack absorbs text-measurement rounding.
            if hidden || x + width > available + 0.5 {
                hidden = true;
                return None;
            }
            next_x = x + width;
            Some(x)
        })
        .collect()
}

impl Rest {
    /// The most a child whose row is `used` px full of `available` may take,
    /// and whether it may be cut to that. `None` when nothing is left for it.
    fn room(self, used: f32, available: f32) -> Option<(f32, bool)> {
        let room = available - used - self.gap;
        (room > 0.0).then_some((room, room >= self.least))
    }
}

impl<W> FitRow<W> {
    /// Lay the lead out short enough for `rest`, the last child, and that in
    /// the room this leaves: where each child then goes, the pushed ones
    /// nowhere. `None`, and nothing changed that shows, where the lead would
    /// have to go under its own least. `kept` is what the kept child takes of
    /// `max`, its gap with it.
    fn lead_cut_for<Message, Theme, Renderer>(
        &mut self,
        rest: Rest,
        tree: &mut Tree,
        renderer: &Renderer,
        max: Size,
        kept: f32,
    ) -> Option<Vec<Option<f32>>>
    where
        W: Widget<Message, Theme, Renderer>,
        Renderer: iced::advanced::Renderer,
    {
        let lead_least = rest.lead_least?;
        let last = self.children.len() - 1;
        let mut width_in = |child: usize, width: f32| {
            let limits = layout::Limits::new(Size::ZERO, Size::new(width, max.height));
            let tree = &mut tree.children[child];
            self.children[child].layout(tree, renderer, &limits);
            tree.size.width
        };
        let least = width_in(last, MEASURE_WIDTH).min(rest.least);
        let room = max.width - kept - rest.gap - least;
        if room < lead_least {
            return None;
        }
        let lead = width_in(0, room);
        // With what the lead's ellipsis left of its own room.
        width_in(last, max.width - lead - kept - rest.gap);
        let mut places = vec![None; self.children.len()];
        places[0] = Some(0.0);
        if self.keeps_second {
            places[1] = Some(lead + self.spacing);
        }
        places[last] = Some(lead + kept + rest.gap);
        Some(places)
    }
}

/// Whether a child laid out by [`FitRow::layout`] is one that shows: hidden
/// children are given no size.
fn shows(tree: &Tree) -> bool {
    tree.size.width > 0.0
}

impl<W> iced::advanced::widget::Meta for FitRow<W> {}

impl<W, Message, Theme, Renderer> Widget<Message, Theme, Renderer> for FitRow<W>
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
            height: Length::Shrink,
        }
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &Renderer, limits: &layout::Limits) {
        let max = limits.max;
        // The lead may use the whole width; the rest are measured unbounded
        // so their natural width is known before deciding whether they fit.
        let natural_limits = layout::Limits::new(Size::ZERO, Size::new(MEASURE_WIDTH, max.height));
        let kept = if self.keeps_second {
            self.children[1].layout(&mut tree.children[1], renderer, &natural_limits);
            tree.children[1].size.width + self.spacing
        } else {
            0.0
        };
        let lead_max = Size::new((max.width - kept).max(0.0), max.height);
        let lead_limits = layout::Limits::new(Size::ZERO, lead_max);
        let measured = self.children.len() - usize::from(self.rest.is_some());
        for (i, (child, tree)) in self
            .children
            .iter_mut()
            .zip(&mut tree.children)
            .take(measured)
            .enumerate()
            // The kept one has its size already.
            .filter(|(i, _)| *i != 1 || !self.keeps_second)
        {
            let child_limits = if i == 0 {
                &lead_limits
            } else {
                &natural_limits
            };
            child.layout(tree, renderer, child_limits);
        }

        let widths: Vec<f32> = tree.children[..measured]
            .iter()
            .map(|child| child.size.width)
            .collect();
        // What a rest that comes first needs is held back from the others.
        let held = match self.rest {
            Some(rest) if rest.first => {
                let (child, tree) = (&mut self.children[measured], &mut tree.children[measured]);
                child.layout(tree, renderer, &natural_limits);
                rest.gap + tree.size.width.min(rest.least)
            }
            _ => 0.0,
        };
        let mut places = placements(&widths, self.spacing, max.width - held);
        if let Some(rest) = self.rest {
            let used = places
                .iter()
                .zip(&widths)
                .filter_map(|(place, width)| place.map(|x| x + width))
                .fold(0.0, f32::max);
            let (child, last) = (&mut self.children[measured], &mut tree.children[measured]);
            places.push(rest.room(used, max.width).and_then(|(room, may_cut)| {
                // One layout either way: at the room it may be cut to, or at
                // its own width to see whether it fits whole.
                let width = if may_cut { room } else { MEASURE_WIDTH };
                let limits = layout::Limits::new(Size::ZERO, Size::new(width, max.height));
                child.layout(last, renderer, &limits);
                (last.size.width <= room + 0.5).then_some(used + rest.gap)
            }));
            let hidden = |place: &Option<f32>| place.is_none();
            if places[1 + usize::from(self.keeps_second)..]
                .iter()
                .all(hidden)
                && let Some(cut) = self.lead_cut_for(rest, tree, renderer, limits.max, kept)
            {
                places = cut;
            }
        }
        let height = tree
            .children
            .iter()
            .zip(&places)
            .filter(|(_, place)| place.is_some())
            .map(|(child, _)| child.size.height)
            .fold(0.0, f32::max);
        let mut content_width = 0.0_f32;
        for (child, place) in tree.children.iter_mut().zip(&places) {
            match place {
                Some(x) => {
                    child.translation = Vector::new(*x, (height - child.size.height) / 2.0);
                    content_width = content_width.max(x + child.size.width);
                }
                None => {
                    child.translation = Vector::ZERO;
                    child.size = Size::ZERO;
                }
            }
        }

        tree.size = limits.resolve(
            Length::Fill,
            Length::Shrink,
            Size::new(content_width, height),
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
        operation.container(None, layout.bounds(), viewport);
        operation.traverse(&mut |operation| {
            self.children
                .iter_mut()
                .zip(layout.iter_mut(&mut tree.children))
                .filter(|(_, (_, tree))| shows(tree))
                .for_each(|(child, (layout, tree))| {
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
        for (child, (layout, tree)) in self
            .children
            .iter_mut()
            .zip(layout.iter_mut(&mut tree.children))
        {
            if shows(tree) {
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
            .filter(|(_, (_, tree))| shows(tree))
            .map(|(child, (layout, tree))| {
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
        for (child, (layout, tree)) in self.children.iter().zip(layout.iter(&tree.children)) {
            if shows(tree) {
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
            .filter(|(_, (_, tree))| shows(tree))
            .flat_map(|(child, (layout, tree))| {
                child.overlay(tree, layout, renderer, viewport, translation, window)
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::{Rest, placements};

    #[test]
    fn everything_shows_while_it_fits() {
        assert_eq!(
            placements(&[100.0, 30.0, 20.0], 6.0, 200.0),
            [Some(0.0), Some(106.0), Some(142.0)]
        );
        // Exactly full still fits.
        assert_eq!(
            placements(&[100.0, 30.0], 6.0, 136.0),
            [Some(0.0), Some(106.0)]
        );
    }

    #[test]
    fn a_child_that_does_not_fit_whole_is_hidden_with_all_after_it() {
        // The second tag would end at 162 of 150: it and the small third
        // one (which alone would fit) are both dropped, so tags never
        // reorder or leave a gap.
        assert_eq!(
            placements(&[100.0, 30.0, 20.0, 4.0], 6.0, 150.0),
            [Some(0.0), Some(106.0), None, None]
        );
    }

    #[test]
    fn a_lead_that_fills_the_row_leaves_no_room_for_tags() {
        assert_eq!(placements(&[150.0, 30.0], 6.0, 150.0), [Some(0.0), None]);
        // The lead always shows, even alone.
        assert_eq!(placements(&[150.0], 6.0, 150.0), [Some(0.0)]);
        assert_eq!(placements(&[], 6.0, 150.0), []);
    }

    #[test]
    fn the_rest_is_cut_down_to_its_least_and_then_left_out() {
        let rest = Rest {
            least: 56.0,
            gap: 6.0,
            first: false,
            lead_least: None,
        };
        assert_eq!(rest.room(100.0, 200.0), Some((94.0, true)));
        assert_eq!(rest.room(138.0, 200.0), Some((56.0, true)));
        // Too little to cut it to: whole or not at all.
        assert_eq!(rest.room(139.0, 200.0), Some((55.0, false)));
        assert_eq!(rest.room(194.0, 200.0), None);
        assert_eq!(rest.room(200.0, 200.0), None);
    }

    /// The last child takes what the title and its mark leave: whole, cut, or
    /// not at all, and a short one shows whole where a long one would go.
    #[tokio::test]
    async fn the_rest_takes_the_room_the_others_leave() {
        use iced::{Length, Size, Widget as _, widget::Space};
        let renderer = crate::test_helpers::software_renderer().await;
        for (lead, rest, laid) in [
            (60.0, 40.0, (79.0, 40.0)),
            (60.0, 400.0, (79.0, 71.0)),
            (100.0, 400.0, (0.0, 0.0)),
            (100.0, 25.0, (119.0, 25.0)),
            (400.0, 25.0, (0.0, 0.0)),
        ] {
            let cell = |width: f32| Space::new().width(Length::Fixed(width)).height(10.0);
            let mut row: iced::Element<'_, ()> = super::FitRow::new(cell(lead))
                .keep(cell(10.0))
                .rest(cell(rest), 56.0, 3.0)
                .spacing(6.0)
                .boxed();
            let tree = crate::test_helpers::mount(&renderer, &mut row, Size::new(150.0, 20.0));
            let last = &tree.children[2];
            assert_eq!(
                (last.translation.x, last.size.width),
                laid,
                "{rest} after {lead}"
            );
        }
    }

    /// A lead too long to leave the rest any room ends early for it, by no
    /// more than the rest's least room or its own width; a row too narrow for
    /// both keeps the lead whole, and one that shows both as it is, or a tag
    /// after the lead, is left alone.
    #[tokio::test]
    async fn a_long_lead_ends_early_for_the_rest() {
        use iced::{Length, Size, Widget as _, widget::Space};
        let renderer = crate::test_helpers::software_renderer().await;
        for (lead, tag, rest, width, laid) in [
            // Both show: nothing is cut that was not before.
            (60.0, 200.0, 400.0, 150.0, [60.0, 0.0, 71.0]),
            (100.0, 200.0, 25.0, 150.0, [100.0, 0.0, 25.0]),
            // The lead gives the least there has to be, and no more.
            (100.0, 200.0, 400.0, 150.0, [75.0, 0.0, 56.0]),
            (400.0, 200.0, 400.0, 150.0, [75.0, 0.0, 56.0]),
            (400.0, 200.0, 25.0, 150.0, [106.0, 0.0, 25.0]),
            // A tag that would fit in the rest's room does not take it.
            (400.0, 30.0, 400.0, 150.0, [75.0, 0.0, 56.0]),
            (80.0, 30.0, 400.0, 150.0, [80.0, 30.0, 0.0]),
            // Under the lead's own least the rest goes.
            (400.0, 200.0, 400.0, 145.0, [70.0, 0.0, 56.0]),
            (400.0, 200.0, 400.0, 144.0, [128.0, 0.0, 0.0]),
        ] {
            let cell = |width: f32| Space::new().width(Length::Fixed(width)).height(10.0);
            let mut row: iced::Element<'_, ()> = super::FitRow::new(cell(lead))
                .keep(cell(10.0))
                .push(cell(tag))
                .rest(cell(rest), 56.0, 3.0)
                .lead_least(Some(70.0))
                .spacing(6.0)
                .boxed();
            let tree = crate::test_helpers::mount(&renderer, &mut row, Size::new(width, 20.0));
            let widths = [0, 2, 3].map(|child: usize| tree.children[child].size.width);
            assert_eq!(widths, laid, "{lead}, {tag}, {rest} in {width}");
            let mark = &tree.children[1];
            assert_eq!(
                (mark.translation.x, mark.size.width),
                (widths[0] + 6.0, 10.0)
            );
            if widths[2] > 0.0 {
                let after = widths[0] + 16.0 + 3.0;
                assert_eq!(tree.children[3].translation.x, after);
            }
        }
    }

    /// ... and every row that showed its rest without that is laid out as it
    /// was, to the pixel.
    #[tokio::test]
    async fn a_row_that_shows_its_rest_is_not_touched() {
        use iced::{Length, Size, Widget as _, widget::Space};
        let renderer = crate::test_helpers::software_renderer().await;
        let laid = |lead: f32, tag: f32, rest: f32, width: f32, least: Option<f32>| {
            let cell = |width: f32| Space::new().width(Length::Fixed(width)).height(10.0);
            let mut row: iced::Element<'_, ()> = super::FitRow::new(cell(lead))
                .push(cell(tag))
                .rest(cell(rest), 56.0, 9.0)
                .lead_least(least)
                .spacing(6.0)
                .boxed();
            let tree = crate::test_helpers::mount(&renderer, &mut row, Size::new(width, 20.0));
            let children = tree.children.iter();
            children
                .map(|child| (child.translation.x, child.size.width))
                .collect::<Vec<_>>()
        };
        let (mut same, mut cut) = (0, 0);
        for width in (60..400).step_by(7) {
            for lead in (20..420).step_by(9) {
                for (tag, rest) in [(30, 20), (30, 90), (500, 20), (500, 90), (500, 600)] {
                    let [width, lead, tag, rest] = [width, lead, tag, rest].map(|px| px as f32);
                    let before = laid(lead, tag, rest, width, None);
                    let after = laid(lead, tag, rest, width, Some(100.0));
                    if before[2].1 > 0.0 || before[1].1 > 0.0 {
                        assert_eq!(before, after, "{lead}, {tag}, {rest} in {width}");
                        same += 1;
                    } else if before != after {
                        assert!(after[0].1 >= 100.0 && after[2].1 >= rest.min(56.0));
                        cut += 1;
                    }
                }
            }
        }
        assert!(same > 1000 && cut > 1000, "{same} the same, {cut} cut");
    }

    /// A rest that comes first keeps its least room, or its own width where
    /// that is less, and the tags show in what is left.
    #[tokio::test]
    async fn a_rest_that_comes_first_outstays_the_tags() {
        use iced::{Length, Size, Widget as _, widget::Space};
        let renderer = crate::test_helpers::software_renderer().await;
        for (first, lead, rest, tag, laid) in [
            (false, 60.0, 400.0, 30.0, 0.0),
            (true, 60.0, 400.0, 0.0, 87.0),
            (true, 40.0, 400.0, 30.0, 71.0),
            (true, 60.0, 20.0, 30.0, 20.0),
        ] {
            let cell = |width: f32| Space::new().width(Length::Fixed(width)).height(10.0);
            let row = super::FitRow::new(cell(lead))
                .push(cell(30.0))
                .rest(cell(rest), 56.0, 3.0)
                .spacing(6.0);
            let row = if first { row.rest_first() } else { row };
            let mut row: iced::Element<'_, ()> = row.boxed();
            let tree = crate::test_helpers::mount(&renderer, &mut row, Size::new(150.0, 20.0));
            let widths = [1, 2].map(|child: usize| tree.children[child].size.width);
            assert_eq!(widths, [tag, laid], "{first}: {rest} after {lead}");
        }
    }

    /// A kept child stands right after a short lead, and ends a long one early
    /// instead of leaving the row; the tags after it still go when they don't
    /// fit.
    #[tokio::test]
    async fn a_kept_child_shows_whatever_the_lead_needs() {
        use iced::{Length, Size, Widget as _, widget::Space};
        let renderer = crate::test_helpers::software_renderer().await;
        let room = Size::new(150.0, 20.0);
        for (lead, lead_width, tag) in [(60.0, 60.0, 30.0), (400.0, 134.0, 0.0)] {
            let cell = |width: f32| Space::new().width(Length::Fixed(width)).height(10.0);
            let mut row: iced::Element<'_, ()> = super::FitRow::new(cell(lead))
                .keep(cell(10.0))
                .push(cell(30.0))
                .spacing(6.0)
                .boxed();
            let tree = crate::test_helpers::mount(&renderer, &mut row, room);
            let laid: Vec<_> = tree
                .children
                .iter()
                .map(|child| (child.translation.x, child.size.width))
                .collect();
            assert_eq!(laid[0], (0.0, lead_width));
            assert_eq!(laid[1], (lead_width + 6.0, 10.0));
            assert_eq!(laid[2].1, tag);
        }
    }
}
