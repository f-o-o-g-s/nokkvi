//! Audio Visualizer Component
//!
//! Modular audio visualizer supporting multiple visualization modes.

mod flash;
mod horizon;
pub(crate) mod milkdrop;
mod onset;
mod particles;
mod pipeline;
mod reflection;
use iced::Widget as _;
pub(crate) use reflection::WATER_LINE;
pub(crate) mod shader;
pub(crate) mod state;
mod tunnel;

use iced::{Color, Element, Length};
use nokkvi_data::types::visualizer_config::BarsGradientMode;
pub(crate) use shader::{ShaderParams, ShaderVisualizer};
pub(crate) use state::{SharedVisualizerConfig, VisualizerState};

/// Visualization mode
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VisualizationMode {
    Bars,
    Lines,
    /// Circular oscilloscope: the time-domain waveform mapped around a ring,
    /// drawn over the now-playing cover art.
    Scope,
    /// Plays MilkDrop presets, filling the panel and replacing the cover.
    Milkdrop,
}

impl VisualizationMode {
    /// The widget mode a visualizer setting draws; `None` for Off.
    pub(crate) fn from_setting(
        mode: nokkvi_data::types::player_settings::VisualizationMode,
    ) -> Option<Self> {
        use nokkvi_data::types::player_settings::VisualizationMode as Mode;
        match mode {
            Mode::Off => None,
            Mode::Bars => Some(Self::Bars),
            Mode::Lines => Some(Self::Lines),
            Mode::Scope => Some(Self::Scope),
            Mode::Milkdrop => Some(Self::Milkdrop),
        }
    }

    /// Fills the whole over-cover panel (Scope's ring, MilkDrop's frame) rather
    /// than a bottom-anchored band of `height_percent`.
    pub(crate) fn fills_panel(self) -> bool {
        match self {
            Self::Scope | Self::Milkdrop => true,
            Self::Bars | Self::Lines => false,
        }
    }

    /// Draws an SDF stroke through a fixed point count (Lines' wave, Scope's
    /// ring). The shader smooths it, so the FFT output skips the CPU smoothing
    /// filters and the Bars flash field, and its glow comes from the bloom pass.
    pub(crate) fn is_stroke(self) -> bool {
        match self {
            Self::Lines | Self::Scope => true,
            Self::Bars | Self::Milkdrop => false,
        }
    }

    /// Plots the raw time-domain waveform rather than the FFT bars: the worker
    /// snapshots each PCM chunk, and `prepare` uploads it into the buffer the
    /// shaders read as `bar_data`.
    pub(crate) fn uses_waveform(self) -> bool {
        match self {
            Self::Scope => true,
            Self::Bars | Self::Lines | Self::Milkdrop => false,
        }
    }
}

/// Every shade the bars, the line and the peak caps are drawn in: the theme's
/// `colors`, and what bars.wgsl makes of them (a gradient that brightens, the
/// faces of a 3D bar). For whoever has to know what text over them reads on.
pub(crate) fn drawn_shades(
    mode: VisualizationMode,
    cfg: &crate::visualizer_config::VisualizerConfig,
    colors: &crate::visualizer_config::ThemeBarColors,
) -> Vec<Color> {
    let bars = mode == VisualizationMode::Bars;
    let of_all = |shades: Vec<Color>, change: fn(f32) -> f32| {
        shades.into_iter().map(move |c| Color {
            r: change(c.r).min(1.0),
            g: change(c.g).min(1.0),
            b: change(c.b).min(1.0),
            ..c
        })
    };
    let mut shades = colors.get_bar_gradient_colors();
    let gradient = shades.clone();
    match cfg.bars.gradient_mode {
        BarsGradientMode::Swell if bars => {
            shades.extend(of_all(gradient.clone(), |c| {
                c * (1.0 + BARS_SWELL_BRIGHTNESS)
            }));
            shades.extend(of_all(gradient, |c| c * (1.0 - BARS_SWELL_BRIGHTNESS)));
        }
        BarsGradientMode::Pulse if bars => {
            shades.extend(of_all(gradient, |c| c * (1.0 + BARS_PULSE_BRIGHTNESS)));
        }
        BarsGradientMode::Static
        | BarsGradientMode::Wave
        | BarsGradientMode::Drift
        | BarsGradientMode::Swell
        | BarsGradientMode::Pulse
        | BarsGradientMode::Ripple => {}
    }
    shades.extend(colors.get_peak_gradient_colors());
    if bars && cfg.bars.bar_depth_3d > 0.0 {
        let faces = shades.clone();
        shades.extend(of_all(faces.clone(), |c| {
            c + (FACE_BRIGHTNESS_TOP - 1.0) * BRIGHTNESS_LIGHTEN_FACTOR
        }));
        shades.extend(of_all(faces, |c| c * FACE_BRIGHTNESS_SIDE));
    }
    shades
}

/// bars.wgsl's constants of the same names, for [`drawn_shades`].
const BARS_SWELL_BRIGHTNESS: f32 = 0.12;
const BARS_PULSE_BRIGHTNESS: f32 = 0.25;
const FACE_BRIGHTNESS_TOP: f32 = 1.4;
const FACE_BRIGHTNESS_SIDE: f32 = 0.45;
const BRIGHTNESS_LIGHTEN_FACTOR: f32 = 0.5;

/// Which render slot the active visualizer occupies: the bottom band (above the
/// player bar, visible on every view), the over-cover overlay (the panel cover
/// in the Queue, Radios, Theater Mode and the cover panes) or the Now Playing
/// card. They are mutually exclusive: at most one field is `Some`, and all are
/// `None` when the visualizer is `Off`. Each field carries the widget mode to
/// draw in that slot.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct VisualizerSlots {
    /// Mode to draw in the bottom band, if any.
    pub bottom_band: Option<VisualizationMode>,
    /// Mode to draw over the now-playing cover art, if any.
    pub over_art: Option<VisualizationMode>,
    /// Mode to draw inside the Now Playing card, if any. Only the app knows
    /// whether a card is on screen (`Nokkvi::visualizer_slots`).
    pub card: Option<VisualizationMode>,
}

/// Resolve the active engine visualization mode plus the per-mode placement
/// settings into the three mutually exclusive render slots.
///
/// Each mode follows its own Placement. `Scope` and `MilkDrop` fill a whole
/// picture, so theirs has no bottom band. `Off` draws nothing. This is the
/// single source of truth for the render fork in `app_view`, so the render
/// sites can never disagree (drawing the same mode twice, or nowhere).
pub(crate) fn resolve_placement(
    mode: nokkvi_data::types::player_settings::VisualizationMode,
    cfg: &crate::visualizer_config::VisualizerConfig,
) -> VisualizerSlots {
    use nokkvi_data::types::player_settings::VisualizationMode as Mode;

    use crate::visualizer_config::VisualizerPlacement;

    let (widget_mode, placement) = match mode {
        Mode::Off => return VisualizerSlots::default(),
        Mode::Bars => (VisualizationMode::Bars, cfg.bars.placement),
        Mode::Lines => (VisualizationMode::Lines, cfg.lines.placement),
        Mode::Scope => (VisualizationMode::Scope, cfg.scope.placement.into()),
        Mode::Milkdrop => (VisualizationMode::Milkdrop, cfg.milkdrop.placement.into()),
    };
    let mut slots = VisualizerSlots::default();
    match placement {
        VisualizerPlacement::BottomBand => slots.bottom_band = Some(widget_mode),
        VisualizerPlacement::OverCover => slots.over_art = Some(widget_mode),
        VisualizerPlacement::NowPlayingCard => slots.card = Some(widget_mode),
    }
    slots
}

#[cfg(test)]
mod placement_tests {
    use nokkvi_data::types::player_settings::VisualizationMode as Mode;

    use super::{VisualizationMode as WidgetMode, VisualizerSlots};
    use crate::visualizer_config::{
        PictureVisualizerPlacement, VisualizerConfig,
        VisualizerPlacement::{self, BottomBand, NowPlayingCard, OverCover},
    };

    /// The slots with Bars and Lines placed so, Scope and MilkDrop as shipped.
    fn resolve_placement(
        mode: Mode,
        bars: VisualizerPlacement,
        lines: VisualizerPlacement,
    ) -> VisualizerSlots {
        let mut cfg = VisualizerConfig::default();
        cfg.bars.placement = bars;
        cfg.lines.placement = lines;
        super::resolve_placement(mode, &cfg)
    }

    /// Scope and MilkDrop go into the card each on its own placement.
    #[test]
    fn scope_and_milkdrop_follow_their_own_placement() {
        let mut cfg = VisualizerConfig::default();
        cfg.scope.placement = PictureVisualizerPlacement::NowPlayingCard;
        let scope = super::resolve_placement(Mode::Scope, &cfg);
        assert_eq!(
            (scope.card, scope.over_art),
            (Some(WidgetMode::Scope), None)
        );
        let milkdrop = super::resolve_placement(Mode::Milkdrop, &cfg);
        assert_eq!(milkdrop.over_art, Some(WidgetMode::Milkdrop));
        cfg.milkdrop.placement = PictureVisualizerPlacement::NowPlayingCard;
        let milkdrop = super::resolve_placement(Mode::Milkdrop, &cfg);
        assert_eq!(
            (milkdrop.card, milkdrop.over_art),
            (Some(WidgetMode::Milkdrop), None)
        );
    }

    /// Exactly one slot is ever `Some` (both `None` only for `Off`). This pins
    /// the invariant that the active visualizer renders in one place, never two
    /// and never none-when-on.
    #[test]
    fn at_most_one_slot_is_filled() {
        let placements = [BottomBand, OverCover];
        for mode in [
            Mode::Off,
            Mode::Bars,
            Mode::Lines,
            Mode::Scope,
            Mode::Milkdrop,
        ] {
            for bars in placements {
                for lines in placements {
                    let slots = resolve_placement(mode, bars, lines);
                    let filled = slots.bottom_band.is_some() as u8
                        + slots.over_art.is_some() as u8
                        + slots.card.is_some() as u8;
                    let expected = if mode == Mode::Off { 0 } else { 1 };
                    assert_eq!(
                        filled, expected,
                        "mode={mode:?} bars={bars:?} lines={lines:?} filled {filled} slots, expected {expected}",
                    );
                }
            }
        }
    }

    #[test]
    fn off_draws_nothing() {
        let slots = resolve_placement(Mode::Off, OverCover, OverCover);
        assert_eq!(slots.bottom_band, None);
        assert_eq!(slots.over_art, None);
    }

    #[test]
    fn scope_ignores_the_bars_and_lines_placements() {
        for bars in VisualizerPlacement::ALL.iter().copied() {
            for lines in VisualizerPlacement::ALL.iter().copied() {
                let slots = resolve_placement(Mode::Scope, bars, lines);
                assert_eq!(slots.over_art, Some(WidgetMode::Scope));
                assert_eq!(slots.bottom_band, None);
            }
        }
    }

    #[test]
    fn placement_puts_milkdrop_over_art() {
        for bars in VisualizerPlacement::ALL.iter().copied() {
            for lines in VisualizerPlacement::ALL.iter().copied() {
                let slots = resolve_placement(Mode::Milkdrop, bars, lines);
                assert_eq!(slots.over_art, Some(WidgetMode::Milkdrop));
                assert_eq!(slots.bottom_band, None);
            }
        }
        assert!(WidgetMode::Milkdrop.fills_panel());
        assert!(WidgetMode::Scope.fills_panel());
        assert!(!WidgetMode::Bars.fills_panel());
    }

