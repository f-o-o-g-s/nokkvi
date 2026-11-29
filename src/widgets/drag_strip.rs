//! Press-and-drag reorder strip for a short, fully visible run of children
//! (the nav tabs): a `Row` or `Column` whose children move by dragging.
//!
//! Unlike [`super::drag_column::DragColumn`] (a virtualized slot window, so its
//! ghost is rendered app-side from data), every child here is on screen, so the
//! strip animates the drag itself, browser-tab style: the grabbed child follows
//! the cursor along the strip's axis and the others step aside to show where it
//! will land. On release it publishes `on_reorder(from, to)`, where `to` is the
//! child's index in the new order; a drop back where it started publishes
//! nothing.
//!
//! The strip owns its children's clicks, because a press can't tell a click
//! from a drag yet: a press and release on one child publishes `on_select`, so
//! dragging a tab never opens it. Children stay passive (hover, pressed look).
//! While a drag is live they get no pointer events, so nothing under the moving
//! tab hovers. Escape or losing the window drops the child back where it was.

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
enum Drag {
    #[default]
    Idle,
    Picking {
        pointer: Pointer,
        index: usize,
        origin: Point,
    },
    Dragging {
        pointer: Pointer,
        index: usize,
        origin: Point,
        cursor: Point,
    },
}

#[derive(Debug, Default)]
struct State {
    drag: Drag,
    flex: layout::flex::Cache,
}

/// The index the grabbed child takes in the new order: how many of the other
/// children have their midpoint before the grabbed child's (moved) midpoint.
/// `other_mids` are the main-axis midpoints of every child but the grabbed
/// one, in strip order.
pub(crate) fn landing_index(grabbed_mid: f32, other_mids: &[f32]) -> usize {
    other_mids.iter().filter(|mid| **mid < grabbed_mid).count()
}

/// Which way child `i` steps aside while child `from` is held over `to`
/// (`landing_index`): `1` toward the end, `-1` toward the start, `0` stays.
pub(crate) fn step_aside(i: usize, from: usize, to: usize) -> i8 {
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

/// `K` names a child: `on_select` and `on_reorder` say which one by its key, so
/// a handler never has to guess which order an index was read in.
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
    on_drag: Box<dyn Fn(bool) -> Message + 'a>,
}

