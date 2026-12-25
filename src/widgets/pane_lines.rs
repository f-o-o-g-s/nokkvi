//! `PaneLines`: the hairlines the pane layout draws in the gaps between its
//! panes (`Nokkvi::pane_lines`), as one layer under the pane grid.
//!
//! The grid's gaps are see-through, so a layer under it shows there and
//! nowhere else. It draws plain quads in the layer it is given and takes no
//! events, so the grid above keeps every press, and a line never sits over
//! the highlight of a gap being dragged.

use iced::{
    Color, Length, Rectangle, Size,
    advanced::{
        Layout, Widget, layout, mouse,
        renderer::{self, Quad},
        widget::Tree,
    },
};

/// How thick a split's hairline is.
pub(crate) const PANE_LINE: f32 = 1.0;
/// How far into the gap between two panes the hairline sits: a whole pixel,
/// so the line stays sharp, and as near the gap's middle as one gets.
pub(crate) const PANE_LINE_INSET: f32 = 1.0;
const _: () = assert!(PANE_LINE_INSET + PANE_LINE <= crate::state::PANE_SPACING);

/// A layer the size of its parent that fills `lines`, each given from the
/// layer's own top-left corner, with `color`.
pub(crate) struct PaneLines {
    lines: Vec<Rectangle>,
    color: Color,
}

/// The layout's hairlines as one layer.
pub(crate) fn pane_lines(lines: Vec<Rectangle>, color: Color) -> PaneLines {
    PaneLines { lines, color }
}

impl iced::advanced::widget::Meta for PaneLines {}

impl<Message, Theme, Renderer> Widget<Message, Theme, Renderer> for PaneLines
where
    Renderer: iced::advanced::Renderer,
{
    fn size(&self) -> Size<Length> {
        Size {
            width: Length::Fill,
            height: Length::Fill,
        }
    }

    fn layout(&mut self, tree: &mut Tree, _renderer: &Renderer, limits: &layout::Limits) {
        tree.size = limits.resolve(Length::Fill, Length::Fill, Size::ZERO);
    }

    fn draw(
        &self,
        _tree: &Tree,
        renderer: &mut Renderer,
        _theme: &Theme,
        _style: &renderer::Style,
        layout: Layout,
        _cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let bounds = layout.bounds();
        for line in &self.lines {
            let line = Rectangle {
                x: bounds.x + line.x,
                y: bounds.y + line.y,
                ..*line
            };
            // Only what is inside the layer and on screen.
            let Some(shown) = line
                .intersection(&bounds)
                .and_then(|line| line.intersection(viewport))
            else {
                continue;
            };
            renderer.fill_quad(
                Quad {
                    bounds: shown,
                    border: iced::Border::default(),
                    shadow: iced::Shadow::default(),
                    snap: true,
                },
                self.color,
            );
        }
    }
}