    #[test]
    fn bars_and_lines_follow_their_own_placement() {
        // Bars in the band, Lines over the cover — independent per-mode routing.
        let slots = resolve_placement(Mode::Bars, BottomBand, OverCover);
        assert_eq!(slots.bottom_band, Some(WidgetMode::Bars));
        assert_eq!(slots.over_art, None);

        let slots = resolve_placement(Mode::Lines, BottomBand, OverCover);
        assert_eq!(slots.bottom_band, None);
        assert_eq!(slots.over_art, Some(WidgetMode::Lines));

        // And the reverse split.
        let slots = resolve_placement(Mode::Bars, OverCover, BottomBand);
        assert_eq!(slots.over_art, Some(WidgetMode::Bars));
        assert_eq!(slots.bottom_band, None);

        let slots = resolve_placement(Mode::Lines, OverCover, BottomBand);
        assert_eq!(slots.bottom_band, Some(WidgetMode::Lines));
        assert_eq!(slots.over_art, None);

        // Into the card, each on its own again.
        let slots = resolve_placement(Mode::Bars, NowPlayingCard, OverCover);
        assert_eq!(slots.card, Some(WidgetMode::Bars));
        let slots = resolve_placement(Mode::Lines, NowPlayingCard, OverCover);
        assert_eq!(
            (slots.card, slots.over_art),
            (None, Some(WidgetMode::Lines))
        );
    }
}

/// `(reflection, horizon)` for `mode`: Bars / Lines only.
fn reflection_and_horizon(
    cfg: &crate::visualizer_config::VisualizerConfig,
    mode: VisualizationMode,
) -> (bool, bool) {
    match mode {
        VisualizationMode::Bars => (cfg.bars.reflection, cfg.bars.horizon),
        VisualizationMode::Lines => (cfg.lines.reflection, cfg.lines.horizon),
        VisualizationMode::Scope | VisualizationMode::Milkdrop => (false, false),
    }
}

/// Whether `mode`'s Reflection hangs its water below the cover, over the UI
/// (Bars / Lines with their Reflection and Reflection Below Cover both on).
/// The one gate for the over-cover spill floor and the root spill layer.
pub(crate) fn reflection_spills(
    cfg: &crate::visualizer_config::VisualizerConfig,
    mode: VisualizationMode,
) -> bool {
    let below_cover = match mode {
        VisualizationMode::Bars => cfg.bars.reflection_below_cover,
        VisualizationMode::Lines => cfg.lines.reflection_below_cover,
        VisualizationMode::Scope | VisualizationMode::Milkdrop => false,
    };
    below_cover && reflection_and_horizon(cfg, mode).0
}

/// The layer that draws a spilling Reflection's water below the cover
/// ([`shader::ReflectionSpill`]): window-sized, pushed at the root of the
/// view above the content while an over-cover Bars / Lines Reflection is on
/// (`Nokkvi::bottom_band_layers`). Draws nothing in a frame whose
/// over-cover visualizer kept its water on the cover, or drew no cover.
pub(crate) fn reflection_spill<'a, Message: 'a>() -> Element<'a, Message> {
    iced::widget::shader(shader::ReflectionSpill)
        .width(Length::Fill)
        .height(Length::Fill)
        .boxed()
}

/// Default bar width in pixels (fallback when dynamic calculation fails)
const BAR_WIDTH: f32 = 4.0;

/// Pixel height of the visualizer overlay area for the current window.
///
/// Same formula `app_view::view()` uses to size the visualizer column —
/// extracted so other code that needs the area's pixel space (e.g.
/// `update/boat.rs` computing the boat's wrap margin) stays in lockstep
/// when the scaling curve changes.
pub(crate) fn visualizer_area_height(
    window_width: f32,
    window_height: f32,
    height_percent: f32,
) -> f32 {
    let width_scale = (window_width / 800.0).sqrt().clamp(0.7, 1.5);
    let scaled_height_percent = height_percent * width_scale;
    (window_height * scaled_height_percent).max(80.0)
}

/// Minimum bar count for display (if fewer bars fit, return 0 to skip rendering)
const MIN_BAR_COUNT: usize = 4;

/// Calculate dynamic bar width based on window width
///
/// This creates a responsive visualizer that adapts to window size:
/// - Small windows (400px) → thin bars (bar_width_min) for dense, detailed look
/// - Large windows (2560px) → thicker bars (bar_width_max) for bold, chunky look
///
/// The formula uses linear interpolation with defined breakpoints.
fn calculate_dynamic_bar_width(window_width: f32, min_bar_width: f32, max_bar_width: f32) -> f32 {
    // Breakpoints for scaling
    const MIN_WINDOW_WIDTH: f32 = 400.0; // Small window threshold
    const MAX_WINDOW_WIDTH: f32 = 2560.0; // Large window threshold (4K width)

    // Clamp window width to our range
    let clamped_width = window_width.clamp(MIN_WINDOW_WIDTH, MAX_WINDOW_WIDTH);

    // Linear interpolation: map window width to bar width
    let t = (clamped_width - MIN_WINDOW_WIDTH) / (MAX_WINDOW_WIDTH - MIN_WINDOW_WIDTH);
    let bar_width = min_bar_width + t * (max_bar_width - min_bar_width);

    // Round to nearest integer pixel (bar widths should be whole pixels)
    bar_width.round()
}

/// Calculate optimal bar count and bar width for a given canvas width.
///
/// Direct O(1) calculation — no iteration or culling needed:
/// 1. Compute how many bars fit at the desired width (from dynamic scaling)
/// 2. Clamp to min(max_bars)
/// 3. Use floor(width) so bars never exceed the canvas
/// 4. Distribute any remainder evenly to both edges for centering
///
/// Note: FFT limits are handled separately in state.rs during engine init.
/// If visual bar count exceeds FFT bins, state.rs interpolates the FFT output.
///
/// Returns (bar_count, bar_width, edge_spacing)
fn calculate_bar_layout(
    canvas_width: f32,
    desired_bar_width: f32,
    bar_spacing: f32,
    border_width: f32,
    max_bars: usize,
) -> (usize, f32, f32) {
    if canvas_width <= 0.0 {
        return (0, 0.0, bar_spacing);
    }

    let base_edge = bar_spacing;
    let gap_between_borders = if border_width > 0.0 {
        border_width
    } else {
        0.0
    };
    let spacing_per_bar = bar_spacing + gap_between_borders;

    // How many bars fit at the desired width?
    // Total = N * bar_width + (N-1) * spacing + 2 * edge
    //       = N * (bar_width + spacing) - spacing + 2 * edge
    // Solving for N:
    //   N = (canvas_width - 2*edge + spacing) / (bar_width + spacing)
    let bar_width = desired_bar_width.max(1.0);
    let natural_count = ((canvas_width - 2.0 * base_edge + spacing_per_bar)
        / (bar_width + spacing_per_bar))
        .floor() as usize;

    // Clamp to [MIN_BAR_COUNT, max_bars]
    let bar_count = natural_count.clamp(MIN_BAR_COUNT, max_bars);
    let n = bar_count as f32;

    // Recalculate the actual bar width for this count (may differ from desired if clamped)
    let total_spacing = if bar_count > 1 {
        (bar_count - 1) as f32 * spacing_per_bar
    } else {
        0.0
    };
    let available = canvas_width - total_spacing - 2.0 * base_edge;

    // When there is no spacing at all (bar_spacing=0 AND border_width=0), use the exact
    // fractional bar width so bars tile perfectly across the full canvas with no gaps.
    // Otherwise, use floor() to guarantee bars never exceed canvas width, distributing
    // the fractional remainder evenly to both edges for centering.
    let no_spacing = bar_spacing < 0.001 && border_width < 0.001;
    let actual_bar_width = if no_spacing {
        (available / n).max(1.0)
    } else {
        (available / n).floor().max(1.0)
    };

    let remainder = available - n * actual_bar_width;
    let edge_spacing = if no_spacing {
        0.0
    } else {
        base_edge + remainder / 2.0
    };

    (bar_count, actual_bar_width, edge_spacing)
}

/// Audio visualizer widget
///
/// `Clone` is preserved for the per-frame builder pattern
/// (`app_view.rs` calls `viz.clone().mode(...).window_height(...)…`).
/// The FFT worker thread's kill switch lives on the
/// `Arc<FftShutdownGuard>` field below: every clone bumps the Arc
/// refcount, and the guard's `Drop` only fires when the LAST
/// `Visualizer` clone is released. That makes per-frame builder
/// clones safe (cheap Arc bump+drop) while still cleaning up the OS
/// thread at session-end so re-login doesn't orphan workers.
#[derive(Clone)]
pub struct Visualizer {
    state: VisualizerState,
    config: SharedVisualizerConfig, // Shared config for hot-reload
    mode: VisualizationMode,
    bar_count: usize,
    point_count: usize,
    window_height: f32, // For scaling line thickness
    window_width: f32,  // For dynamic bar count calculation
    // Bars mode config
    bar_width: f32,
    bar_spacing: f32,
    edge_spacing: f32, // Edge spacing for centering bars
    border_width: f32,
    peak_enabled: bool,
    peak_alpha: f32,
    peak_color: Color,
    // Lines mode config
    line_thickness: f32,
    // Dynamic bars
    dynamic_bars: bool,
    max_bars: usize, // Maximum bar count to try when calculating
    /// Logical px of the canvas above the band (`horizon_headroom`).
    headroom: f32,
    /// Over the cover: the lowest window y the Reflection's water may hang
    /// down to below the band (`spill_floor`). `None` keeps it in the band.
    spill_floor: Option<f32>,
    /// How many times its laid-out size the canvas is drawn (`drawn_at`).
    drawn_scale: f32,
    /// The radius MilkDrop's corners are cut to (`rounded`).
    corner_radius: f32,
    /// The share of the Opacity setting it is drawn at (`strength`).
    strength: f32,
    /// Without the effects that add light over the scene (`plain`).
    plain: bool,
    /// Without the figures a thumbnail has no pixels for (`miniature`).
    miniature: bool,
    /// Refcount-keyed kill switch for the FFT worker.
    /// See [`state::FftShutdownGuard`] for the lifecycle invariant.
    _shutdown_guard: std::sync::Arc<state::FftShutdownGuard>,
}

