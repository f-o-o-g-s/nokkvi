//! Press-and-drag reorder strip for a short run of children (the nav tabs): a
//! row or column whose children move by dragging.
//!
//! Unlike [`super::drag_column::DragColumn`] (a virtualized slot window, so its
//! ghost is rendered app-side from data), every child here is on screen, so the
//! strip animates the drag itself, browser-tab style: the grabbed child follows
//! the cursor along the strip's axis and the others step aside to show where it
//! will land. A drop somewhere new publishes `on_reorder(key, to)`, `to` being
//! the child's index in the new order.
//!
//! The strip owns its children's clicks, because a press can't tell a click
//! from a drag yet: a press and release on one child publishes `on_select`, so
//! dragging a tab never opens it. A child takes a press only where it shows the
//! pointer cursor, so the gaps inside a cell stay dead. While a drag is live
//! the children get no pointer events, so nothing under the moving tab hovers,
//! and an empty overlay holds the pointer ([`HeldPointer`]), so nothing beside
//! the strip does either.
//! Escape (which publishes `on_cancel`), losing the window or losing the touch
//! drops the child back where it was.
//!
//! A gesture names its child by key: the order can change under it (a config
//! hot reload), and an index would then move whichever child sits there now.
//!
//! The strip may sit in a scrolling list (a Navigation pane too short for its
//! rows). There its layout and the cursor it is handed are in the list's
//! coordinates while a pointer event still carries the window's, so it reads
//! every event's point through the translation its `overlay` call is handed;
//! and a dragged child stays in the part of the strip that is on screen.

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
    keyboard, mouse, touch, window,
};

/// Movement (px) along the strip's axis before a press becomes a drag. The
/// same 5 px as the queue's `DragColumn`.
const DRAG_THRESHOLD: f32 = 5.0;

/// A drag that never got further than this (px) and drops where it began was a
/// sloppy click, and selects.
const CLICK_SLOP: f32 = 12.0;

/// The strip's main axis.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StripAxis {
    Horizontal,
    Vertical,
}

impl StripAxis {
    fn main(self, point: Point) -> f32 {
        match self {
            Self::Horizontal => point.x,
            Self::Vertical => point.y,
        }
    }

    /// `(start, length)` of a rectangle along the main axis.
    fn span(self, rect: Rectangle) -> (f32, f32) {
        match self {
            Self::Horizontal => (rect.x, rect.width),
            Self::Vertical => (rect.y, rect.height),
        }
    }

    fn vector(self, amount: f32) -> Vector {
        match self {
            Self::Horizontal => Vector::new(amount, 0.0),
            Self::Vertical => Vector::new(0.0, amount),
        }
    }
}

/// What holds a child: the left mouse button or one finger.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Pointer {
    Mouse,
    Finger(touch::Finger),
}

/// What a pointer event does to a gesture.
#[derive(Debug, Clone, Copy)]
enum Phase {
    Press,
    Move(Point),
    Release,
    /// The system took the touch away: never a click, never a drop.
    Lost,
}

/// The pointer and phase of a mouse or touch event the strip acts on.
fn pointer_event(event: &Event) -> Option<(Pointer, Phase)> {
    let (pointer, phase) = match event {
        Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
            (Pointer::Mouse, Phase::Press)
        }
        Event::Mouse(mouse::Event::CursorMoved { position, .. }) => {
            (Pointer::Mouse, Phase::Move(*position))
        }
        Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
            (Pointer::Mouse, Phase::Release)
        }
        Event::Touch(touch::Event::FingerPressed { id, .. }) => {
            (Pointer::Finger(*id), Phase::Press)
        }
        Event::Touch(touch::Event::FingerMoved { id, position }) => {
            (Pointer::Finger(*id), Phase::Move(*position))
        }
        Event::Touch(touch::Event::FingerLifted { id, .. }) => {
            (Pointer::Finger(*id), Phase::Release)
        }
        Event::Touch(touch::Event::FingerLost { id, .. }) => (Pointer::Finger(*id), Phase::Lost),
        _ => return None,
    };
    Some((pointer, phase))
}

fn is_escape(event: &Event) -> bool {
    matches!(
        event,
        Event::Keyboard(keyboard::Event::KeyPressed {
            key: keyboard::Key::Named(keyboard::key::Named::Escape),
            ..
        })
    )
}

#[derive(Debug, Clone, Copy, Default)]
enum Drag<K> {
    #[default]
    Idle,
    Picking {
        pointer: Pointer,
        key: K,
        origin: Point,
        /// Where the pointer last was. The release is judged by this: iced
        /// hands every event of a batch the batch's LAST cursor, so a quick
        /// click on the way elsewhere would read as released off the child.
        at: Point,
    },
    Dragging {
        pointer: Pointer,
        key: K,
        origin: Point,
        at: Point,
        /// The furthest the pointer got from `origin` along the axis.
        reach: f32,
    },
}

impl<K: Copy> Drag<K> {
    fn pointer(&self) -> Option<Pointer> {
        match self {
            Self::Idle => None,
            Self::Picking { pointer, .. } | Self::Dragging { pointer, .. } => Some(*pointer),
        }
    }
}

#[derive(Debug)]
struct State<K> {
    drag: Drag<K>,
    flex: layout::flex::Cache,
    /// From the strip's layout to the window: zero unless something the
    /// strip sits in scrolls. iced hands it to `overlay`, which it calls
    /// ahead of every batch of events.
    translation: Vector,
}

impl<K> Default for State<K> {
    fn default() -> Self {
        Self {
            drag: Drag::Idle,
            flex: layout::flex::Cache::default(),
            translation: Vector::ZERO,
        }
    }
}

/// `delta` held to where a child at `span` (`(start, length)`) stays inside
/// `visible` (`(start, end)`), the stretch of the strip's axis on screen. A
/// child that rests partly out of sight is never pulled further in than it
/// rests: a drag starts from where the child is.
fn within_sight(span: (f32, f32), visible: (f32, f32), delta: f32) -> f32 {
    let (start, len) = span;
    let back = (visible.0 - start).min(0.0);
    let on = (visible.1 - start - len).max(0.0);
    delta.min(on).max(back)
}

/// A drag laid out along the axis.
#[derive(Debug, PartialEq)]
struct Arrangement {
    /// The index the grabbed child takes in the new order.
    to: usize,
    /// How far each child is drawn from its resting place.
    offsets: Vec<f32>,
}

