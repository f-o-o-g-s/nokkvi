//! Extend Cover Edges: the backdrop beside a Native Shape cover filled from
//! the cover's own edges.
//!
//! A cover drawn at its own shape (Cover Pane Fit or Theater Cover Fit at
//! Native Shape) is a centred square, and its pane or Theater Mode's window
//! rarely is one, so the rest of the field shows the backdrop. With the
//! setting on (`theme::cover_extend_edges`), the picture's line of pixels
//! that faces each gap is stretched across that gap and fades into the
//! backdrop, so the cover seems to carry on past its frame (the owner's
//! pick, 2026-12-16, of four mock-ups in `local/mockups/`).
//!
//! It is drawn from the cover's own handle with no image work: iced draws a
//! picture scaled to any rectangle and clipped to another, so the whole
//! cover is drawn so stretched that one line of it covers the gap, clipped
//! to the gap. A single line stretched that far shows the cover's fine
//! detail as pinstripes, so the strip is drawn [`COPIES`] times, slid a
//! little along the edge, at opacities 1, 1/2, 1/3, …: each copy blends
//! into the ones before it so the result is their average, a soft blur
//! along the edge. The line is the second one in from the edge: linear
//! filtering at a thirty-fold stretch reads half a texel past the line, and
//! past the picture's outermost line that is whatever iced's atlas holds
//! beside it.
//!
//! The widget wraps the cover square and keeps the square's bounds, so the
//! panel's menu, its hover corner and every layer on the cover keep theirs.
//! (It wraps a cover that fills its field too, with no picture, so a fit
//! change keeps the panel's tree: `base_slot_list_layout::edge_fill`.)
//! It draws OUTSIDE those bounds, into the field the square is centred in,
//! whose size the panel's `responsive` hands it. Each gap is drawn in a
//! layer of its own, clipped to the gap, and the fade (a quad) in a layer
//! above that: within one layer iced draws quads before images. Under the
//! lyrics the cover is dimmed by their scrim, so each gap takes the scrim
//! too, in a layer between the strips and the fade ([`scrim_over`]); MilkDrop
//! over the cover replaces it, and the panel fills no gap then
//! (`PanelShape::fills_beside_cover`).

use std::f32::consts::{FRAC_PI_2, PI};

use iced::{
    Background, Color, Event, Gradient, Length, Radians, Rectangle, Size, Vector,
    advanced::{
        Layout, Shell, Widget, image, layout, mouse, overlay, renderer,
        widget::{Operation, Tree},
    },
};

/// How many copies of a strip are averaged along the edge: one in place,
/// the rest in pairs either side of it.
pub(crate) const COPIES: usize = 7;

/// The copies' spacing along the edge per pixel of the cover's side: 2 px on
/// a 652 px cover (the mock-up the owner picked), scaled with the cover so a
/// fullscreen Theater cover blurs alike.
const STEP_PER_COVER_PX: f32 = 2.0 / 652.0;

/// How much of the backdrop covers a strip at the gap's outer edge (none at
/// the cover's edge, rising evenly in between).
const OUTER_FADE: f32 = 0.85;

/// A gap thinner than this (rounding at the field's edge) is left alone.
const MIN_GAP: f32 = 1.0;

/// Which side of the cover a gap is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Side {
    Left,
    Right,
    Top,
    Bottom,
}

/// One gap beside the cover: where it is, and which side of the cover it is
/// on.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Gap {
    pub(crate) side: Side,
    pub(crate) rect: Rectangle,
}

/// The gaps beside `square` (the cover's bounds) when it is centred in a
/// field of `field` size: left and right in a field wider than the cover,
/// top and bottom in a taller one, none in a square one.
pub(crate) fn gaps(square: Rectangle, field: Size) -> impl Iterator<Item = Gap> {
    let across = ((field.width - square.width) / 2.0).max(0.0);
    let down = ((field.height - square.height) / 2.0).max(0.0);
    let beside = (across >= MIN_GAP).then_some([
        Gap {
            side: Side::Left,
            rect: Rectangle {
                x: square.x - across,
                width: across,
                ..square
            },
        },
        Gap {
            side: Side::Right,
            rect: Rectangle {
                x: square.x + square.width,
                width: across,
                ..square
            },
        },
    ]);
    let above_below = (down >= MIN_GAP).then_some([
        Gap {
            side: Side::Top,
            rect: Rectangle {
                y: square.y - down,
                height: down,
                ..square
            },
        },
        Gap {
            side: Side::Bottom,
            rect: Rectangle {
                y: square.y + square.height,
                height: down,
                ..square
            },
        },
    ]);
    beside
        .into_iter()
        .flatten()
        .chain(above_below.into_iter().flatten())
}