impl Visualizer {
    /// Create a new visualizer with bars mode
    pub fn new(
        bar_count: usize,
        config: SharedVisualizerConfig,
        milkdrop: std::sync::Arc<milkdrop::MilkdropShared>,
    ) -> Self {
        let state = VisualizerState::new(bar_count, config.clone(), milkdrop);
        let shutdown_guard = state.make_fft_shutdown_guard();

        // Read initial settings from config
        let cfg = config.read();
        let (bar_spacing, border_width, point_count, line_thickness, max_bars) = (
            cfg.bars.bar_spacing,
            cfg.bars.border_width,
            cfg.lines.point_count,
            cfg.lines.line_thickness,
            cfg.bars.max_bars,
        );
        drop(cfg);

        Self {
            state,
            config,
            mode: VisualizationMode::Bars,
            bar_count: 192,       // Default for bars mode
            point_count,          // From config
            window_height: 800.0, // Default window height
            window_width: 1200.0, // Default window width
            // Bars mode config
            bar_width: BAR_WIDTH, // Fixed minimum bar width
            bar_spacing,
            edge_spacing: bar_spacing, // Edge spacing = bar spacing
            max_bars,                  // From config (default 256)
            border_width,              // From config
            peak_enabled: true,
            peak_alpha: 1.0,
            peak_color: Color::TRANSPARENT,
            // Lines mode config
            line_thickness, // From config
            // Dynamic bars enabled
            dynamic_bars: true,
            headroom: 0.0,
            spill_floor: None,
            drawn_scale: 1.0,
            corner_radius: 0.0,
            strength: 1.0,
            plain: false,
            miniature: false,
            _shutdown_guard: shutdown_guard,
        }
    }

    /// Logical px the Horizon needs above a `band_h`-tall band: its far rows
    /// crest past the band's top, by up to [`horizon::HEADROOM`] of the scene
    /// (the band, or its part above the waterline with Reflection on; with a
    /// spill floor the water may hang below the band, which leaves the scene
    /// up to the whole band). The layout makes the canvas that much taller,
    /// upward, and passes it to [`Self::headroom`]; the bars / line keep the
    /// band. 0 when this mode's Horizon is off.
    pub(crate) fn horizon_headroom(&self, band_h: f32) -> f32 {
        let (reflection, horizon) = self.grounds(&self.config.read());
        if !horizon {
            return 0.0;
        }
        let scene = if reflection && self.spill_floor.is_none() {
            band_h * WATER_LINE
        } else {
            band_h
        };
        scene * horizon::HEADROOM
    }

    /// The canvas's top `px` are headroom above the band (see
    /// [`Self::horizon_headroom`]).
    pub(crate) fn headroom(mut self, px: f32) -> Self {
        self.headroom = px.max(0.0);
        self
    }

    /// Over the cover: let the Reflection's water hang below the band, down
    /// to window y `floor` (logical px). The scene then stands on the band's
    /// bottom edge, and the water below the cover is drawn by the
    /// [`reflection_spill`] layer, over whatever UI lies there. With no room
    /// below the band the water stays in it, as without a floor.
    pub(crate) fn spill_floor(mut self, floor: f32) -> Self {
        self.spill_floor = Some(floor);
        self
    }

    /// How much of its band the scene took in the last frame drawn with the
    /// Reflection on: where the over-cover boat's waterline is, as a share
    /// of the band from its top (`WATER_LINE` until a spilling frame lands).
    pub(crate) fn scene_share(&self) -> f32 {
        self.state.scene_share()
    }

    /// The canvas lies in a [`Scaled`](crate::widgets::scaled::Scaled)
    /// parent, drawn `scale` times the size it lays out at. The GPU sees the
    /// drawn size, so what is sized off the layout follows it; give
    /// [`Self::width`] the drawn width too.
    pub(crate) fn drawn_at(mut self, scale: f32) -> Self {
        self.drawn_scale = scale;
        self
    }

    /// Cut MilkDrop's corners to `radius`, in the px it is drawn at: it is
    /// opaque, so on a round tile its square ones stuck out. The other modes
    /// draw nothing in the corners.
    pub(crate) fn rounded(mut self, radius: f32) -> Self {
        self.corner_radius = radius;
        self
    }

    /// Draw at `share` of the Opacity setting, 0..=1.
    pub(crate) fn strength(mut self, share: f32) -> Self {
        self.strength = share.clamp(0.0, 1.0);
        self
    }

    /// Without the effects that add light over the bars whatever their
    /// opacity (bloom, the stroke's glow, the beat's flash and lift, the
    /// film), nor the grounds that pile up past it (the Reflection's near
    /// opaque water, the Horizon's stacked rows): for a visualizer behind
    /// text, whose legibility is worked out from the colours alone. Its
    /// [`Self::strength`] holds for the finished picture, so a fill under a
    /// stroke or the faces of a 3D bar don't add up past it. Trails and Echo
    /// keep the brighter of two pixels, so they stay within it.
    pub(crate) fn plain(mut self) -> Self {
        self.plain = true;
        self
    }

    /// For a canvas the size of a thumbnail: [`Self::plain`], and without the
    /// Tunnel and Echo, whose lines keep their width in pixels and run
    /// together into one white disc there, nor the dust.
    pub(crate) fn miniature(mut self) -> Self {
        self.miniature = true;
        self.plain()
    }

    /// `(reflection, horizon)` as this one draws them.
    fn grounds(&self, cfg: &crate::visualizer_config::VisualizerConfig) -> (bool, bool) {
        if self.plain {
            (false, false)
        } else {
            reflection_and_horizon(cfg, self.mode)
        }
    }

    /// The floor [`Self::spill_floor`] set, if any.
    #[cfg(test)]
    pub(crate) fn spill_floor_value(&self) -> Option<f32> {
        self.spill_floor
    }

    /// Set window height for scaling
    pub fn window_height(mut self, height: f32) -> Self {
        self.window_height = height;
        self
    }

    /// Set window width and recalculate bar count/width if dynamic bars enabled
    /// Bar width is dynamically calculated based on window size for optimal aesthetics
    /// Bar spacing is still read from config for hot-reload support
    pub fn width(mut self, width: f32) -> Self {
        self.window_width = width;

        if self.dynamic_bars && self.mode == VisualizationMode::Bars {
            // Read bar width min/max and spacing from shared config for hot-reload support
            let cfg = self.config.read();
            let (
                bar_width_min,
                bar_width_max,
                config_bar_spacing,
                config_max_bars,
                config_border_width,
            ) = (
                cfg.bars.bar_width_min,
                cfg.bars.bar_width_max,
                cfg.bars.bar_spacing,
                cfg.bars.max_bars,
                cfg.bars.border_width,
            );
            drop(cfg);

            // Calculate dynamic bar width based on window size and config limits
            let dynamic_bar_width =
                calculate_dynamic_bar_width(width, bar_width_min, bar_width_max);

            // Update local fields from config
            self.bar_spacing = config_bar_spacing;
            self.max_bars = config_max_bars;
            self.border_width = config_border_width;

            // Calculate optimal bar count, width, and edge spacing to fill the screen
            let (new_bar_count, calculated_bar_width, edge_spacing) = calculate_bar_layout(
                width,
                dynamic_bar_width, // dynamically calculated based on window size
                config_bar_spacing,
                self.border_width,
                self.max_bars,
            );

            // Compare against target bar count (includes pending resize)
            // This prevents redundant resize calls while debouncing is active
            let target = self.state.target_bar_count();
            if new_bar_count != target && new_bar_count > 0 {
                // Resize the state - this queues a debounced engine reinitialization
                self.state.resize(new_bar_count);
            }

            // Update bar count, width, and edge spacing for rendering
            self.bar_count = new_bar_count;
            self.bar_width = calculated_bar_width;
            self.edge_spacing = edge_spacing;
        }

        self
    }

    /// Set visualization mode and resize the spectrum engine for the new mode's count
    /// Also reads lines config from shared config for hot-reload
    ///
    /// NOTE: For Bars mode, we do NOT resize here - width() handles that since
    /// bar count is dynamically calculated based on window size.
    ///
    /// Picks what this render draws only. The FFT worker's mode is written from
    /// update (`Nokkvi::sync_visualizer_mode`), never from a `view()` builder.
    pub fn mode(mut self, mode: VisualizationMode) -> Self {
        self.mode = mode;

        // Lines and Scope both render a fixed point count (Catmull-Rom in the
        // shader); Bars lets width() pick the count from the window size. Scope
        // reads its own [visualizer.scope] point_count/line_thickness so it can
        // be tuned independently of Lines (see the per-mode branch below).
        if mode.is_stroke() {
            let cfg = self.config.read();
            let (config_point_count, config_line_thickness) = if mode == VisualizationMode::Scope {
                (cfg.scope.point_count, cfg.scope.line_thickness)
            } else {
                (cfg.lines.point_count, cfg.lines.line_thickness)
            };
            drop(cfg);

            tracing::trace!(
                "📊 {:?} mode: read config point_count={}, thickness={}",
                mode,
                config_point_count,
                config_line_thickness
            );
            self.point_count = config_point_count;
            self.line_thickness = config_line_thickness;

            // Get current and pending counts from state
            let current_count = self.state.bar_count();
            let pending_count = self.state.target_bar_count();

            // Only resize if target differs from both current AND pending
            if self.point_count != current_count
                && self.point_count != pending_count
                && self.point_count > 0
            {
                tracing::debug!(
                    "📊 Resizing visualizer from {} to {} for Lines mode",
                    current_count,
                    self.point_count
                );
                self.state.resize(self.point_count);
            }
        }

        self
    }

    /// Set bar width (bars mode)
    pub fn bar_width(mut self, width: f32) -> Self {
        self.bar_width = width;
        self
    }

    /// Set bar spacing (bars mode)
    pub fn bar_spacing(mut self, spacing: f32) -> Self {
        self.bar_spacing = spacing;
        self
    }

    /// Set maximum bar count to try when calculating dynamic bars
    pub fn max_bars(mut self, count: usize) -> Self {
        self.max_bars = count;
        self
    }

    /// Set line thickness (lines mode)
    pub fn line_thickness(mut self, thickness: f32) -> Self {
        self.line_thickness = thickness;
        self
    }

    /// Set border width (bars mode)
    pub fn border_width(mut self, width: f32) -> Self {
        self.border_width = width;
        self
    }

    /// Enable or disable peak bars (bars mode)
    pub fn peak_enabled(mut self, enabled: bool) -> Self {
        self.peak_enabled = enabled;
        self
    }

    /// Decay peaks (call periodically for animation)
    pub fn decay_peaks(&self, delta_time: std::time::Duration) {
        self.state.decay_peaks(delta_time);
    }

    /// Get audio callback for connecting to audio engine.
    /// Returns a closure taking samples, sample rate and channel count directly
    /// from the streaming source (`VisualizerCallback`).
    pub fn audio_callback(
        &self,
    ) -> impl Fn(&[f32], u32, std::num::NonZero<u16>) + Send + Sync + use<> {
        self.state.audio_callback()
    }

    /// Snapshot the current bar buffer (the same data the lines shader
    /// consumes). Used by the boat overlay to sample the live waveform
    /// height. Locks the display mutex briefly and clones — fine at 60 Hz.
    pub(crate) fn current_bars(&self) -> Vec<f64> {
        self.state.get_bars()
    }

    /// Fast smoothed spectral-flux onset envelope (`[0, ~1]`). The
    /// boat handler reads this each tick to scale sail thrust by the
    /// music's instantaneous energy — boat surges on hits, glides on
    /// quiet passages. Lock-free atomic read.
    pub(crate) fn current_onset_energy(&self) -> f32 {
        self.state.current_onset_energy()
    }

    /// The music for the Harbour Trawl scene (a coarse spectrum and a kick
    /// envelope), from whichever path the FFT worker runs.
    pub(crate) fn scene_music(&self) -> state::SceneMusic {
        self.state.scene_music()
    }

