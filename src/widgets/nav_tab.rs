//! The look of a navigation's cells, in one place for every place that draws
//! one: the top bar, the sidebar, a Navigation pane and a pane's own strip of
//! tabs.
//!
//! The current view's cell is quiet: a ground one step raised from the bar,
//! with a line of the accent on the edge that faces the content. The accent as
//! a whole fill belongs to the playing row, which must stay the loudest thing
//! beside a list. [`tab_look`] decides a cell's colours from its [`TabState`],
//! and [`tab_face`] puts a cell on its ground and draws the line.

use iced::{
    Color, Event, Length, Rectangle, Size, Vector,
    advanced::{
        Layout, Shell, Widget, layout, mouse, overlay,
        renderer::{self, Quad},
        widget::{Operation, Tree},
    },
    border::Radius,
    widget::{Container, container, tooltip},
};

use crate::theme;

/// What a navigation's cell says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TabState {
    Idle,
    /// A button whose menu is open (the app menu, the library picker): raised
    /// like the current cell, without the line, which says "you are here".
    Open,
    /// The view on screen.
    Current,
    /// The view the keys act on, in another pane than the list whose line the
    /// bar shares (One Strip), which is the current one there.
    KeysElsewhere,
    /// The keyboard highlight (Focus Navigation) is on the cell; `current`
    /// when it is the view on screen as well.
    Highlighted {
        current: bool,
    },
}

impl TabState {
    /// A cell that is the current one or not, with no highlight and no menu.
    pub(crate) const fn current(current: bool) -> Self {
        if current { Self::Current } else { Self::Idle }
    }

    /// A cell the keyboard can highlight.
    pub(crate) const fn new(current: bool, highlighted: bool) -> Self {
        if highlighted {
            Self::Highlighted { current }
        } else {
            Self::current(current)
        }
    }

    /// A button that opens a menu.
    pub(crate) const fn open(open: bool) -> Self {
        if open { Self::Open } else { Self::Idle }
    }
}

/// How a cell is drawn.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct TabLook {
    /// The cell's ground. An idle cell has the bar's own, so that a dragged one
    /// covers the labels it passes.
    pub fill: Color,
    /// The label and icon.
    pub ink: Color,
    /// The line on the cell's edge.
    pub line: Option<Color>,
}

/// The one place a cell's colours are decided.
///
/// The keyboard highlight inverts the theme's text pair (`fg0` ground,
/// `bg0_hard` ink), the chip a TV app focuses: it has to read from across a
/// room, and outranks the current cell. On the current cell the line stays on
/// it, so the two chips differ.
pub(crate) fn tab_look(state: TabState) -> TabLook {
    let quiet = theme::quiet_tab();
    match state {
        TabState::Idle => TabLook {
            fill: theme::bg0_hard(),
            ink: quiet.idle_ink,
            line: None,
        },
        TabState::Open => TabLook {
            fill: quiet.fill,
            ink: quiet.ink,
            line: None,
        },
        TabState::Current => TabLook {
            fill: quiet.fill,
            ink: quiet.ink,
            line: Some(quiet.line),
        },
        TabState::KeysElsewhere => TabLook {
            line: Some(theme::fg2()),
            ..tab_look(TabState::Idle)
        },
        TabState::Highlighted { current } => {
            let chip = theme::fg0();
            TabLook {
                fill: chip,
                ink: theme::bg0_hard(),
                line: current.then(|| theme::selection_ring_on(chip)),
            }
        }
    }
}

/// Where a navigation's cells are drawn: it decides the edge their line is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TabPlace {
    /// The top bar; `at_bottom` when the pane layout docked it along a bottom
    /// edge, with its content above it.
    TopBar { at_bottom: bool },
    /// The sidebar; `content_on_left` when it is docked on a right edge.
    Sidebar { content_on_left: bool },
    /// A Navigation pane drawn as one row of cells.
    PaneRow,
    /// A Navigation pane drawn as a list.
    PaneList,
    /// A pane's own tabs, along its top.
    PaneTabs,
}

/// An edge of a cell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TabEdge {
    Top,
    Bottom,
    Left,
    Right,
}

impl TabPlace {
    /// The cell's corners: a pill on the bars, the small radius in a pane.
    pub(crate) fn radius(self) -> Radius {
        match self {
            Self::TopBar { .. } | Self::Sidebar { .. } => theme::ui_radius_pill(),
            Self::PaneRow | Self::PaneList | Self::PaneTabs => theme::ui_radius_sm(),
        }
    }