impl<'a, K, Message, Renderer> DragStrip<'a, K, Message, Renderer>
where
    K: Copy,
    Renderer: renderer::Renderer,
{
    /// `on_select(key)`: the child was clicked. `on_reorder(key, to)`: a drag
    /// dropped it somewhere new, `to` being its index in the new order.
    /// `on_drag(live)`: a drag began (`true`) or ended some way other than
    /// Escape (`false`, before the reorder); Escape ends it without a word.
    pub(crate) fn new(
        axis: StripAxis,
        on_select: impl Fn(K) -> Message + 'a,
        on_reorder: impl Fn(K, usize) -> Message + 'a,
        on_drag: impl Fn(bool) -> Message + 'a,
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
            on_drag: Box::new(on_drag),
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

    /// The child under `position`.
    fn child_at(layout: Layout, tree: &Tree, position: Point) -> Option<usize> {
        layout
            .iter(&tree.children)
            .position(|(child, _)| child.bounds().contains(position))
    }

    /// Where the grabbed child would land with the cursor at `cursor`.
    fn landing(
        &self,
        layout: Layout,
        tree: &Tree,
        index: usize,
        origin: Point,
        cursor: Point,
    ) -> usize {
        let axis = self.axis;
        let delta = axis.main(cursor) - axis.main(origin);
        let mut grabbed_mid = 0.0;
        let mut others = Vec::with_capacity(self.children.len());
        for (i, (child, _)) in layout.iter(&tree.children).enumerate() {
            let (start, len) = axis.span(child.bounds());
            let mid = start + len / 2.0;
            if i == index {
                grabbed_mid = mid + delta;
            } else {
                others.push(mid);
            }
        }
        landing_index(grabbed_mid, &others)
    }
}

impl<K, Message, Renderer> iced::advanced::widget::Meta for DragStrip<'_, K, Message, Renderer> {}

impl<K, Message, Renderer> Widget<Message, Theme, Renderer> for DragStrip<'_, K, Message, Renderer>
where
    K: Copy,
    Renderer: renderer::Renderer,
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
            width: self.width,
            height: self.height,
        }
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &Renderer, limits: &layout::Limits) {
        let state = tree.state.downcast_mut::<State>();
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
        let drag = tree.state.downcast_ref::<State>().drag;
        let dragging = matches!(drag, Drag::Dragging { .. });
        let pointer = pointer_event(event);

        // What ends a gesture without a click or a drop.
        let escaped = dragging && is_escape(event);
        let interrupted = matches!(event, Event::Window(window::Event::Unfocused))
            || matches!(
                (drag, pointer),
                (
                    Drag::Picking { pointer: held, .. } | Drag::Dragging { pointer: held, .. },
                    Some((by, Phase::Lost)),
                ) if by == held
            );

        // A live drag keeps the pointer from the children; everything else
        // (redraws, keys, the release that ends their pressed look) reaches
        // them.
        let is_pointer = matches!(event, Event::Mouse(_) | Event::Touch(_));
        let released = matches!(pointer, Some((_, Phase::Release | Phase::Lost)));
        if !dragging || !is_pointer || released {
            self.children
                .iter_mut()
                .zip(layout.iter_mut(&mut tree.children))
                .for_each(|(child, (layout, tree))| {
                    child.update(tree, event, layout, cursor, renderer, shell, viewport);
                });
        }

        if escaped || interrupted {
            if dragging {
                if escaped {
                    shell.capture_event();
                } else {
                    shell.publish((self.on_drag)(false));
                }
                shell.request_redraw();
            }
            tree.state.downcast_mut::<State>().drag = Drag::Idle;
            return;
        }

        let Some((by, phase)) = pointer else {
            if dragging && is_pointer {
                shell.capture_event();
            }
            return;
        };

        let next = match (phase, drag) {
            // A second pointer never takes over a gesture in progress.
            (_, Drag::Picking { pointer: held, .. } | Drag::Dragging { pointer: held, .. })
                if held != by =>
            {
                if dragging {
                    shell.capture_event();
                }
                drag
            }
            // A press while the same pointer holds a child means its release
            // never came: start over.
            (Phase::Press, _) => {
                if dragging {
                    shell.publish((self.on_drag)(false));
                    shell.request_redraw();
                }
                let pressed = if shell.is_event_captured() {
                    None
                } else {
                    cursor
                        .position_over(layout.bounds())
                        .and_then(|origin| Some((Self::child_at(layout, tree, origin)?, origin)))
                };
                match pressed {
                    Some((index, origin)) => {
                        shell.capture_event();
                        Drag::Picking {
                            pointer: by,
                            index,
                            origin,
                        }
                    }
                    None => Drag::Idle,
                }
            }
            (
                Phase::Move(position),
                Drag::Picking {
                    pointer,
                    index,
                    origin,
                },
            ) => {
                if (self.axis.main(position) - self.axis.main(origin)).abs() >= DRAG_THRESHOLD {
                    // The press is over for the children: a lifted child is
                    // drawn hovered, not pressed (`draw`), and the pressed
                    // wash sits under an opaque child's own fill.
                    let released = Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left));
                    self.children
                        .iter_mut()
                        .zip(layout.iter_mut(&mut tree.children))
                        .for_each(|(child, (layout, tree))| {
                            child
                                .update(tree, &released, layout, cursor, renderer, shell, viewport);
                        });
                    shell.publish((self.on_drag)(true));
                    shell.capture_event();
                    shell.request_redraw();
                    Drag::Dragging {
                        pointer,
                        index,
                        origin,
                        cursor: position,
                    }
                } else {
                    drag
                }
            }
            (
                Phase::Move(position),
                Drag::Dragging {
                    pointer,
                    index,
                    origin,
                    ..
                },
            ) => {
                shell.capture_event();
                shell.request_redraw();
                Drag::Dragging {
                    pointer,
                    index,
                    origin,
                    cursor: position,
                }
            }
            (Phase::Release, Drag::Picking { index, .. }) => {
                if let Some(position) = cursor.position_over(layout.bounds())
                    && Self::child_at(layout, tree, position) == Some(index)
                    && let Some(key) = self.keys.get(index)
                {
                    shell.publish((self.on_select)(*key));
                }
                Drag::Idle
            }
            (
                Phase::Release,
                Drag::Dragging {
                    index,
                    origin,
                    cursor,
                    ..
                },
            ) => {
                shell.publish((self.on_drag)(false));
                let to = self.landing(layout, tree, index, origin, cursor);
                if to != index
                    && let Some(key) = self.keys.get(index)
                {
                    shell.publish((self.on_reorder)(*key, to));
                }
                shell.request_redraw();
                Drag::Idle
            }
            // `Lost` was handled above; with nothing held there is nothing to
            // move or release.
            (Phase::Lost, _) | (_, Drag::Idle) => drag,
        };
        tree.state.downcast_mut::<State>().drag = next;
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
            tree.state.downcast_ref::<State>().drag,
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
        let Drag::Dragging {
            index,
            origin,
            cursor: drag_cursor,
            ..
        } = tree.state.downcast_ref::<State>().drag
        else {
            for (child, (layout, state)) in self.children.iter().zip(layout.iter(&tree.children)) {
                child.draw(state, renderer, theme, style, layout, cursor, viewport);
            }
            return;
        };

        let axis = self.axis;
        let strip = layout.bounds();
        let to = self.landing(layout, tree, index, origin, drag_cursor);
        let (grabbed_start, grabbed_len) = layout
            .iter(&tree.children)
            .nth(index)
            .map_or((0.0, 0.0), |(child, _)| axis.span(child.bounds()));
        let step = grabbed_len + self.spacing;

        // The others step aside to open the gap the grabbed child lands in.
        // No child is hovered mid-drag (they get no events either).
        for (i, (child, (child_layout, state))) in self
            .children
            .iter()
            .zip(layout.iter(&tree.children))
            .enumerate()
        {
            if i == index {
                continue;
            }
            let shift = f32::from(step_aside(i, index, to)) * step;
            renderer.with_translation(axis.vector(shift), |renderer| {
                child.draw(
                    state,
                    renderer,
                    theme,
                    style,
                    child_layout,
                    mouse::Cursor::Unavailable,
                    viewport,
                );
            });
        }

        // The grabbed child follows the cursor, kept inside the strip, in its
        // own layer so it draws over its neighbours. It gets the point it was
        // grabbed at as its cursor, so it keeps its hovered look (an idle pill
        // has no fill of its own to be seen by).
        let (strip_start, strip_len) = axis.span(strip);
        let delta = (axis.main(drag_cursor) - axis.main(origin)).clamp(
            strip_start - grabbed_start,
            strip_start + strip_len - grabbed_start - grabbed_len,
        );
        if let Some((child_layout, state)) = layout.iter(&tree.children).nth(index)
            && let Some(child) = self.children.get(index)
        {
            renderer.with_layer(*viewport, |renderer| {
                renderer.with_translation(axis.vector(delta), |renderer| {
                    child.draw(
                        state,
                        renderer,
                        theme,
                        style,
                        child_layout,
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
    use iced::{
        Widget as _,
        advanced::graphics::core::shell::{Bus, Waker},
        widget::Space,
    };

    use super::*;

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum Out {
        Select(char),
        Reorder(char, usize),
        Drag(bool),
    }

    const KEYS: [char; 4] = ['a', 'b', 'c', 'd'];

    /// A mounted strip of four 100 px children along `axis`.
    struct Mounted {
        axis: StripAxis,
        tree: Tree,
        cursor: Point,
    }

    impl Mounted {
        fn new(axis: StripAxis) -> Self {
            let mut strip = Self::strip(axis);
            let mut tree = Tree {
                tag: Widget::<Out, Theme, ()>::tag(&strip),
                state: Widget::<Out, Theme, ()>::state(&strip),
                translation: Vector::ZERO,
                size: Size::ZERO,
                children: Vec::new(),
            };
            strip.diff(&mut tree);
            strip.layout(
                &mut tree,
                &(),
                &layout::Limits::new(Size::ZERO, Size::new(1000.0, 1000.0)),
            );
            Self {
                axis,
                tree,
                cursor: Point::ORIGIN,
            }
        }

        fn strip(axis: StripAxis) -> DragStrip<'static, char, Out, ()> {
            let mut strip = DragStrip::new(axis, Out::Select, Out::Reorder, Out::Drag);
            for key in KEYS {
                strip = strip.push(
                    key,
                    Space::new()
                        .width(Length::Fixed(100.0))
                        .height(Length::Fixed(100.0))
                        .boxed(),
                );
            }
            strip
        }

        /// A point `along` px down the strip, 50 px across it.
        fn at(&self, along: f32) -> Point {
            match self.axis {
                StripAxis::Horizontal => Point::new(along, 50.0),
                StripAxis::Vertical => Point::new(50.0, along),
            }
        }

        /// Send `event`: what it published, and whether the strip captured it.
        fn send(&mut self, event: &Event) -> (Vec<Out>, bool) {
            static WINDOW: window::Headless = window::Headless;
            let mut bus = Bus::new();
            let mut shell = Shell::new(&WINDOW, Waker::noop(), &mut bus);
            let mut strip = Self::strip(self.axis);
            let size = self.tree.size;
            strip.update(
                &mut self.tree,
                event,
                Layout::new(size),
                mouse::Cursor::Available(self.cursor),
                &(),
                &mut shell,
                &Rectangle::with_size(Size::new(1000.0, 1000.0)),
            );
            let captured = shell.is_event_captured();
            (bus.drain().map(|(out, _)| out).collect(), captured)
        }

        fn press(&mut self, along: f32) -> (Vec<Out>, bool) {
            self.cursor = self.at(along);
            self.send(&Event::Mouse(mouse::Event::ButtonPressed(
                mouse::Button::Left,
            )))
        }

        fn move_to(&mut self, along: f32) -> (Vec<Out>, bool) {
            self.cursor = self.at(along);
            let position = self.cursor;
            self.send(&Event::Mouse(mouse::Event::CursorMoved { position }))
        }

        fn release(&mut self) -> Vec<Out> {
            self.send(&Event::Mouse(mouse::Event::ButtonReleased(
                mouse::Button::Left,
            )))
            .0
        }

        fn escape(&mut self) -> (Vec<Out>, bool) {
            self.send(&Event::Keyboard(keyboard::Event::KeyPressed {
                key: keyboard::Key::Named(keyboard::key::Named::Escape),
                modified_key: keyboard::Key::Named(keyboard::key::Named::Escape),
                physical_key: keyboard::key::Physical::Code(keyboard::key::Code::Escape),
                location: keyboard::Location::Standard,
                modifiers: keyboard::Modifiers::default(),
                text: None,
                repeat: false,
            }))
        }
    }

    const BOTH: [StripAxis; 2] = [StripAxis::Horizontal, StripAxis::Vertical];

    #[test]
    fn a_click_selects_on_release() {
        for axis in BOTH {
            let mut strip = Mounted::new(axis);
            assert_eq!(strip.press(150.0), (vec![], true), "{axis:?}");
            // A shaky click, under the threshold.
            assert_eq!(strip.move_to(153.0).0, vec![]);
            assert_eq!(strip.release(), vec![Out::Select('b')]);
        }
    }

    #[test]
    fn a_drag_moves_the_child_and_never_selects_it() {
        for axis in BOTH {
            let mut strip = Mounted::new(axis);
            strip.press(350.0);
            assert_eq!(strip.move_to(300.0), (vec![Out::Drag(true)], true));
            assert_eq!(strip.move_to(20.0), (vec![], true));
            assert_eq!(
                strip.release(),
                vec![Out::Drag(false), Out::Reorder('d', 0)],
                "{axis:?}"
            );
        }
    }

    #[test]
    fn a_drop_back_in_place_publishes_no_reorder() {
        let mut strip = Mounted::new(StripAxis::Horizontal);
        strip.press(150.0);
        strip.move_to(260.0);
        strip.move_to(155.0);
        assert_eq!(strip.release(), vec![Out::Drag(false)]);
    }

    #[test]
    fn a_release_off_the_pressed_child_selects_nothing() {
        let mut strip = Mounted::new(StripAxis::Horizontal);
        strip.press(150.0);
        strip.cursor = Point::new(150.0, 400.0);
        assert_eq!(strip.release(), vec![]);
        // A press that began elsewhere and ends on a child is no click.
        strip.cursor = strip.at(150.0);
        assert_eq!(strip.release(), vec![]);
    }

    #[test]
    fn escape_drops_the_child_back() {
        let mut strip = Mounted::new(StripAxis::Horizontal);
        strip.press(350.0);
        strip.move_to(20.0);
        assert_eq!(strip.escape(), (vec![], true));
        assert_eq!(strip.release(), vec![]);
        // With no drag live the key is not the strip's.
        assert_eq!(strip.escape(), (vec![], false));
    }

    #[test]
    fn losing_the_window_ends_the_drag() {
        let mut strip = Mounted::new(StripAxis::Horizontal);
        strip.press(350.0);
        strip.move_to(20.0);
        assert_eq!(
            strip.send(&Event::Window(window::Event::Unfocused)).0,
            vec![Out::Drag(false)]
        );
        assert_eq!(strip.release(), vec![]);
    }

    #[test]
    fn a_finger_taps_and_drags() {
        let id = touch::Finger(1);
        let mut strip = Mounted::new(StripAxis::Horizontal);
        strip.cursor = strip.at(50.0);
        let position = strip.cursor;
        strip.send(&Event::Touch(touch::Event::FingerPressed { id, position }));
        assert_eq!(
            strip
                .send(&Event::Touch(touch::Event::FingerLifted { id, position }))
                .0,
            vec![Out::Select('a')]
        );

        strip.send(&Event::Touch(touch::Event::FingerPressed { id, position }));
        strip.cursor = strip.at(260.0);
        let position = strip.cursor;
        strip.send(&Event::Touch(touch::Event::FingerMoved { id, position }));
        assert_eq!(
            strip
                .send(&Event::Touch(touch::Event::FingerLifted { id, position }))
                .0,
            vec![Out::Drag(false), Out::Reorder('a', 2)]
        );
    }

    #[test]
    fn a_second_finger_never_takes_over() {
        let (first, second) = (touch::Finger(1), touch::Finger(2));
        let mut strip = Mounted::new(StripAxis::Horizontal);
        strip.cursor = strip.at(50.0);
        let position = strip.cursor;
        strip.send(&Event::Touch(touch::Event::FingerPressed {
            id: first,
            position,
        }));
        strip.cursor = strip.at(150.0);
        let other = strip.cursor;
        strip.send(&Event::Touch(touch::Event::FingerPressed {
            id: second,
            position: other,
        }));
        assert_eq!(
            strip
                .send(&Event::Touch(touch::Event::FingerLifted {
                    id: second,
                    position: other,
                }))
                .0,
            vec![]
        );
    }

    #[test]
    fn landing_counts_the_midpoints_passed() {
        let others = [50.0, 150.0, 250.0];
        assert_eq!(landing_index(10.0, &others), 0);
        assert_eq!(landing_index(100.0, &others), 1);
        assert_eq!(landing_index(300.0, &others), 3);
    }

    #[test]
    fn moving_right_pulls_the_passed_children_left() {
        // 0 held over slot 2: 1 and 2 step back, 3 stays.
        assert_eq!(step_aside(0, 0, 2), 0);
        assert_eq!(step_aside(1, 0, 2), -1);
        assert_eq!(step_aside(2, 0, 2), -1);
        assert_eq!(step_aside(3, 0, 2), 0);
    }

    #[test]
    fn moving_left_pushes_the_passed_children_right() {
        // 3 held over slot 1: 1 and 2 step forward, 0 stays.
        assert_eq!(step_aside(0, 3, 1), 0);
        assert_eq!(step_aside(1, 3, 1), 1);
        assert_eq!(step_aside(2, 3, 1), 1);
        assert_eq!(step_aside(4, 3, 1), 0);
    }

    #[test]
    fn holding_in_place_moves_nothing() {
        for i in 0..5 {
            assert_eq!(step_aside(i, 2, 2), 0);
        }
    }
}