    /// Slow-decay onset envelope (~10 s time constant). Used to scale
    /// the boat's baseline sail thrust by the song's overall energy
    /// level — energetic tracks make the boat sail noticeably faster
    /// even between transients. Lock-free atomic read.
    pub(crate) fn current_long_onset_energy(&self) -> f32 {
        self.state.current_long_onset_energy()
    }

    /// Reset the visualizer state for a new track
    /// This reinitializes the spectrum engine to reset autosensitivity calibration, preventing
    /// the 2-4 second pause when manually switching to a track with different loudness.
    pub fn reset(&self) {
        self.state.reset();
    }

    /// Apply config changes (hot-reload support)
    /// Reinitializes the spectrum engine with updated parameters from config
    pub fn apply_config(&self) {
        self.state.apply_config();
    }

    /// Toggle the feed gate. Driven by the cycle-visualization handler: `false`
    /// when the visualizer is turned Off (idles the FFT worker + drops incoming
    /// audio batches), `true` for Bars/Lines.
    pub fn set_feed_active(&self, active: bool) {
        self.state.set_feed_active(active);
    }

    /// Point the FFT worker at `mode` (MilkDrop feeds its analyzer instead of
    /// the spectrum engine). Shared by every clone, so update writes it once.
    pub fn set_mode(&self, mode: VisualizationMode) {
        self.state.set_mode(mode);
    }

    /// The mode the FFT worker processes for.
    #[cfg(test)]
    pub(crate) fn worker_mode(&self) -> VisualizationMode {
        self.state.mode()
    }

    /// Whether a [`Self::reset`] is still waiting for the FFT worker (close
    /// the feed gate first, or the worker may consume it).
    #[cfg(test)]
    pub(crate) fn reset_pending(&self) -> bool {
        self.state.reset_pending()
    }

    /// Whether the feed gate is open (the visualizer is not Off).
    #[cfg(test)]
    pub(crate) fn feed_active(&self) -> bool {
        self.state.feed_active()
    }

    /// Get callback for clearing sample buffer on track changes
    ///
    /// Clears the raw sample buffer used by the visualizer.
    /// When tracks change, we only clear the sample buffer to prevent the visualizer from
    /// processing stale audio from the previous track.
    pub fn clear_buffer_callback(&self) -> impl Fn() + Send + Sync + 'static {
        let state = self.state.clone();
        move || {
            state.clear_sample_buffer();
        }
    }

    /// Construct the `ShaderParams` from a config snapshot, theme colors, and
    /// the widget's per-instance state.
    ///
    /// Sources, by axis:
    /// - `cfg.bars.*` / `cfg.lines.*` / `cfg.opacity` — hot-reloaded TOML
    ///   config (units converted: peak hold/fade ms → seconds, peak height
    ///   percentage → ratio).
    /// - `colors.*` — theme palette (border color/opacity, bar/peak gradient
    ///   palettes).
    /// - `self.peak_enabled` / `peak_alpha` / `peak_color` / `line_thickness` /
    ///   `bar_width` / `bar_spacing` / `edge_spacing` — per-widget builder
    ///   state set by `width()` / `mode()` / the `peak_*` setters.
    /// - `cfg.lines.glow_intensity` — neon-halo strength for Lines mode,
    ///   exposed in the Visualizer settings tab and consumed by `lines.wgsl`.
    pub(crate) fn build_shader_params(
        &self,
        cfg: &crate::visualizer_config::VisualizerConfig,
        colors: &crate::visualizer_config::ThemeBarColors,
    ) -> ShaderParams {
        // Scope reuses the lines_* shader fields but sources its appearance from
        // its own [visualizer.scope] config so it can be styled independently of
        // Lines mode. (line_thickness is sourced via self.line_thickness, set in
        // mode().) scope_radius/scope_sensitivity are scope-only geometry.
        let is_scope = self.mode == VisualizationMode::Scope;

        // Motion trails / echo are per-mode (each mode tunes its own after-image
        // and feedback). Only one mode renders at a time, so source the active
        // mode's values.
        let (trails, echo) = match self.mode {
            VisualizationMode::Bars => (cfg.bars.trails, cfg.bars.echo),
            VisualizationMode::Lines => (cfg.lines.trails, cfg.lines.echo),
            VisualizationMode::Scope => (cfg.scope.trails, cfg.scope.echo),
            // No shader params for MilkDrop; `view()` returns before this runs.
            VisualizationMode::Milkdrop => (0.0, 0.0),
        };
        let echo = if self.miniature { 0.0 } else { echo };
        let tunnel = cfg.scope.tunnel && !self.miniature;
        let (reflection, horizon) = self.grounds(cfg);
        // Behind text the strength holds for the finished picture; elsewhere
        // it only fades it, as the Opacity setting does.
        let (global_opacity, scene_strength) = if self.plain {
            (cfg.opacity, self.strength)
        } else {
            (cfg.opacity * self.strength, 1.0)
        };

        let (
            outline_thickness,
            outline_opacity,
            animation_speed,
            gradient_mode,
            fill_opacity,
            glow_intensity,
            style,
            mirror,
        ) = if is_scope {
            (
                cfg.scope.outline_thickness,
                cfg.scope.outline_opacity,
                cfg.scope.animation_speed,
                cfg.scope.get_gradient_mode_value(),
                // The Tunnel is the ring's interior; the radial fill would veil
                // it. A miniature leaves the Tunnel out and the ring open.
                if cfg.scope.tunnel {
                    0.0
                } else {
                    cfg.scope.fill_opacity
                },
                cfg.scope.glow_intensity,
                cfg.scope.get_style_value(),
                false,
            )
        } else {
            (
                cfg.lines.outline_thickness,
                cfg.lines.outline_opacity,
                cfg.lines.animation_speed,
                cfg.lines.get_gradient_mode_value(),
                cfg.lines.fill_opacity,
                cfg.lines.glow_intensity,
                cfg.lines.get_style_value(),
                cfg.lines.mirror,
            )
        };

        ShaderParams {
            gradient_colors: colors.get_bar_gradient_colors(),
            peak_gradient_colors: colors.get_peak_gradient_colors(),
            border_color: colors.get_border_color(),
            border_width: cfg.bars.border_width,
            peak_enabled: self.peak_enabled,
            peak_thickness: cfg.bars.peak_height_ratio as f32 / 100.0,
            peak_alpha: self.peak_alpha,
            peak_color: self.peak_color,
            line_thickness: self.line_thickness,
            bar_width: self.bar_width,
            bar_spacing: self.bar_spacing,
            edge_spacing: self.edge_spacing,
            led_bars: cfg.bars.led_bars,
            led_segment_share: cfg.bars.led_segment_height_percent,
            led_border_opacity: colors.led_border_opacity,
            border_opacity: colors.border_opacity,
            gradient_mode: cfg.bars.get_gradient_mode_value(),
            gradient_orientation: cfg.bars.get_gradient_orientation_value(),
            peak_gradient_mode: cfg.bars.get_peak_gradient_mode_value(),
            peak_mode: cfg.bars.get_peak_mode_value(),
            peak_hold_time: cfg.bars.peak_hold_time as f32 / 1000.0,
            peak_fade_time: cfg.bars.peak_fade_time as f32 / 1000.0,
            bar_depth_3d: cfg.bars.bar_depth_3d,
            global_opacity,
            scene_strength,
            lines_outline_thickness: outline_thickness,
            lines_outline_opacity: outline_opacity,
            lines_animation_speed: animation_speed,
            lines_gradient_mode: gradient_mode,
            lines_fill_opacity: fill_opacity,
            lines_mirror: mirror,
            lines_glow_intensity: if self.plain { 0.0 } else { glow_intensity },
            lines_style: style,
            scope_radius: cfg.scope.radius,
            scope_sensitivity: cfg.scope.sensitivity,
            scope_particles: cfg.scope.particles && !self.miniature,
            scope_beam: cfg.scope.beam,
            scope_tunnel: tunnel,
            bars_flash_intensity: if self.plain {
                0.0
            } else {
                cfg.bars.flash_intensity
            },
            bloom_enabled: cfg.bloom && !self.plain,
            bloom_intensity: cfg.bloom_intensity,
            beat_reactivity: if self.plain { 0.0 } else { cfg.beat_reactivity },
            trails,
            echo,
            crt: if self.plain { 0.0 } else { cfg.crt },
            reflection,
            horizon,
            headroom: self.headroom,
            spill_floor: self.spill_floor,
            drawn_scale: self.drawn_scale,
        }
    }

    /// Convert to widget element based on mode
    /// Uses GPU shader widget for hardware-accelerated rendering
    pub fn view<'a, Message: 'a>(&self) -> Element<'a, Message> {
        use iced::widget::shader;

        if self.mode == VisualizationMode::Milkdrop {
            return shader(milkdrop::MilkdropProgram {
                shared: self.state.milkdrop_shared(),
                corner_radius: self.corner_radius,
            })
            .width(Length::Fill)
            .height(Length::Fill)
            .boxed();
        }

        // Read behavior config from shared config (hot-reload from config.toml)
        // Colors now come from the theme system (not config.toml)
        let cfg = self.config.read();
        let colors: crate::visualizer_config::ThemeBarColors =
            crate::theme::get_visualizer_colors().into();
        let params = self.build_shader_params(&cfg, &colors);
        drop(cfg);

        // Create shader-based visualizer (GPU accelerated)
        let shader_viz = ShaderVisualizer::new(self.state.clone(), self.mode, params);

        shader(shader_viz)
            .width(Length::Fill)
            .height(Length::Fill)
            .boxed()
    }
}

/// Helper function to create a visualizer
pub(crate) fn visualizer(
    bar_count: usize,
    config: SharedVisualizerConfig,
    milkdrop: std::sync::Arc<milkdrop::MilkdropShared>,
) -> Visualizer {
    Visualizer::new(bar_count, config, milkdrop)
}

#[cfg(test)]
mod bar_layout_tests {
    use super::{calculate_bar_layout, calculate_dynamic_bar_width};

    /// Bars get wider with the window, from the least width of Settings to its
    /// most.
    #[test]
    fn bars_widen_with_the_window_between_their_two_limits() {
        let widths = [300.0, 400.0, 1480.0, 2560.0, 4000.0]
            .map(|window| calculate_dynamic_bar_width(window, 4.0, 20.0));
        assert_eq!(widths, [4.0, 4.0, 12.0, 20.0, 20.0]);
    }

    /// As many bars as fit at the wanted width fill the canvas, with less than
    /// a bar left over at the edges.
    #[test]
    fn as_many_bars_as_fit_fill_the_width() {
        for (canvas, wanted) in [(600.0, 9.0), (1280.0, 12.0), (2560.0, 20.0)] {
            let (spacing, border) = (2.0, 1.0);
            let (count, width, edge) = calculate_bar_layout(canvas, wanted, spacing, border, 2048);
            assert_eq!(width, wanted, "{canvas}: the width asked for");
            let step = width + spacing + border;
            let used = count as f32 * step - (spacing + border) + 2.0 * edge;
            assert!((used - canvas).abs() < 0.01, "{canvas}: fills {used}");
            assert!(2.0 * edge < 2.0 * spacing + step, "{canvas}: room for more");
        }
        let (count, width, _) = calculate_bar_layout(1280.0, 4.0, 2.0, 1.0, 64);
        assert_eq!(count, 64, "Max Bars");
        assert!(width > 4.0, "and they share the room");
    }
}