/// The line of the picture, in its own pixels, that is stretched across the
/// gap on `side`: the second line in from that edge of the centred
/// `min(w, h)` square the cover shows (`ContentFit::Cover` crops a picture
/// that is not square to it). `None` for a picture too small to have a line
/// inside its edge.
pub(crate) fn edge_line(picture: Size<u32>, side: Side) -> Option<Rectangle<u32>> {
    let side_len = picture.width.min(picture.height);
    if side_len < 3 {
        return None;
    }
    let x0 = (picture.width - side_len) / 2;
    let y0 = (picture.height - side_len) / 2;
    let column = |x| Rectangle {
        x,
        y: y0,
        width: 1,
        height: side_len,
    };
    let row = |y| Rectangle {
        x: x0,
        y,
        width: side_len,
        height: 1,
    };
    Some(match side {
        Side::Left => column(x0 + 1),
        Side::Right => column(x0 + side_len - 2),
        Side::Top => row(y0 + 1),
        Side::Bottom => row(y0 + side_len - 2),
    })
}

/// Where the whole picture is drawn so that `line` lands on `gap`, stretched
/// to fill it, slid `shift` px along the edge. Clipped to the gap, only the
/// line shows.
pub(crate) fn picture_bounds(
    picture: Size<u32>,
    line: Rectangle<u32>,
    gap: Gap,
    shift: f32,
) -> Rectangle {
    let scale_x = gap.rect.width / line.width as f32;
    let scale_y = gap.rect.height / line.height as f32;
    let slide = match gap.side {
        Side::Left | Side::Right => Vector::new(0.0, shift),
        Side::Top | Side::Bottom => Vector::new(shift, 0.0),
    };
    Rectangle {
        x: gap.rect.x - line.x as f32 * scale_x + slide.x,
        y: gap.rect.y - line.y as f32 * scale_y + slide.y,
        width: picture.width as f32 * scale_x,
        height: picture.height as f32 * scale_y,
    }
}

/// How far each copy of a strip is slid along the edge, the one in place
/// first (it covers the whole gap, so nothing of the backdrop shows through
/// the copies), then a pair at a time outwards.
pub(crate) fn copy_shifts(cover_side: f32) -> [f32; COPIES] {
    let step = (cover_side * STEP_PER_COVER_PX).max(1.0);
    std::array::from_fn(|i| {
        let reach = i.div_ceil(2) as f32 * step;
        if i % 2 == 1 { -reach } else { reach }
    })
}

/// The opacity of copy `i`: drawn over the `i` before it at `1 / (i + 1)`,
/// it leaves the average of all of them.
pub(crate) fn copy_opacity(i: usize) -> f32 {
    1.0 / (i + 1) as f32
}

/// The direction of the fade over the gap on `side`, from the cover's edge
/// outwards. iced's gradient angles run like CSS's: 0 points up, a quarter
/// turn points right.
pub(crate) fn fade_angle(side: Side) -> Radians {
    Radians(match side {
        Side::Top => 0.0,
        Side::Right => FRAC_PI_2,
        Side::Bottom => PI,
        Side::Left => PI + FRAC_PI_2,
    })
}

/// The fade over the gap on `side`: clear at the cover's edge, the backdrop
/// at [`OUTER_FADE`] at the gap's outer edge.
fn fade(side: Side, backdrop: Color) -> Gradient {
    Gradient::Linear(
        iced::gradient::Linear::new(fade_angle(side))
            .add_stop(0.0, Color { a: 0.0, ..backdrop })
            .add_stop(
                1.0,
                Color {
                    a: OUTER_FADE,
                    ..backdrop
                },
            ),
    )
}

