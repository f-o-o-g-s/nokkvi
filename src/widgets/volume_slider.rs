//! Unified Volume Slider Widget with flat styling and drag-to-adjust
//!
//! A single parameterized widget for both main volume and SFX volume controls.
//! Flat-design rendering:
//! - Vertical: single 8×44 bar with 1 px `theme::border()` outline,
//!   `theme::bg0()` track, accent-bright fill from the bottom up to the
//!   current volume level. Each volume slider is one bar — main + sfx in
//!   the player bar render side-by-side as two bars total.
//! - Horizontal: 6 px thin track with a 14 px handle (matches progress bar).
//! - Variant determines accent color (Music = bright accent, SFX = base accent).

use iced::{
    Color, Event, Length, Rectangle, Size, Theme,
    advanced::{
        Shell,
        layout::{self, Layout},
        renderer,
        widget::{self, Widget},
    },
    mouse, touch,
};

use crate::widgets::slider_drag::{self, Axis, SliderDragState};

/// Volume change per wheel line (a mouse wheel notch): 1 %.
const WHEEL_STEP_LINES: f32 = 0.01;
/// Volume change per wheel pixel (a touchpad's smooth scroll): finer.
const WHEEL_STEP_PIXELS: f32 = 0.001;

/// The volume change one wheel event asks for: the one conversion for the
/// slider, the player bar's body and the Now Playing card, so the wheel
/// moves the volume by the same step wherever it lands.
pub(crate) fn wheel_step(delta: mouse::ScrollDelta) -> f32 {
    match delta {
        mouse::ScrollDelta::Lines { y, .. } => y * WHEEL_STEP_LINES,
        mouse::ScrollDelta::Pixels { y, .. } => y * WHEEL_STEP_PIXELS,
    }
}

// ───────────────────────── dimensions ─────────────────────────
// Vertical: single 8 px bar, 44 px tall (matches mode-button height). The
// player bar renders music + sfx volume as two side-by-side sliders, each
// using one bar — two bars total at the right edge.
pub(crate) const BAR_WIDTH: f32 = 8.0;
const VERTICAL_WIDTH: f32 = BAR_WIDTH;
const VERTICAL_HEIGHT: f32 = 44.0;

// Horizontal: 6 px thin track, 55 px long (1.25× vertical for drag range),
// 14 px handle (matches progress bar).
pub(crate) const HORIZONTAL_LENGTH: f32 = 55.0;
const HORIZONTAL_TRACK_THICKNESS: f32 = 6.0;
const HORIZONTAL_HANDLE_SIZE: f32 = 14.0;
/// The height a horizontal slider is laid out in; its handle reaches past it.
pub(crate) const HORIZONTAL_THICKNESS: f32 = VERTICAL_WIDTH;

/// Minimum volume change to trigger an update during dragging.
/// This prevents flooding the audio system with redundant volume commands.
const VOLUME_THROTTLE_THRESHOLD: f32 = 0.02; // 2% change required

/// Visual theme variant for the volume slider
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum SliderVariant {
    /// Bright accent for main music volume
    #[default]
    Music,
    /// Darker accent for sound effects volume
    Sfx,
}

impl SliderVariant {
    /// Get the accent color for this variant
    fn accent_color(&self) -> Color {
        match self {
            SliderVariant::Music => crate::theme::accent_fill(),
            SliderVariant::Sfx => crate::theme::accent_fill_calm(),
        }
    }
}

/// State for volume slider interaction
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct State {
    drag: SliderDragState,
}

/// Custom volume slider with flat styling (vertical stereo bars or horizontal track)
pub(crate) struct VolumeSlider<'a, Message> {
    volume: f32, // 0.0-1.0
    on_change: Box<dyn Fn(f32) -> Message + 'a>,
    on_release: Option<Box<dyn Fn(f32) -> Message + 'a>>,
    on_scroll: Option<Box<dyn Fn(f32) -> Message + 'a>>,
    width: f32,
    height: f32,
    variant: SliderVariant,
    horizontal: bool,
    /// The unfilled track's colour; `None` is `theme::bg0()`.
    track: Option<Color>,
    /// The filled part's colour and the handle's; `None` is the variant's.
    fill: Option<Color>,
}