#[cfg(test)]
mod wgsl_helper_tests {
    //! Smoke tests pinning the WGSL-side helpers + constants extracted in Group N Lane 2
    //! (audit findings #1, #5, #6, #11, #12, #13). These prevent silent regression — a
    //! future agent stripping the helper/const and reinlining the magic literal would
    //! fail these tests before shipping.
    //!
    //! Naga parse + validation is covered headlessly by `wgsl_compile_tests`; these
    //! tests are a separate string-level guard for the "did the helper get removed?"
    //! question, which a shader that still compiles with the literal reinlined can't answer.
    const BARS: &str = include_str!("shaders/bars.wgsl");
    const LINES: &str = include_str!("shaders/lines.wgsl");

    /// Bars, lines, AND scope all emit miter-tiled per-quad TriangleLists now (6
    /// verts/segment via corner_to_quad). A pipeline left on TriangleStrip stitches
    /// those quad verts into one continuous strip → a garbage web of triangles
    /// (the bug the scope port shipped with until the pipelines were flipped). No
    /// geometry pipeline should bind TriangleStrip; this fails fast if one does.
    #[test]
    fn visualizer_geometry_pipelines_are_triangle_list() {
        const PIPELINE_RS: &str = include_str!("pipeline.rs");
        assert!(
            !PIPELINE_RS.contains("PrimitiveTopology::TriangleStrip"),
            "a visualizer geometry pipeline still binds TriangleStrip — bars/lines/scope \
             all emit TriangleList miter-quads, so a strip topology renders garbage",
        );
    }

    #[test]
    fn bars_wgsl_brightness_and_led_helpers_are_defined() {
        assert!(
            BARS.contains("fn apply_brightness_mod(color: vec4<f32>, bm: f32) -> vec4<f32>"),
            "bars.wgsl is missing apply_brightness_mod helper",
        );
        assert!(
            BARS.contains("fn snap_to_led_segments(bar_height: f32"),
            "bars.wgsl is missing snap_to_led_segments helper",
        );
        // Confirm callsites use the helper rather than reinlining the body.
        assert!(
            BARS.contains("apply_brightness_mod(base_color, brightness_mod)"),
            "bars.wgsl gradient-bar path is not calling apply_brightness_mod",
        );
        assert!(
            BARS.contains("apply_brightness_mod(final_color, input.brightness_mod)"),
            "bars.wgsl border/peak path is not calling apply_brightness_mod",
        );
    }

    /// The LED gap mirrors the horizontal bar gap (`spacing_per_bar`), so
    /// every LED-gap reader goes through `led_segment_gap()` — including
    /// `vs_main`'s bar pitch, which keeps the two axes from drifting.
    #[test]
    fn bars_wgsl_led_gap_follows_bar_spacing() {
        assert!(
            BARS.contains("fn led_segment_gap() -> f32"),
            "bars.wgsl is missing led_segment_gap helper",
        );
        assert_eq!(
            BARS.matches(
                "snap_to_led_segments(bar_height, uniforms.config.led_segment_height, led_segment_gap())"
            )
            .count(),
            2,
            "both LED snap call sites (bar + peak) must use led_segment_gap()",
        );
        assert!(
            BARS.contains("let segment_period = segment_height + led_segment_gap();"),
            "led_gap_offset is not using led_segment_gap() for the LED period",
        );
        assert!(
            BARS.contains("let spacing_per_bar = led_segment_gap();"),
            "vs_main bar pitch is not using led_segment_gap()",
        );
        assert!(
            !BARS.contains("uniforms.config.led_segment_height, uniforms.config.border_width)"),
            "an LED snap still uses border_width as the gap",
        );
    }

    /// Every non-static bars gradient mode needs its own branch in
    /// `bars.wgsl`; a missing one silently falls through to the static
    /// gradient, so the dropdown entry would look identical to Static.
    #[test]
    fn bars_wgsl_branches_on_every_gradient_mode() {
        use nokkvi_data::types::visualizer_config::BarsGradientMode;
        for mode in BarsGradientMode::ALL {
            if *mode == BarsGradientMode::Static {
                continue;
            }
            let branch = format!("gradient_mode == {}u", mode.as_u32());
            assert!(
                BARS.contains(&branch),
                "bars.wgsl has no `{branch}` branch for {mode:?}",
            );
        }
    }

    /// Each LED gets its own outline, the way each bar does: the fill and the
    /// border quads share one gap helper, border quads are told apart from
    /// peak fills by `is_border`, and the side-face unslant is keyed on the
    /// face type so the side border (brightness 1.0) is unslanted too. In 3D
    /// each gap shows the top face of the LED below (fill and outline alike
    /// test it through `on_led_top_face`), lit like the topmost LED's.
    #[test]
    fn bars_wgsl_led_outline_per_segment() {
        assert!(
            BARS.contains("@location(10) is_border: f32"),
            "bars.wgsl VertexOutput is missing is_border",
        );
        assert!(
            BARS.contains("@location(11) x_in_bar: f32"),
            "bars.wgsl VertexOutput is missing x_in_bar",
        );
        assert_eq!(
            BARS.matches("let gap_offset = led_gap_offset(").count(),
            2,
            "the fill and border paths must both measure the gap with led_gap_offset",
        );
        assert!(
            BARS.contains("if (!led_gap_shows_top_face(gap_offset, input.x_in_bar))"),
            "gradient (fill) path is not drawing the LED top face in the gap",
        );
        assert!(
            BARS.contains("if (led_gap_cuts_border(gap_offset, input.x_in_bar))"),
            "border path is not cutting through led_gap_cuts_border",
        );
        assert_eq!(
            BARS.matches("on_led_top_face(gap_offset, x_in_bar, ")
                .count(),
            2,
            "the gap fill and the gap outline must share on_led_top_face",
        );
        assert_eq!(
            BARS.matches("FACE_BRIGHTNESS_TOP;").count(),
            2,
            "the topmost LED's top quad and the gap top faces must share FACE_BRIGHTNESS_TOP",
        );
        assert!(
            BARS.contains("output.local_y = pixel_y + (pixel_x - c_tl.x);"),
            "side-face unslant is not the per-vertex horizontal offset",
        );
        assert!(
            !BARS.contains("if (brightness < 0.5)"),
            "side-face unslant is still keyed on brightness",
        );
    }

    #[test]
    fn drawn_shades_has_the_shaders_own_constants() {
        for (name, value) in [
            ("BARS_SWELL_BRIGHTNESS", super::BARS_SWELL_BRIGHTNESS),
            ("BARS_PULSE_BRIGHTNESS", super::BARS_PULSE_BRIGHTNESS),
            ("FACE_BRIGHTNESS_TOP", super::FACE_BRIGHTNESS_TOP),
            ("FACE_BRIGHTNESS_SIDE", super::FACE_BRIGHTNESS_SIDE),
            (
                "BRIGHTNESS_LIGHTEN_FACTOR",
                super::BRIGHTNESS_LIGHTEN_FACTOR,
            ),
        ] {
            assert!(
                BARS.contains(&format!("const {name}: f32 = {value};")),
                "bars.wgsl: {name} is not {value}"
            );
        }
    }

    #[test]
    fn bars_wgsl_constants_are_defined() {
        assert!(
            BARS.contains("const BARS_GRADIENT_CYCLE_SPEED: f32 = 0.25;"),
            "bars.wgsl is missing BARS_GRADIENT_CYCLE_SPEED const",
        );
        assert!(
            BARS.contains("const BRIGHTNESS_TOP_THRESHOLD: f32 = 1.1;"),
            "bars.wgsl is missing BRIGHTNESS_TOP_THRESHOLD const",
        );
        assert!(
            BARS.contains("const BRIGHTNESS_SIDE_THRESHOLD: f32 = 0.9;"),
            "bars.wgsl is missing BRIGHTNESS_SIDE_THRESHOLD const",
        );
        assert!(
            BARS.contains("const BRIGHTNESS_LIGHTEN_FACTOR: f32 = 0.5;"),
            "bars.wgsl is missing BRIGHTNESS_LIGHTEN_FACTOR const",
        );
        // Palette segment-count constants — NAMING ONLY per audit Finding #1 warning.
        assert!(
            BARS.contains("const BARS_PALETTE_SEGMENTS_STATIC: f32 = 5.0;"),
            "bars.wgsl is missing BARS_PALETTE_SEGMENTS_STATIC const",
        );
        assert!(
            BARS.contains("const BARS_PALETTE_SEGMENTS_LOOPED: f32 = 6.0;"),
            "bars.wgsl is missing BARS_PALETTE_SEGMENTS_LOOPED const",
        );
        assert!(
            BARS.contains("const BARS_PALETTE_INDEX_TAIL: u32 = 5u;"),
            "bars.wgsl is missing BARS_PALETTE_INDEX_TAIL const",
        );
        assert!(
            BARS.contains("const BARS_PALETTE_INDEX_MOD: u32 = 6u;"),
            "bars.wgsl is missing BARS_PALETTE_INDEX_MOD const",
        );
        // Peak-flash bloom: a linear response (squaring collapsed the CPU-side
        // neighbor spread onto the core bar) weighted by height within the bar.
        assert!(
            BARS.contains("const BARS_FLASH_GAIN: f32 = 0.6;"),
            "bars.wgsl is missing BARS_FLASH_GAIN const",
        );
        assert!(
            BARS.contains("const BARS_FLASH_TOP_BASE: f32 = 0.35;"),
            "bars.wgsl is missing BARS_FLASH_TOP_BASE const",
        );
        assert!(
            BARS.contains("flash * BARS_FLASH_GAIN * top_weight")
                && !BARS.contains("flash * flash"),
            "bars.wgsl peak-flash bloom is no longer linear in the flash envelope",
        );
    }

    #[test]
    fn lines_wgsl_dead_output_helper_defined() {
        assert!(
            LINES.contains("fn dead_output() -> VertexOutput"),
            "lines.wgsl is missing dead_output helper",
        );
        // Every dead-output callsite must use the helper rather than reinlining.
        assert!(
            LINES.contains("return dead_output();"),
            "lines.wgsl is not calling dead_output() at early-return sites",
        );
    }

    #[test]
    fn lines_wgsl_palette_constants_are_defined() {
        assert!(
            LINES.contains("const LINES_PALETTE_SEGMENTS_STATIC: f32 = 7.0;"),
            "lines.wgsl is missing LINES_PALETTE_SEGMENTS_STATIC const",
        );
        assert!(
            LINES.contains("const LINES_PALETTE_SEGMENTS_LOOPED: f32 = 8.0;"),
            "lines.wgsl is missing LINES_PALETTE_SEGMENTS_LOOPED const",
        );
        assert!(
            LINES.contains("const LINES_PALETTE_INDEX_TAIL: u32 = 7u;"),
            "lines.wgsl is missing LINES_PALETTE_INDEX_TAIL const",
        );
        assert!(
            LINES.contains("const LINES_PALETTE_INDEX_MOD: u32 = 8u;"),
            "lines.wgsl is missing LINES_PALETTE_INDEX_MOD const",
        );
    }

