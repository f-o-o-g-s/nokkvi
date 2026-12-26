//! Scroll indicator overlay for slot list views
//!
//! Custom widget that overlays a proportionally-sized scrollbar handle on the
//! right edge of the slot list. Behavior is governed by the user's
//! [`ScrollbarVisibility`] setting:
//! - `OnHover`: a transient handle that fades in on hover/scroll and floats over
//!   a Stack — the slot list keeps its full width, no shifting.
//! - `Always` (default): a permanent track + handle that never fades. The caller
//!   reserves a gutter column (right padding) so the bar never floats over content.
//! - `Hidden`: nothing is drawn and no gutter is reserved; mouse-wheel scrolling
//!   still works via the surrounding wheel handler (`wrap_with_scroll`, applied
//!   around this widget's result by the slot-list view builders).

use std::time::Instant;

use iced::{
    Alignment, Color, Element, Event, Length, Padding, Point, Rectangle, Size, Theme, Widget as _,
    advanced::{
        Shell,
        layout::{self, Layout},
        renderer,
        widget::{self, Widget},
    },
    mouse, touch,
    widget::{container, stack},
};
use nokkvi_data::types::player_settings::ScrollbarVisibility;

use crate::{
    theme,
    widgets::slot_list_view::{SlotListView, scrollbar_opacity_at},
};

/// Base track width in pixels (at reference row height)
const BASE_TRACK_WIDTH: f32 = 16.0;

/// Minimum handle height in pixels (so it stays grabbable)
const MIN_HANDLE_HEIGHT: f32 = 40.0;

/// Maximum handle height as a fraction of track height (prevents giant
/// handles on short lists that barely exceed the viewport)
const MAX_HANDLE_RATIO: f32 = 0.4;

/// Reference row height for scaling — at this height the scrollbar
/// uses the base dimensions. Smaller rows → thinner scrollbar.
const REFERENCE_ROW_HEIGHT: f32 = 80.0;

/// Padding from the right edge of the widget bounds
const RIGHT_PADDING: f32 = 2.0;

/// Widget state for drag interaction
#[derive(Debug, Clone, Copy, Default)]
struct ScrollbarState {
    is_dragging: bool,
    /// Fraction (0.0–1.0) being dragged to — updated live during drag
    drag_fraction: f32,
    /// The share of a list on show when its handle was taken while rows were
    /// still to come ([`ScrollbarOverlay::length_held`]). `None` for a list
    /// that has them all, the Queue's among them, and for slots.
    grabbed_ratio: Option<f32>,
}

/// Transparent overlay scrollbar widget.
///
/// Fills the entire parent area but only draws a narrow track + handle
/// at the right edge. Interaction (click/drag) is limited to the track area.
struct ScrollbarOverlay<'a, Message> {
    /// Current scroll fraction (0.0 = top, 1.0 = bottom)
    fraction: f32,
    /// Ratio of visible items to total items (determines handle size)
    viewport_ratio: f32,
    /// The last scroll, the transient fade's anchor: the widget times the fade
    /// at draw time (`scrollbar_opacity_at`) and asks for the next frame while
    /// it shows, so the fade runs without the view being rebuilt per frame.
    /// Ignored in `always` mode.
    last_scrolled: Option<Instant>,
    /// Scaled track width based on row height
    track_width: f32,
    /// "Always" mode: draw a permanent track behind the handle and force full
    /// opacity (no hover/scroll fade). The caller reserves a matching gutter.
    always: bool,
    /// Whether the list actually overflows the viewport. In `always` mode with
    /// no overflow the track is drawn but the handle is omitted.
    has_overflow: bool,
    /// Whether rows of a list are still to come. They can land under a held
    /// handle and change the list's length: it is then dragged by the one it
    /// had when grabbed.
    is_loading: bool,
    /// Callback mapping a fraction (0.0–1.0) to a Message
    on_seek: Box<dyn Fn(f32) -> Message + 'a>,
}

impl<'a, Message> ScrollbarOverlay<'a, Message> {
    fn new(
        fraction: f32,
        viewport_ratio: f32,
        last_scrolled: Option<Instant>,
        track_width: f32,
        always: bool,
        has_overflow: bool,
        on_seek: impl Fn(f32) -> Message + 'a,
    ) -> Self {
        Self {
            fraction: fraction.clamp(0.0, 1.0),
            viewport_ratio: viewport_ratio.clamp(0.0, 1.0),
            last_scrolled,
            track_width,
            always,
            has_overflow,
            is_loading: false,
            on_seek: Box::new(on_seek),
        }
    }