/// Lay out a drag of child `index` by `delta` px. `spans` are the children's
/// resting `(start, length)`, `spacing` the gap between them.
///
/// The grabbed child stays inside the strip, and it takes the place of every
/// child whose middle its LEADING edge has passed: at either wall it has passed
/// them all, so a child pushed to the end always lands there, however wide it
/// is (comparing middles left a wide one stuck a place short).
fn arrange(spans: &[(f32, f32)], spacing: f32, index: usize, delta: f32) -> Arrangement {
    let mut offsets = vec![0.0; spans.len()];
    let (Some(&(start, len)), Some(&(first, _)), Some(&(last, last_len))) =
        (spans.get(index), spans.first(), spans.last())
    else {
        return Arrangement { to: index, offsets };
    };
    // `min` then `max`: `clamp` panics should rounding put the bounds the
    // wrong way round (one child as long as the strip).
    let delta = delta.min(last + last_len - start - len).max(first - start);
    let edge = if delta > 0.0 { start + len } else { start } + delta;
    let to = spans
        .iter()
        .enumerate()
        .filter(|(i, (start, len))| *i != index && start + len / 2.0 < edge)
        .count();
    for (i, offset) in offsets.iter_mut().enumerate() {
        *offset = if i == index {
            delta
        } else {
            f32::from(step_aside(i, index, to)) * (len + spacing)
        };
    }
    Arrangement { to, offsets }
}

/// Which way child `i` steps aside while child `from` is held over `to`
/// (its place in the new order): `1` toward the end, `-1` toward the start, `0` stays.
fn step_aside(i: usize, from: usize, to: usize) -> i8 {
    if i == from {
        return 0;
    }
    if from < to && i > from && i <= to {
        -1
    } else if to < from && i >= to && i < from {
        1
    } else {
        0
    }
}

/// `K` names a child: `on_select` and `on_reorder` say which one by its key.
pub(crate) struct DragStrip<'a, K, Message, Renderer = iced::Renderer> {
    axis: StripAxis,
    spacing: f32,
    width: Length,
    height: Length,
    align: Alignment,
    keys: Vec<K>,
    children: Vec<Element<'a, Message, Theme, Renderer>>,
    on_select: Box<dyn Fn(K) -> Message + 'a>,
    on_reorder: Box<dyn Fn(K, usize) -> Message + 'a>,
    on_cancel: Message,
}

impl<'a, K, Message, Renderer> DragStrip<'a, K, Message, Renderer>
where
    K: Copy + PartialEq + 'static,
    Message: Clone,
    Renderer: renderer::Renderer,
{
    /// `on_select(key)`: the child was clicked. `on_reorder(key, to)`: a drag
    /// dropped it somewhere new, `to` being its index in the new order.
    /// `on_cancel`: the key press being handled is the Escape that dropped a
    /// dragged child back.
    pub(crate) fn new(
        axis: StripAxis,
        on_select: impl Fn(K) -> Message + 'a,
        on_reorder: impl Fn(K, usize) -> Message + 'a,
        on_cancel: Message,
    ) -> Self {
        Self {
            axis,
            spacing: 0.0,
            width: Length::Shrink,
            height: Length::Shrink,
            align: Alignment::Start,
            keys: Vec::new(),
            children: Vec::new(),
            on_select: Box::new(on_select),
            on_reorder: Box::new(on_reorder),
            on_cancel,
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

    /// Cross-axis alignment of the children.
    pub(crate) fn align(mut self, align: Alignment) -> Self {
        self.align = align;
        self
    }

    pub(crate) fn push(mut self, key: K, child: Element<'a, Message, Theme, Renderer>) -> Self {
        self.keys.push(key);
        self.children.push(child);
        self
    }

    fn index_of(&self, key: K) -> Option<usize> {
        self.keys.iter().position(|k| *k == key)
    }

    /// The child under `position`.
    fn child_at(layout: Layout, tree: &Tree, position: Point) -> Option<usize> {
        layout
            .iter(&tree.children)
            .position(|(child, _)| child.bounds().contains(position))
    }

    /// Pass `event` on to every child.
    #[expect(
        clippy::too_many_arguments,
        reason = "the arguments of `Widget::update`"
    )]
    fn forward(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        self.children
            .iter_mut()
            .zip(layout.iter_mut(&mut tree.children))
            .for_each(|(child, (layout, tree))| {
                child.update(tree, event, layout, cursor, renderer, shell, viewport);
            });
    }

    /// The child a press at the cursor takes: one that shows the pointer
    /// cursor there.
    fn pressed_child(
        &self,
        layout: Layout,
        tree: &Tree,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        viewport: &Rectangle,
    ) -> Option<(K, Point)> {
        let origin = cursor.position_over(layout.bounds())?;
        let index = Self::child_at(layout, tree, origin)?;
        let (child_layout, state) = layout.iter(&tree.children).nth(index)?;
        let interaction = self.children.get(index)?.mouse_interaction(
            state,
            child_layout,
            cursor,
            viewport,
            renderer,
        );
        (interaction == mouse::Interaction::Pointer).then_some((*self.keys.get(index)?, origin))
    }

    /// The drag of child `index` from `origin` to `at`, laid out. The child
    /// stays in the part of the strip `viewport` shows.
    fn arrangement(
        &self,
        layout: Layout,
        tree: &Tree,
        index: usize,
        origin: Point,
        at: Point,
        viewport: &Rectangle,
    ) -> Arrangement {
        let axis = self.axis;
        let spans: Vec<_> = layout
            .iter(&tree.children)
            .map(|(child, _)| axis.span(child.bounds()))
            .collect();
        let delta = axis.main(at) - axis.main(origin);
        let delta = spans.get(index).map_or(delta, |span| {
            let (start, length) = axis.span(*viewport);
            within_sight(*span, (start, start + length), delta)
        });
        arrange(&spans, self.spacing, index, delta)
    }
}

impl<K, Message, Renderer> iced::advanced::widget::Meta for DragStrip<'_, K, Message, Renderer> {}