impl<'a, Message> VolumeSlider<'a, Message> {
    pub(crate) fn new<F>(volume: f32, on_change: F) -> Self
    where
        F: 'a + Fn(f32) -> Message,
    {
        Self {
            volume: volume.clamp(0.0, 1.0),
            on_change: Box::new(on_change),
            on_release: None,
            on_scroll: None,
            width: VERTICAL_WIDTH,
            height: VERTICAL_HEIGHT,
            variant: SliderVariant::default(),
            horizontal: false,
            track: None,
            fill: None,
        }
    }

    /// Set the visual theme variant (Music or SFX)
    pub(crate) fn variant(mut self, variant: SliderVariant) -> Self {
        self.variant = variant;
        self
    }

    /// Set the drag-release callback. The release message is emitted with the
    /// final drag value when the user lifts the mouse button (or finger) after
    /// a drag, in addition to the regular `on_change` stream. Use this when
    /// the consumer needs to distinguish "still dragging" from "drag finished"
    /// — e.g. to force-persist the final value past a throttle on `on_change`.
    pub(crate) fn on_release<F>(mut self, on_release: F) -> Self
    where
        F: 'a + Fn(f32) -> Message,
    {
        self.on_release = Some(Box::new(on_release));
        self
    }

    /// Set the wheel-scroll callback. The argument passed to the callback is
    /// the **delta** (not the new absolute volume), so the consumer can add it
    /// to fresh app state at message-handling time. This avoids the staleness
    /// trap where computing `self.volume + delta` in the widget uses a snapshot
    /// from the most recent render — two wheel events arriving between renders
    /// otherwise see the same base and silently overwrite each other.
    ///
    /// When unset, wheel events fall back to the absolute computation via
    /// `on_release` (or `on_change` if `on_release` is also unset).
    pub(crate) fn on_scroll<F>(mut self, on_scroll: F) -> Self
    where
        F: 'a + Fn(f32) -> Message,
    {
        self.on_scroll = Some(Box::new(on_scroll));
        self
    }

    /// Set horizontal orientation (swaps width/height, uses longer track)
    pub(crate) fn horizontal(mut self, horizontal: bool) -> Self {
        if horizontal {
            self.horizontal = true;
            self.width = HORIZONTAL_LENGTH;
            self.height = HORIZONTAL_THICKNESS;
        }
        self
    }

    /// Override the length along the drag axis (width when horizontal,
    /// height when vertical): the Now Playing card's longer slider.
    pub(crate) fn length(mut self, length: f32) -> Self {
        if self.horizontal {
            self.width = length;
        } else {
            self.height = length;
        }
        self
    }

    /// The unfilled track's colour, for a slider over a ground that is not
    /// the theme's chrome (the Now Playing card over a cover), where
    /// `theme::bg0()` all but vanishes.
    pub(crate) fn track_color(mut self, color: Color) -> Self {
        self.track = Some(color);
        self
    }

    /// The filled part's colour and the handle's, for a slider over a ground
    /// the accent is lost on; `None` is the variant's own.
    pub(crate) fn fill_color(mut self, color: Option<Color>) -> Self {
        self.fill = color;
        self
    }

    /// Override the cross-axis thickness (height when horizontal, width when vertical).
    /// Used to size stacked horizontal sliders so their combined height matches button height.
    pub(crate) fn thickness(mut self, size: f32) -> Self {
        if self.horizontal {
            self.height = size;
        } else {
            self.width = size;
        }
        self
    }