    fn loading(mut self, is_loading: bool) -> Self {
        self.is_loading = is_loading;
        self
    }

    /// The handle is taken, at `fraction` of the way down.
    fn grab(&self, state: &mut ScrollbarState, fraction: f32) {
        *state = ScrollbarState {
            is_dragging: true,
            drag_fraction: fraction,
            grabbed_ratio: self.is_loading.then_some(self.viewport_ratio),
        };
    }

    /// The share on show the handle is drawn and dragged by.
    fn ratio(&self, state: &ScrollbarState) -> f32 {
        (state.grabbed_ratio)
            .filter(|_| state.is_dragging)
            .unwrap_or(self.viewport_ratio)
    }

    /// Where a drag to `fraction` of the list as it was when grabbed is in the
    /// list as it is: as far down as before, not as large a share of it. Rows
    /// that land under a held handle then move nothing.
    fn length_held(&self, state: &ScrollbarState, fraction: f32) -> f32 {
        let grabbed = state.grabbed_ratio.filter(|ratio| *ratio > 0.0);
        let Some(grabbed) = grabbed.filter(|_| self.viewport_ratio > 0.0) else {
            return fraction;
        };
        // The room to scroll, in windows.
        let then = 1.0 / grabbed - 1.0;
        let now = 1.0 / self.viewport_ratio - 1.0;
        if now > 0.0 {
            (fraction * then / now).min(1.0)
        } else {
            fraction
        }
    }

    /// The scroll fade's opacity now; a permanent bar is always full.
    fn fade_opacity(&self) -> f32 {
        if self.always {
            1.0
        } else {
            scrollbar_opacity_at(self.last_scrolled, Instant::now())
        }
    }

    /// The track rectangle at the right edge of the widget
    fn track_bounds(&self, bounds: Rectangle) -> Rectangle {
        Rectangle {
            x: bounds.x + bounds.width - self.track_width - RIGHT_PADDING,
            y: bounds.y,
            width: self.track_width,
            height: bounds.height,
        }
    }

    /// Calculate the handle height as a proportion of the track
    fn handle_height(track_height: f32, ratio: f32) -> f32 {
        let max_height = track_height * MAX_HANDLE_RATIO;
        (track_height * ratio)
            .min(max_height)
            .max(MIN_HANDLE_HEIGHT)
    }

    /// Calculate the handle Y position within the track
    fn handle_y(track: Rectangle, handle_h: f32, fraction: f32) -> f32 {
        let available = track.height - handle_h;
        track.y + fraction * available
    }

    /// Convert a cursor Y position to a scroll fraction
    fn y_to_fraction(cursor_y: f32, track: Rectangle, ratio: f32) -> f32 {
        let handle_h = Self::handle_height(track.height, ratio);
        let available = track.height - handle_h;

        if available <= 0.0 {
            return 0.0;
        }

        let relative_y = cursor_y - track.y - handle_h / 2.0;
        (relative_y / available).clamp(0.0, 1.0)
    }
}

impl<Message> iced::advanced::widget::Meta for ScrollbarOverlay<'_, Message> {}