    /// The side of a cell its tooltip hangs on: over the content, clear of the
    /// cells beside it.
    pub(crate) const fn tip(self) -> tooltip::Position {
        match self {
            Self::TopBar { at_bottom: true } => tooltip::Position::Top,
            Self::TopBar { at_bottom: false } | Self::PaneRow | Self::PaneTabs => {
                tooltip::Position::Bottom
            }
            Self::Sidebar {
                content_on_left: true,
            } => tooltip::Position::Left,
            Self::Sidebar {
                content_on_left: false,
            }
            | Self::PaneList => tooltip::Position::Right,
        }
    }

    /// The edge the line is on: the one facing the content. A list has its
    /// content on no side in particular, and reads from its left edge.
    pub(crate) const fn edge(self) -> TabEdge {
        match self {
            Self::TopBar { at_bottom: true } => TabEdge::Top,
            Self::TopBar { at_bottom: false } | Self::PaneRow | Self::PaneTabs => TabEdge::Bottom,
            Self::Sidebar {
                content_on_left: false,
            } => TabEdge::Right,
            Self::Sidebar {
                content_on_left: true,
            }
            | Self::PaneList => TabEdge::Left,
        }
    }
}

/// A cell's face: `cell` on the ground its `state` gives, its corners rounded
/// as its `place` has them, with the current one's line on the edge the place
/// gives. `mark` is how much of that edge the cell's label or icon takes: a
/// rounded cell's line is as long. The caller draws the label and icon in
/// [`tab_look`]'s ink and adds the press and the hover wash (`HoverOverlay`).
///
/// The line is inside the cell: it presses in with it and travels with a tab
/// being dragged. Every cell has the wrapper, the line or not, so a cell that
/// becomes the current one keeps its widget state.
pub(crate) fn tab_face<'a, W>(
    cell: Container<'a, W>,
    state: TabState,
    place: TabPlace,
    mark: f32,
) -> TabFace<'a, W> {
    face(cell, tab_look(state), place.edge(), place.radius(), mark)
}

fn face<'a, W>(
    cell: Container<'a, W>,
    look: TabLook,
    edge: TabEdge,
    radius: Radius,
    mark: f32,
) -> TabFace<'a, W> {
    TabFace {
        cell: cell.style(move |_theme| container::Style {
            background: Some(look.fill.into()),
            text_color: Some(look.ink),
            border: iced::Border {
                radius,
                ..Default::default()
            },
            ..Default::default()
        }),
        edge,
        radius: radius.top_left,
        mark,
        line: look.line,
    }
}

/// How a row of the view button's menu is drawn (One Strip's Single View
/// Button): the current view's row is raised from the menu with the accent
/// line, as the current item of a navigation drawn as a list is, and the view
/// the keys act on in another pane has the quieter line alone. Every other row
/// is a menu's plain row.
pub(crate) fn menu_row_look(state: TabState) -> TabLook {
    let quiet = theme::quiet_menu_row();
    let plain = TabLook {
        fill: Color::TRANSPARENT,
        ink: theme::fg0(),
        line: None,
    };
    match state {
        TabState::Current | TabState::Highlighted { .. } => TabLook {
            fill: quiet.fill,
            ink: quiet.ink,
            line: Some(quiet.line),
        },
        TabState::KeysElsewhere => TabLook {
            line: Some(quiet.idle_ink),
            ..plain
        },
        TabState::Idle | TabState::Open => plain,
    }
}

/// A menu row's face, [`menu_row_look`]'s ground and line under `cell`: the
/// line is on the row's left edge, `mark` long in a rounded row.
pub(crate) fn menu_row_face<'a, W>(
    cell: Container<'a, W>,
    state: TabState,
    mark: f32,
) -> TabFace<'a, W> {
    face(
        cell,
        menu_row_look(state),
        TabPlace::PaneList.edge(),
        theme::ui_radius_xs(),
        mark,
    )
}

/// See [`tab_face`].
pub(crate) struct TabFace<'a, W> {
    cell: Container<'a, W>,
    edge: TabEdge,
    radius: f32,
    mark: f32,
    line: Option<Color>,
}

/// The line's thickness. The quad is snapped, so it covers whole physical
/// pixels at any scale.
const THICKNESS: f32 = 3.0;