    /// The line stroke is an analytic signed-distance field over miter-tiled
    /// per-segment quads (TriangleList), NOT the legacy join-less fixed-width
    /// ribbon that self-intersected at sharp bends (the triangular-spike bug).
    /// Pin the load-bearing pieces so a future edit can't silently regress to
    /// the folding ribbon.
    #[test]
    fn lines_wgsl_uses_sdf_stroke_not_folding_ribbon() {
        assert!(
            LINES.contains("fn sd_segment(p: vec2<f32>, a: vec2<f32>, b: vec2<f32>) -> f32"),
            "lines.wgsl is missing the sd_segment distance primitive",
        );
        assert!(
            LINES.contains("fn joint_miter("),
            "lines.wgsl is missing joint_miter — the bisector tiling that keeps \
             per-segment quads non-overlapping (no double-composite seam)",
        );
        // The fragment must derive coverage from the true distance-to-segment,
        // not the old interpolated `distance_to_center` perpendicular varying
        // (which degenerated into spikes at folds).
        assert!(
            LINES.contains("sd_segment(input.frag_pos, input.seg_a, input.seg_b)"),
            "lines.wgsl fragment is not computing coverage from sd_segment",
        );
        assert!(
            !LINES.contains("distance_to_center"),
            "lines.wgsl still references distance_to_center — the folding-ribbon \
             coverage path the SDF stroke replaced",
        );
        // The Lines glow is the post-process BLOOM of the thin crisp stroke, not
        // an in-shader halo: the analytic halo round-capped into spikes at sharp
        // vertices (and faceted when made anisotropic). So the geometry must NOT
        // be widened by the glow extent, and the fragment must draw no halo.
        assert!(
            !LINES.contains("pass_glow_extent"),
            "lines.wgsl still widens the stroke geometry by the glow extent — the \
             glow is bloom-driven now, the stroke must stay thin",
        );
        assert!(
            LINES.contains("color.a *= core;") && !LINES.contains("halo_coverage"),
            "lines.wgsl fragment still draws an in-shader glow halo — the line is \
             the crisp core only; its glow is the post-process bloom now",
        );
        // 6 verts per dense segment (two triangles) × a SINGLE samples/segment
        // const shared by vs_main + dense_point: MUST match the
        // `vertices_per_quad` / `samples_per_segment` literals in
        // shader.rs::draw_bars_and_lines or the shader walks past its geometry.
        assert!(
            LINES.contains("vertex_index / 6u")
                && LINES.contains("const LINES_SAMPLES_PER_SEGMENT: i32 = 16;"),
            "lines.wgsl vertex walk drifted from 6 verts/quad × 16 samples/segment",
        );
    }

    /// Scope got the same SDF-stroke + bloom-glow rework as Lines (closed ring).
    /// Pin its load-bearing pieces too, and the CPU↔GPU vertex-count interlock:
    /// scope walks 6 verts/segment over SCOPE_SP samples, and shader.rs's scope
    /// draw must agree (total_samples * 6). A drift renders a garbage ring.
    #[test]
    fn scope_wgsl_uses_sdf_stroke_not_folding_ribbon() {
        const SCOPE: &str = include_str!("shaders/scope.wgsl");
        assert!(
            SCOPE.contains("fn sd_segment(") && SCOPE.contains("fn joint_miter("),
            "scope.wgsl is missing the SDF-stroke helpers (sd_segment / joint_miter)",
        );
        assert!(
            SCOPE.contains("sd_segment(input.frag_pos, input.seg_a, input.seg_b)"),
            "scope.wgsl fragment is not computing coverage from sd_segment",
        );
        assert!(
            !SCOPE.contains("distance_to_center") && !SCOPE.contains("halo_coverage"),
            "scope.wgsl still references the folding-ribbon / in-shader-halo path \
             the SDF stroke + bloom glow replaced",
        );
        // 6 verts/segment × SCOPE_SP=12: MUST match shader.rs::draw_bars_and_lines'
        // scope branch (total_samples * 6 over SCOPE_SAMPLES_PER_SEGMENT) or the
        // shader walks past its geometry.
        assert!(
            SCOPE.contains("vertex_index / 6u") && SCOPE.contains("const SCOPE_SP: i32 = 12;"),
            "scope.wgsl vertex walk drifted from 6 verts/quad × SCOPE_SP=12 samples/segment",
        );
    }
}

#[cfg(test)]
mod wgsl_config_identity_tests {
    use iced::wgpu::naga;

    /// Extract the `struct Config { … }` block from a WGSL source, strip
    /// line comments + whitespace, and return the remaining field lines
    /// joined by newlines.
    ///
    /// Comments are removed so the assertion checks the field structure
    /// only — Lane 2's visualizer-dedup work touches `gradient_mode` and
    /// `lines_gradient_mode` doc comments asymmetrically between the
    /// two shaders, and we don't want comment drift to fail the check.
    /// The Rust-side `VisualizerConfig` (shader.rs) is the byte-layout
    /// source of truth; this test catches a field drift between the
    /// two WGSL mirrors.
    fn extract_config_block(src: &str) -> String {
        let start = src
            .find("struct Config {")
            .expect("WGSL must contain `struct Config {`");
        let tail = &src[start..];
        let end = tail
            .find('}')
            .expect("WGSL struct Config must close with `}`")
            + 1;
        let block = &tail[..end];
        block
            .lines()
            .map(|line| line.split("//").next().unwrap_or("").trim())
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[test]
    fn wgsl_config_blocks_declare_identical_fields() {
        const BARS: &str = include_str!("shaders/bars.wgsl");
        const LINES: &str = include_str!("shaders/lines.wgsl");
        const SCOPE: &str = include_str!("shaders/scope.wgsl");
        let bars_cfg = extract_config_block(BARS);
        let lines_cfg = extract_config_block(LINES);
        let scope_cfg = extract_config_block(SCOPE);
        let horizon_cfg = extract_config_block(include_str!("shaders/horizon.wgsl"));
        assert_eq!(
            bars_cfg, horizon_cfg,
            "WGSL Config block in horizon.wgsl must declare identical fields to bars.wgsl. \
             It binds the same uniform buffer; a drift reinterprets memory."
        );
        let tunnel_cfg = extract_config_block(include_str!("shaders/tunnel.wgsl"));
        assert_eq!(
            bars_cfg, tunnel_cfg,
            "WGSL Config block in tunnel.wgsl must declare identical fields to bars.wgsl. \
             It binds the same uniform buffer; a drift reinterprets memory."
        );
        assert_eq!(
            bars_cfg, lines_cfg,
            "WGSL Config blocks in bars.wgsl + lines.wgsl must declare identical fields. \
             The Rust-side VisualizerConfig (shader.rs) is the byte-layout source of truth; \
             both shaders must mirror its field list verbatim or the bytemuck cast UB-fails."
        );
        assert_eq!(
            bars_cfg, scope_cfg,
            "WGSL Config block in scope.wgsl must declare identical fields to bars.wgsl. \
             All three shaders share the same bytemuck::Pod uniform; a drift reinterprets memory."
        );
    }

    /// Every field of the shaders' `Config` is read from the byte the Rust
    /// `VisualizerConfig` (shader.rs) holds it at. A field added there goes
    /// into this list too. The other shaders' blocks are held to bars.wgsl's by
    /// `wgsl_config_blocks_declare_identical_fields`.
    #[test]
    fn wgsl_config_field_names_match_rust_struct() {
        macro_rules! offsets {
            ($($field:ident),* $(,)?) => {
                [$((
                    stringify!($field),
                    std::mem::offset_of!(super::shader::VisualizerConfig, $field),
                )),*]
            };
        }
        let rust = offsets![
            bar_count,
            mode,
            border_width,
            peak_enabled,
            peak_thickness,
            peak_alpha,
            line_thickness,
            bar_width,
            bar_spacing,
            edge_spacing,
            time,
            led_bars,
            led_segment_height,
            led_border_opacity,
            border_opacity,
            gradient_mode,
            peak_gradient_mode,
            peak_mode,
            peak_hold_time,
            peak_fade_time,
            flash_count,
            bar_depth_3d,
            gradient_orientation,
            average_energy,
            global_opacity,
            lines_outline_thickness,
            lines_outline_opacity,
            lines_animation_speed,
            lines_gradient_mode,
            lines_fill_opacity,
            lines_mirror,
            lines_glow_intensity,
            lines_style,
            bars_flash_intensity,
            scope_radius,
            scope_sensitivity,
            flash_data,
        ];
        let module = naga::front::wgsl::parse_str(include_str!("shaders/bars.wgsl"))
            .unwrap_or_else(|e| panic!("{e}"));
        let config = module
            .types
            .iter()
            .find_map(|(_, ty)| match &ty.inner {
                naga::TypeInner::Struct { members, .. } if ty.name.as_deref() == Some("Config") => {
                    Some(members)
                }
                _ => None,
            })
            .expect("bars.wgsl has a `struct Config`");
        let shader: Vec<_> = config
            .iter()
            .map(|m| (m.name.as_deref().unwrap_or_default(), m.offset as usize))
            .collect();
        assert_eq!(
            shader, rust,
            "a field of bars.wgsl's Config is not at its byte in VisualizerConfig: the shader \
             would read another setting's number"
        );
    }

    /// Strip `//` line comments + blank lines and trim each remaining line, so
    /// two shaders' copies of a snippet compare equal when only comments differ.
    fn normalize_wgsl(src: &str) -> String {
        src.lines()
            .map(|line| line.split("//").next().unwrap_or("").trim())
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// Extract `fn <name>(…) { … }` (balanced braces) from a WGSL source and
    /// normalize it. Panics if the function is missing or never closes.
    fn extract_fn(src: &str, name: &str) -> String {
        let start = src
            .find(&format!("fn {name}("))
            .unwrap_or_else(|| panic!("WGSL missing `fn {name}(`"));
        let rest = &src[start..];
        let open = rest
            .find('{')
            .unwrap_or_else(|| panic!("`fn {name}` has no opening brace"));
        let mut depth = 0i32;
        let mut end = None;
        for (i, c) in rest[open..].char_indices() {
            match c {
                '{' => depth += 1,
                '}' => {
                    depth -= 1;
                    if depth == 0 {
                        end = Some(open + i + c.len_utf8());
                        break;
                    }
                }
                _ => {}
            }
        }
        let end = end.unwrap_or_else(|| panic!("`fn {name}` body never closes"));
        normalize_wgsl(&rest[..end])
    }

    /// Extract `const <NAME> … ;` from a WGSL source and normalize it.
    fn extract_const(src: &str, name: &str) -> String {
        let start = src
            .find(&format!("const {name}"))
            .unwrap_or_else(|| panic!("WGSL missing `const {name}`"));
        let rest = &src[start..];
        let end = rest
            .find(';')
            .unwrap_or_else(|| panic!("`const {name}` has no `;`"))
            + 1;
        normalize_wgsl(&rest[..end])
    }

    /// scope.wgsl copies the Lines mode's gradient + glow helpers verbatim (WGSL
    /// has no include mechanism). Nothing else pins those copies, so a future
    /// edit to one and not the other would silently diverge the two modes' look.
    /// This asserts each shared helper + constant is byte-identical (comments
    /// aside) across lines.wgsl and scope.wgsl. If it fails, mirror the change
    /// from lines.wgsl (the source of truth) into scope.wgsl.
    #[test]
    fn wgsl_shared_helpers_match_between_lines_and_scope() {
        const LINES: &str = include_str!("shaders/lines.wgsl");
        const SCOPE: &str = include_str!("shaders/scope.wgsl");

        const SHARED_FNS: &[&str] = &[
            "catmull_rom",
            "get_gradient_color_animated",
            "get_gradient_color_static",
            "get_gradient_color_by_position",
            "get_gradient_color_by_height",
            "get_gradient_color_wave",
            "get_lines_gradient_color",
            "lines_glow_radius",
            "lines_glow_extent",
            // SDF-stroke helpers, copied verbatim into both shaders.
            "sd_segment",
            "corner_to_quad",
            "joint_miter",
        ];
        for name in SHARED_FNS {
            assert_eq!(
                extract_fn(LINES, name),
                extract_fn(SCOPE, name),
                "WGSL helper `fn {name}` drifted between lines.wgsl and scope.wgsl. \
                 scope.wgsl copies it verbatim from lines.wgsl; mirror any edit into both."
            );
        }

        const SHARED_CONSTS: &[&str] = &[
            "LINES_PALETTE_SEGMENTS_STATIC",
            "LINES_PALETTE_SEGMENTS_LOOPED",
            "LINES_PALETTE_INDEX_TAIL",
            "LINES_PALETTE_INDEX_MOD",
            "LINES_GLOW_MIN_RADIUS",
            "LINES_GLOW_MAX_RADIUS",
            "LINES_GLOW_EXTENT_MULT",
        ];
        for name in SHARED_CONSTS {
            assert_eq!(
                extract_const(LINES, name),
                extract_const(SCOPE, name),
                "WGSL constant `{name}` drifted between lines.wgsl and scope.wgsl."
            );
        }
    }

    /// The Tunnel sizes and centres its rings exactly as scope.wgsl sizes the
    /// live ring, so the tunnel's mouth stays under the ring at every Radius,
    /// Glow and Line Thickness. tunnel.wgsl copies the helpers verbatim.
    #[test]
    fn wgsl_tunnel_ring_geometry_matches_scope() {
        const SCOPE: &str = include_str!("shaders/scope.wgsl");
        const TUNNEL: &str = include_str!("shaders/tunnel.wgsl");
        for name in [
            "lines_glow_radius",
            "lines_glow_extent",
            "ring_available_radius",
        ] {
            assert_eq!(
                extract_fn(SCOPE, name),
                extract_fn(TUNNEL, name),
                "WGSL helper `fn {name}` drifted between scope.wgsl and tunnel.wgsl."
            );
        }
        for name in [
            "SCOPE_RADIUS_MIN",
            "SCOPE_RADIUS_MAX",
            "LINES_GLOW_MIN_RADIUS",
            "LINES_GLOW_MAX_RADIUS",
            "LINES_GLOW_EXTENT_MULT",
        ] {
            assert_eq!(
                extract_const(SCOPE, name),
                extract_const(TUNNEL, name),
                "WGSL constant `{name}` drifted between scope.wgsl and tunnel.wgsl."
            );
        }
    }
}

#[cfg(test)]
mod wgsl_compile_tests {
    //! Headless WGSL compile gate. wgpu parses + validates each shader with naga
    //! inside `create_shader_module` at first paint, so without these a WGSL typo
    //! passes fmt/clippy/test/build and panics the running app instead. naga is
    //! reached through iced's wgpu re-export (no extra dependency), and each test
    //! feeds it the exact source `pipeline.rs` compiles.
    use iced::wgpu::naga;

    const PIPELINE_RS: &str = include_str!("pipeline.rs");

    /// Parse + validate `src` the way wgpu-core does (`ValidationFlags::all()`),
    /// panicking with naga's span-annotated diagnostic so the failure names the
    /// shader and points at the offending line.
    fn validate_wgsl(name: &str, src: &str) {
        let module = naga::front::wgsl::parse_str(src).unwrap_or_else(|e| {
            panic!(
                "{name}: WGSL parse error\n{}",
                e.emit_to_string_with_path(src, name)
            )
        });
        // Empty capabilities: iced requests no device features (bar an optional
        // SHADER_F16), so every naga capability is adapter-dependent; the empty
        // set is the floor the shaders can rely on across all adapters.
        naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::empty(),
        )
        .validate(&module)
        .unwrap_or_else(|e| {
            panic!(
                "{name}: WGSL validation error\n{}",
                e.emit_to_string_with_path(src, name)
            )
        });
    }

    /// The MSAA blit shader is an inline raw string in `pipeline.rs`, not a file.
    /// Slice it out of the same source so the test sees the exact bytes handed to
    /// `create_shader_module`, with no copy to drift.
    fn inline_blit_wgsl() -> &'static str {
        let label = PIPELINE_RS
            .find("\"visualizer blit shader\"")
            .expect("pipeline.rs must label the blit shader module");
        let rest = &PIPELINE_RS[label..];
        let start = rest
            .find("r#\"")
            .expect("blit shader source must be an r#\"…\"# literal")
            + "r#\"".len();
        let len = rest[start..]
            .find("\"#")
            .expect("blit shader raw string never closes");
        &rest[start..start + len]
    }