impl<Message: Clone> Widget<Message, Theme, iced::Renderer> for ScrollbarOverlay<'_, Message> {
    fn tag(&self) -> widget::tree::Tag {
        widget::tree::Tag::of::<ScrollbarState>()
    }

    fn state(&self) -> widget::tree::State {
        widget::tree::State::new(ScrollbarState::default())
    }

    fn size(&self) -> Size<Length> {
        Size {
            width: Length::Fill,
            height: Length::Fill,
        }
    }

    fn layout(
        &mut self,
        tree: &mut widget::Tree,
        _renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) {
        let size = limits.resolve(Length::Fill, Length::Fill, Size::ZERO);
        tree.size = size;
    }

    fn update(
        &mut self,
        tree: &mut widget::Tree,
        event: &Event,
        layout: Layout,
        cursor: mouse::Cursor,
        _renderer: &iced::Renderer,
        shell: &mut Shell<'_, Message>,
        _viewport: &Rectangle,
    ) {
        // Nothing to scroll → the track is purely decorative (only reachable in
        // "Always" mode on a non-overflowing list). Skip drag handling so it
        // isn't clickable. Transient mode always has overflow here.
        if !self.has_overflow {
            return;
        }

        let state = tree.state.downcast_mut::<ScrollbarState>();
        let bounds = layout.bounds();
        let track = self.track_bounds(bounds);

        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
            | Event::Touch(touch::Event::FingerPressed { .. }) => {
                // Only start drag if click is on the track area
                if let Some(cursor_position) = cursor.position_over(track) {
                    let new_fraction =
                        Self::y_to_fraction(cursor_position.y, track, self.viewport_ratio);
                    self.grab(state, new_fraction);
                    shell.publish((self.on_seek)(new_fraction));
                    shell.capture_event();
                    shell.request_redraw();
                }
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))
            | Event::Touch(touch::Event::FingerLifted { .. } | touch::Event::FingerLost { .. })
                if state.is_dragging =>
            {
                shell.publish((self.on_seek)(self.length_held(state, state.drag_fraction)));
                state.is_dragging = false;
            }
            // The transient handle times its fade at draw (`fade_opacity`),
            // so it asks for the next frame while it shows: the app's
            // display-rate loop is off while nothing else moves
            // (`Nokkvi::frames_wanted`).
            Event::Window(iced::window::Event::RedrawRequested(_))
                if !self.always && self.fade_opacity() > 0.0 =>
            {
                shell.request_redraw();
            }
            Event::Mouse(mouse::Event::CursorMoved { .. })
            | Event::Touch(touch::Event::FingerMoved { .. }) => {
                if state.is_dragging
                    && let Some(Point { y, .. }) = cursor.position()
                {
                    let new_fraction = Self::y_to_fraction(y, track, self.ratio(state));
                    state.drag_fraction = new_fraction;
                    shell.publish((self.on_seek)(self.length_held(state, new_fraction)));
                    shell.capture_event();
                    shell.request_redraw();
                }
            }
            _ => {}
        }
    }

    fn draw(
        &self,
        tree: &widget::Tree,
        renderer: &mut iced::Renderer,
        _theme: &Theme,
        _style: &renderer::Style,
        layout: Layout,
        cursor: mouse::Cursor,
        _viewport: &Rectangle,
    ) {
        use iced::advanced::Renderer;

        let state = tree.state.downcast_ref::<ScrollbarState>();
        let bounds = layout.bounds();
        let track = self.track_bounds(bounds);
        let is_hovered_track = cursor.is_over(track) || state.is_dragging;

        // Hover detection: cursor anywhere in the overlay bounds (= slot list area)
        let is_mouse_in_area = cursor.is_over(bounds);

        // Effective opacity. In "Always" mode the bar is permanent → full
        // opacity, no scroll-fade / hover gating. Otherwise it's the max of the
        // scroll-fade opacity and a hover-presence floor (transient style).
        let effective_opacity = if self.always {
            1.0
        } else {
            let hover_opacity = if is_hovered_track {
                0.6
            } else if is_mouse_in_area {
                0.3
            } else {
                0.0
            };
            self.fade_opacity().max(hover_opacity)
        };

        if effective_opacity <= 0.0 {
            return;
        }

        // "Always" mode draws a permanent track/rail behind the handle so the
        // reserved gutter reads as a real scrollbar column. Transient mode keeps
        // the modern handle-only look. `bg3` is a faintly-raised neutral that
        // stays subordinate to the accent handle.
        if self.always {
            renderer.fill_quad(
                renderer::Quad {
                    bounds: track,
                    border: iced::Border {
                        radius: theme::ui_radius_pill(),
                        width: 0.0,
                        color: Color::TRANSPARENT,
                    },
                    ..Default::default()
                },
                Color {
                    a: 0.5,
                    ..theme::bg3()
                },
            );
        }

        // No handle when the list fits the viewport. This is only reachable in
        // "Always" mode (transient mode early-returns upstream when it fits), so
        // the empty track stands in as a "nothing to scroll" affordance.
        if !self.has_overflow {
            return;
        }

        // Use drag fraction during drag for smooth visual feedback
        let fraction = if state.is_dragging {
            state.drag_fraction
        } else {
            self.fraction
        };

        let handle_h = Self::handle_height(track.height, self.ratio(state));
        let handle_y = Self::handle_y(track, handle_h, fraction);

        // --- Handle ---
        let handle_bounds = Rectangle {
            x: track.x + 2.0,
            y: handle_y,
            width: track.width - 4.0,
            height: handle_h,
        };

        // Always use accent-family colors so the handle stays visible over
        // selected (accent_bright) and now-playing (accent) slot backgrounds.
        // Hover/drag: deeper accent for extra contrast; idle: bright accent.
        let handle_base = if is_hovered_track {
            theme::accent()
        } else {
            theme::accent_bright()
        };

        let handle_color = Color {
            a: effective_opacity * if is_hovered_track { 0.9 } else { 0.7 },
            ..handle_base
        };

        // Rounded mode → fully-pill handle; flat mode → square.
        let handle_radius = theme::ui_radius_pill();

        // Use the darkest theme color for a crisp border that pops against any bg
        let border_color = Color {
            a: effective_opacity * 0.8,
            ..theme::bg0_hard()
        };

        renderer.fill_quad(
            renderer::Quad {
                bounds: handle_bounds,
                border: iced::Border {
                    radius: handle_radius,
                    width: 1.0,
                    color: border_color,
                },
                ..Default::default()
            },
            handle_color,
        );
    }

    fn mouse_interaction(
        &self,
        tree: &widget::Tree,
        layout: Layout,
        cursor: mouse::Cursor,
        _viewport: &Rectangle,
        _renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        // Decorative track (Always mode, nothing to scroll) → normal cursor.
        if !self.has_overflow {
            return mouse::Interaction::default();
        }

        let state = tree.state.downcast_ref::<ScrollbarState>();
        let track = self.track_bounds(layout.bounds());

        if state.is_dragging {
            mouse::Interaction::Grabbing
        } else if cursor.is_over(track) {
            mouse::Interaction::Grab
        } else {
            mouse::Interaction::default()
        }
    }
}