    /// Calculate volume from cursor position.
    /// Vertical: top = 1.0, bottom = 0.0
    /// Horizontal: left = 0.0, right = 1.0
    fn locate(&self, cursor_pos: f32, bounds: Rectangle) -> f32 {
        if self.horizontal {
            slider_drag::project_fraction(
                cursor_pos,
                bounds,
                HORIZONTAL_HANDLE_SIZE,
                Axis::Horizontal,
            )
            .unwrap_or(self.volume)
        } else {
            // Vertical: full bar height maps 0..1 (no handle inset — the fill
            // is a level meter, not a draggable handle). Invert: top=0
            // becomes volume=1.0, bottom=height becomes volume=0.0.
            slider_drag::project_fraction(cursor_pos, bounds, 0.0, Axis::Vertical)
                .map_or(self.volume, |fraction| 1.0 - fraction)
        }
    }
}

impl<Message> iced::advanced::widget::Meta for VolumeSlider<'_, Message> {}

impl<Message: Clone> Widget<Message, Theme, iced::Renderer> for VolumeSlider<'_, Message> {
    fn tag(&self) -> widget::tree::Tag {
        widget::tree::Tag::of::<State>()
    }

    fn state(&self) -> widget::tree::State {
        widget::tree::State::new(State::default())
    }

    fn size(&self) -> Size<Length> {
        Size {
            width: Length::Fixed(self.width),
            height: Length::Fixed(self.height),
        }
    }

    fn layout(
        &mut self,
        tree: &mut widget::Tree,
        _renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) {
        tree.size = layout::atomic(limits, self.width, self.height);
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
        let state = tree.state.downcast_mut::<State>();
        let bounds = layout.bounds();

        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
            | Event::Touch(touch::Event::FingerPressed { .. }) => {
                if let Some(cursor_position) = cursor.position_over(bounds) {
                    let coord = if self.horizontal {
                        cursor_position.x
                    } else {
                        cursor_position.y
                    };
                    let new_volume = self.locate(coord, bounds);
                    // Publish immediately on click for real-time feedback
                    shell.publish((self.on_change)(state.drag.press(new_volume)));
                    shell.capture_event();
                    shell.request_redraw();
                }
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))
            | Event::Touch(touch::Event::FingerLifted { .. } | touch::Event::FingerLost { .. })
                if state.drag.is_dragging() =>
            {
                // Publish final value (if it drifted from the last 2%-threshold
                // value) so consumers without an on_release callback still see
                // the trailing edge. NO capture/redraw on release — only the
                // settings slider does that.
                if let Some(trailing) = state.drag.release(0.001) {
                    shell.publish((self.on_change)(trailing));
                }
                // Emit the dedicated release signal — consumers use this to
                // bypass any throttle on `on_change` and guarantee the final
                // value reaches disk.
                if let Some(ref on_release) = self.on_release {
                    shell.publish(on_release(state.drag.current()));
                }
            }
            Event::Mouse(mouse::Event::CursorMoved { .. })
            | Event::Touch(touch::Event::FingerMoved { .. }) => {
                if state.drag.is_dragging()
                    && let Some(pos) = cursor.position()
                {
                    let coord = if self.horizontal { pos.x } else { pos.y };
                    let new_volume = self.locate(coord, bounds);

                    // THROTTLE: Only publish to audio system if change is significant (>= 2%)
                    // This prevents flooding the audio pipeline during fast dragging
                    // (the visual drag position still updates on every move).
                    if let Some(value) = state.drag.drag(new_volume, VOLUME_THROTTLE_THRESHOLD) {
                        shell.publish((self.on_change)(value));
                    }

                    shell.capture_event();
                    shell.request_redraw();
                }
            }
            Event::Mouse(mouse::Event::WheelScrolled { delta }) if cursor.is_over(bounds) => {
                // Wheel scroll publishes a delta to `on_scroll` only. The
                // delta-based callback lets the parent add to fresh app
                // state at handler time — computing `self.volume + delta`
                // inside the widget would use the constructor-captured
                // value, and two rapid wheel events between renders would
                // both see the same stale base (silently overwriting an
                // adjacent notch). Callers that want wheel support MUST
                // wire `on_scroll`; without it, wheel events are dropped
                // (no `on_change` / `on_release` fallback that could
                // reintroduce the stale-base bug).
                if let Some(ref on_scroll) = self.on_scroll {
                    shell.publish(on_scroll(wheel_step(*delta)));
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
        _cursor: mouse::Cursor,
        _viewport: &Rectangle,
    ) {
        let state = tree.state.downcast_ref::<State>();
        let bounds = layout.bounds();

        // Calculate level - use the drag position when dragging for smooth
        // visual feedback
        let volume = state.drag.display_value(self.volume);

        let accent = self.fill.unwrap_or_else(|| self.variant.accent_color());
        let border = crate::theme::border();
        let track_bg = self.track.unwrap_or_else(crate::theme::bg0);

        if self.horizontal {
            Self::draw_horizontal(renderer, bounds, volume, accent, border, track_bg);
        } else {
            Self::draw_vertical_bar(renderer, bounds, volume, accent, border, track_bg);
        }
    }

    fn mouse_interaction(
        &self,
        tree: &widget::Tree,
        layout: Layout,
        cursor: mouse::Cursor,
        _viewport: &Rectangle,
        _renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        let state = tree.state.downcast_ref::<State>();
        slider_drag::grab_interaction(state.drag.is_dragging(), cursor.is_over(layout.bounds()))
    }
}