    /// Shader files `pipeline.rs` loads via `include_str!`, each gated below.
    const FILE_SHADERS: &[&str] = &[
        "bars",
        "lines",
        "scope",
        "particles",
        "horizon",
        "tunnel",
        "reflection",
        "bloom",
        "echo",
        "crt",
    ];

    /// Every `create_shader_module` call in pipeline.rs must have a compile test
    /// here: the file shaders above plus the inline blit. A new shader module
    /// without a gate fails this count first.
    #[test]
    fn wgsl_gate_covers_every_pipeline_shader_module() {
        for name in FILE_SHADERS {
            assert!(
                PIPELINE_RS.contains(&format!("\"shaders/{name}.wgsl\"")),
                "pipeline.rs no longer loads shaders/{name}.wgsl — update FILE_SHADERS",
            );
        }
        assert_eq!(
            PIPELINE_RS.matches("create_shader_module(").count(),
            FILE_SHADERS.len() + 1,
            "pipeline.rs compiles a shader module with no WGSL compile test — add a \
             `*_wgsl_compiles` test and a FILE_SHADERS entry for it",
        );
    }

    #[test]
    fn bars_wgsl_compiles() {
        validate_wgsl("bars.wgsl", include_str!("shaders/bars.wgsl"));
    }

    #[test]
    fn lines_wgsl_compiles() {
        validate_wgsl("lines.wgsl", include_str!("shaders/lines.wgsl"));
    }

    #[test]
    fn scope_wgsl_compiles() {
        validate_wgsl("scope.wgsl", include_str!("shaders/scope.wgsl"));
    }

    #[test]
    fn reflection_wgsl_compiles() {
        validate_wgsl("reflection.wgsl", include_str!("shaders/reflection.wgsl"));
    }

    #[test]
    fn horizon_wgsl_compiles() {
        validate_wgsl("horizon.wgsl", include_str!("shaders/horizon.wgsl"));
    }

    #[test]
    fn tunnel_wgsl_compiles() {
        validate_wgsl("tunnel.wgsl", include_str!("shaders/tunnel.wgsl"));
    }

    #[test]
    fn particles_wgsl_compiles() {
        validate_wgsl("particles.wgsl", include_str!("shaders/particles.wgsl"));
    }

    #[test]
    fn bloom_wgsl_compiles() {
        validate_wgsl("bloom.wgsl", include_str!("shaders/bloom.wgsl"));
    }

    #[test]
    fn echo_wgsl_compiles() {
        validate_wgsl("echo.wgsl", include_str!("shaders/echo.wgsl"));
    }

    #[test]
    fn crt_wgsl_compiles() {
        validate_wgsl("crt.wgsl", include_str!("shaders/crt.wgsl"));
    }

    #[test]
    fn blit_wgsl_compiles() {
        validate_wgsl("pipeline.rs (inline blit)", inline_blit_wgsl());
    }
}

#[cfg(test)]
mod build_shader_params_tests {
    //! Output pinning for `Visualizer::build_shader_params`.
    //!
    //! Constructs a Visualizer with a known config + default theme colors
    //! and asserts a handful of specific field outputs on the returned
    //! `ShaderParams`. Pins the unit conversions (ms → seconds, percent →
    //! ratio) and the routing of cfg-vs-colors-vs-self fields so a future
    //! agent who reorders the helper sees the assertions fail before the
    //! UI flickers.
    use std::sync::Arc;

    use parking_lot::RwLock;

    use super::*;
    use crate::visualizer_config::{ThemeBarColors, VisualizerConfig};

    #[test]
    fn build_shader_params_routes_known_fields() {
        // Known config — adjust a few fields away from default so the
        // assertions cannot accidentally pass on a wrong source.
        let mut cfg = VisualizerConfig::default();
        cfg.bars.border_width = 3.5;
        cfg.bars.peak_height_ratio = 80; // → 0.8 ratio
        cfg.bars.peak_hold_time = 1234; // → 1.234 s
        cfg.bars.peak_fade_time = 500; // → 0.5 s
        cfg.bars.led_bars = true;
        cfg.opacity = 0.42;
        cfg.lines.mirror = true;
        cfg.lines.glow_intensity = 0.7;
        cfg.bars.flash_intensity = 0.9;
        // Distinct per-mode trails/echo so the mode-routing assertions below
        // cannot pass on a wrong source (a Bars/Lines/Scope swap) or on an
        // always-zero regression.
        cfg.bars.trails = 0.25;
        cfg.bars.echo = 0.6;
        cfg.lines.trails = 0.5;
        cfg.lines.echo = 0.7;
        cfg.scope.trails = 0.9;
        cfg.scope.echo = 0.1;
        // Opposite Reflection / Horizon per mode, so a Bars/Lines swap fails.
        cfg.bars.reflection = true;
        cfg.lines.horizon = true;

        let shared = Arc::new(RwLock::new(cfg.clone()));
        let viz = Visualizer::new(64, shared.clone(), Default::default());
        let colors = ThemeBarColors::default();
        let params = viz.build_shader_params(&cfg, &colors);

        // cfg-routed (cfg.bars.*)
        assert!((params.border_width - 3.5).abs() < 1e-6);
        assert!((params.peak_thickness - 0.80).abs() < 1e-6);
        assert!((params.peak_hold_time - 1.234).abs() < 1e-6);
        assert!((params.peak_fade_time - 0.5).abs() < 1e-6);
        assert!(params.led_bars);

        // cfg-routed (cfg.opacity / cfg.lines.*)
        assert!((params.global_opacity - 0.42).abs() < 1e-6);
        assert!(params.lines_mirror);
        assert!((params.lines_glow_intensity - 0.7).abs() < 1e-6);
        assert!((params.bars_flash_intensity - 0.9).abs() < 1e-6);

        // Per-mode trails/echo routing. A fresh Visualizer defaults to Bars
        // mode, so it must source the Bars values (not Lines/Scope, not zero).
        assert!((params.trails - 0.25).abs() < 1e-6);
        assert!((params.echo - 0.6).abs() < 1e-6);
        assert!(params.reflection && !params.horizon);

        // Lines mode must source cfg.lines.*; Scope mode must source cfg.scope.*.
        let lines_params = Visualizer::new(64, shared.clone(), Default::default())
            .mode(VisualizationMode::Lines)
            .build_shader_params(&cfg, &colors);
        assert!((lines_params.trails - 0.5).abs() < 1e-6);
        assert!((lines_params.echo - 0.7).abs() < 1e-6);
        assert!(!lines_params.reflection && lines_params.horizon);

        let scope_params = Visualizer::new(64, shared, Default::default())
            .mode(VisualizationMode::Scope)
            .build_shader_params(&cfg, &colors);
        assert!((scope_params.trails - 0.9).abs() < 1e-6);
        assert!((scope_params.echo - 0.1).abs() < 1e-6);
        assert!(
            !scope_params.reflection && !scope_params.horizon,
            "Bars / Lines only"
        );

        // colors-routed — peak/bar gradient palettes must be padded to 8.
        assert_eq!(params.gradient_colors.len(), 8);
        assert_eq!(params.peak_gradient_colors.len(), 8);

        // self-routed: Visualizer::new defaults peak_enabled=true,
        // peak_alpha=1.0, peak_color=TRANSPARENT.
        assert!(params.peak_enabled);
        assert!((params.peak_alpha - 1.0).abs() < 1e-6);
        assert_eq!(params.peak_color, iced::Color::TRANSPARENT);
        assert!(params.headroom.abs() < 1e-6, "no headroom unless asked");
        let lifted = Visualizer::new(64, Arc::new(RwLock::new(cfg.clone())), Default::default())
            .headroom(12.0)
            .build_shader_params(&cfg, &colors);
        assert!((lifted.headroom - 12.0).abs() < 1e-6);
    }