/// Wrap a slot list element with a scroll indicator, honoring the user's
/// [`ScrollbarVisibility`] setting.
///
/// Call this on the raw content and wrap the RESULT in the wheel `mouse_area`
/// (`wrap_with_scroll`), not the other way around — the `Always` gutter narrows
/// the content here, so the wheel handler must stay full-width on the outside
/// or it would lose wheel events over the reserved gutter.
///
/// - `OnHover`: a transient overlay handle on the right edge that
///   fades in on hover/scroll. The list keeps its full width (Stack, no shift),
///   and nothing is drawn when the list fits the viewport.
/// - `Always` (default): a permanent track + handle. A gutter the width of the track is
///   reserved on the right (content narrows) so the bar never floats over rows;
///   the track stays drawn even when the list fits (the handle is omitted then).
/// - `Hidden`: returns `inner` untouched — no bar, no gutter. Mouse-wheel
///   scrolling still works via the surrounding wheel handler.
///
/// The handle height is proportional to the visible viewport
/// (`slot_count / total_items`), and styling uses the app's theme colors.
///
/// # Arguments
/// * `inner` – The slot list Element to wrap
/// * `sl` – SlotListView state for computing position and opacity
/// * `total_items` – Total number of items in the filtered list
/// * `row_height` – Current row height for scaling the track width
/// * `on_seek` – Callback mapping a fractional position (0.0 = top, 1.0 = bottom) to a Message
pub(crate) fn wrap_with_scroll_indicator<'a, Message: Clone + 'a>(
    inner: Element<'a, Message>,
    sl: &SlotListView,
    total_items: usize,
    row_height: f32,
    on_seek: impl Fn(f32) -> Message + 'a,
) -> Element<'a, Message> {
    let mode = theme::scrollbar_visibility();

    // Hidden: never draw a bar and reserve no gutter (full width retained).
    if matches!(mode, ScrollbarVisibility::Hidden) {
        return inner;
    }

    // A truly empty list has nothing to show or reserve a column for, in any
    // mode — fall back to plain content (full width, no track).
    if total_items == 0 {
        return inner;
    }

    let always = matches!(mode, ScrollbarVisibility::Always);
    // `total_items > 0` is guaranteed by the early-return above, so a bare
    // `>` against the unsigned `slot_count` is sufficient.
    let list = sl.list().map(|list| list.viewport());
    let has_overflow = match list {
        Some(list) => list.max_scroll() > 0.0,
        None => total_items > sl.slot_count,
    };

    // Transient mode draws nothing when the list fits the viewport. Always mode
    // keeps the reserved gutter + track even when it fits, so the column doesn't
    // appear/disappear as the list crosses the overflow threshold.
    if !always && !has_overflow {
        return inner;
    }

    let current_fraction = if let Some(list) = list {
        list.fraction()
    } else if has_overflow && total_items > 1 {
        sl.viewport_offset as f32 / (total_items - 1) as f32
    } else {
        0.0
    };

    // Visible/total ratio drives the handle height; 1.0 when the list fits so
    // the handle math stays well-defined (the handle isn't drawn in that case).
    let viewport_ratio = if let Some(list) = list {
        list.visible_ratio()
    } else if has_overflow {
        sl.slot_count as f32 / total_items as f32
    } else {
        1.0
    };

    // Scale scrollbar dimensions relative to row height
    let scale = (row_height / REFERENCE_ROW_HEIGHT).clamp(0.5, 2.0);
    let track_width = (BASE_TRACK_WIDTH * scale).round().max(6.0);

    let scrollbar: Element<'a, Message> = ScrollbarOverlay::new(
        current_fraction,
        viewport_ratio,
        sl.last_scrolled,
        track_width,
        always,
        has_overflow,
        on_seek,
    )
    .loading(list.is_some_and(|list| list.layout().missing() > 0))
    .boxed();

    let overlay = container(scrollbar)
        .width(Length::Fill)
        .height(Length::Fill)
        .align_x(Alignment::End);

    if always {
        // Reserve a gutter so the permanent track never floats over content.
        // The track sits at `[W - track_width - RIGHT_PADDING, W - RIGHT_PADDING]`;
        // pad the content's right edge to the track's left edge (+2px breathing
        // room) so rows end just before the bar.
        let gutter = track_width + RIGHT_PADDING + 2.0;
        let reserved = container(inner).padding(Padding {
            top: 0.0,
            right: gutter,
            bottom: 0.0,
            left: 0.0,
        });
        stack![reserved, overlay]
            .width(Length::Fill)
            .height(Length::Fill)
            .boxed()
    } else {
        // Transient: float over content (no reserved width).
        stack![inner, overlay]
            .width(Length::Fill)
            .height(Length::Fill)
            .boxed()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bar<'a>(ratio: f32, is_loading: bool) -> ScrollbarOverlay<'a, f32> {
        ScrollbarOverlay::new(0.5, ratio, None, 8.0, true, true, |to| to).loading(is_loading)
    }

    fn grabbed(bar: &ScrollbarOverlay<'_, f32>) -> ScrollbarState {
        let mut state = ScrollbarState::default();
        bar.grab(&mut state, 0.5);
        state
    }

    /// Rows that land under a held handle change how long a list is. The
    /// handle keeps its height, and the same spot stays as far down the list.
    #[test]
    fn a_held_list_keeps_the_length_it_was_grabbed_with() {
        // Grabbed at 100 windows long, 200 now: half way down was row 49.5
        // windows down, and is still. The last rows may be here by then.
        let state = grabbed(&bar(0.01, true));
        for is_loading in [true, false] {
            let now = bar(1.0 / 200.0, is_loading);
            assert_eq!(now.ratio(&state), 0.01);
            assert!((now.length_held(&state, 0.5) * 199.0 - 49.5).abs() < 0.01);
        }
        // It got shorter: no further than its end.
        let short = bar(0.1, true);
        assert_eq!(short.length_held(&state, 1.0), 1.0);
        // Nothing landed: a drag is what it was.
        assert!((bar(0.01, true).length_held(&state, 0.3) - 0.3).abs() < 1e-6);
        let free = ScrollbarState::default();
        assert_eq!(bar(0.005, true).ratio(&free), 0.005);
    }

    #[tokio::test]
    async fn a_press_further_down_the_bar_goes_further_down_the_list() {
        let renderer = crate::test_helpers::software_renderer().await;
        let bar = bar(0.1, false);
        let sought = crate::test_helpers::Hand::new(&renderer, bar, (8.0, 300.0)).down(None);
        assert!(
            sought.first() < sought.last() && sought.is_sorted(),
            "how far down the list each press goes, from the top: {sought:?}"
        );
    }

    /// Slots, and a list with all its rows: the Queue, which grows and shrinks
    /// under a held handle too, is dragged by the length it has.
    #[test]
    fn a_list_with_nothing_to_come_seeks_by_its_length_as_ever() {
        let state = grabbed(&bar(0.01, false));
        let now = bar(0.05, false);
        assert_eq!(now.ratio(&state), 0.05);
        assert_eq!(now.length_held(&state, 0.3), 0.3);
    }
}
