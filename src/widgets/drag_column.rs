// Drag-and-drop column widget for queue reordering.
//
// Adapted from flowsurface's column_drag.rs (credits: github.com/airstrike/dragking).
// Key differences from flowsurface:
// - Whole-row drag (no handle) with 5px movement threshold for click-vs-drag
// - Below threshold, press+release passes through to children (stars, hearts)
// - During active drag, events are NOT forwarded to children, and the release
//   that ends it reaches them with no pointer over them (a drop is no click)

use iced::{
    Element, Length, Padding, Pixels, Point, Rectangle, Size, Theme, Vector,
    advanced::{
        Shell,
        layout::{self, Layout},
        overlay, renderer,
        widget::{Operation, Tree, Widget, tree},
    },
    alignment::Alignment,
    event::Event,
    mouse,
};
use tracing::debug;

/// Minimum vertical movement (px) before a press becomes a drag.
const DRAG_THRESHOLD: f32 = 5.0;

/// Vertical band (px) at the top/bottom of the drag column within which the
/// cursor arms edge auto-scroll during a within-list drag.
const DRAG_EDGE_ZONE_PX: f32 = 48.0;

/// Which vertical edge band (if any) the drag cursor currently occupies. Emitted
/// on the [`DragEvent::Dragged`] channel so the app can drive tick-based edge
/// auto-scroll during a within-list drag. `None` when the cursor is centred.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum EdgeZone {
    #[default]
    None,
    Top,
    Bottom,
}

impl EdgeZone {
    /// Classify a cursor Y (window space) against a widget's vertical bounds:
    /// within `edge_px` of the top (or above it) → `Top`, within `edge_px` of
    /// the bottom (or below it) → `Bottom`, otherwise `None`. When the bounds
    /// are shorter than `2 * edge_px` the zones overlap and `Top` wins; such
    /// short lists top-pack and auto-scroll is a no-op there anyway.
    pub(crate) fn from_cursor(
        cursor_y: f32,
        bounds_top: f32,
        bounds_height: f32,
        edge_px: f32,
    ) -> Self {
        if cursor_y <= bounds_top + edge_px {
            EdgeZone::Top
        } else if cursor_y >= bounds_top + bounds_height - edge_px {
            EdgeZone::Bottom
        } else {
            EdgeZone::None
        }
    }
}

/// The column's tree state: the drag gesture plus the flex layout cache iced's
/// `Column` keeps (it reuses the per-child bookkeeping between layouts).
#[derive(Debug, Default)]
struct State {
    drag: DragState,
    /// The drop target the app was last told of.
    target: Option<usize>,
    flex: layout::flex::Cache,
}

#[derive(Debug, Clone, Default)]
pub(crate) enum DragState {
    #[default]
    Idle,
    Picking {
        index: usize,
        origin: Point,
    },
    Dragging {
        index: usize,
        origin: Point,
        last_cursor: Point,
    },
}

#[derive(Debug, Clone)]
pub enum DragEvent {
    Picked {
        index: usize,
    },
    /// Fired on every cursor move during an active drag. Carries the RAW
    /// (unclamped) cursor so the app-level floating ghost tracks the pointer and
    /// edge detection can see past the list edge; the live `edge` band drives
    /// tick auto-scroll; `target_slot` (from `compute_target_index`) drives the
    /// drop-indicator line. DragColumn never handles the wheel event at all, so
    /// wheel-scroll-during-drag keeps working (the outer scroll `mouse_area`
    /// still sees it).
    Dragged {
        cursor: Point,
        edge: EdgeZone,
        target_slot: usize,
    },
    Dropped {
        index: usize,
        target_index: usize,
    },
}

pub(crate) struct DragColumn<'a, Message, Theme = iced::Theme, Renderer = iced::Renderer> {
    spacing: f32,
    width: Length,
    height: Length,
    children: Vec<Element<'a, Message, Theme, Renderer>>,
    on_drag: Option<Box<dyn Fn(DragEvent) -> Message + 'a>>,
    /// `Some(y)`: a scrolled window. See [`Self::scrolled`].
    first_y: Option<f32>,
    /// `Some(y)`: the first child is held there. See [`Self::held`].
    held_y: Option<f32>,
}