/// The lyrics scrim over the gap on `side`, carried on from the cover's
/// edge: beside the cover (left, right) the gap shares the cover's rows, so
/// it takes the scrim's own ramp; above and below, the scrim's edge shade.
pub(crate) fn scrim_over(side: Side) -> Background {
    match side {
        Side::Left | Side::Right => crate::widgets::lyrics_viewport::scrim_gradient().into(),
        Side::Top | Side::Bottom => crate::widgets::lyrics_viewport::scrim_edge_color().into(),
    }
}

/// See the module docs.
pub(crate) struct CoverEdgeFill<W> {
    content: W,
    /// The cover to fill from; `None` draws the content alone.
    picture: Option<image::Handle>,
    field: Size,
    backdrop: Color,
    /// Whether the lyrics scrim dims the cover, so the gaps take it too.
    scrim: bool,
}

impl<W> CoverEdgeFill<W> {
    /// `content` is the cover panel (a square centred in its field, or one
    /// that fills it), `picture` the cover to fill from (`None`: fill
    /// nothing, always so for a panel that fills its field), `field` the
    /// size of the field, and `backdrop` the field's colour, which the
    /// strips fade into.
    pub(crate) fn new(
        content: W,
        picture: Option<image::Handle>,
        field: Size,
        backdrop: Color,
    ) -> Self {
        Self {
            content,
            picture,
            field,
            backdrop,
            scrim: false,
        }
    }

    /// The cover to fill from, for tests of the panel builder.
    #[cfg(test)]
    pub(crate) fn picture(&self) -> Option<&image::Handle> {
        self.picture.as_ref()
    }

    /// Whether the gaps take the lyrics scrim, for tests of the panel
    /// builder.
    #[cfg(test)]
    pub(crate) fn is_under_scrim(&self) -> bool {
        self.scrim
    }

    /// The cover is dimmed by the lyrics scrim
    /// (`lyrics_viewport::lyrics_scrim`): each gap is dimmed alike under its
    /// fade, or a bright band would frame the dimmed cover.
    pub(crate) fn under_scrim(mut self, scrim: bool) -> Self {
        self.scrim = scrim;
        self
    }

    fn draw_fill<Renderer>(&self, renderer: &mut Renderer, square: Rectangle, viewport: &Rectangle)
    where
        Renderer: image::Renderer<Handle = image::Handle>,
    {
        let Some(handle) = &self.picture else {
            return;
        };
        let Some(picture) = renderer.measure_image(handle) else {
            // Not uploaded yet: the cover itself draws nothing this frame
            // either.
            return;
        };
        let shifts = copy_shifts(square.width);
        for gap in gaps(square, self.field) {
            let (Some(line), Some(clip)) = (
                edge_line(picture, gap.side),
                gap.rect.intersection(viewport),
            ) else {
                continue;
            };
            renderer.with_layer(clip, |renderer| {
                for (i, shift) in shifts.iter().enumerate() {
                    renderer.draw_image(
                        image::Image {
                            handle: handle.clone(),
                            filter_method: image::FilterMethod::Linear,
                            rotation: Radians(0.0),
                            border_radius: iced::border::Radius::default(),
                            opacity: copy_opacity(i),
                        },
                        picture_bounds(picture, line, gap, *shift),
                        clip,
                    );
                }
                // Each in a layer above the strips: within one layer iced
                // draws quads before images.
                if self.scrim {
                    renderer.with_layer(clip, |renderer| {
                        renderer.fill_quad(
                            renderer::Quad {
                                bounds: gap.rect,
                                ..renderer::Quad::default()
                            },
                            scrim_over(gap.side),
                        );
                    });
                }
                renderer.with_layer(clip, |renderer| {
                    renderer.fill_quad(
                        renderer::Quad {
                            bounds: gap.rect,
                            ..renderer::Quad::default()
                        },
                        fade(gap.side, self.backdrop),
                    );
                });
            });
        }
    }
}

impl<W> iced::advanced::widget::Meta for CoverEdgeFill<W> {}