/// How far a rounded cell's line stays from its outline.
const ROUNDED_INSET: f32 = 2.0;

/// Where the line is in a cell with `bounds`: the whole of its `edge` in a
/// square cell. A rounded one has no straight edge to run along, so there the
/// line is a bar as long as the label beside it (`mark`), centred, and no
/// longer than the corners' curve leaves room for.
fn line_rect(bounds: Rectangle, edge: TabEdge, radius: f32, mark: f32) -> Rectangle {
    let across = matches!(edge, TabEdge::Top | TabEdge::Bottom);
    let (along, thick) = if across {
        (bounds.width, bounds.height)
    } else {
        (bounds.height, bounds.width)
    };
    let radius = radius.min(along / 2.0).min(thick / 2.0);
    let (inset, length) = if radius > 0.0 {
        // The curve's half-width at the line's outer side.
        let curve = (radius.powi(2) - (radius - ROUNDED_INSET).max(0.0).powi(2)).sqrt();
        let room = along - 2.0 * (radius - curve + ROUNDED_INSET);
        (ROUNDED_INSET, mark.min(room).round())
    } else {
        (0.0, along)
    };
    let start = (along - length) / 2.0;
    let (x, y) = match edge {
        TabEdge::Top => (start, inset),
        TabEdge::Bottom => (start, bounds.height - THICKNESS - inset),
        TabEdge::Left => (inset, start),
        TabEdge::Right => (bounds.width - THICKNESS - inset, start),
    };
    let (width, height) = if across {
        (length, THICKNESS)
    } else {
        (THICKNESS, length)
    };
    Rectangle {
        x: bounds.x + x,
        y: bounds.y + y,
        width,
        height,
    }
}

impl<W> iced::advanced::widget::Meta for TabFace<'_, W> {}