/// The slot index drag events give for the child held over the rows
/// ([`DragColumn::held`]), which is none of the rows: a drag that starts on it,
/// or one let go over it.
pub(crate) const HELD_SLOT: usize = usize::MAX;

impl<'a, Message, Theme, Renderer> DragColumn<'a, Message, Theme, Renderer>
where
    Renderer: renderer::Renderer,
{
    pub(crate) fn new() -> Self {
        Self::from_vec(Vec::new())
    }

    pub(crate) fn with_capacity(capacity: usize) -> Self {
        Self::from_vec(Vec::with_capacity(capacity))
    }

    pub(crate) fn with_children(
        children: impl IntoIterator<Item = Element<'a, Message, Theme, Renderer>>,
    ) -> Self {
        let iterator = children.into_iter();
        Self::with_capacity(iterator.size_hint().0).extend(iterator)
    }

    pub(crate) fn from_vec(children: Vec<Element<'a, Message, Theme, Renderer>>) -> Self {
        Self {
            spacing: 0.0,
            width: Length::Shrink,
            height: Length::Shrink,
            children,
            on_drag: None,
            first_y: None,
            held_y: None,
        }
    }

    pub(crate) fn spacing(mut self, amount: impl Into<Pixels>) -> Self {
        self.spacing = amount.into().0;
        self
    }

    pub(crate) fn width(mut self, width: impl Into<Length>) -> Self {
        self.width = width.into();
        self
    }

    pub(crate) fn height(mut self, height: impl Into<Length>) -> Self {
        self.height = height.into();
        self
    }

    pub(crate) fn push(mut self, child: impl Into<Element<'a, Message, Theme, Renderer>>) -> Self {
        self.children.push(child.into());
        self
    }

    pub(crate) fn extend(
        self,
        children: impl IntoIterator<Item = Element<'a, Message, Theme, Renderer>>,
    ) -> Self {
        children.into_iter().fold(self, Self::push)
    }

    /// Lay the children out from `first_y` down, each at its own height, in a
    /// window that clips them: a list scrolled partway into its first row. A
    /// plain column would instead squeeze the last row into what room is left.
    /// Every child must have a fixed height.
    pub(crate) fn scrolled(mut self, first_y: f32) -> Self {
        self.first_y = Some(first_y);
        self
    }

    /// Hold `child` over the scrolled rows with its top at `y`, clipped with
    /// them: an album's header while its songs scroll beneath. It takes the
    /// pointer ahead of the rows under it, and a drag that starts on it picks
    /// [`HELD_SLOT`]. Pushed before the rows, so it keeps its place in the
    /// widget tree however many of them show. A drag let go over it, or past
    /// the top edge, lands on [`HELD_SLOT`] too.
    pub(crate) fn held(mut self, child: Element<'a, Message, Theme, Renderer>, y: f32) -> Self {
        self.children.insert(0, child);
        self.held_y = Some(y);
        self
    }

    /// How many children lead the rows: the held one, if there is one.
    fn lead(&self) -> usize {
        usize::from(self.held_y.is_some())
    }

    /// The part of the window the held child covers.
    fn held_bounds(&self, layout: Layout, children: &[Tree]) -> Option<Rectangle> {
        self.held_y?;
        let (held, _) = layout.iter(children).next()?;
        held.bounds().intersection(&layout.bounds())
    }

    /// The cursor as the held child and as the rows see it: a scrolled child
    /// can reach past the window, where it must not answer, and nor may a row
    /// behind the held child.
    fn child_cursors(
        &self,
        cursor: mouse::Cursor,
        layout: Layout,
        children: &[Tree],
    ) -> (mouse::Cursor, mouse::Cursor) {
        let hidden = mouse::Cursor::Unavailable;
        if self.first_y.is_none() {
            (cursor, cursor)
        } else if !cursor.is_over(layout.bounds()) {
            (hidden, hidden)
        } else if self
            .held_bounds(layout, children)
            .is_some_and(|held| cursor.is_over(held))
        {
            (cursor, hidden)
        } else {
            (hidden, cursor)
        }
    }

    /// Set the callback for drag events. When `None`, the widget acts as a normal column.
    pub(crate) fn on_drag(mut self, on_drag: impl Fn(DragEvent) -> Message + 'a) -> Self {
        self.on_drag = Some(Box::new(on_drag));
        self
    }

    fn compute_target_index(
        &self,
        cursor_position: Point,
        layout: Layout,
        children: &[Tree],
    ) -> usize {
        let bounds = layout.bounds();
        let cursor_y = cursor_position.y;
        let rows = self.children.len() - self.lead();

        // Past the top edge too: the first row there is behind the held child.
        if self
            .held_bounds(layout, children)
            .is_some_and(|held| cursor_y < held.y + held.height)
        {
            return HELD_SLOT;
        }
        if cursor_y <= bounds.y {
            return 0;
        }
        if cursor_y >= bounds.y + bounds.height {
            return rows;
        }

        for (i, (child_layout, _)) in layout.iter(children).skip(self.lead()).enumerate() {
            let child_bounds = child_layout.bounds();
            let y = child_bounds.y;
            let height = child_bounds.height;
            let middle = y + height / 2.0;

            if cursor_y >= y && cursor_y <= y + height {
                if cursor_y < middle {
                    return i;
                }
                return i + 1;
            } else if cursor_y < y {
                return i;
            }
        }

        rows
    }

    /// The live end of a drag, as the app draws and scrolls by it.
    fn dragged_event(&self, cursor: Point, layout: Layout, children: &[Tree]) -> DragEvent {
        let bounds = layout.bounds();
        DragEvent::Dragged {
            cursor,
            edge: EdgeZone::from_cursor(cursor.y, bounds.y, bounds.height, DRAG_EDGE_ZONE_PX),
            target_slot: self.compute_target_index(cursor, layout, children),
        }
    }
}