// =============================================================================
// Draw helpers (flat redesign)
// =============================================================================

impl<Message> VolumeSlider<'_, Message> {
    /// Vertical mono meter: a single bar with a 1 px border on the bg0
    /// track and an accent fill rising from the bottom to the current
    /// volume level. In rounded mode the bar becomes a pill. Player bar
    /// places music + sfx sliders side-by-side, giving two bars at the
    /// right edge — one per volume control, no L/R duplication.
    fn draw_vertical_bar(
        renderer: &mut iced::Renderer,
        bounds: Rectangle,
        volume: f32,
        accent: Color,
        border: Color,
        track_bg: Color,
    ) {
        use iced::advanced::Renderer;

        // `ui_radius_pill()` already returns `0.0.into()` in flat mode;
        // the helper handles the mode-switch internally.
        let radius = crate::theme::ui_radius_pill_player();

        // Center the single bar inside the widget bounds so external
        // `thickness()` overrides don't shift it off-center.
        let bar_x = bounds.x + (bounds.width - BAR_WIDTH) / 2.0;
        let bar_bounds = Rectangle {
            x: bar_x,
            y: bounds.y,
            width: BAR_WIDTH,
            height: bounds.height,
        };

        // Track (outlined, bg0 fill).
        renderer.fill_quad(
            renderer::Quad {
                bounds: bar_bounds,
                border: iced::Border {
                    color: border,
                    width: 1.0,
                    radius,
                },
                ..Default::default()
            },
            track_bg,
        );

        // Fill from bottom up to the current level. Inset by 1 px on each
        // side so the fill sits inside the border.
        let inner_height = (bounds.height - 2.0).max(0.0);
        let fill_height = (inner_height * volume).clamp(0.0, inner_height);
        if fill_height > 0.0 {
            let fill_y = bar_bounds.y + 1.0 + (inner_height - fill_height);
            renderer.fill_quad(
                renderer::Quad {
                    bounds: Rectangle {
                        x: bar_bounds.x + 1.0,
                        y: fill_y,
                        width: BAR_WIDTH - 2.0,
                        height: fill_height,
                    },
                    border: iced::Border {
                        radius,
                        ..Default::default()
                    },
                    ..Default::default()
                },
                accent,
            );
        }
    }

    /// Horizontal track + handle, matching the progress bar's flat style.
    fn draw_horizontal(
        renderer: &mut iced::Renderer,
        bounds: Rectangle,
        volume: f32,
        accent: Color,
        border: Color,
        track_bg: Color,
    ) {
        use iced::advanced::Renderer;

        // `ui_radius_pill()` already returns `0.0.into()` in flat mode;
        // the helper handles the mode-switch internally.
        let radius = crate::theme::ui_radius_pill_player();

        // Track centered vertically within widget bounds.
        let track_y = bounds.y + (bounds.height - HORIZONTAL_TRACK_THICKNESS) / 2.0;
        renderer.fill_quad(
            renderer::Quad {
                bounds: Rectangle {
                    x: bounds.x,
                    y: track_y,
                    width: bounds.width,
                    height: HORIZONTAL_TRACK_THICKNESS,
                },
                border: iced::Border {
                    radius,
                    ..Default::default()
                },
                ..Default::default()
            },
            track_bg,
        );

        // Handle (square in flat / pill in rounded).
        let effective = bounds.width - HORIZONTAL_HANDLE_SIZE;
        let handle_x = bounds.x + volume * effective.max(0.0);
        let handle_y = bounds.y + (bounds.height - HORIZONTAL_HANDLE_SIZE) / 2.0;
        let handle_bounds = Rectangle {
            x: handle_x,
            y: handle_y,
            width: HORIZONTAL_HANDLE_SIZE,
            height: HORIZONTAL_HANDLE_SIZE,
        };

        // Fill from left edge up to the handle's center.
        let fill_width =
            (handle_x - bounds.x + HORIZONTAL_HANDLE_SIZE / 2.0).clamp(0.0, bounds.width);
        if fill_width > 0.0 {
            renderer.fill_quad(
                renderer::Quad {
                    bounds: Rectangle {
                        x: bounds.x,
                        y: track_y,
                        width: fill_width,
                        height: HORIZONTAL_TRACK_THICKNESS,
                    },
                    border: iced::Border {
                        radius,
                        ..Default::default()
                    },
                    ..Default::default()
                },
                accent,
            );
        }

        renderer.fill_quad(
            renderer::Quad {
                bounds: handle_bounds,
                border: iced::Border {
                    color: border,
                    width: 1.0,
                    radius,
                },
                ..Default::default()
            },
            accent,
        );
    }
}