impl<W, Message, Theme, Renderer> Widget<Message, Theme, Renderer> for CoverEdgeFill<W>
where
    W: Widget<Message, Theme, Renderer>,
    Renderer: iced::advanced::Renderer + image::Renderer<Handle = image::Handle>,
{
    fn diff(&mut self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_mut(&mut self.content));
    }

    fn size(&self) -> Size<Length> {
        self.content.size()
    }

    // The child fills our bounds exactly (zero translation, same size), so it
    // shares our `Layout` everywhere below.
    fn layout(&mut self, tree: &mut Tree, renderer: &Renderer, limits: &layout::Limits) {
        self.content.layout(&mut tree.children[0], renderer, limits);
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
        self.content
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
        self.content.update(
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
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        self.draw_fill(renderer, layout.bounds(), viewport);
        self.content.draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            layout,
            cursor,
            viewport,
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
        self.content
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
    ) -> Vec<overlay::Element<'b, Message, Theme, Renderer>> {
        self.content.overlay(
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

    const SQUARE: Rectangle = Rectangle {
        x: 30.0,
        y: 0.0,
        width: 652.0,
        height: 652.0,
    };

    #[test]
    fn a_wide_field_has_a_gap_either_side_and_none_above() {
        let gaps: Vec<_> = gaps(SQUARE, Size::new(712.0, 652.0)).collect();
        assert_eq!(
            gaps,
            [
                Gap {
                    side: Side::Left,
                    rect: Rectangle::new(iced::Point::new(0.0, 0.0), Size::new(30.0, 652.0)),
                },
                Gap {
                    side: Side::Right,
                    rect: Rectangle::new(iced::Point::new(682.0, 0.0), Size::new(30.0, 652.0)),
                },
            ]
        );
    }

    #[test]
    fn a_tall_field_has_a_gap_above_and_below() {
        let square = Rectangle::new(iced::Point::new(0.0, 40.0), Size::new(500.0, 500.0));
        let sides: Vec<_> = gaps(square, Size::new(500.0, 580.0))
            .map(|gap| (gap.side, gap.rect))
            .collect();
        assert_eq!(
            sides,
            [
                (
                    Side::Top,
                    Rectangle::new(iced::Point::new(0.0, 0.0), Size::new(500.0, 40.0))
                ),
                (
                    Side::Bottom,
                    Rectangle::new(iced::Point::new(0.0, 540.0), Size::new(500.0, 40.0))
                ),
            ]
        );
    }

    #[test]
    fn a_square_field_or_a_sliver_has_no_gap() {
        assert_eq!(gaps(SQUARE, Size::new(652.0, 652.0)).count(), 0);
        assert_eq!(gaps(SQUARE, Size::new(653.0, 652.0)).count(), 0);
    }

    #[test]
    fn the_line_is_the_second_in_from_each_edge_of_a_square_picture() {
        let picture = Size::new(1000, 1000);
        assert_eq!(
            edge_line(picture, Side::Left),
            Some(Rectangle {
                x: 1,
                y: 0,
                width: 1,
                height: 1000
            })
        );
        assert_eq!(edge_line(picture, Side::Right).map(|l| l.x), Some(998));
        assert_eq!(
            edge_line(picture, Side::Top),
            Some(Rectangle {
                x: 0,
                y: 1,
                width: 1000,
                height: 1
            })
        );
        assert_eq!(edge_line(picture, Side::Bottom).map(|l| l.y), Some(998));
    }

    /// `ContentFit::Cover` shows a wide picture's middle square, so the line
    /// comes from that square's edge, not the picture's.
    #[test]
    fn a_wide_picture_gives_the_lines_of_the_square_it_shows() {
        let picture = Size::new(1200, 1000);
        assert_eq!(
            edge_line(picture, Side::Left).map(|l| (l.x, l.y)),
            Some((101, 0))
        );
        assert_eq!(edge_line(picture, Side::Right).map(|l| l.x), Some(1098));
        assert_eq!(
            edge_line(picture, Side::Top).map(|l| (l.x, l.width)),
            Some((100, 1000))
        );
        assert_eq!(edge_line(Size::new(2, 2), Side::Left), None);
    }

    /// Drawn at these bounds, the line covers the gap exactly: its left edge
    /// at the gap's, one picture pixel stretched to the gap's width, and the
    /// picture's rows on the cover's rows.
    #[test]
    fn the_picture_is_placed_so_its_line_fills_the_gap() {
        let picture = Size::new(1000, 1000);
        let gap = Gap {
            side: Side::Left,
            rect: Rectangle::new(iced::Point::new(0.0, 0.0), Size::new(30.0, 652.0)),
        };
        let line = edge_line(picture, Side::Left).unwrap();
        let bounds = picture_bounds(picture, line, gap, 0.0);
        assert_eq!(bounds.width, 30_000.0);
        assert_eq!(bounds.height, 652.0);
        // Pixel 1's left edge lands on the gap's left edge.
        assert_eq!(bounds.x + 30.0, gap.rect.x);
        assert_eq!(bounds.y, 0.0);
        // A copy slides along the edge, never across it.
        let slid = picture_bounds(picture, line, gap, 4.0);
        assert_eq!((slid.x, slid.y), (bounds.x, bounds.y + 4.0));
    }

    #[test]
    fn a_top_gap_slides_its_copies_sideways() {
        let picture = Size::new(800, 800);
        let gap = Gap {
            side: Side::Top,
            rect: Rectangle::new(iced::Point::new(0.0, 0.0), Size::new(400.0, 20.0)),
        };
        let line = edge_line(picture, Side::Top).unwrap();
        let bounds = picture_bounds(picture, line, gap, 0.0);
        let slid = picture_bounds(picture, line, gap, 3.0);
        assert_eq!(bounds.height, 800.0 * 20.0);
        assert_eq!(bounds.y + 20.0, 0.0);
        assert_eq!((slid.x, slid.y), (bounds.x + 3.0, bounds.y));
    }

    #[test]
    fn the_copies_spread_evenly_either_side_of_the_one_in_place() {
        assert_eq!(copy_shifts(652.0), [0.0, -2.0, 2.0, -4.0, 4.0, -6.0, 6.0]);
        // A small cover still spreads them a pixel apart.
        assert_eq!(copy_shifts(100.0)[1..3], [-1.0, 1.0]);
    }

    /// Each copy drawn over the ones before it at its opacity leaves their
    /// plain average.
    #[test]
    fn the_copies_blend_to_their_average() {
        let values = [0.9, 0.1, 0.5, 0.3, 0.7, 0.2, 0.6];
        let blended = values.iter().enumerate().fold(0.0, |acc, (i, v)| {
            acc * (1.0 - copy_opacity(i)) + v * copy_opacity(i)
        });
        let mean = values.iter().sum::<f32>() / values.len() as f32;
        assert!((blended - mean).abs() < 1e-6, "{blended} vs {mean}");
        assert_eq!(copy_opacity(0), 1.0, "the first copy hides the backdrop");
    }

    /// Under the lyrics scrim a gap beside the cover takes the scrim's own
    /// ramp (it shares the cover's rows), and a gap above or below it the
    /// scrim's edge shade, so the dimmed cover's edges carry on dimmed.
    #[test]
    fn the_scrim_carries_on_from_the_covers_edge() {
        use crate::widgets::lyrics_viewport::{scrim_edge_color, scrim_gradient};
        // Both sides read the live palette.
        let _theme = crate::theme::THEME_MODE_LOCK.lock();
        for side in [Side::Left, Side::Right] {
            assert_eq!(scrim_over(side), Background::from(scrim_gradient()));
        }
        for side in [Side::Top, Side::Bottom] {
            assert_eq!(scrim_over(side), Background::from(scrim_edge_color()));
        }
    }

    /// The fade starts (clear) on the cover's side of each gap and ends on
    /// the outer side.
    #[test]
    fn each_fade_runs_from_the_cover_outwards() {
        for gap in gaps(SQUARE, Size::new(712.0, 652.0)).chain(gaps(
            Rectangle::new(iced::Point::new(0.0, 40.0), Size::new(500.0, 500.0)),
            Size::new(500.0, 580.0),
        )) {
            let (start, end) = gap.rect.chord(fade_angle(gap.side));
            let outwards = match gap.side {
                Side::Left => start.x > end.x,
                Side::Right => start.x < end.x,
                Side::Top => start.y > end.y,
                Side::Bottom => start.y < end.y,
            };
            assert!(outwards, "{:?}: {start:?} -> {end:?}", gap.side);
        }
    }
}