impl<K, Message, Renderer> Widget<Message, Theme, Renderer> for DragStrip<'_, K, Message, Renderer>
where
    K: Copy + PartialEq + 'static,
    Message: Clone,
    Renderer: renderer::Renderer,
{
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State<K>>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::<K>::default())
    }

    fn diff(&mut self, tree: &mut Tree) {
        tree.diff_children(&mut self.children);
    }

    fn size(&self) -> Size<Length> {
        Size {
            width: self.width,
            height: self.height,
        }
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &Renderer, limits: &layout::Limits) {
        let state = tree.state.downcast_mut::<State<K>>();
        let axis = match self.axis {
            StripAxis::Horizontal => layout::flex::Axis::Horizontal,
            StripAxis::Vertical => layout::flex::Axis::Vertical,
        };
        tree.size = layout::flex::resolve(
            axis,
            renderer,
            limits,
            self.width,
            self.height,
            Padding::ZERO,
            self.spacing,
            self.align,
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
        let State {
            drag, translation, ..
        } = *tree.state.downcast_ref::<State<K>>();
        let dragging = matches!(drag, Drag::Dragging { .. });
        // An event's point is the window's; the layout may be a scrolled
        // list's.
        let pointer = pointer_event(event).map(|(by, phase)| match phase {
            Phase::Move(at) => (by, Phase::Move(at - translation)),
            Phase::Press | Phase::Release | Phase::Lost => (by, phase),
        });

        // A live drag keeps the pointer from the children. Everything else
        // reaches them: redraws, keys, and every event outside a drag. A
        // redraw then comes with no cursor, or each child the dragged one
        // passes over would open its tooltip.
        let is_pointer = matches!(event, Event::Mouse(_) | Event::Touch(_));
        if !(dragging && is_pointer) {
            let cursor = if dragging {
                mouse::Cursor::Unavailable
            } else {
                cursor
            };
            self.forward(tree, event, layout, cursor, renderer, shell, viewport);
        }

        // What ends a gesture without a click or a drop. A press whose release
        // the window never saw (the cursor left) is over; a drag goes on out
        // there, since it holds the pointer.
        let escaped = dragging && is_escape(event);
        let interrupted = match (event, pointer) {
            (Event::Window(window::Event::Unfocused), _) => true,
            (Event::Mouse(mouse::Event::CursorLeft), _) => {
                !dragging && drag.pointer() == Some(Pointer::Mouse)
            }
            (_, Some((by, Phase::Lost))) => drag.pointer() == Some(by),
            _ => false,
        };
        if escaped || interrupted {
            tree.state.downcast_mut::<State<K>>().drag = Drag::Idle;
            if dragging {
                shell.request_redraw();
            }
            if escaped {
                shell.publish(self.on_cancel.clone());
            }
            if escaped || (dragging && is_pointer) {
                shell.capture_event();
            }
            return;
        }

        // A drag owns every pointer event but its own end: the wheel, the other
        // buttons, a second finger.
        if dragging && is_pointer && !matches!(pointer, Some((_, Phase::Release))) {
            shell.capture_event();
        }
        let Some((by, phase)) = pointer else {
            return;
        };
        // A second pointer never takes over a gesture in progress.
        if drag.pointer().is_some_and(|held| held != by) {
            return;
        }

        let next = match (phase, drag) {
            // A press while the same pointer holds a child means its release
            // never came: start over.
            (Phase::Press, _) => {
                // The drag's own overlay lifted the cursor off the strip.
                let cursor = if dragging {
                    shell.request_redraw();
                    cursor.land()
                } else {
                    cursor
                };
                let pressed = if shell.is_event_captured() && !dragging {
                    None
                } else {
                    self.pressed_child(layout, tree, cursor, renderer, viewport)
                };
                match pressed {
                    Some((key, origin)) => {
                        shell.capture_event();
                        Drag::Picking {
                            pointer: by,
                            key,
                            origin,
                            at: origin,
                        }
                    }
                    None => Drag::Idle,
                }
            }
            (
                Phase::Move(at),
                Drag::Picking {
                    pointer,
                    key,
                    origin,
                    ..
                },
            ) => {
                let reach = (self.axis.main(at) - self.axis.main(origin)).abs();
                if reach < DRAG_THRESHOLD {
                    Drag::Picking {
                        pointer,
                        key,
                        origin,
                        at,
                    }
                } else {
                    // The press is over for the children: a lifted child is
                    // drawn hovered, not pressed (`draw`), and the pressed
                    // wash sits under an opaque child's own fill.
                    let released = Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left));
                    self.forward(tree, &released, layout, cursor, renderer, shell, viewport);
                    shell.capture_event();
                    shell.request_redraw();
                    Drag::Dragging {
                        pointer,
                        key,
                        origin,
                        at,
                        reach,
                    }
                }
            }
            (
                Phase::Move(at),
                Drag::Dragging {
                    pointer,
                    key,
                    origin,
                    reach,
                    ..
                },
            ) => {
                shell.request_redraw();
                Drag::Dragging {
                    pointer,
                    key,
                    origin,
                    at,
                    reach: reach.max((self.axis.main(at) - self.axis.main(origin)).abs()),
                }
            }
            (Phase::Release, Drag::Picking { key, at, .. }) => {
                let index = self.index_of(key);
                if index.is_some() && Self::child_at(layout, tree, at) == index {
                    shell.publish((self.on_select)(key));
                }
                Drag::Idle
            }
            (
                Phase::Release,
                Drag::Dragging {
                    key,
                    origin,
                    at,
                    reach,
                    ..
                },
            ) => {
                if let Some(index) = self.index_of(key) {
                    let to = self
                        .arrangement(layout, tree, index, origin, at, viewport)
                        .to;
                    if to != index {
                        shell.publish((self.on_reorder)(key, to));
                    } else if reach < CLICK_SLOP && Self::child_at(layout, tree, at) == Some(index)
                    {
                        shell.publish((self.on_select)(key));
                    }
                }
                shell.request_redraw();
                Drag::Idle
            }
            // `Lost` was handled above; with nothing held there is nothing to
            // move or release.
            (Phase::Lost, _) | (_, Drag::Idle) => drag,
        };
        tree.state.downcast_mut::<State<K>>().drag = next;
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        if matches!(
            tree.state.downcast_ref::<State<K>>().drag,
            Drag::Dragging { .. }
        ) {
            return mouse::Interaction::Grabbing;
        }
        self.children
            .iter()
            .zip(layout.iter(&tree.children))
            .map(|(child, (layout, state))| {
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
        style: &renderer::Style,
        layout: Layout,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let lifted = match tree.state.downcast_ref::<State<K>>().drag {
            Drag::Dragging {
                key, origin, at, ..
            } => self.index_of(key).map(|index| (index, origin, at)),
            Drag::Idle | Drag::Picking { .. } => None,
        };
        let Some((index, origin, at)) = lifted else {
            for (child, (layout, state)) in self.children.iter().zip(layout.iter(&tree.children)) {
                child.draw(state, renderer, theme, style, layout, cursor, viewport);
            }
            return;
        };

        let axis = self.axis;
        let Arrangement { offsets, .. } =
            self.arrangement(layout, tree, index, origin, at, viewport);
        let cells = || {
            self.children
                .iter()
                .zip(layout.iter(&tree.children))
                .zip(&offsets)
                .enumerate()
        };

        // The others step aside to open the gap the grabbed child lands in.
        // No child is hovered mid-drag (they get no events either).
        for (_, ((child, (layout, state)), offset)) in cells().filter(|(i, _)| *i != index) {
            renderer.with_translation(axis.vector(*offset), |renderer| {
                child.draw(
                    state,
                    renderer,
                    theme,
                    style,
                    layout,
                    mouse::Cursor::Unavailable,
                    viewport,
                );
            });
        }

        // The grabbed child draws over its neighbours, in its own layer, and
        // covers the ones it passes with its own ground (give each child one, or
        // their labels show through). It
        // gets the point it was grabbed at as its cursor, so it keeps its
        // hovered look.
        for (_, ((child, (layout, state)), offset)) in cells().filter(|(i, _)| *i == index) {
            renderer.with_layer(*viewport, |renderer| {
                renderer.with_translation(axis.vector(*offset), |renderer| {
                    child.draw(
                        state,
                        renderer,
                        theme,
                        style,
                        layout,
                        mouse::Cursor::Available(origin),
                        viewport,
                    );
                });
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
        let state = tree.state.downcast_mut::<State<K>>();
        state.translation = translation;
        let dragging = matches!(state.drag, Drag::Dragging { .. });
        let mut shown = overlay::from_children(
            &mut self.children,
            tree,
            layout,
            renderer,
            viewport,
            translation,
            window,
        );
        if dragging {
            shown.push(overlay::Element::new(Box::new(HeldPointer)));
        }
        shown
    }
}

/// A live drag's claim on the pointer: it draws nothing, and iced gives the
/// widgets under an overlay that shows a cursor of its own no pointer, so
/// nothing beside the strip lights or opens a tooltip as the child passes
/// over it. The strip reads the drag from the events.
struct HeldPointer;

impl<Message, Renderer> overlay::Overlay<Message, Theme, Renderer> for HeldPointer
where
    Renderer: iced::advanced::Renderer,
{
    fn draw(
        &self,
        _renderer: &mut Renderer,
        _theme: &Theme,
        _style: &renderer::Style,
        _cursor: mouse::Cursor,
    ) {
    }

    fn mouse_interaction(
        &self,
        _cursor: mouse::Cursor,
        _renderer: &Renderer,
    ) -> mouse::Interaction {
        mouse::Interaction::Grabbing
    }
}

#[cfg(test)]
mod tests {
    use std::{
        cell::{Cell, RefCell},
        rc::Rc,
    };

    use iced::{
        Widget as _,
        advanced::graphics::core::shell::{Bus, Waker},
    };

    use super::*;

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum Out {
        Select(char),
        Reorder(char, usize),
        Cancel,
        /// A child's own message (`Probe::publishes`).
        Child,
    }

    /// What the children were handed.
    type Log = Rc<RefCell<Vec<Event>>>;

    /// A child that notes every event it gets and shows the pointer cursor
    /// everywhere but its first `gap` px along x, as a tab's cell does.
    struct Probe {
        size: Size,
        gap: f32,
        log: Log,
        captures: bool,
        /// Set by a redraw that finds the cursor on the child, which is when
        /// a tooltip opens.
        tip: Rc<Cell<bool>>,
    }

    impl iced::advanced::widget::Meta for Probe {}

    impl Widget<Out, Theme, ()> for Probe {
        fn size(&self) -> Size<Length> {
            Size::new(
                Length::Fixed(self.size.width),
                Length::Fixed(self.size.height),
            )
        }

        fn layout(&mut self, tree: &mut Tree, _renderer: &(), _limits: &layout::Limits) {
            tree.size = self.size;
        }

        fn update(
            &mut self,
            _tree: &mut Tree,
            event: &Event,
            layout: Layout,
            cursor: mouse::Cursor,
            _renderer: &(),
            shell: &mut Shell<'_, Out>,
            _viewport: &Rectangle,
        ) {
            self.log.borrow_mut().push(event.clone());
            if matches!(event, Event::Window(window::Event::RedrawRequested(_)))
                && cursor.is_over(layout.bounds())
            {
                self.tip.set(true);
            }
            if self.captures {
                shell.publish(Out::Child);
                shell.capture_event();
            }
        }

        fn mouse_interaction(
            &self,
            _tree: &Tree,
            layout: Layout,
            cursor: mouse::Cursor,
            _viewport: &Rectangle,
            _renderer: &(),
        ) -> mouse::Interaction {
            match cursor.position_in(layout.bounds()) {
                Some(at) if at.x >= self.gap => mouse::Interaction::Pointer,
                _ => mouse::Interaction::None,
            }
        }

        fn draw(
            &self,
            _tree: &Tree,
            _renderer: &mut (),
            _theme: &Theme,
            _style: &renderer::Style,
            _layout: Layout,
            _cursor: mouse::Cursor,
            _viewport: &Rectangle,
        ) {
        }
    }

    /// Unequal lengths, 10 px apart: `a` 0..100, `b` 110..310, `c` 320..380,
    /// `d` 390..470.
    const LENGTHS: [(char, f32); 4] = [('a', 100.0), ('b', 200.0), ('c', 60.0), ('d', 80.0)];
    const SPACING: f32 = 10.0;
    const BOTH: [StripAxis; 2] = [StripAxis::Horizontal, StripAxis::Vertical];

    /// What one event did.
    #[derive(Debug, PartialEq)]
    struct Effect {
        out: Vec<Out>,
        captured: bool,
        redraw: bool,
    }

    /// A mounted strip.
    struct Mounted {
        axis: StripAxis,
        order: Vec<(char, f32)>,
        gap: f32,
        captures: bool,
        log: Log,
        tip: Rc<Cell<bool>>,
        tree: Tree,
        cursor: mouse::Cursor,
        /// How far a list the strip sits in is scrolled along the axis: the
        /// strip's layout and cursor are that far from the window's points.
        scroll: f32,
        /// The part of the strip on screen, in its own coordinates.
        viewport: Rectangle,
    }

    impl Mounted {
        fn new(axis: StripAxis) -> Self {
            let mut mounted = Self {
                axis,
                order: LENGTHS.to_vec(),
                gap: 0.0,
                captures: false,
                log: Log::default(),
                tip: Rc::default(),
                tree: Tree::empty(),
                cursor: mouse::Cursor::Unavailable,
                scroll: 0.0,
                viewport: Rectangle::with_size(Size::new(1000.0, 1000.0)),
            };
            let strip = mounted.strip();
            mounted.tree = Tree {
                tag: strip.tag(),
                state: strip.state(),
                translation: Vector::ZERO,
                size: Size::ZERO,
                children: Vec::new(),
            };
            mounted.lay_out();
            mounted
        }

        fn strip(&self) -> DragStrip<'static, char, Out, ()> {
            let mut strip =
                DragStrip::new(self.axis, Out::Select, Out::Reorder, Out::Cancel).spacing(SPACING);
            for (key, length) in &self.order {
                let size = match self.axis {
                    StripAxis::Horizontal => Size::new(*length, 40.0),
                    StripAxis::Vertical => Size::new(40.0, *length),
                };
                let probe = Probe {
                    size,
                    gap: self.gap,
                    log: self.log.clone(),
                    captures: self.captures,
                    tip: self.tip.clone(),
                };
                strip = strip.push(*key, probe.boxed());
            }
            strip
        }

        fn lay_out(&mut self) {
            let mut strip = self.strip();
            strip.diff(&mut self.tree);
            let limits = layout::Limits::new(Size::ZERO, Size::new(1000.0, 1000.0));
            strip.layout(&mut self.tree, &(), &limits);
        }

        /// A point `along` px down the strip, 20 px across it.
        fn at(&self, along: f32) -> Point {
            match self.axis {
                StripAxis::Horizontal => Point::new(along, 20.0),
                StripAxis::Vertical => Point::new(20.0, along),
            }
        }

        fn send(&mut self, event: &Event) -> Effect {
            static WINDOW: window::Headless = window::Headless;
            let mut bus = Bus::new();
            let mut shell = Shell::new(&WINDOW, Waker::noop(), &mut bus);
            let mut strip = self.strip();
            let size = self.tree.size;
            strip.update(
                &mut self.tree,
                event,
                Layout::new(size),
                self.cursor,
                &(),
                &mut shell,
                &self.viewport,
            );
            let captured = shell.is_event_captured();
            let redraw = shell.redraw_request() != window::RedrawRequest::Wait;
            Effect {
                out: bus.drain().map(|(out, _)| out).collect(),
                captured,
                redraw,
            }
        }

        fn press(&mut self, along: f32) -> Effect {
            self.cursor = mouse::Cursor::Available(self.at(along));
            self.send(&left(true))
        }

        fn move_to(&mut self, along: f32) -> Effect {
            self.move_point(self.at(along))
        }

        /// The pointer moved to `position` of the strip's layout: the event
        /// names the window's point for it.
        fn move_point(&mut self, position: Point) -> Effect {
            self.cursor = mouse::Cursor::Available(position);
            let position = position - self.axis.vector(self.scroll);
            self.send(&Event::Mouse(mouse::Event::CursorMoved { position }))
        }

        /// Put the strip in a list scrolled `by` px along its axis that
        /// shows `visible` (start, end) of it, as a scrollable hands them
        /// down: the translation through `overlay`, the stretch as the
        /// viewport.
        fn scrolled(&mut self, by: f32, visible: (f32, f32)) {
            self.scroll = by;
            let (start, end) = visible;
            self.viewport = match self.axis {
                StripAxis::Horizontal => {
                    Rectangle::new(Point::new(start, 0.0), Size::new(end - start, 1000.0))
                }
                StripAxis::Vertical => {
                    Rectangle::new(Point::new(0.0, start), Size::new(1000.0, end - start))
                }
            };
            let mut strip = self.strip();
            let size = self.tree.size;
            let overlays = strip.overlay(
                &mut self.tree,
                Layout::new(size),
                &(),
                &self.viewport,
                Vector::ZERO - self.axis.vector(by),
                Size::new(1000.0, 1000.0),
            );
            assert!(overlays.is_empty());
        }

        fn release(&mut self) -> Vec<Out> {
            self.send(&left(false)).out
        }

        fn interaction(&self) -> mouse::Interaction {
            self.strip().mouse_interaction(
                &self.tree,
                Layout::new(self.tree.size),
                self.cursor,
                &Rectangle::with_size(Size::new(1000.0, 1000.0)),
                &(),
            )
        }

        /// The events the children got since the last call, one child's worth.
        fn seen(&self) -> Vec<Event> {
            let seen = self.log.take();
            seen.into_iter().step_by(LENGTHS.len()).collect()
        }
    }

    fn left(pressed: bool) -> Event {
        Event::Mouse(if pressed {
            mouse::Event::ButtonPressed(mouse::Button::Left)
        } else {
            mouse::Event::ButtonReleased(mouse::Button::Left)
        })
    }

    fn escape() -> Event {
        Event::Keyboard(keyboard::Event::KeyPressed {
            key: keyboard::Key::Named(keyboard::key::Named::Escape),
            modified_key: keyboard::Key::Named(keyboard::key::Named::Escape),
            physical_key: keyboard::key::Physical::Code(keyboard::key::Code::Escape),
            location: keyboard::Location::Standard,
            modifiers: keyboard::Modifiers::default(),
            text: None,
            repeat: false,
        })
    }

    fn wheel() -> Event {
        Event::Mouse(mouse::Event::WheelScrolled {
            delta: mouse::ScrollDelta::Lines { x: 0.0, y: 1.0 },
        })
    }

    fn finger(id: u64) -> touch::Finger {
        touch::Finger(id)
    }

    // --- clicks ---

    #[test]
    fn a_click_selects_on_release() {
        for axis in BOTH {
            let mut strip = Mounted::new(axis);
            let press = strip.press(150.0);
            assert_eq!((press.out, press.captured), (vec![], true), "{axis:?}");
            // Shaky, just under the threshold.
            assert_eq!(strip.move_to(154.9).out, vec![]);
            assert_ne!(strip.interaction(), mouse::Interaction::Grabbing);
            assert_eq!(strip.release(), vec![Out::Select('b')]);
        }
    }

    #[test]
    fn a_sloppy_click_still_selects_and_a_drag_back_in_place_does_not() {
        let mut strip = Mounted::new(StripAxis::Horizontal);
        strip.press(200.0);
        strip.move_to(211.9);
        assert_eq!(strip.release(), vec![Out::Select('b')]);

        // Out past the slop in two moves (the first starts the drag), and back.
        strip.press(200.0);
        strip.move_to(206.0);
        strip.move_to(212.0);
        strip.move_to(201.0);
        assert_eq!(strip.release(), vec![]);
    }

    /// iced gives every event of a batch the batch's last cursor.
    #[test]
    fn a_quick_click_on_the_way_elsewhere_selects() {
        let mut strip = Mounted::new(StripAxis::Horizontal);
        strip.press(150.0);
        strip.cursor = mouse::Cursor::Available(Point::new(700.0, 700.0));
        assert_eq!(strip.release(), vec![Out::Select('b')]);
    }

    #[test]
    fn a_release_off_the_pressed_child_selects_nothing() {
        let mut strip = Mounted::new(StripAxis::Horizontal);
        strip.press(150.0);
        strip.move_point(Point::new(150.0, 400.0));
        assert_eq!(strip.release(), vec![]);
        // A press that began elsewhere and ends on a child is no click.
        strip.move_to(150.0);
        assert_eq!(strip.release(), vec![]);
    }

    #[test]
    fn a_gap_inside_a_cell_takes_no_press() {
        let mut strip = Mounted::new(StripAxis::Horizontal);
        strip.gap = 8.0;
        assert!(!strip.press(115.0).captured);
        assert_eq!(strip.release(), vec![]);
        assert!(strip.press(118.0).captured);
        assert_eq!(strip.release(), vec![Out::Select('b')]);
        // Nor does the spacing between two children.
        assert!(!strip.press(105.0).captured);
    }

    #[test]
    fn a_press_a_child_took_is_not_the_strips() {
        let mut strip = Mounted::new(StripAxis::Horizontal);
        strip.captures = true;
        strip.press(150.0);
        strip.captures = false;
        assert_eq!(strip.release(), vec![]);
    }

    /// A child with a right-click menu of its own (the nav tabs' Hide Tab):
    /// the right button reaches the child, the strip starts no gesture on it,
    /// and the child taking it leaves the next click a click.
    #[test]
    fn a_right_press_is_the_childs_and_starts_no_gesture() {
        let right = |pressed: bool| {
            Event::Mouse(if pressed {
                mouse::Event::ButtonPressed(mouse::Button::Right)
            } else {
                mouse::Event::ButtonReleased(mouse::Button::Right)
            })
        };
        for axis in BOTH {
            let mut strip = Mounted::new(axis);
            strip.cursor = mouse::Cursor::Available(strip.at(150.0));
            strip.seen();
            let pressed = strip.send(&right(true));
            assert_eq!(strip.seen(), vec![right(true)], "{axis:?}");
            assert_eq!((pressed.out, pressed.captured), (vec![], false), "{axis:?}");
            // Nothing is held: a move past the threshold drags nothing, and
            // neither release selects or reorders.
            assert_eq!(strip.move_to(250.0).out, vec![], "{axis:?}");
            assert_ne!(strip.interaction(), mouse::Interaction::Grabbing);
            assert_eq!(strip.send(&right(false)).out, vec![], "{axis:?}");
            assert_eq!(strip.release(), vec![], "{axis:?}");

            // The child takes the press (it opens its menu).
            strip.cursor = mouse::Cursor::Available(strip.at(150.0));
            strip.captures = true;
            let taken = strip.send(&right(true));
            strip.captures = false;
            assert!(taken.captured, "{axis:?}");
            assert!(taken.out.iter().all(|out| *out == Out::Child), "{axis:?}");
            assert_eq!(strip.send(&right(false)).out, vec![], "{axis:?}");
            // The next click on it is still a click.
            strip.press(150.0);
            assert_eq!(strip.release(), vec![Out::Select('b')], "{axis:?}");
        }
    }

    #[test]
    fn a_press_under_an_overlay_is_not_the_strips() {
        let mut strip = Mounted::new(StripAxis::Horizontal);
        strip.cursor = mouse::Cursor::Available(strip.at(150.0)).levitate();
        assert!(!strip.send(&left(true)).captured);
        assert_eq!(strip.release(), vec![]);
    }

    // --- drags ---

    #[test]
    fn a_drag_moves_the_child_and_never_selects_it() {
        for axis in BOTH {
            let mut strip = Mounted::new(axis);
            strip.press(430.0);
            for along in [425.0, 200.0, 20.0] {
                let moved = strip.move_to(along);
                assert_eq!(
                    moved,
                    Effect {
                        out: vec![],
                        captured: true,
                        redraw: true
                    },
                    "{axis:?} {along}"
                );
                assert_eq!(strip.interaction(), mouse::Interaction::Grabbing);
            }
            let drop = strip.send(&left(false));
            assert_eq!(drop.out, vec![Out::Reorder('d', 0)], "{axis:?}");
            assert!(drop.redraw);
            assert_ne!(strip.interaction(), mouse::Interaction::Grabbing);
        }
    }

    #[test]
    fn movement_across_the_strip_starts_no_drag() {
        let mut strip = Mounted::new(StripAxis::Horizontal);
        strip.press(150.0);
        strip.move_point(Point::new(150.0, 39.0));
        assert_eq!(strip.release(), vec![Out::Select('b')]);
    }

    #[test]
    fn a_drop_outside_the_strip_still_lands() {
        let mut strip = Mounted::new(StripAxis::Horizontal);
        strip.press(50.0);
        strip.move_point(Point::new(900.0, 700.0));
        // Leaving the window does not end a drag, which holds the pointer.
        strip.cursor = mouse::Cursor::Unavailable;
        strip.send(&Event::Mouse(mouse::Event::CursorLeft));
        assert_eq!(strip.release(), vec![Out::Reorder('a', 3)]);
    }

    #[test]
    fn children_get_no_pointer_events_while_one_is_dragged() {
        let mut strip = Mounted::new(StripAxis::Horizontal);
        strip.press(150.0);
        strip.seen();
        // The move that starts the drag ends their press, then nothing more.
        strip.move_to(250.0);
        assert_eq!(strip.seen().last(), Some(&left(false)));
        strip.move_to(260.0);
        assert!(strip.send(&wheel()).captured);
        assert!(
            strip
                .send(&Event::Mouse(mouse::Event::ButtonPressed(
                    mouse::Button::Right
                )))
                .captured
        );
        assert_eq!(strip.seen(), vec![]);
        // Anything that isn't the pointer still reaches them.
        let redraw = Event::Window(window::Event::RedrawRequested(std::time::Instant::now()));
        assert!(!strip.send(&redraw).captured);
        assert_eq!(strip.seen(), vec![redraw]);
        // Outside a drag they get it all, uncaptured.
        strip.release();
        strip.seen();
        assert!(!strip.send(&wheel()).captured);
        assert_eq!(strip.seen(), vec![wheel()]);
    }

    /// A tooltip opens on any redraw that finds the cursor over it, and a drag
    /// redraws on every move: the children it passes would each say their name.
    #[test]
    fn no_child_opens_a_tooltip_under_a_dragged_one() {
        let redraw = Event::Window(window::Event::RedrawRequested(iced::time::Instant::now()));
        let mut strip = Mounted::new(StripAxis::Horizontal);
        strip.move_to(50.0);
        strip.send(&redraw);
        assert!(strip.tip.take(), "at rest the child under the cursor does");
        strip.press(50.0);
        strip.move_to(80.0);
        strip.move_to(200.0);
        strip.send(&redraw);
        assert!(!strip.tip.take());
        strip.release();
        strip.send(&redraw);
        assert!(strip.tip.take(), "and again after the drop");
    }

    #[test]
    fn the_order_changing_mid_drag_moves_the_child_that_was_grabbed() {
        let mut strip = Mounted::new(StripAxis::Horizontal);
        strip.press(50.0);
        strip.move_to(60.0);
        strip.order.rotate_left(1);
        strip.lay_out();
        strip.move_to(-900.0);
        assert_eq!(strip.release(), vec![Out::Reorder('a', 0)]);

        // Gone altogether: nothing to move.
        strip.press(50.0);
        strip.move_to(900.0);
        strip.order.remove(0);
        strip.lay_out();
        assert_eq!(strip.release(), vec![]);
    }

    // --- endings ---

    #[test]
    fn escape_drops_the_child_back() {
        let mut strip = Mounted::new(StripAxis::Horizontal);
        strip.press(430.0);
        strip.move_to(20.0);
        assert_eq!(
            strip.send(&escape()),
            Effect {
                out: vec![Out::Cancel],
                captured: true,
                redraw: true
            }
        );
        assert_eq!(strip.release(), vec![]);
        // With no drag live the key is not the strip's.
        let spare = strip.send(&escape());
        assert_eq!((spare.out, spare.captured), (vec![], false));
        strip.press(430.0);
        assert!(!strip.send(&escape()).captured);
    }

    #[test]
    fn losing_the_window_ends_the_gesture() {
        let unfocused = Event::Window(window::Event::Unfocused);
        let mut strip = Mounted::new(StripAxis::Horizontal);
        strip.press(430.0);
        strip.move_to(20.0);
        let lost = strip.send(&unfocused);
        assert_eq!((lost.out, lost.redraw), (vec![], true));
        assert_eq!(strip.release(), vec![]);

        strip.press(430.0);
        strip.send(&unfocused);
        assert_eq!(strip.release(), vec![]);
    }

    #[test]
    fn a_press_that_left_the_window_is_over() {
        let mut strip = Mounted::new(StripAxis::Horizontal);
        strip.press(150.0);
        strip.send(&Event::Mouse(mouse::Event::CursorLeft));
        assert!(!strip.move_to(300.0).captured);
        assert_ne!(strip.interaction(), mouse::Interaction::Grabbing);
    }

    #[test]
    fn a_press_mid_drag_starts_over() {
        let mut strip = Mounted::new(StripAxis::Horizontal);
        strip.press(430.0);
        strip.move_to(20.0);
        // The drag's own overlay is still up when the press lands.
        strip.cursor = mouse::Cursor::Available(strip.at(150.0)).levitate();
        assert!(strip.send(&left(true)).redraw);
        assert_eq!(strip.release(), vec![Out::Select('b')]);
    }

    // --- touch ---

    impl Mounted {
        fn touch(
            &mut self,
            id: u64,
            along: f32,
            event: fn(touch::Finger, Point) -> touch::Event,
        ) -> Effect {
            let position = self.at(along);
            self.cursor = mouse::Cursor::Available(position);
            self.send(&Event::Touch(event(finger(id), position)))
        }
    }

    fn down(id: touch::Finger, position: Point) -> touch::Event {
        touch::Event::FingerPressed { id, position }
    }
    fn slide(id: touch::Finger, position: Point) -> touch::Event {
        touch::Event::FingerMoved { id, position }
    }
    fn lift(id: touch::Finger, position: Point) -> touch::Event {
        touch::Event::FingerLifted { id, position }
    }
    fn lost(id: touch::Finger, position: Point) -> touch::Event {
        touch::Event::FingerLost { id, position }
    }

    #[test]
    fn a_finger_taps_and_drags() {
        let mut strip = Mounted::new(StripAxis::Horizontal);
        strip.touch(1, 50.0, down);
        assert_eq!(strip.touch(1, 50.0, lift).out, vec![Out::Select('a')]);

        strip.touch(1, 50.0, down);
        strip.touch(1, 900.0, slide);
        assert_eq!(strip.touch(1, 900.0, lift).out, vec![Out::Reorder('a', 3)]);
    }

    #[test]
    fn a_touch_the_system_took_ends_the_gesture() {
        let mut strip = Mounted::new(StripAxis::Horizontal);
        strip.touch(1, 50.0, down);
        strip.touch(1, 900.0, slide);
        strip.touch(1, 900.0, lost);
        assert_eq!(strip.touch(1, 900.0, lift).out, vec![]);
        // Another finger's loss is not this gesture's.
        strip.touch(1, 50.0, down);
        strip.touch(2, 150.0, lost);
        assert_eq!(strip.touch(1, 50.0, lift).out, vec![Out::Select('a')]);
    }

    #[test]
    fn a_second_pointer_never_takes_over() {
        let mut strip = Mounted::new(StripAxis::Horizontal);
        strip.touch(1, 50.0, down);
        strip.touch(2, 150.0, down);
        assert_eq!(strip.touch(2, 150.0, lift).out, vec![]);
        // Nor mid-drag, where it is swallowed.
        strip.touch(1, 900.0, slide);
        assert!(strip.touch(2, 150.0, down).captured);
        assert_eq!(strip.touch(2, 150.0, lift).out, vec![]);
        assert_eq!(strip.touch(1, 900.0, lift).out, vec![Out::Reorder('a', 3)]);
    }

    // --- in a scrolling list ---

    #[test]
    fn in_a_scrolled_list_a_click_and_a_drag_take_the_child_under_the_pointer() {
        for axis in BOTH {
            let mut strip = Mounted::new(axis);
            // Scrolled 150 px: the window's points are 150 short of the
            // strip's own.
            strip.scrolled(150.0, (150.0, 470.0));
            strip.press(340.0);
            strip.move_to(342.0);
            assert_eq!(strip.release(), vec![Out::Select('c')], "{axis:?}");
            // `c` (320..380) back 140 px: past b's middle (210), not a's.
            strip.press(340.0);
            strip.move_to(200.0);
            assert_eq!(strip.release(), vec![Out::Reorder('c', 1)], "{axis:?}");
        }
    }

    #[test]
    fn a_dragged_child_stays_in_the_part_of_the_strip_on_screen() {
        for axis in BOTH {
            // 100..350 of the strip shows: `a` ends at its top edge, `c`
            // (320..380) rests half out of it.
            let mut strip = Mounted::new(axis);
            strip.scrolled(100.0, (100.0, 350.0));
            strip.press(340.0);
            // Pulled far past the top: it stops at 100, past b's middle
            // only, so it lands second and not first.
            strip.move_to(-500.0);
            assert_eq!(strip.release(), vec![Out::Reorder('c', 1)], "{axis:?}");
            // Pushed on, toward what is out of sight: it stays.
            strip.press(340.0);
            strip.move_to(900.0);
            assert_eq!(strip.release(), vec![], "{axis:?}");
        }
    }

    #[test]
    fn a_child_is_held_to_the_stretch_on_screen_from_where_it_rests() {
        // In sight with room both ways.
        assert_eq!(within_sight((320.0, 60.0), (100.0, 500.0), -500.0), -220.0);
        assert_eq!(within_sight((320.0, 60.0), (100.0, 500.0), 500.0), 120.0);
        assert_eq!(within_sight((320.0, 60.0), (100.0, 500.0), 30.0), 30.0);
        // Resting past an edge: never pulled in, free the other way.
        assert_eq!(within_sight((320.0, 60.0), (100.0, 350.0), 500.0), 0.0);
        assert_eq!(within_sight((80.0, 60.0), (100.0, 350.0), -500.0), 0.0);
        assert_eq!(within_sight((80.0, 60.0), (100.0, 350.0), 50.0), 50.0);
    }

    // --- where a drag lands ---

    const SPANS: [(f32, f32); 4] = [(0.0, 100.0), (110.0, 200.0), (320.0, 60.0), (390.0, 80.0)];

    #[test]
    fn the_leading_edge_passing_a_middle_takes_its_place() {
        // `a` (0..100) forward: b's middle is 210, c's 350, d's 430.
        assert_eq!(arrange(&SPANS, SPACING, 0, 110.0).to, 0);
        assert_eq!(arrange(&SPANS, SPACING, 0, 111.0).to, 1);
        assert_eq!(arrange(&SPANS, SPACING, 0, 251.0).to, 2);
        // `d` (390..470) back.
        assert_eq!(arrange(&SPANS, SPACING, 3, -40.0).to, 2);
        assert_eq!(arrange(&SPANS, SPACING, 3, -39.0).to, 3);
        assert_eq!(arrange(&SPANS, SPACING, 3, -341.0).to, 0);
        // Not moved at all.
        for index in 0..SPANS.len() {
            assert_eq!(arrange(&SPANS, SPACING, index, 0.0).to, index);
        }
    }

    /// The wide `b` clamps at either wall 160 px (170 px) before its middle
    /// passes the last (first) child's.
    #[test]
    fn a_child_pushed_to_a_wall_lands_at_that_end() {
        for index in 0..SPANS.len() {
            let end = arrange(&SPANS, SPACING, index, 10_000.0);
            assert_eq!(end.to, 3, "{index}");
            let (start, len) = SPANS[index];
            assert!((start + len + end.offsets[index] - 470.0).abs() < 0.01);

            let front = arrange(&SPANS, SPACING, index, -10_000.0);
            assert_eq!(front.to, 0, "{index}");
            assert!((start + front.offsets[index]).abs() < 0.01);
        }
    }

    #[test]
    fn the_others_stand_where_the_drop_will_put_them() {
        for index in 0..SPANS.len() {
            for delta in [-400.0, -150.0, -60.0, 0.0, 60.0, 150.0, 400.0] {
                let drag = arrange(&SPANS, SPACING, index, delta);
                let mut order: Vec<usize> = (0..SPANS.len()).filter(|i| *i != index).collect();
                order.insert(drag.to, index);
                let mut start = 0.0;
                for i in order {
                    if i != index {
                        let drawn = SPANS[i].0 + drag.offsets[i];
                        assert!((drawn - start).abs() < 0.01, "{index} {delta} {i}");
                    }
                    start += SPANS[i].1 + SPACING;
                }
            }
        }
    }

    #[test]
    fn one_child_as_long_as_the_strip_stays_put() {
        let lone = arrange(&[(0.1, 0.2)], 0.0, 0, 5.0);
        assert_eq!(lone.to, 0);
        assert!(lone.offsets[0].abs() < 0.01);
        assert_eq!(arrange(&[], 0.0, 0, 5.0).to, 0);
    }
}