impl<Message, Renderer> Default for DragColumn<'_, Message, Theme, Renderer>
where
    Renderer: renderer::Renderer,
{
    fn default() -> Self {
        Self::new()
    }
}

impl<'a, Message, Theme, Renderer: renderer::Renderer>
    FromIterator<Element<'a, Message, Theme, Renderer>>
    for DragColumn<'a, Message, Theme, Renderer>
{
    fn from_iter<T: IntoIterator<Item = Element<'a, Message, Theme, Renderer>>>(iter: T) -> Self {
        Self::with_children(iter)
    }
}

impl<Message, Theme, Renderer> iced::advanced::widget::Meta
    for DragColumn<'_, Message, Theme, Renderer>
{
}

impl<Message, Theme, Renderer> Widget<Message, Theme, Renderer>
    for DragColumn<'_, Message, Theme, Renderer>
where
    Renderer: renderer::Renderer + iced::advanced::text::Renderer,
{
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::default())
    }

    fn diff(&mut self, tree: &mut Tree) {
        tree.diff_children(&mut self.children);

        // A `Fit` axis takes on its children's sizing (a `Fill` child makes
        // the column `Fill`), exactly as iced's own `Column::diff` does.
        if self.width.is_fit() || self.height.is_fit() {
            for child in &self.children {
                let size = child.size();

                self.width = self.width.cross(size.width);
                self.height = self.height.stack(size.height);
            }
        }
    }

    fn size(&self) -> Size<Length> {
        Size {
            width: self.width,
            height: self.height,
        }
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &Renderer, limits: &layout::Limits) {
        if let Some(first_y) = self.first_y {
            let size = limits.resolve(self.width, self.height, Size::ZERO);
            let room = layout::Limits::new(Size::ZERO, Size::new(size.width, f32::MAX));
            let mut children = self.children.iter_mut().zip(&mut tree.children);
            if let Some(held_y) = self.held_y
                && let Some((child, tree)) = children.next()
            {
                child.layout(tree, renderer, &room);
                tree.translation = Vector::new(0.0, held_y);
            }
            let mut y = first_y;
            for (child, tree) in children {
                child.layout(tree, renderer, &room);
                tree.translation = Vector::new(0.0, y);
                y += tree.size.height;
            }
            tree.size = size;
            return;
        }

        let state = tree.state.downcast_mut::<State>();

        tree.size = layout::flex::resolve(
            layout::flex::Axis::Vertical,
            renderer,
            limits,
            self.width,
            self.height,
            Padding::ZERO,
            self.spacing,
            Alignment::Start,
            &mut tree.children,
            &mut self.children,
            &mut state.flex,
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
                .for_each(|(child, (layout, state))| {
                    child.operate(state, layout, viewport, renderer, operation);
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
        // A release that drops a row is no click on what lies under it.
        let mut dropped = false;
        // The window lost the focus with the button down.
        let mut lost = false;

        // Only handle drag logic when on_drag is set
        if self.on_drag.is_some() {
            let state = tree.state.downcast_mut::<State>();
            let action = &mut state.drag;

            match event {
                Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                    let bounds = layout.bounds();
                    if let Some(cursor_position) = cursor.position_over(bounds) {
                        // Find which child was clicked: the held one leads.
                        let pressed = layout
                            .iter(&tree.children)
                            .position(|(child, _)| child.bounds().contains(cursor_position));
                        if let Some(child) = pressed {
                            *action = DragState::Picking {
                                index: child.checked_sub(self.lead()).unwrap_or(HELD_SLOT),
                                origin: cursor_position,
                            };
                        }
                    }
                }
                Event::Mouse(mouse::Event::CursorMoved { .. }) => {
                    match *action {
                        DragState::Picking { index, origin } => {
                            if let Some(cursor_position) = cursor.position() {
                                let dy = (cursor_position.y - origin.y).abs();
                                if dy >= DRAG_THRESHOLD {
                                    // Threshold crossed — transition to Dragging
                                    *action = DragState::Dragging {
                                        index,
                                        origin,
                                        last_cursor: cursor_position,
                                    };
                                    state.target = None;
                                    if let Some(on_drag) = &self.on_drag {
                                        shell.publish(on_drag(DragEvent::Picked { index }));
                                    }
                                }
                            }
                        }
                        DragState::Dragging { origin, index, .. } => {
                            if let Some(cursor_position) = cursor.position() {
                                *action = DragState::Dragging {
                                    last_cursor: cursor_position,
                                    origin,
                                    index,
                                };

                                // Surface the RAW cursor (so the app-level ghost
                                // follows the pointer and edge detection sees
                                // past-edge), the edge band, and the live
                                // drop-target slot. A plain publish on a
                                // CursorMoved: DragColumn never matches the wheel
                                // event, so wheel-scroll-during-drag still reaches
                                // the outer scroll `mouse_area`.
                                if let Some(on_drag) = &self.on_drag {
                                    let event =
                                        self.dragged_event(cursor_position, layout, &tree.children);
                                    if let DragEvent::Dragged { target_slot, .. } = event {
                                        state.target = Some(target_slot);
                                    }
                                    shell.publish(on_drag(event));
                                }

                                shell.request_redraw();
                            }
                        }
                        DragState::Idle => {}
                    }
                }
                // Rows of different heights scrolled under a cursor at rest
                // (the edge auto-scroll, the wheel) move the gap it points at.
                Event::Window(iced::window::Event::RedrawRequested(_))
                    if self.first_y.is_some() =>
                {
                    if let DragState::Dragging { last_cursor, .. } = *action
                        && let Some(on_drag) = &self.on_drag
                    {
                        let event = self.dragged_event(last_cursor, layout, &tree.children);
                        if let DragEvent::Dragged { target_slot, .. } = event
                            && state.target.is_some_and(|target| target != target_slot)
                        {
                            state.target = Some(target_slot);
                            shell.publish(on_drag(event));
                        }
                    }
                }
                Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                    match *action {
                        DragState::Dragging {
                            index, last_cursor, ..
                        } => {
                            let target_index =
                                self.compute_target_index(last_cursor, layout, &tree.children);
                            debug!(
                                "🖱️ [DRAG] Dropped child {} → target {}",
                                index, target_index
                            );
                            if let Some(on_drag) = &self.on_drag {
                                shell.publish(on_drag(DragEvent::Dropped {
                                    index,
                                    target_index,
                                }));
                            }
                            *action = DragState::Idle;
                            dropped = true;
                        }
                        DragState::Picking { .. } => {
                            // Released without exceeding threshold — treat as a click.
                            *action = DragState::Idle;
                        }
                        DragState::Idle => {}
                    }
                }
                // An unfocused window may never hear the button go up.
                Event::Window(iced::window::Event::Unfocused)
                    if !matches!(action, DragState::Idle) =>
                {
                    *action = DragState::Idle;
                    lost = true;
                }
                _ => {}
            }

            // When actively dragging, do NOT forward events to children.
            // This prevents accidental star/heart clicks mid-drag.
            if matches!(
                tree.state.downcast_ref::<State>().drag,
                DragState::Dragging { .. }
            ) {
                return;
            }
        }

        // Forward events to children (normal column behavior). The row the drag
        // began on hears the release that drops it too, and lets go of its
        // press, but with no pointer over it: let go where it was, or where an
        // auto-scroll brought another row, it would count as a click there. A
        // lost one is handed to it the same way, or it stays pressed and takes
        // the next click's release from the row clicked.
        let released = Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left));
        let event = if lost { &released } else { event };
        let cursor = if dropped || lost {
            mouse::Cursor::Unavailable
        } else {
            cursor
        };
        let (held, rows) = self.child_cursors(cursor, layout, &tree.children);
        let lead = self.lead();
        self.children
            .iter_mut()
            .zip(layout.iter_mut(&mut tree.children))
            .enumerate()
            .for_each(|(i, (child, (layout, tree)))| {
                let cursor = if i < lead { held } else { rows };
                child.update(tree, event, layout, cursor, renderer, shell, viewport);
            });
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        if self.on_drag.is_some() {
            match tree.state.downcast_ref::<State>().drag {
                DragState::Dragging { .. } | DragState::Picking { .. } => {
                    return mouse::Interaction::Grabbing;
                }
                DragState::Idle => {}
            }
        }

        let (held, rows) = self.child_cursors(cursor, layout, &tree.children);
        let lead = self.lead();
        self.children
            .iter()
            .zip(layout.iter(&tree.children))
            .enumerate()
            .map(|(i, (child, (layout, state)))| {
                let cursor = if i < lead { held } else { rows };
                child.mouse_interaction(state, layout, cursor, viewport, renderer)
            })
            .max()
            .unwrap_or_default()
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        defaults: &renderer::Style,
        layout: Layout,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        // Every row draws normally in every state — including during a drag.
        //
        // The slot list is a virtualized data-offset window: lifting the grabbed
        // child by its FROZEN slot position (as this widget used to) redraws
        // whatever item currently occupies that slot, so the ghost's content
        // cycled as the list scrolled under the drag. Instead the grabbed row is
        // represented by an app-level floating ghost rendered from data BY
        // IDENTITY (`Nokkvi::render_within_list_drag_slot`), and the destination
        // by the drop-indicator line (`slot_list_view_with_drag`'s
        // `drop_indicator_slot`, fed by the live `DragEvent::Dragged.target_slot`).
        // So the widget never translates a child, and nothing cycles.
        let bounds = layout.bounds();
        let (held, rows) = self.child_cursors(cursor, layout, &tree.children);
        let lead = self.lead();
        let draw = |renderer: &mut Renderer,
                    viewport: &Rectangle,
                    cursor: mouse::Cursor,
                    children: std::ops::Range<usize>| {
            for (child, (layout, state)) in self
                .children
                .iter()
                .zip(layout.iter(&tree.children))
                .skip(children.start)
                .take(children.len())
            {
                child.draw(state, renderer, theme, defaults, layout, cursor, viewport);
            }
        };
        let count = self.children.len();
        if self.first_y.is_none() {
            draw(renderer, viewport, rows, 0..count);
        } else if let Some(window) = bounds.intersection(viewport) {
            renderer.with_layer(window, |renderer| {
                draw(renderer, &window, rows, lead..count);
            });
            // A layer of its own: within one, every text is over every quad.
            if lead > 0 {
                renderer.with_layer(window, |renderer| draw(renderer, &window, held, 0..lead));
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
        overlay::from_children(
            &mut self.children,
            tree,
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
    use super::{DragColumn, EdgeZone};
    use crate::{test_helpers::software_renderer, views::header_row::shown::texts};

    /// An operation reaches what a row says, its links and what is under its
    /// menu among it, as it does in iced's own column.
    #[tokio::test]
    async fn an_operation_reaches_every_row() {
        use iced::Widget as _;

        use crate::widgets::{
            context_menu::{LibraryContextEntry, wrap_library_row},
            link_text::LinkText,
        };
        let renderer = software_renderer().await;
        let menu = wrap_library_row(
            crate::View::Albums,
            0,
            LinkText::new("two").size(12.0).boxed(),
            vec![LibraryContextEntry::GetInfo],
            None,
            |_, _| (),
            |_| (),
        );
        let rows = vec![iced::widget::text("one").boxed(), menu];
        let column: DragColumn<'_, (), iced::Theme, iced::Renderer> = DragColumn::from_vec(rows);
        let shown = texts(column.boxed(), 100.0, 100.0, &renderer);
        let said: Vec<_> = shown.iter().map(|(text, _)| text.as_str()).collect();
        assert_eq!(said, ["one", "two"]);
    }

    #[tokio::test]
    async fn a_shaky_click_on_a_row_drags_nothing() {
        use iced::Widget as _;
        let renderer = software_renderer().await;
        let rows = (0..3).map(|_| iced::widget::Space::new().width(100.0).height(20.0).boxed());
        let column: DragColumn<'_, String, iced::Theme, iced::Renderer> =
            DragColumn::from_vec(rows.collect()).on_drag(|event| format!("{event:?}"));
        let mut hand = crate::test_helpers::Hand::new(&renderer, column, (100.0, 60.0));
        let sent = hand.drag((50.0, 10.0).into(), (50.0, 13.0).into());
        assert!(sent.is_empty(), "{sent:?}");
        let sent = hand.drag((50.0, 10.0).into(), (50.0, 55.0).into());
        assert_eq!(
            sent.last().map(String::as_str),
            Some("Dropped { index: 0, target_index: 3 }")
        );
    }

    // bounds: top = 100, height = 400 → bottom = 500, edge band = 48px.
    const TOP: f32 = 100.0;
    const HEIGHT: f32 = 400.0;
    const EDGE: f32 = 48.0;

    #[test]
    fn edge_zone_middle_is_none() {
        assert_eq!(
            EdgeZone::from_cursor(300.0, TOP, HEIGHT, EDGE),
            EdgeZone::None
        );
    }

    #[test]
    fn edge_zone_just_inside_top() {
        // 148 is exactly top+edge → Top (inclusive).
        assert_eq!(
            EdgeZone::from_cursor(148.0, TOP, HEIGHT, EDGE),
            EdgeZone::Top
        );
        assert_eq!(
            EdgeZone::from_cursor(120.0, TOP, HEIGHT, EDGE),
            EdgeZone::Top
        );
    }

    #[test]
    fn edge_zone_just_inside_bottom() {
        // 452 is exactly bottom-edge → Bottom (inclusive).
        assert_eq!(
            EdgeZone::from_cursor(452.0, TOP, HEIGHT, EDGE),
            EdgeZone::Bottom
        );
        assert_eq!(
            EdgeZone::from_cursor(480.0, TOP, HEIGHT, EDGE),
            EdgeZone::Bottom
        );
    }

    #[test]
    fn edge_zone_past_edges_clamp_to_bands() {
        // Above the top / below the bottom still classify as Top / Bottom.
        assert_eq!(
            EdgeZone::from_cursor(90.0, TOP, HEIGHT, EDGE),
            EdgeZone::Top
        );
        assert_eq!(
            EdgeZone::from_cursor(520.0, TOP, HEIGHT, EDGE),
            EdgeZone::Bottom
        );
    }

    #[test]
    fn edge_zone_default_is_none() {
        assert_eq!(EdgeZone::default(), EdgeZone::None);
    }
}