    /// The Horizon's headroom follows the active mode's own toggles: the
    /// scene's share of the band, none without the Horizon or outside
    /// Bars / Lines.
    #[test]
    fn horizon_headroom_sizes_off_the_active_modes_scene() {
        let mut cfg = VisualizerConfig::default();
        cfg.lines.horizon = true;
        cfg.lines.reflection = true;
        cfg.bars.horizon = true;
        cfg.scope.tunnel = true;
        let shared = Arc::new(RwLock::new(cfg));
        let viz = |mode| Visualizer::new(64, shared.clone(), Default::default()).mode(mode);

        let bars = viz(VisualizationMode::Bars).horizon_headroom(200.0);
        assert!((bars - 200.0 * horizon::HEADROOM).abs() < 1e-4);
        let lines = viz(VisualizationMode::Lines).horizon_headroom(200.0);
        assert!(
            (lines - 200.0 * WATER_LINE * horizon::HEADROOM).abs() < 1e-4,
            "Reflection leaves the scene only the band above the waterline"
        );
        assert_eq!(viz(VisualizationMode::Scope).horizon_headroom(200.0), 0.0);
        assert_eq!(
            viz(VisualizationMode::Milkdrop).horizon_headroom(200.0),
            0.0
        );

        shared.write().bars.horizon = false;
        assert_eq!(viz(VisualizationMode::Bars).horizon_headroom(200.0), 0.0);
    }

    /// A thumbnail's ring is drawn alone, whatever figures are on.
    #[test]
    fn a_miniature_scope_is_its_ring() {
        let mut cfg = VisualizerConfig::default();
        cfg.scope.tunnel = true;
        cfg.scope.particles = true;
        cfg.scope.fill_opacity = 0.5;
        cfg.scope.echo = 1.0;
        cfg.scope.glow_intensity = 1.0;
        let shared = Arc::new(RwLock::new(cfg.clone()));
        let scope = Visualizer::new(64, shared, Default::default())
            .mode(VisualizationMode::Scope)
            .miniature();
        let params = scope.build_shader_params(&cfg, &ThemeBarColors::default());
        assert!(!params.scope_tunnel && !params.scope_particles);
        assert_eq!((params.echo, params.lines_glow_intensity), (0.0, 0.0));
        assert_eq!(
            params.lines_fill_opacity, 0.0,
            "the Tunnel hides the Fill, drawn or not"
        );
    }

    /// Behind text neither the water nor the Horizon is drawn: both cover the
    /// ground past the strength the text was measured against.
    #[test]
    fn a_plain_visualizer_draws_no_water_and_no_horizon() {
        let mut cfg = VisualizerConfig::default();
        cfg.lines.horizon = true;
        cfg.lines.reflection = true;
        let shared = Arc::new(RwLock::new(cfg.clone()));
        let lines = Visualizer::new(64, shared, Default::default())
            .mode(VisualizationMode::Lines)
            .plain();
        let params = lines.build_shader_params(&cfg, &ThemeBarColors::default());
        assert!(!params.reflection && !params.horizon);
        // One share for the finished picture, over the Opacity setting: a
        // share of each coat added up past it wherever two lay on each other.
        cfg.opacity = 0.8;
        let params = lines
            .clone()
            .strength(0.25)
            .build_shader_params(&cfg, &ThemeBarColors::default());
        assert_eq!((params.global_opacity, params.scene_strength), (0.8, 0.25));
        assert_eq!(lines.horizon_headroom(200.0), 0.0);
    }

    /// A canvas in a scaled parent is laid out at its own size and drawn at
    /// the parent's: what is sized off the layout follows the drawn one.
    #[test]
    fn a_scaled_canvas_sizes_the_line_by_what_is_drawn() {
        use iced::widget::shader::Program;
        let cfg = VisualizerConfig::default();
        let shared = Arc::new(RwLock::new(cfg.clone()));
        let thickness = |scale: f32| {
            let lines = Visualizer::new(64, shared.clone(), Default::default())
                .mode(VisualizationMode::Lines)
                .drawn_at(scale);
            let params = lines.build_shader_params(&cfg, &ThemeBarColors::default());
            let drawn = Program::<()>::draw(
                &shader::ShaderVisualizer::new(lines.state.clone(), lines.mode, params),
                &(),
                iced::mouse::Cursor::Unavailable,
                iced::Rectangle::with_size(iced::Size::new(300.0, 100.0)),
            );
            match drawn {
                shader::VisualizerDraw::Scene(scene) => scene.config.line_thickness,
                shader::VisualizerDraw::Spill => unreachable!("a visualizer draws its scene"),
            }
        };
        assert!(thickness(1.0) > 0.0);
        assert_eq!(thickness(2.0), 2.0 * thickness(1.0));
    }

    /// Over the cover the Reflection's water may hang below the band, which
    /// leaves the scene up to the whole band, so the Horizon sizes its
    /// headroom for that; the floor reaches the primitive with the params.
    #[test]
    fn a_spilling_reflection_sizes_the_headroom_for_the_whole_band() {
        let mut cfg = VisualizerConfig::default();
        cfg.lines.horizon = true;
        cfg.lines.reflection = true;
        let shared = Arc::new(RwLock::new(cfg.clone()));
        let lines = Visualizer::new(64, shared.clone(), Default::default())
            .mode(VisualizationMode::Lines)
            .spill_floor(900.0);

        assert!((lines.horizon_headroom(200.0) - 200.0 * horizon::HEADROOM).abs() < 1e-4);
        let params = lines.build_shader_params(&cfg, &ThemeBarColors::default());
        assert_eq!(params.spill_floor, Some(900.0));

        let in_band =
            Visualizer::new(64, shared, Default::default()).mode(VisualizationMode::Lines);
        assert_eq!(
            in_band
                .build_shader_params(&cfg, &ThemeBarColors::default())
                .spill_floor,
            None,
            "no floor, no spill (the bottom band)"
        );
    }

    /// Scope's Tunnel rides `scope_tunnel`, and while it is on the ring's
    /// radial Fill is dropped (the tunnel is the ring's interior); off, the
    /// Fill passes through.
    #[test]
    fn scope_tunnel_routes_and_hides_the_fill() {
        let mut cfg = VisualizerConfig::default();
        cfg.scope.fill_opacity = 0.6;
        cfg.scope.tunnel = true;
        let shared = Arc::new(RwLock::new(cfg.clone()));
        let colors = ThemeBarColors::default();
        let scope = Visualizer::new(64, shared, Default::default()).mode(VisualizationMode::Scope);

        let on = scope.build_shader_params(&cfg, &colors);
        assert!(on.scope_tunnel);
        assert_eq!(on.lines_fill_opacity, 0.0, "the tunnel replaces the fill");

        cfg.scope.tunnel = false;
        let off = scope.build_shader_params(&cfg, &colors);
        assert!(!off.scope_tunnel);
        assert!((off.lines_fill_opacity - 0.6).abs() < 1e-6);
    }
}

#[cfg(test)]
mod fft_shutdown_guard_tests {
    //! Pins the FFT-thread lifecycle invariant established by audit
    //! item #7: each `Visualizer` shares one `Arc<FftShutdownGuard>`,
    //! and the guard's `Drop` is the kill switch. Per-frame clones
    //! (e.g. `app_view.rs`'s builder pattern) bump the Arc refcount,
    //! so shutdown only fires once the LAST `Visualizer` clone drops.
    use std::sync::{Arc, atomic::Ordering};

    use parking_lot::RwLock;

    use super::*;
    use crate::visualizer_config::VisualizerConfig;

    fn build_visualizer() -> Visualizer {
        let shared: SharedVisualizerConfig = Arc::new(RwLock::new(VisualizerConfig::default()));
        Visualizer::new(192, shared, Default::default())
    }

    #[test]
    fn last_visualizer_drop_stops_fft_thread() {
        let viz = build_visualizer();
        let running = viz.state.fft_thread_running_handle();
        assert!(running.load(Ordering::Relaxed));

        drop(viz);

        // Last (and only) clone dropped → guard's Drop fires
        // synchronously: store(false) + join — flag observably false.
        assert!(!running.load(Ordering::Relaxed));
    }

    #[test]
    fn intermediate_clone_drop_keeps_fft_thread_running() {
        // Models the per-frame `self.visualizer.clone().mode(...)…` builder clone in app_view's view():
        // the builder clone drops at end of frame while `self.visualizer`
        // still owns the original. Shutdown must wait until the original
        // also drops.
        let viz = build_visualizer();
        let running = viz.state.fft_thread_running_handle();

        let viz_builder_clone = viz.clone();
        drop(viz_builder_clone);

        assert!(
            running.load(Ordering::Relaxed),
            "Intermediate Visualizer clone drop must NOT flip the flag — \
             Arc<FftShutdownGuard> refcount is still > 0",
        );

        drop(viz);
        assert!(!running.load(Ordering::Relaxed));
    }

    #[test]
    fn dropping_visualizer_state_clone_does_not_stop_fft_thread() {
        // Models per-frame `view()` cloning `state` into `ShaderVisualizer`.
        // VisualizerState clones do NOT carry the shutdown guard, so their
        // drop is always safe regardless of Visualizer's refcount.
        let viz = build_visualizer();
        let running = viz.state.fft_thread_running_handle();

        let state_clone = viz.state.clone();
        drop(state_clone);

        assert!(running.load(Ordering::Relaxed));
        drop(viz);
        assert!(!running.load(Ordering::Relaxed));
    }
}