/// Helper function to create a volume slider (Music variant by default)
pub(crate) fn volume_slider<'a, Message: Clone + 'a>(
    volume: f32,
    on_change: impl Fn(f32) -> Message + 'a,
) -> VolumeSlider<'a, Message> {
    VolumeSlider::new(volume, on_change)
}

#[cfg(test)]
mod tests {
    use super::{mouse, wheel_step};

    /// A wheel notch is 1 % and a touchpad pixel a tenth of that, wherever
    /// the wheel lands (the slider, the bar's body, the card). The card's
    /// own tests read their step from this function, so this pins the step.
    #[test]
    fn a_notch_is_one_percent_and_a_pixel_a_tenth_of_that() {
        let step = |delta| wheel_step(delta);
        assert!((step(mouse::ScrollDelta::Lines { x: 0.0, y: 1.0 }) - 0.01).abs() < 1e-6);
        assert!((step(mouse::ScrollDelta::Lines { x: 0.0, y: -2.0 }) + 0.02).abs() < 1e-6);
        assert!((step(mouse::ScrollDelta::Pixels { x: 0.0, y: 1.0 }) - 0.001).abs() < 1e-6);
    }

    #[tokio::test]
    async fn a_vertical_bar_is_loudest_at_its_top() {
        let renderer = crate::test_helpers::software_renderer().await;
        let bar = super::volume_slider(0.5, |volume| volume);
        let volumes = crate::test_helpers::Hand::new(&renderer, bar, (8.0, 44.0)).down(None);
        assert!(
            volumes.len() > 3 && volumes.is_sorted_by(|a, b| a > b),
            "from the top down: {volumes:?}"
        );
    }
}