impl<W, Message, Renderer> Widget<Message, iced::Theme, Renderer> for TabFace<'_, W>
where
    W: Widget<Message, iced::Theme, Renderer>,
    Renderer: iced::advanced::Renderer,
{
    fn diff(&mut self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_mut(&mut self.cell));
    }

    fn size(&self) -> Size<Length> {
        self.cell.size()
    }

    // The child fills our bounds exactly (zero translation, same size), so it
    // shares our `Layout` everywhere below.
    fn layout(&mut self, tree: &mut Tree, renderer: &Renderer, limits: &layout::Limits) {
        self.cell.layout(&mut tree.children[0], renderer, limits);
        tree.size = tree.children[0].size;
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout,
        viewport: &Rectangle,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        self.cell
            .operate(&mut tree.children[0], layout, viewport, renderer, operation);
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
        self.cell.update(
            &mut tree.children[0],
            event,
            layout,
            cursor,
            renderer,
            shell,
            viewport,
        );
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &iced::Theme,
        style: &renderer::Style,
        layout: Layout,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        self.cell.draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            layout,
            cursor,
            viewport,
        );
        let Some(color) = self.line else {
            return;
        };
        let line = line_rect(layout.bounds(), self.edge, self.radius, self.mark);
        renderer.fill_quad(
            Quad {
                bounds: line,
                border: iced::Border {
                    radius: if self.radius > 0.0 {
                        Radius::new(THICKNESS / 2.0)
                    } else {
                        Radius::default()
                    },
                    ..Default::default()
                },
                shadow: iced::Shadow::default(),
                snap: true,
            },
            color,
        );
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        self.cell
            .mouse_interaction(&tree.children[0], layout, cursor, viewport, renderer)
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
        window: Size,
    ) -> Vec<overlay::Element<'b, Message, iced::Theme, Renderer>> {
        self.cell.overlay(
            &mut tree.children[0],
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
    use super::*;
    use crate::theme::THEME_MODE_LOCK;

    #[test]
    fn the_current_cell_is_raised_and_lined_never_filled_with_the_accent() {
        let _guard = THEME_MODE_LOCK.lock();
        let quiet = theme::quiet_tab();
        let current = tab_look(TabState::Current);
        assert_eq!(current.fill, quiet.fill);
        assert_ne!(current.fill, theme::accent_fill());
        assert_eq!((current.ink, current.line), (quiet.ink, Some(quiet.line)));
        assert_eq!(
            tab_look(TabState::Idle),
            TabLook {
                fill: theme::bg0_hard(),
                ink: quiet.idle_ink,
                line: None
            }
        );
    }

    #[test]
    fn an_open_menus_button_is_raised_without_the_line() {
        let _guard = THEME_MODE_LOCK.lock();
        let quiet = theme::quiet_tab();
        assert_eq!(
            tab_look(TabState::Open),
            TabLook {
                fill: quiet.fill,
                ink: quiet.ink,
                line: None
            }
        );
    }

    #[test]
    fn the_line_is_on_the_edge_that_faces_the_content() {
        for (place, edge) in [
            (TabPlace::TopBar { at_bottom: false }, TabEdge::Bottom),
            (TabPlace::TopBar { at_bottom: true }, TabEdge::Top),
            (
                TabPlace::Sidebar {
                    content_on_left: false,
                },
                TabEdge::Right,
            ),
            (
                TabPlace::Sidebar {
                    content_on_left: true,
                },
                TabEdge::Left,
            ),
            (TabPlace::PaneRow, TabEdge::Bottom),
            (TabPlace::PaneList, TabEdge::Left),
            (TabPlace::PaneTabs, TabEdge::Bottom),
        ] {
            assert_eq!(place.edge(), edge, "{place:?}");
        }
    }

    const CELL: Rectangle = Rectangle {
        x: 100.0,
        y: 40.0,
        width: 90.0,
        height: 31.0,
    };

    #[test]
    fn a_flat_line_runs_the_whole_edge_inside_the_cell() {
        let rect = |x, y, width, height| Rectangle {
            x,
            y,
            width,
            height,
        };
        for (edge, line) in [
            (TabEdge::Top, rect(100.0, 40.0, 90.0, 3.0)),
            (TabEdge::Bottom, rect(100.0, 68.0, 90.0, 3.0)),
            (TabEdge::Left, rect(100.0, 40.0, 3.0, 31.0)),
            (TabEdge::Right, rect(187.0, 40.0, 3.0, 31.0)),
        ] {
            assert_eq!(line_rect(CELL, edge, 0.0, 42.0), line, "{edge:?}");
        }
    }

    /// Every corner of the bar is inside the cell's outline, curve included.
    fn inside_the_outline(cell: Rectangle, radius: f32, line: Rectangle) -> bool {
        let radius = radius.min(cell.width / 2.0).min(cell.height / 2.0);
        let core = cell.shrink(radius);
        [line.x, line.x + line.width].into_iter().all(|x| {
            [line.y, line.y + line.height].into_iter().all(|y| {
                let dx = (core.x - x).max(x - core.x - core.width).max(0.0);
                let dy = (core.y - y).max(y - core.y - core.height).max(0.0);
                dx.hypot(dy) <= radius + 1e-3
            })
        })
    }

    #[test]
    fn a_rounded_line_is_as_long_as_the_label_and_inside_the_curve() {
        let across = [TabEdge::Top, TabEdge::Bottom];
        for edge in [TabEdge::Top, TabEdge::Bottom, TabEdge::Left, TabEdge::Right] {
            for radius in [8.0, 999.0] {
                // A label with room to spare, and one longer than the cell.
                for (mark, fits) in [(8.0, true), (200.0, false)] {
                    let line = line_rect(CELL, edge, radius, mark);
                    let (length, thickness) = if across.contains(&edge) {
                        assert_eq!(line.center_x(), CELL.center_x());
                        (line.width, line.height)
                    } else {
                        assert_eq!(line.center_y(), CELL.center_y());
                        (line.height, line.width)
                    };
                    assert_eq!(thickness, THICKNESS);
                    assert_eq!(length == mark, fits, "{edge:?} {radius} {mark}: {length}");
                    assert!(
                        inside_the_outline(CELL, radius, line),
                        "{edge:?} {radius} {mark}: {line:?}"
                    );
                }
            }
        }
    }

    /// The view the keys act on carries a line in the menu, the quiet tab's
    /// other mark: its row is no plain one, and not the current one either.
    #[test]
    fn the_view_with_the_keys_is_marked_in_the_menu() {
        let _guard = crate::theme::THEME_MODE_LOCK.lock();
        let line = |state| menu_row_look(state).line;
        assert_eq!(line(TabState::Idle), None);
        assert!(line(TabState::KeysElsewhere).is_some());
        assert_ne!(line(TabState::KeysElsewhere), line(TabState::Current));
    }
}
