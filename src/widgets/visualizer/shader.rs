//! GPU Shader-based Visualizer
//!
//! Uses Iced's shader widget with wgpu for GPU-accelerated rendering.
//! This offloads rendering from the CPU, allowing smooth animations
//! even during other UI operations like slot list navigation.

// Global start time for animation - lazily initialized
use std::{
    sync::OnceLock,
    time::{Duration, Instant},
};

use iced::{
    Color, Rectangle, mouse, wgpu,
    widget::shader::{self, Viewport},
};

use super::{
    VisualizationMode,
    reflection::{REFLECTION_STRETCH, RIPPLE_SLOTS, WATER_LINE},
    state::VisualizerState,
};
static START_TIME: OnceLock<Instant> = OnceLock::new();

/// Where the visualizer stands in its canvas, in fractions of the canvas
/// height from the top: the Horizon's headroom, then the scene (the bars /
/// line), then with Reflection on the water below the waterline. The canvas
/// is the widget, plus the water a spilling Reflection hangs below it
/// ([`Self::spill`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct BandLayout {
    /// The headroom above the band (0 without the Horizon).
    top: f32,
    /// The scene: the band, or its part above the waterline.
    scene: f32,
    /// Logical px the canvas runs past the widget's bottom edge.
    spill: f32,
}

/// What lies under the scene in a [`BandLayout`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Water {
    /// No Reflection: the scene fills the band.
    Dry,
    /// The Reflection's water, free to hang up to `room` logical px below
    /// the widget (0 or less keeps it inside the band).
    Reflection { room: f32 },
}

impl BandLayout {
    /// A canvas `headroom` px of whose `canvas_h` px sit above the band.
    ///
    /// The Reflection's water takes `1 - WATER_LINE` of the band plus
    /// whatever room it hangs into, so the waterline sinks as the room grows
    /// and reaches the widget's bottom edge, the scene filling the band, once
    /// the room holds a whole reflection. Any more room stays unused.
    pub(super) fn new(headroom: f32, canvas_h: f32, water: Water) -> Self {
        let canvas_h = canvas_h.max(1.0);
        let band = canvas_h - headroom.clamp(0.0, canvas_h);
        let (scene, spill) = match water {
            Water::Dry => (band, 0.0),
            Water::Reflection { room } => {
                let spill = room.clamp(0.0, band * (1.0 - WATER_LINE) / WATER_LINE);
                ((band + spill) * WATER_LINE, spill)
            }
        };
        let total = canvas_h + spill;
        Self {
            top: (canvas_h - band) / total,
            scene: scene / total,
            spill,
        }
    }

    /// The scene's bottom edge: the waterline when Reflection is on.
    pub(super) fn water_line(self) -> f32 {
        (self.top + self.scene).min(1.0)
    }

    /// Logical px the canvas runs past the widget's bottom edge: the water a
    /// spilling Reflection hangs below it (0 when it stays in the band).
    pub(super) fn spill(self) -> f32 {
        self.spill
    }

    /// Inside a canvas rect `[x, y, w, h]`: the backdrop's rect (headroom +
    /// scene, so the Horizon's far rows can crest above the band) and the
    /// scene's (where the bars / line lay out).
    pub(super) fn rects(self, [x, y, w, h]: [f32; 4]) -> ([f32; 4], [f32; 4]) {
        (
            [x, y, w, h * self.water_line()],
            [x, y + h * self.top, w, h * self.scene],
        )
    }

    /// Texture rows of a `tex_h`-row canvas the backdrop and scene cover.
    fn rows(self, tex_h: u32) -> u32 {
        ((tex_h as f32 * self.water_line()).round() as u32).clamp(1, tex_h.max(1))
    }
}

impl Default for BandLayout {
    fn default() -> Self {
        Self {
            top: 0.0,
            scene: 1.0,
            spill: 0.0,
        }
    }
}

/// Put a Bars layout on the target's pixel grid: `[x, y]` are the target px
/// one logical px covers (the scale factor, Interface Scale included). The
/// layout comes in logical px, so at a zoom like 160% a 1 px border is 1.6
/// target px and a 2 px gap 3.2: every edge falls at its own fraction of a
/// pixel and rounds its own way, and the borders and gaps draw a pixel wider
/// on some bars than on others. Here each size becomes a whole number of
/// target px (a border at least one), the bar width gives pixels back when
/// the rounded layout would overrun the canvas, and the edge recentres the
/// bars. bars.wgsl rounds the heights onto the same grid
/// (`Uniforms::pixel_grid`).
fn snap_bars_to_grid(config: &mut VisualizerConfig, canvas_w: f32, [sx, sy]: [f32; 2]) {
    if sx <= 0.0 || sy <= 0.0 || config.bar_count == 0 {
        return;
    }
    let whole = |logical: f32, scale: f32| (logical * scale).round().max(0.0);
    let border = if config.border_width > 0.0 {
        whole(config.border_width, sx).max(1.0)
    } else {
        0.0
    };
    let spacing = whole(config.bar_spacing, sx);
    // Fill to fill, as `led_segment_gap()` in bars.wgsl measures it.
    let gap = spacing + border;
    let n = config.bar_count as f32;
    let canvas = (canvas_w * sx).floor();
    // The edges keep room for the bar spacing and the outer borders.
    let fits = ((canvas - (n - 1.0) * gap - 2.0 * spacing.max(border)) / n).floor();
    let bar = whole(config.bar_width, sx).min(fits).max(1.0);
    let edge = ((canvas - n * bar - (n - 1.0) * gap) / 2.0)
        .floor()
        .max(0.0);

    config.border_width = border / sx;
    config.bar_spacing = spacing / sx;
    config.bar_width = bar / sx;
    config.edge_spacing = edge / sx;
    config.led_segment_height = whole(config.led_segment_height, sy).max(1.0) / sy;
    if config.bar_depth_3d > 0.0 {
        config.bar_depth_3d = whole(config.bar_depth_3d, sx).max(1.0) / sx;
    }
}

/// An LED segment's height in logical px: `share` of the bars' full height
/// (`scene_h`), so a column holds about as many LEDs in a small window as in
/// a fullscreen one, where a fixed pixel height drew a few chunky LEDs in the
/// one and a column of thin stripes in the other. [`snap_bars_to_grid`] then
/// rounds it to whole target px, at least one.
fn led_segment_height(share: f32, scene_h: f32) -> f32 {
    (share * scene_h).max(0.0)
}

/// The offscreen targets' size in target px: the canvas (`width` x
/// `canvas_h` logical px) scaled and rounded up to whole px.
fn offscreen_size(width: f32, canvas_h: f32, scale: f32) -> (u32, u32) {
    (
        (width * scale).ceil() as u32,
        (canvas_h * scale).ceil() as u32,
    )
}

/// The nudge iced applies before rounding a clip rect onto the pixel grid
/// (`iced_wgpu::nudge::NUDGE`), so the spill snaps its rows exactly the way
/// iced snapped the scene's clip.
const SNAP_NUDGE: f32 = 0.001;

/// `rect` (logical px) scaled to the target and snapped the way iced snaps a
/// primitive's clip bounds.
fn snap_to_target(rect: Rectangle, scale: f32) -> Option<Rectangle<u32>> {
    (rect * scale + iced::Vector::new(SNAP_NUDGE, SNAP_NUDGE)).snap()
}

/// The target px both halves of a spilling canvas share as their viewport
/// origin: the top-left corner of the scene's clip, which iced snaps from
/// the widget's bounds and the scene's render reads back as `clip_bounds`.
fn spill_origin(bounds: &Rectangle, scale: f32) -> [f32; 2] {
    snap_to_target(*bounds, scale).map_or([0.0; 2], |clip| [clip.x as f32, clip.y as f32])
}

/// The target rows (and the widget's columns) a spilling Reflection's water
/// covers: from the row where the scene's clip ends down through `spill`
/// logical px more, clamped to the `target`. `None` when nothing is left.
fn spill_scissor(
    bounds: &Rectangle,
    spill: f32,
    scale: f32,
    target: iced::Size<u32>,
) -> Option<Rectangle<u32>> {
    let clip = snap_to_target(*bounds, scale)?;
    let canvas = snap_to_target(
        Rectangle {
            height: bounds.height + spill,
            ..*bounds
        },
        scale,
    )?;
    let top = clip.y + clip.height;
    let bottom = (canvas.y + canvas.height).min(target.height);
    let right = (clip.x + clip.width).min(target.width);
    (bottom > top && right > clip.x).then(|| Rectangle {
        x: clip.x,
        y: top,
        width: right - clip.x,
        height: bottom - top,
    })
}

fn get_elapsed_time() -> f32 {
    let start = START_TIME.get_or_init(Instant::now);
    start.elapsed().as_secs_f32()
}

/// Soft-knee brightness cutoff for the bloom bright-pass (premultiplied luma).
/// Only scene pixels brighter than this bleed a glow; tuned conservative so the
/// dark background and faint AA edges don't haze.
const BLOOM_THRESHOLD: f32 = 0.35;

/// Lines-mode glow is produced by blooming the thin crisp stroke (the analytic
/// in-shader halo spiked at sharp vertices). This maps the line's
/// `lines_glow_intensity` (0..1) onto the bloom composite strength — >1 so a full
/// glow reads as a strong neon halo through the half-res, soft-knee bloom.
const LINES_GLOW_BLOOM_GAIN: f32 = 3.2;

/// Number of separable-blur iterations for the Lines glow (the effect bloom uses
/// 1). Each extra iteration re-blurs the already-smooth half-res buffer, widening
/// the halo (~√N) while staying smooth — the streak-free way to make a thin line
/// glow reach far. Higher = wider/softer; cheap (half-res fullscreen passes).
const LINES_GLOW_BLUR_ITERATIONS: u32 = 4;

/// Bloom brightness cutoff for the Lines glow — much lower than the effect's
/// `BLOOM_THRESHOLD`. The effect's high cutoff (so dark backdrops don't haze)
/// makes the thin line glow SPOTTY: the half-res blur dilutes it on steep/diagonal
/// stretches below the cutoff, so only the brightest crests glow. The line scene
/// is transparent except the stroke itself, so a near-zero cutoff lets the whole
/// line glow evenly without hazing anything.
const LINES_GLOW_BLOOM_THRESHOLD: f32 = 0.06;

/// Pixel format for the motion-trail accumulator. It MUST be a float format,
/// not the 8-bit surface format: a multiplicative per-frame fade (`trail *=
/// decay`) on an 8-bit UNORM target has a rounding fixed point — `round(v *
/// 0.92) >= v` for any stored `v <= 6` — so dim pixels get stuck at ~1/255 and
/// never fade, leaving a permanent ghost of wherever the visualizer has been.
/// Rgba16Float has no such floor and is a blendable + filterable render target
/// on Vulkan/Metal/DX12 with no extra wgpu feature. The trail texture and the
/// trail fade/max pipelines must share this format.
pub(super) const TRAIL_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

/// Beat-reactive bloom: intensity = bloom_intensity * (dip_base + pump).
/// `dip_base` falls from 1.0 (reactivity 0 = steady glow at the configured
/// strength) toward BLOOM_DIP as reactivity rises, and `pump` surges on bass
/// drops (weighted heavily) plus a touch of any-transient beat. So at full
/// reactivity the glow dips between hits and blooms hard on the bass.
const BLOOM_DIP: f32 = 0.55;
const BLOOM_BEAT_GAIN: f32 = 0.35;
const BLOOM_BASS_GAIN: f32 = 0.85;

/// Echo (Milkdrop feedback) warp tuning. `decay` (persistence) = echo * MAX_DECAY.
/// The warp zooms slowly inward (BASE_ZOOM) and harder on bass (BASS_ZOOM), and
/// spins slowly (BASE_ROT rad/frame) and faster on the beat (BEAT_ROT) — both
/// audio terms scaled by beat reactivity.
const ECHO_MAX_DECAY: f32 = 0.94;
const ECHO_BASE_ZOOM: f32 = 0.012;
const ECHO_BASS_ZOOM: f32 = 0.04;
const ECHO_BASE_ROT: f32 = 0.005;
const ECHO_BEAT_ROT: f32 = 0.02;

/// Spline samples per ring segment for Scope mode. MUST match `SCOPE_SP` in
/// `shaders/scope.wgsl` — the CPU vertex count and the shader's vertex indexing
/// have to agree or the ring drops a segment / overdraws the seam.
const SCOPE_SAMPLES_PER_SEGMENT: u32 = 12;

/// Configuration passed to the GPU shader
#[derive(Debug, Clone, Copy)]
#[repr(C, align(16))]
pub(crate) struct VisualizerConfig {
    pub bar_count: u32,
    pub mode: u32, // 0 = bars, 1 = lines, 2 = scope
    pub border_width: f32,
    pub peak_enabled: u32,
    pub peak_thickness: f32,
    pub peak_alpha: f32,
    pub line_thickness: f32,
    pub bar_width: f32,               // Fixed bar width in pixels
    pub bar_spacing: f32,             // Fixed spacing between bars in pixels
    pub edge_spacing: f32,            // Edge spacing for centering bars in pixels
    pub time: f32,                    // Time in seconds for animation
    pub led_bars: u32,                // 0 = normal bars, 1 = LED segmented bars
    pub led_segment_height: f32,      // LED segment height in logical px (`prepare` sizes it)
    pub led_border_opacity: f32, // 0.0 = transparent, 1.0 = opaque (outline around each LED, LED mode)
    pub border_opacity: f32,     // 0.0 = transparent, 1.0 = opaque (bar outline, non-LED mode)
    pub gradient_mode: u32,      // 0=static, 2=wave, 3=drift, 4=swell, 5=pulse, 6=ripple (1 unused)
    pub peak_gradient_mode: u32, // 0=static, 1=cycle, 2=height, 3=match
    pub peak_mode: u32,          // 0=none, 1=fade, 2=fall, 3=fall_accel, 4=fall_fade
    pub peak_hold_time: f32,     // Time in seconds for peak to hold
    pub peak_fade_time: f32,     // Time in seconds for peak to fade (fade mode only)
    pub flash_count: u32,        // Number of bars (for flash data bounds checking)
    pub bar_depth_3d: f32,       // Isometric 3D depth in pixels (0 = flat)
    pub gradient_orientation: u32, // 0 = vertical, 1 = horizontal
    pub average_energy: f32,     // Average bar amplitude (0.0-1.0), computed CPU-side
    pub global_opacity: f32,     // Overall visualizer opacity (0.0-1.0)
    pub lines_outline_thickness: f32, // Lines mode: outline width in pixels (0 = disabled)
    pub lines_outline_opacity: f32, // Lines mode: outline alpha (0.0-1.0)
    pub lines_animation_speed: f32, // Lines mode: color cycling speed (0.05-1.0)
    pub lines_gradient_mode: u32, // Lines mode: 0=breathing, 1=static, 2=position, 3=height
    pub lines_fill_opacity: f32, // Lines mode: fill under curve (0.0 = disabled)
    pub lines_mirror: u32,       // Lines mode: 0=normal, 1=mirrored
    pub lines_glow_intensity: f32, // Lines mode: glow bloom (0.0 = disabled)
    pub lines_style: u32,        // Lines mode: 0=smooth, 1=angular, 2=stepped
    pub bars_flash_intensity: f32, // Bars mode: peak-flash bloom strength (0 = off)
    pub scope_radius: f32,       // Scope mode: mean ring radius as fraction of available space
    pub scope_sensitivity: f32,  // Scope mode: waveform swing / gain
    // (scope_radius + scope_sensitivity occupy the 8 bytes that were `_pad`, so
    // flash_data stays 16-byte aligned at offset 144 — size is unchanged.)
    // Flash intensities: one per bar (0.0-1.0), stored as vec4s for GPU efficiency
    // Up to 2048 bars = 512 vec4s
    pub flash_data: [[f32; 4]; 512], // 2048 bars max
}

unsafe impl bytemuck::Pod for VisualizerConfig {}
unsafe impl bytemuck::Zeroable for VisualizerConfig {}

// --- Byte-layout interlock: VisualizerConfig (Rust) <-> Config (bars.wgsl / lines.wgsl) ---
// bytemuck::Pod makes a Rust-vs-WGSL field-order/size mismatch SILENT memory
// reinterpretation, not a compile error. naga validates each .wgsl internally but
// cannot see this struct. These const-asserts + the offset_of checks below + the
// wgsl-vs-rust field-name test in mod.rs are the only guard on the GPU upload contract.
const _: () = assert!(
    core::mem::align_of::<VisualizerConfig>() == 16,
    "VisualizerConfig must stay 16-byte aligned for the std140-style WGSL uniform",
);
const _: () = assert!(
    core::mem::size_of::<VisualizerConfig>() == 8336,
    "VisualizerConfig size changed — update bars.wgsl + lines.wgsl Config and this assert",
);
// First and last scalar before the pad, plus the two array members, anchor the layout.
const _: () = assert!(core::mem::offset_of!(VisualizerConfig, bar_count) == 0);
const _: () = assert!(core::mem::offset_of!(VisualizerConfig, time) == 40);
const _: () = assert!(core::mem::offset_of!(VisualizerConfig, lines_style) == 128);
const _: () = assert!(
    core::mem::offset_of!(VisualizerConfig, scope_radius) == 136,
    "scope_radius/scope_sensitivity reuse the old _pad slot (136..144) so flash_data stays 16-byte aligned (144)",
);
const _: () = assert!(
    core::mem::offset_of!(VisualizerConfig, flash_data) == 144,
    "flash_data must be 16-byte aligned (WGSL array<vec4<f32>> stride = 16)",
);

/// GPU-rendered visualizer primitive
/// Contains per-frame data to upload to GPU
#[derive(Debug)]
pub(crate) struct VisualizerPrimitive {
    /// Gradient colors for bars (blue to aqua)
    pub gradient_colors: [[f32; 4]; 8],
    /// Peak breathing colors (warm colors: orange/yellow/red)
    pub peak_gradient_colors: [[f32; 4]; 8],
    /// Peak bar color
    pub peak_color: [f32; 4],
    /// Border color
    pub border_color: [f32; 4],
    /// Which mode this primitive draws: picks the pipeline and the buffer it
    /// uploads. Never MilkDrop, which `Visualizer::view` hands its own program.
    pub mode: VisualizationMode,
    /// Configuration
    pub config: VisualizerConfig,
    /// Reference to state for dirty flag checking
    pub state: VisualizerState,
    /// Whether perspective lean is active (triggers MSAA render path)
    pub has_perspective: bool,
    /// What the finished scene is multiplied by, once, before the trails and
    /// the display. `global_opacity` dims each coat (fill, stroke, a 3D bar's
    /// faces) on its own, and coats that lie over each other add up past it;
    /// this holds the whole picture to one share, for a visualizer behind
    /// text. 1.0 = as drawn.
    pub scene_strength: f32,
    /// Whether bloom post-processing is active (routes through the render()
    /// offscreen path so the scene can be blurred + additively composited)
    pub bloom_enabled: bool,
    /// Bloom glow strength (0.0-1.0), uploaded to the bloom uniform in prepare()
    pub bloom_intensity: f32,
    /// Separable-blur iterations. >1 re-blurs the half-res buffer to widen the
    /// halo smoothly; the Lines glow uses several, the effect bloom uses 1.
    pub bloom_blur_iterations: u32,
    /// Bloom brightness cutoff. The Lines glow uses a near-zero cutoff so the
    /// whole thin line glows evenly; the effect keeps the higher BLOOM_THRESHOLD.
    pub bloom_threshold: f32,
    /// Beat reactivity (0.0-1.0) — scales how hard effects pump on beat/bass
    pub beat_reactivity: f32,
    /// Whether motion trails are active (routes through the offscreen path so
    /// the scene can be accumulated into the persistent trail texture)
    pub trails_enabled: bool,
    /// Per-frame trail persistence/decay (0.0 = no trail). Set as the fade
    /// pass's blend constant each frame.
    pub trails_decay: f32,
    /// Whether echo (Milkdrop feedback) is active — routes through the offscreen
    /// path and takes over the display.
    pub echo_enabled: bool,
    /// Echo amount (0.0-1.0) — drives the EchoParams decay + warp in prepare().
    pub echo: f32,
    /// Whether the CRT/film composite is active — replaces the plain display blit.
    pub crt_enabled: bool,
    /// CRT amount (0.0-1.0) — master retro intensity, into CrtParams.
    pub crt: f32,
    /// Scope particle-field snapshot (two `vec4`s per particle), empty unless
    /// Scope mode + particles are enabled. Uploaded in prepare() and drawn
    /// (instanced, additive) after the ring.
    pub particle_data: Vec<[f32; 8]>,
    /// Number of particles to draw (== `particle_data.len()`, capped at MAX).
    pub particle_count: u32,
    /// Scope mode: render the ring additively for the luminous-beam look.
    pub scope_beam: bool,
    /// Bars / Lines: stand on a waterline and mirror in the water below
    /// (reflection.wgsl); the visualizer draws in the band above `WATER_LINE`.
    pub reflection: bool,
    /// Bars / Lines: the receding rows behind the visualizer (horizon.wgsl),
    /// drawn from `horizon_data` (uploaded into the particle buffer, which
    /// only Scope's dust uses otherwise). Empty when the Horizon is off.
    pub horizon_data: Vec<[f32; 8]>,
    /// Logical px of the canvas above the band (`ShaderParams::headroom`,
    /// clamped to the canvas).
    pub headroom: f32,
    /// How far down the Reflection's water may hang below the widget
    /// (`ShaderParams::spill_floor`).
    pub spill_floor: Option<f32>,
    /// Bars LED mode: each segment's share of the bars' full height
    /// (`ShaderParams::led_segment_share`), sized into `config` in prepare().
    pub led_segment_share: f32,
    /// Scope: the Tunnel's receding rings (tunnel.wgsl), drawn behind the ring
    /// from this snapshot (uploaded into the peak buffer, which Scope never
    /// reads otherwise). Empty when the Tunnel is off.
    pub tunnel_data: Vec<f32>,
}

/// Shader visualizer parameters grouped for cleaner API
/// This reduces the number of function arguments by grouping related configuration
#[derive(Debug, Clone)]
pub(crate) struct ShaderParams {
    /// Gradient colors for bars (bottom to top), 8 colors
    pub gradient_colors: Vec<Color>,
    /// Peak breathing colors (warm colors), 8 colors  
    pub peak_gradient_colors: Vec<Color>,
    /// Border color for bars
    pub border_color: Color,
    /// Border width around each bar in pixels
    pub border_width: f32,
    /// Whether peak bars are enabled
    pub peak_enabled: bool,
    /// Peak bar thickness as ratio of visualizer height
    pub peak_thickness: f32,
    /// Peak bar opacity (0.0-1.0)
    pub peak_alpha: f32,
    /// Peak bar color (for static peak color mode)
    pub peak_color: Color,
    /// Line thickness for lines mode (as ratio of height)
    pub line_thickness: f32,
    /// Fixed bar width in pixels
    pub bar_width: f32,
    /// Spacing between bars in pixels
    pub bar_spacing: f32,
    /// Edge spacing for centering bars in pixels
    pub edge_spacing: f32,
    /// Enable LED-style segmented bars
    pub led_bars: bool,
    /// LED segment height as a share of the bars' full height (0.02 = 2%);
    /// `prepare` turns it into whole screen pixels for the canvas it draws on
    pub led_segment_share: f32,
    /// Border opacity in LED mode (0.0-1.0)
    pub led_border_opacity: f32,
    /// Border opacity in non-LED mode (0.0-1.0)
    pub border_opacity: f32,
    /// Gradient mode: 0=static, 2=wave (1 is intentionally unused)
    pub gradient_mode: u32,
    /// Peak gradient mode: 0=static, 1=cycle, 2=height, 3=match
    pub peak_gradient_mode: u32,
    /// Peak behavior mode: 0=none, 1=fade, 2=fall, 3=fall_accel, 4=fall_fade
    pub peak_mode: u32,
    /// Time in seconds for peaks to hold before falling/fading
    pub peak_hold_time: f32,
    /// Time in seconds for peaks to fade (fade mode only)
    pub peak_fade_time: f32,
    /// Isometric 3D depth in pixels (0.0 = flat, up to 20.0)
    pub bar_depth_3d: f32,
    /// Gradient orientation: 0=vertical, 1=horizontal
    pub gradient_orientation: u32,
    /// Overall visualizer opacity (0.0 = invisible, 1.0 = fully opaque)
    pub global_opacity: f32,
    /// The share of itself the finished scene is drawn at
    /// ([`VisualizerPrimitive::scene_strength`]).
    pub scene_strength: f32,
    /// Lines mode: outline thickness in pixels (0.0 = disabled)
    pub lines_outline_thickness: f32,
    /// Lines mode: outline opacity (0.0 = invisible, 1.0 = fully opaque)
    pub lines_outline_opacity: f32,
    /// Lines mode: color animation cycle speed (0.05 = slow, 1.0 = fast)
    pub lines_animation_speed: f32,
    /// Lines mode: gradient mode (0=breathing, 1=static, 2=position, 3=height)
    pub lines_gradient_mode: u32,
    /// Lines mode: fill opacity under curve (0.0 = disabled, 1.0 = fully opaque)
    pub lines_fill_opacity: f32,
    /// Lines mode: mirror mode (false = normal, true = symmetric oscilloscope)
    pub lines_mirror: bool,
    /// Lines mode: glow bloom intensity (0.0 = disabled, 1.0 = full glow)
    pub lines_glow_intensity: f32,
    /// Lines mode: interpolation style (0=smooth, 1=angular, 2=stepped)
    pub lines_style: u32,
    /// Scope mode: mean ring radius as a fraction of the available space inside
    /// the cover (0.1 = tiny, 0.95 = nearly fills the panel)
    pub scope_radius: f32,
    /// Scope mode: waveform swing / gain (how hard loud audio pushes the ring)
    pub scope_sensitivity: f32,
    /// Scope mode: whether the particle field is enabled (drawn after the ring)
    pub scope_particles: bool,
    /// Scope mode: luminous-beam look — render the ring with additive blending
    pub scope_beam: bool,
    /// Scope mode: the Tunnel of receding past rings behind the ring
    pub scope_tunnel: bool,
    /// Bars mode: peak-flash bloom strength (0.0 = disabled, 1.0 = max)
    pub bars_flash_intensity: f32,
    /// Bloom post-processing enabled (soft additive glow over the whole scene)
    pub bloom_enabled: bool,
    /// Bloom glow strength (0.0 = off, 1.0 = max additive glow)
    pub bloom_intensity: f32,
    /// Beat reactivity (0.0 = static, 1.0 = full pump) — scales the bloom
    /// surge, glow flare, and bar lift together
    pub beat_reactivity: f32,
    /// Motion trails amount (0.0 = off, 1.0 = long after-images)
    pub trails: f32,
    /// Echo (Milkdrop feedback) amount (0.0 = off, 1.0 = strong persistence)
    pub echo: f32,
    /// CRT / film composite amount (0.0 = off, 1.0 = full retro)
    pub crt: f32,
    /// Bars / Lines Reflection (the active mode's `reflection`).
    pub reflection: bool,
    /// Bars / Lines Horizon (the active mode's `horizon`).
    pub horizon: bool,
    /// Logical px of the canvas above the band, room for the Horizon's far
    /// rows (`Visualizer::horizon_headroom`); 0 without it.
    pub headroom: f32,
    /// Over the cover: the lowest window y (logical px) the Reflection's
    /// water may hang down to below the widget (`Visualizer::spill_floor`).
    /// `None` keeps the water inside the band.
    pub spill_floor: Option<f32>,
    /// How many times its laid-out size the canvas is drawn
    /// (`Visualizer::drawn_at`).
    pub drawn_scale: f32,
}

impl VisualizerPrimitive {
    /// Create primitive from visualizer state and shader parameters
    pub(crate) fn new(
        state: &VisualizerState,
        mode: VisualizationMode,
        params: &ShaderParams,
    ) -> Self {
        // Convert gradient colors to array (pad to 8 colors)
        let mut gradient: [[f32; 4]; 8] = [[0.0; 4]; 8];
        for (i, color) in params.gradient_colors.iter().take(8).enumerate() {
            gradient[i] = [color.r, color.g, color.b, color.a];
        }

        // Convert peak gradient colors to array (pad to 8 colors)
        let mut peak_gradient: [[f32; 4]; 8] = [[0.0; 4]; 8];
        for (i, color) in params.peak_gradient_colors.iter().take(8).enumerate() {
            peak_gradient[i] = [color.r, color.g, color.b, color.a];
        }

        let peak_col = [
            params.peak_color.r,
            params.peak_color.g,
            params.peak_color.b,
            params.peak_alpha,
        ];
        let border_col = [
            params.border_color.r,
            params.border_color.g,
            params.border_color.b,
            params.border_color.a,
        ];

        // Get flash intensities from state
        let flash_intensities = state.get_flash_intensities();
        let flash_count = flash_intensities.len().min(2048) as u32;

        // Pack flash data into vec4s (4 floats per vec4)
        let mut flash_data: [[f32; 4]; 512] = [[0.0; 4]; 512];
        for (i, &intensity) in flash_intensities.iter().take(2048).enumerate() {
            let vec_idx = i / 4;
            let component = i % 4;
            flash_data[vec_idx][component] = intensity;
        }

        // Compute average energy CPU-side (avoids per-vertex loop in the shader)
        let bars = state.get_bars();
        let bar_count_val = state.bar_count();
        let average_energy = if bar_count_val > 0 {
            bars.iter().map(|&v| v as f32).sum::<f32>() / bar_count_val as f32
        } else {
            0.0
        };

        let config = VisualizerConfig {
            bar_count: bar_count_val as u32,
            // Informational for the shaders only: each mode binds its own
            // pipeline, so no WGSL branches on it, and Rust reads the
            // primitive's `mode`, never this. MilkDrop never reaches this
            // shader (`Visualizer::view` hands it its own program); Bars'
            // value keeps the match exhaustive.
            mode: match mode {
                VisualizationMode::Bars | VisualizationMode::Milkdrop => 0,
                VisualizationMode::Lines => 1,
                VisualizationMode::Scope => 2,
            },
            border_width: params.border_width,
            peak_enabled: if params.peak_enabled { 1 } else { 0 },
            peak_thickness: params.peak_thickness,
            peak_alpha: params.peak_alpha,
            line_thickness: params.line_thickness,
            bar_width: params.bar_width,
            bar_spacing: params.bar_spacing,
            edge_spacing: params.edge_spacing,
            time: get_elapsed_time(),
            led_bars: if params.led_bars { 1 } else { 0 },
            // Sized per frame in `prepare` from `led_segment_share`, once the
            // canvas height is known.
            led_segment_height: 0.0,
            led_border_opacity: params.led_border_opacity,
            border_opacity: params.border_opacity,
            gradient_mode: params.gradient_mode,
            peak_gradient_mode: params.peak_gradient_mode,
            peak_mode: params.peak_mode,
            peak_hold_time: params.peak_hold_time,
            peak_fade_time: params.peak_fade_time,
            flash_count,
            bar_depth_3d: params.bar_depth_3d,
            gradient_orientation: params.gradient_orientation,
            average_energy,
            global_opacity: params.global_opacity,
            lines_outline_thickness: params.lines_outline_thickness,
            lines_outline_opacity: params.lines_outline_opacity,
            lines_animation_speed: params.lines_animation_speed,
            lines_gradient_mode: params.lines_gradient_mode,
            lines_fill_opacity: params.lines_fill_opacity,
            lines_mirror: u32::from(params.lines_mirror),
            lines_glow_intensity: params.lines_glow_intensity,
            lines_style: params.lines_style,
            bars_flash_intensity: params.bars_flash_intensity,
            scope_radius: params.scope_radius,
            scope_sensitivity: params.scope_sensitivity,
            flash_data,
        };

        let has_perspective = params.bar_depth_3d > 0.001;
        // Lines AND Scope glow by blooming the thin crisp stroke (the in-shader
        // analytic halo spiked / faceted at sharp bends). Auto-route both through
        // the bloom path, driven by the stroke's own glow setting and independent
        // of the user's global Bloom effect; if both are on, take the stronger.
        // (For Scope, params.lines_glow_intensity carries cfg.scope.glow_intensity.)
        let effect_bloom = params.bloom_enabled && params.bloom_intensity > 0.001;
        let stroke_glow = mode.is_stroke() && params.lines_glow_intensity > 0.001;
        let stroke_bloom_intensity = if stroke_glow {
            LINES_GLOW_BLOOM_GAIN * params.lines_glow_intensity
        } else {
            0.0
        };
        let bloom_enabled = effect_bloom || stroke_glow;
        let bloom_intensity = if effect_bloom {
            params.bloom_intensity.max(stroke_bloom_intensity)
        } else {
            stroke_bloom_intensity
        };
        // The stroke glow wants a wider halo than the tight effect-bloom default
        // so it reads as neon escaping the thin stroke; it widens via extra blur
        // iterations (smooth), not a wider per-tap step (which streaks across the
        // thin stroke). The effect bloom keeps a single blur.
        let bloom_blur_iterations = if stroke_glow {
            LINES_GLOW_BLUR_ITERATIONS
        } else {
            1
        };
        // The stroke glow uses a near-zero brightness cutoff so the whole thin
        // stroke glows evenly (the effect's high cutoff makes it spotty); the
        // effect bloom keeps BLOOM_THRESHOLD so dark backdrops don't haze.
        let bloom_threshold = if stroke_glow {
            LINES_GLOW_BLOOM_THRESHOLD
        } else {
            BLOOM_THRESHOLD
        };
        // Map the trails amount to a per-frame decay. Any non-zero amount maps
        // into a visible range (short 0.6 → long 0.92); 0 disables entirely.
        let trails_enabled = params.trails > 0.001;
        let echo_enabled = params.echo > 0.001;
        let crt_enabled = params.crt > 0.001;
        let trails_decay = if trails_enabled {
            0.6 + 0.32 * params.trails.clamp(0.0, 1.0)
        } else {
            0.0
        };

        // Scope particle field: pull the latest snapshot only in Scope mode with
        // particles enabled (otherwise empty → nothing drawn). Dim by the global
        // visualizer opacity and cap to the GPU buffer size.
        let reflection = !mode.uses_waveform() && params.reflection;
        let horizon_data = if !mode.uses_waveform() && params.horizon {
            let mut rows = state.get_horizon();
            rows.truncate(VisualizerPipeline::MAX_PARTICLES);
            // The header's free slot carries the headroom, so the rows can
            // crest above the band (horizon.wgsl `lift`).
            if let Some(head) = rows.first_mut() {
                head[7] = params.headroom;
            }
            rows
        } else {
            Vec::new()
        };
        let particle_data = if mode == VisualizationMode::Scope && params.scope_particles {
            let opacity = params.global_opacity.clamp(0.0, 1.0);
            let mut p = state.get_particles();
            p.truncate(VisualizerPipeline::MAX_PARTICLES);
            for particle in &mut p {
                particle[3] *= opacity; // alpha channel
            }
            p
        } else {
            Vec::new()
        };
        let particle_count = particle_data.len() as u32;
        let tunnel_data = if mode == VisualizationMode::Scope && params.scope_tunnel {
            state.get_tunnel()
        } else {
            Vec::new()
        };

        Self {
            gradient_colors: gradient,
            peak_gradient_colors: peak_gradient,
            peak_color: peak_col,
            border_color: border_col,
            mode,
            config,
            state: state.clone(),
            has_perspective,
            bloom_enabled,
            bloom_intensity,
            bloom_blur_iterations,
            scene_strength: params.scene_strength,
            bloom_threshold,
            beat_reactivity: params.beat_reactivity,
            trails_enabled,
            trails_decay,
            echo_enabled,
            echo: params.echo,
            crt_enabled,
            crt: params.crt,
            particle_data,
            particle_count,
            scope_beam: params.scope_beam,
            reflection,
            horizon_data,
            headroom: params.headroom,
            spill_floor: params.spill_floor,
            led_segment_share: params.led_segment_share,
            tunnel_data,
        }
    }
}

/// GPU pipeline for visualizer rendering
pub(crate) struct VisualizerPipeline {
    pub(super) bars_pipeline: wgpu::RenderPipeline,
    pub(super) bars_pipeline_msaa: wgpu::RenderPipeline,
    pub(super) lines_pipeline: wgpu::RenderPipeline,
    pub(super) lines_pipeline_msaa: wgpu::RenderPipeline,
    pub(super) scope_pipeline: wgpu::RenderPipeline,
    pub(super) scope_pipeline_msaa: wgpu::RenderPipeline,
    pub(super) particle_pipeline: wgpu::RenderPipeline,
    pub(super) particle_pipeline_msaa: wgpu::RenderPipeline,
    pub(super) scope_pipeline_beam: wgpu::RenderPipeline,
    pub(super) scope_pipeline_beam_msaa: wgpu::RenderPipeline,
    /// Horizon rows (horizon.wgsl), drawn behind the bars / line.
    pub(super) horizon_pipeline: wgpu::RenderPipeline,
    pub(super) horizon_pipeline_msaa: wgpu::RenderPipeline,
    /// Scope Tunnel (tunnel.wgsl), drawn behind the ring.
    pub(super) tunnel_pipeline: wgpu::RenderPipeline,
    pub(super) tunnel_pipeline_msaa: wgpu::RenderPipeline,
    pub(super) uniform_buffer: wgpu::Buffer,
    pub(super) bar_buffer: wgpu::Buffer,
    pub(super) particle_buffer: wgpu::Buffer,
    pub(super) peak_buffer: wgpu::Buffer,
    pub(super) peak_alpha_buffer: wgpu::Buffer,
    pub(super) bind_group: wgpu::BindGroup,
    pub(super) max_bars: usize,
    /// Cached 4x MSAA texture for antialiased perspective rendering
    pub(super) msaa_texture: Option<(wgpu::Texture, wgpu::TextureView)>,
    /// Widget-sized resolve target (MSAA resolves here, then blitted to framebuffer)
    pub(super) resolve_texture: Option<(wgpu::Texture, wgpu::TextureView)>,
    /// Widget-sized resolve of the RING ONLY (no particles). Only rendered when
    /// echo is active; it is the scene the echo feedback loop warps, so the dust
    /// stays out of the warp and is re-drawn fresh on the display instead.
    pub(super) ring_only_texture: Option<(wgpu::Texture, wgpu::TextureView)>,
    /// Bind group for the blit pass (references resolve_texture + sampler)
    pub(super) blit_bind_group: Option<wgpu::BindGroup>,
    /// Pipeline for blitting the resolve texture onto the framebuffer
    pub(super) blit_pipeline: wgpu::RenderPipeline,
    pub(super) blit_bind_group_layout: wgpu::BindGroupLayout,
    pub(super) sampler: wgpu::Sampler,
    pub(super) msaa_size: (u32, u32),
    /// When a scene was last prepared: the pipeline's `trim` releases the
    /// targets left undrawn ([`targets_idle`]).
    pub(super) last_prepared: Option<Instant>,
    /// The last prepared primitive's band within its canvas (`prepare`).
    pub(super) band: BandLayout,
    /// Its canvas in target px: the widget's bounds, plus the water a
    /// spilling Reflection hangs below them.
    pub(super) canvas_px: [f32; 4],
    /// This frame's water below the cover, planned by the scene's `prepare`
    /// for the spill layer that draws it later in the frame; `trim` drops it
    /// once the frame is done.
    pub(super) spill: Option<SpillPlan>,
    pub(super) format: wgpu::TextureFormat,
    // --- Bloom post-processing ---
    /// resolve_texture -> half-res bloom (horizontal blur + soft-knee threshold)
    pub(super) bloom_bright_pipeline: wgpu::RenderPipeline,
    /// half-res bloom -> half-res bloom (vertical blur)
    pub(super) bloom_blur_v_pipeline: wgpu::RenderPipeline,
    /// half-res bloom -> half-res bloom (horizontal blur, no threshold) — used by
    /// the wide-glow iterations to re-blur the buffer without re-thresholding.
    pub(super) bloom_blur_h_pipeline: wgpu::RenderPipeline,
    /// half-res bloom -> framebuffer (additive composite, One/One blend)
    pub(super) bloom_composite_pipeline: wgpu::RenderPipeline,
    /// Bind group layout for bloom passes (texture + sampler + BloomParams uniform)
    pub(super) bloom_bind_group_layout: wgpu::BindGroupLayout,
    /// BloomParams uniform (intensity + threshold), refreshed each frame in prepare()
    pub(super) bloom_uniform_buffer: wgpu::Buffer,
    /// Half-res ping-pong bloom targets (created alongside the resolve texture)
    pub(super) bloom_texture_a: Option<(wgpu::Texture, wgpu::TextureView)>,
    pub(super) bloom_texture_b: Option<(wgpu::Texture, wgpu::TextureView)>,
    /// Bloom bind groups, recreated with the textures: sample resolve / bloom_a / bloom_b
    pub(super) bloom_bg_scene: Option<wgpu::BindGroup>,
    pub(super) bloom_bg_a: Option<wgpu::BindGroup>,
    pub(super) bloom_bg_b: Option<wgpu::BindGroup>,
    // --- Motion trails ---
    /// In-place fade pass (trail *= decay via a Zero/Constant blend; the
    /// decay is the per-frame blend constant). Reuses the blit bind group.
    pub(super) trail_fade_pipeline: wgpu::RenderPipeline,
    /// The same multiply over the scene itself (`dim_scene`), in the
    /// surface's format. It binds nothing: the scene is its target.
    pub(super) scene_dim_pipeline: wgpu::RenderPipeline,
    /// In-place max-blend pass (trail = max(scene, faded trail)) so bright
    /// motion leaves a fading ghost without saturating. Samples resolve.
    pub(super) trail_max_pipeline: wgpu::RenderPipeline,
    /// Persistent full-res trail accumulator (NOT cleared between frames).
    pub(super) trail_texture: Option<(wgpu::Texture, wgpu::TextureView)>,
    /// Blit bind group that samples the trail texture (for the final display).
    pub(super) blit_bg_trail: Option<wgpu::BindGroup>,
    /// Whether trails rendered last frame. The accumulator is only reallocated
    /// on resize, so prepare() uses this to detect the off->on transition.
    pub(super) trails_were_active: bool,
    /// Set by prepare() on the off->on transition: the trail fade pass clears
    /// instead of loads, so a stale trail from a prior session can't ghost back
    /// in. (A freshly resized accumulator is already zero, so it's a no-op then.)
    pub(super) trail_needs_clear: bool,
    // --- Echo (Milkdrop zoom/rotate feedback) ---
    /// Feedback pass: `max(scene, decay * echo_prev(warp(uv)))` -> echo_texture.
    pub(super) echo_feedback_pipeline: wgpu::RenderPipeline,
    /// Bind group layout: scene tex + prev-echo (scratch) tex + sampler + EchoParams.
    pub(super) echo_bind_group_layout: wgpu::BindGroupLayout,
    /// EchoParams uniform (decay + warp), refreshed each frame in prepare().
    pub(super) echo_uniform_buffer: wgpu::Buffer,
    /// Persistent echo accumulator (written by the feedback pass, then displayed).
    pub(super) echo_texture: Option<(wgpu::Texture, wgpu::TextureView)>,
    /// Per-frame copy of the accumulator that the feedback pass samples (warped),
    /// so the warped read never aliases the write — no ping-pong parity needed.
    pub(super) echo_temp: Option<(wgpu::Texture, wgpu::TextureView)>,
    /// Feedback bind group (resolve scene + echo_temp + sampler + uniform).
    pub(super) echo_feedback_bg: Option<wgpu::BindGroup>,
    /// Blit bind group that samples echo_texture for the final display.
    pub(super) blit_bg_echo: Option<wgpu::BindGroup>,
    /// Off->on transition tracking (clear stale echo on re-enable, like trails).
    pub(super) echo_were_active: bool,
    pub(super) echo_needs_clear: bool,
    // --- CRT / film composite ---
    /// Post-process pipeline: samples the display source (group 0 = the blit
    /// bind-group layout) + CrtParams (group 1), applies the retro stack, and
    /// writes the framebuffer in place of the plain blit.
    pub(super) crt_pipeline: wgpu::RenderPipeline,
    /// CrtParams uniform (amount + beat + time), refreshed each frame.
    pub(super) crt_uniform_buffer: wgpu::Buffer,
    /// Bind group for the CrtParams uniform (group 1; reused every frame).
    pub(super) crt_uniform_bind_group: wgpu::BindGroup,
    /// Reflection pass (reflection.wgsl): blit layout + ReflectionParams.
    pub(super) reflection_pipeline: wgpu::RenderPipeline,
    pub(super) reflection_uniform_buffer: wgpu::Buffer,
    pub(super) reflection_uniform_bind_group: wgpu::BindGroup,
}

/// The part of a spilling Reflection's canvas below the cover, as the spill
/// layer draws it ([`VisualizerDraw::Spill`]): the scene's own display
/// passes, over the rows the scene's clip leaves out.
#[derive(Debug, Clone, Copy)]
pub(super) struct SpillPlan {
    /// The canvas's top-left corner in target px, shared with the scene.
    origin: [f32; 2],
    /// The target px below the cover the water covers.
    scissor: Rectangle<u32>,
    /// What the scene displays (`display_bind_group`) and whether it blooms.
    echo: bool,
    trails: bool,
    bloom: bool,
}

/// Reflection pass parameters (reflection.wgsl `ReflectionParams`) — a small
/// standalone uniform like `BloomParams`, outside the `VisualizerConfig` interlock.
#[derive(Debug, Clone, Copy)]
#[repr(C)]
pub(super) struct ReflectionParams {
    /// waterline (fraction from the top), clock s, beat pulse, bass level
    pub(super) surface: [f32; 4],
    /// canvas width px, height px, mirror compression, and the cover's
    /// bottom edge (fraction from the top; 1 when the water stays on it)
    pub(super) size: [f32; 4],
    /// water body colour (the theme's dark stroke)
    pub(super) tint: [f32; 4],
    /// surface highlight colour (the first peak colour)
    pub(super) glint: [f32; 4],
    /// kick ripples: x (0..1 across), age s, strength (0 = none), unused
    pub(super) ripples: [[f32; 4]; RIPPLE_SLOTS],
}

unsafe impl bytemuck::Pod for ReflectionParams {}
unsafe impl bytemuck::Zeroable for ReflectionParams {}

/// Bloom pass parameters — a small standalone uniform, deliberately NOT part of
/// the 8336-byte `VisualizerConfig` interlock.
#[derive(Debug, Clone, Copy)]
#[repr(C)]
pub(super) struct BloomParams {
    pub(super) intensity: f32,
    pub(super) threshold: f32,
    pub(super) _pad: [f32; 2],
}

unsafe impl bytemuck::Pod for BloomParams {}
unsafe impl bytemuck::Zeroable for BloomParams {}

/// Echo (Milkdrop zoom/rotate feedback) params — a small standalone uniform.
/// The feedback warps the previous frame by `zoom` + a rotation given as
/// precomputed `sin_a`/`cos_a`, then fades it by `decay` and maxes the scene on
/// top. `decay = 0` clears the accumulator (used on the off->on transition).
#[derive(Debug, Clone, Copy)]
#[repr(C)]
pub(super) struct EchoParams {
    pub(super) decay: f32,
    pub(super) zoom: f32,
    pub(super) sin_a: f32,
    pub(super) cos_a: f32,
}

unsafe impl bytemuck::Pod for EchoParams {}
unsafe impl bytemuck::Zeroable for EchoParams {}

/// CRT / film composite params — master `amount` plus the beat pulse (zoom
/// punch) and time (grain + scanline scroll). A small standalone uniform.
#[derive(Debug, Clone, Copy)]
#[repr(C)]
pub(super) struct CrtParams {
    pub(super) amount: f32,
    pub(super) beat: f32,
    pub(super) time: f32,
    pub(super) _pad: f32,
}

unsafe impl bytemuck::Pod for CrtParams {}
unsafe impl bytemuck::Zeroable for CrtParams {}

/// Uniforms passed to the shader
#[derive(Debug, Clone, Copy)]
#[repr(C)]
pub(super) struct Uniforms {
    /// Viewport dimensions
    pub(super) viewport: [f32; 4], // x, y, width, height
    /// Gradient colors for bars (blue to aqua)
    pub(super) gradient_colors: [[f32; 4]; 8],
    /// Peak breathing colors (warm colors)
    pub(super) peak_gradient_colors: [[f32; 4]; 8],
    /// Peak color
    pub(super) peak_color: [f32; 4],
    /// Border color
    pub(super) border_color: [f32; 4],
    /// Config
    pub(super) config: VisualizerConfig,
    /// Audio signals for beat-reactive effects: `[beat * reactivity, bass, mid, treble]`.
    /// Appended after `config` (lands 16-aligned), so it sits OUTSIDE the
    /// pinned 8336-byte Config layout. Every shader's WGSL `Uniforms` ends
    /// with `audio` and `pixel_grid` in this order.
    pub(super) audio: [f32; 4],
    /// `[x, y, 0, 0]`: the target px one logical px covers in the pass the
    /// scene draws in (the scale factor, or the offscreen texture's own
    /// rounded-up size over the canvas). bars.wgsl rounds its heights onto
    /// this grid; [`snap_bars_to_grid`] puts the widths on it.
    pub(super) pixel_grid: [f32; 4],
}

unsafe impl bytemuck::Pod for Uniforms {}
unsafe impl bytemuck::Zeroable for Uniforms {}

impl VisualizerPrimitive {
    /// Whether the scene draws into the offscreen targets (`render`) rather
    /// than straight into iced's pass (`draw`): perspective/3D (MSAA), bloom,
    /// trails, echo, CRT and the Reflection all sample or accumulate it, and
    /// a dimmed scene is finished before it is dimmed.
    fn draws_offscreen(&self) -> bool {
        self.has_perspective
            || self.dims_scene()
            || self.bloom_enabled
            || self.trails_enabled
            || self.echo_enabled
            || self.crt_enabled
            || self.reflection
    }

    fn dims_scene(&self) -> bool {
        self.scene_strength < 1.0
    }

    /// Multiply the finished scene in `view` by [`Self::scene_strength`]. It
    /// is premultiplied, so all four channels take the same share.
    fn dim_scene(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        view: &wgpu::TextureView,
        pipeline: &VisualizerPipeline,
    ) {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("visualizer scene dim pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        let share = f64::from(self.scene_strength.clamp(0.0, 1.0));
        pass.set_blend_constant(wgpu::Color {
            r: share,
            g: share,
            b: share,
            a: share,
        });
        pass.set_pipeline(&pipeline.scene_dim_pipeline);
        pass.draw(0..3, 0..1);
    }

    /// The fullscreen backdrop drawn behind the bars / line / ring: the Scope
    /// Tunnel, else the Horizon, else none.
    fn backdrop_pipe<'a>(
        &self,
        pipeline: &'a VisualizerPipeline,
        msaa: bool,
    ) -> Option<&'a wgpu::RenderPipeline> {
        if !self.tunnel_data.is_empty() {
            return Some(if msaa {
                &pipeline.tunnel_pipeline_msaa
            } else {
                &pipeline.tunnel_pipeline
            });
        }
        self.echo_backdrop_pipe(pipeline, msaa)
    }

    /// The backdrop in echo's ring-only scene: the Horizon warps with the
    /// bars, but the Tunnel stays out of the feedback (it would smear into
    /// the warp) and is drawn fresh under the displayed scene instead.
    fn echo_backdrop_pipe<'a>(
        &self,
        pipeline: &'a VisualizerPipeline,
        msaa: bool,
    ) -> Option<&'a wgpu::RenderPipeline> {
        if self.horizon_data.is_empty() {
            return None;
        }
        Some(if msaa {
            &pipeline.horizon_pipeline_msaa
        } else {
            &pipeline.horizon_pipeline
        })
    }

    /// Shared draw logic for both the non-MSAA and MSAA render paths.
    /// Accepts individual pipeline references to allow the caller to choose
    /// between the standard and MSAA pipeline variants.
    #[expect(
        clippy::too_many_arguments,
        reason = "the per-pass pipeline picks; the callers choose MSAA or not"
    )]
    fn draw_bars_and_lines(
        mode: VisualizationMode,
        config: &VisualizerConfig,
        bind_group: &wgpu::BindGroup,
        bars_pipeline: &wgpu::RenderPipeline,
        lines_pipeline: &wgpu::RenderPipeline,
        scope_pipeline: &wgpu::RenderPipeline,
        backdrop: Option<&wgpu::RenderPipeline>,
        (backdrop_rect, scene_rect): ([f32; 4], [f32; 4]),
        render_pass: &mut wgpu::RenderPass<'_>,
    ) {
        let bar_count = config.bar_count;
        let set_viewport = |pass: &mut wgpu::RenderPass<'_>, [x, y, w, h]: [f32; 4]| {
            pass.set_viewport(x, y, w, h, 0.0, 1.0);
        };

        render_pass.set_bind_group(0, bind_group, &[]);

        // The backdrop (Horizon rows / Scope Tunnel) sits behind the bars /
        // line / ring: one fullscreen triangle over the headroom + scene, so
        // the Horizon's far rows crest above the band.
        if let Some(backdrop) = backdrop {
            set_viewport(render_pass, backdrop_rect);
            render_pass.set_pipeline(backdrop);
            render_pass.draw(0..3, 0..1);
        }
        set_viewport(render_pass, scene_rect);

        match mode {
            VisualizationMode::Bars => {
                render_pass.set_pipeline(bars_pipeline);

                let vertices_per_bar = 6;
                let quads_per_bar = 6u32;
                let peak_multiplier = if config.peak_enabled != 0 {
                    quads_per_bar
                } else {
                    0
                };
                let total_quads = bar_count * quads_per_bar + bar_count * peak_multiplier;

                render_pass.draw(0..(total_quads * vertices_per_bar), 0..1);
            }
            VisualizationMode::Lines => {
                // SDF stroke: one miter-tiled quad per dense segment.
                render_pass.set_pipeline(lines_pipeline);

                // MUST match `samples_per_segment` in lines.wgsl (the 6-verts-per-
                // dense-segment TriangleList draw the shader walks via vertex_index).
                let samples_per_segment = 16u32;
                let num_segments = bar_count.saturating_sub(1);
                let num_dense_segments = num_segments * samples_per_segment;
                let vertices_per_quad = 6u32; // two triangles per dense segment
                let vertices_per_pass = num_dense_segments * vertices_per_quad;

                // Mirror mode doubles the instances (3 top + 3 bottom reflection)
                let instance_count = if config.lines_mirror != 0 { 6 } else { 3 };
                render_pass.draw(0..vertices_per_pass, 0..instance_count);
            }
            VisualizationMode::Scope => {
                // Circular oscilloscope.
                render_pass.set_pipeline(scope_pipeline);

                // Closed loop: one miter-tiled quad (6 verts) per dense ring
                // segment; segment i joins dense sample i -> i+1, wrapping back to
                // sample 0 to seal the ring. MUST match SCOPE_SP / the 6-vert walk
                // in scope.wgsl.
                let samples_per_segment = SCOPE_SAMPLES_PER_SEGMENT;
                let total_samples = bar_count * samples_per_segment;
                let vertices_per_quad = 6u32;
                let vertices_per_pass = total_samples * vertices_per_quad;

                // Instance 0 = fill, 1 = outline (under), 2 = main line (on top).
                render_pass.draw(0..vertices_per_pass, 0..3);
            }
            // `Visualizer::view` hands MilkDrop its own program, so no
            // primitive carries it.
            VisualizationMode::Milkdrop => {}
        }
    }

    /// A pass straight onto the display target over the widget's area
    /// (loads what is there), for the layers drawn fresh after echo.
    fn begin_overlay_pass<'e>(
        encoder: &'e mut wgpu::CommandEncoder,
        target: &'e wgpu::TextureView,
        clip_bounds: &Rectangle<u32>,
        (tex_w, tex_h): (u32, u32),
        label: &'static str,
    ) -> wgpu::RenderPass<'e> {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some(label),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_viewport(
            clip_bounds.x as f32,
            clip_bounds.y as f32,
            tex_w as f32,
            tex_h as f32,
            0.0,
            1.0,
        );
        pass.set_scissor_rect(
            clip_bounds.x,
            clip_bounds.y,
            clip_bounds.width,
            clip_bounds.height,
        );
        pass
    }

    /// Draw the Scope particle field (instanced glowing quads, additive). No-op
    /// when there are no particles (every non-scope mode + particles-off).
    /// Shares the bind group with the bars/lines/scope draw; the additive blend
    /// lives on the pipeline.
    fn draw_particles(
        particle_pipeline: &wgpu::RenderPipeline,
        bind_group: &wgpu::BindGroup,
        particle_count: u32,
        render_pass: &mut wgpu::RenderPass<'_>,
    ) {
        if particle_count == 0 {
            return;
        }
        render_pass.set_pipeline(particle_pipeline);
        render_pass.set_bind_group(0, bind_group, &[]);
        // 6 vertices per particle (two triangles), one instance per particle.
        render_pass.draw(0..6, 0..particle_count);
    }

    /// Non-MSAA render fallback (when MSAA texture isn't ready yet)
    fn render_without_msaa(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        clip_bounds: &Rectangle<u32>,
        pipeline: &VisualizerPipeline,
    ) {
        let mut render_pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("visualizer non-MSAA render pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });

        render_pass.set_scissor_rect(
            clip_bounds.x,
            clip_bounds.y,
            clip_bounds.width,
            clip_bounds.height,
        );

        let scope_pipe = if self.scope_beam {
            &pipeline.scope_pipeline_beam
        } else {
            &pipeline.scope_pipeline
        };
        Self::draw_bars_and_lines(
            self.mode,
            &self.config,
            &pipeline.bind_group,
            &pipeline.bars_pipeline,
            &pipeline.lines_pipeline,
            scope_pipe,
            self.backdrop_pipe(pipeline, false),
            // The band's fractions are of the whole canvas, water below the
            // widget included.
            pipeline.band.rects([
                clip_bounds.x as f32,
                clip_bounds.y as f32,
                clip_bounds.width as f32,
                pipeline.canvas_px[3],
            ]),
            &mut render_pass,
        );
        Self::draw_particles(
            &pipeline.particle_pipeline,
            &pipeline.bind_group,
            self.particle_count,
            &mut render_pass,
        );
    }
}

/// What a visualizer shader layer draws. Both kinds share one
/// [`VisualizerPipeline`] (iced keeps one pipeline per primitive type), which
/// is what lets the spill draw from the textures the scene rendered.
#[derive(Debug)]
pub(crate) enum VisualizerDraw {
    /// The visualizer over its widget: the scene, and the water as far as
    /// the widget reaches.
    Scene(Box<VisualizerPrimitive>),
    /// The water a spilling Reflection hangs below the cover, from a layer
    /// above everything the cover sits among ([`ReflectionSpill`]).
    Spill,
}

impl shader::Primitive for VisualizerDraw {
    type Pipeline = VisualizerPipeline;

    fn prepare(
        &self,
        pipeline: &mut Self::Pipeline,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        bounds: &Rectangle,
        viewport: &Viewport,
    ) {
        match self {
            Self::Scene(scene) => {
                pipeline.last_prepared = Some(Instant::now());
                scene.prepare(pipeline, device, queue, bounds, viewport);
            }
            // The scene's prepare (an earlier layer) planned it.
            Self::Spill => {}
        }
    }

    fn draw(&self, pipeline: &Self::Pipeline, render_pass: &mut wgpu::RenderPass<'_>) -> bool {
        match self {
            Self::Scene(scene) => scene.draw(pipeline, render_pass),
            Self::Spill => {
                pipeline.draw_spill(render_pass);
                true
            }
        }
    }

    fn render(
        &self,
        pipeline: &Self::Pipeline,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        clip_bounds: &Rectangle<u32>,
    ) {
        match self {
            Self::Scene(scene) => scene.render(pipeline, encoder, target, clip_bounds),
            // Drawn in iced's pass (`draw` always takes it).
            Self::Spill => {}
        }
    }
}

impl VisualizerPrimitive {
    fn prepare(
        &self,
        pipeline: &mut VisualizerPipeline,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        bounds: &Rectangle,
        viewport: &Viewport,
    ) {
        // NOTE: tick() runs on a background FFT thread, decoupled from the render path.
        // The shader widget self-drives redraws via Action::request_redraw() in update().

        // IMPORTANT: Read FRESH bar data from state, not the stale snapshot from draw().
        //
        // The previous approach captured bar_data at draw() time, but the dirty flag
        // could change between draw() and prepare(), causing stale data to be uploaded
        // and the dirty flag to be incorrectly cleared.
        //
        // By reading fresh data here, we guarantee we always upload the current state.
        let fresh_bars = self.state.get_bars();
        let fresh_peaks = self.state.get_peak_bars();
        let fresh_peak_alphas = self.state.get_peak_alphas();

        // Convert to f32 for GPU. Scope mode uploads the signed time-domain
        // waveform into the same storage buffer the bars/lines shaders read as
        // `bar_data` — scope.wgsl interprets the entries as signed (-1..1).
        let bar_data: Vec<f32> = if self.mode.uses_waveform() {
            self.state.get_waveform()
        } else {
            fresh_bars.iter().map(|&v| v as f32).collect()
        };
        // Scope never reads peaks, so its Tunnel rides the peak buffer.
        let peak_data: Vec<f32> = if self.tunnel_data.is_empty() {
            fresh_peaks.iter().map(|&v| v as f32).collect()
        } else {
            self.tunnel_data.clone()
        };
        let peak_alpha_data: Vec<f32> = fresh_peak_alphas.iter().map(|&v| v as f32).collect();

        // Clear dirty flag since we've read the current state
        self.state.clear_dirty();

        // The scene stands in the band below the Horizon's headroom, above
        // the waterline when the Reflection is on. Over the cover the water
        // may hang below the widget, down to the spill floor.
        let water = if self.reflection {
            Water::Reflection {
                room: self
                    .spill_floor
                    .map_or(0.0, |floor| floor - (bounds.y + bounds.height)),
            }
        } else {
            Water::Dry
        };
        let band = BandLayout::new(self.headroom, bounds.height, water);
        pipeline.band = band;
        // The canvas: the widget, plus the water hanging below it.
        let canvas_h = bounds.height + band.spill();
        let scale = viewport.scale_factor();
        pipeline.canvas_px = [
            bounds.x * scale,
            bounds.y * scale,
            bounds.width * scale,
            canvas_h * scale,
        ];
        if self.reflection {
            // The over-cover boat rides the waterline wherever it settled.
            let band_h = (bounds.height - self.headroom).max(1.0);
            self.state.set_scene_share(band.scene * canvas_h / band_h);
        }

        // The target px one logical px covers where the scene draws: the
        // offscreen texture is the canvas rounded up to whole px.
        let pixel_grid = if self.draws_offscreen() {
            let (w, h) = offscreen_size(bounds.width, canvas_h, scale);
            let per = |px: u32, logical: f32| {
                if logical > 0.0 {
                    px as f32 / logical
                } else {
                    scale
                }
            };
            [per(w, bounds.width), per(h, canvas_h)]
        } else {
            [scale, scale]
        };
        // The bars stand in `scene_h` logical px of the canvas.
        let scene_h = band.scene * canvas_h;
        let mut config = self.config;
        if self.mode == VisualizationMode::Bars {
            config.led_segment_height = led_segment_height(self.led_segment_share, scene_h);
            snap_bars_to_grid(&mut config, bounds.width, pixel_grid);
        }

        // Update uniforms
        let uniforms = Uniforms {
            viewport: [bounds.x, bounds.y + self.headroom, bounds.width, scene_h],
            gradient_colors: self.gradient_colors,
            peak_gradient_colors: self.peak_gradient_colors,
            peak_color: self.peak_color,
            border_color: self.border_color,
            config,
            audio: {
                // [beat (scaled by reactivity, drives the glow flare + bar
                // pump), bass, mid, treble]. Bands are raw for future
                // band-driven shader effects (motion trails, warp).
                let (bass, mid, treble) = self.state.current_bands();
                let beat = self.state.current_beat_pulse() * self.beat_reactivity;
                [beat, bass, mid, treble]
            },
            pixel_grid: [pixel_grid[0], pixel_grid[1], 0.0, 0.0],
        };
        queue.write_buffer(&pipeline.uniform_buffer, 0, bytemuck::bytes_of(&uniforms));
        if self.reflection {
            let (bass, _, _) = self.state.current_bands();
            let params = ReflectionParams {
                surface: [
                    band.water_line(),
                    self.config.time,
                    self.state.current_beat_pulse() * self.beat_reactivity,
                    bass,
                ],
                size: [
                    bounds.width,
                    canvas_h,
                    REFLECTION_STRETCH,
                    bounds.height / canvas_h,
                ],
                tint: self.border_color,
                glint: self.peak_gradient_colors[0],
                ripples: self.state.reflection_ripples(),
            };
            queue.write_buffer(
                &pipeline.reflection_uniform_buffer,
                0,
                bytemuck::bytes_of(&params),
            );
        }

        // Update bar data (pad to max size)
        let mut bar_data_padded = bar_data;
        bar_data_padded.resize(pipeline.max_bars, 0.0);
        queue.write_buffer(
            &pipeline.bar_buffer,
            0,
            bytemuck::cast_slice(&bar_data_padded),
        );

        // Update peak data
        let mut peak_data_padded = peak_data;
        peak_data_padded.resize(pipeline.max_bars, 0.0);
        queue.write_buffer(
            &pipeline.peak_buffer,
            0,
            bytemuck::cast_slice(&peak_data_padded),
        );

        // Update peak alpha data
        let mut peak_alpha_padded = peak_alpha_data;
        peak_alpha_padded.resize(pipeline.max_bars, 1.0);
        queue.write_buffer(
            &pipeline.peak_alpha_buffer,
            0,
            bytemuck::cast_slice(&peak_alpha_padded),
        );

        // Update particle data (Scope mode; only the first particle_count entries
        // are read by the draw, so no padding is needed).
        if !self.particle_data.is_empty() {
            queue.write_buffer(
                &pipeline.particle_buffer,
                0,
                bytemuck::cast_slice(&self.particle_data),
            );
        }
        // The Horizon rows share that buffer (Scope's dust and the Horizon
        // never draw in the same mode).
        if !self.horizon_data.is_empty() {
            queue.write_buffer(
                &pipeline.particle_buffer,
                0,
                bytemuck::cast_slice(&self.horizon_data),
            );
        }

        // Create/resize offscreen targets if perspective/3D, bloom, trails, OR
        // echo are active (all need the resolve texture; bloom adds the half-res
        // targets, trails the accumulator, echo the accumulator + scratch).
        if self.draws_offscreen() {
            let (w, h) = offscreen_size(bounds.width, canvas_h, scale);

            if w > 0 && h > 0 && pipeline.msaa_size != (w, h) {
                // 4x MSAA texture (widget-sized)
                let msaa_tex = device.create_texture(&wgpu::TextureDescriptor {
                    label: Some("visualizer MSAA texture"),
                    size: wgpu::Extent3d {
                        width: w,
                        height: h,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 4,
                    dimension: wgpu::TextureDimension::D2,
                    format: pipeline.format,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                    view_formats: &[],
                });
                let msaa_view = msaa_tex.create_view(&wgpu::TextureViewDescriptor::default());

                // 1x resolve texture (widget-sized, also TEXTURE_BINDING for blit sampling)
                let resolve_tex = device.create_texture(&wgpu::TextureDescriptor {
                    label: Some("visualizer resolve texture"),
                    size: wgpu::Extent3d {
                        width: w,
                        height: h,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: pipeline.format,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                        | wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                });
                let resolve_view = resolve_tex.create_view(&wgpu::TextureViewDescriptor::default());

                // Ring-only resolve target — same format as `resolve`, used solely
                // as the echo feedback scene so particles stay out of the warp loop
                // (see the echo pass + the ring-only render pass in render()).
                let ring_only_tex = device.create_texture(&wgpu::TextureDescriptor {
                    label: Some("visualizer ring-only resolve texture"),
                    size: wgpu::Extent3d {
                        width: w,
                        height: h,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: pipeline.format,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                        | wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                });
                let ring_only_view =
                    ring_only_tex.create_view(&wgpu::TextureViewDescriptor::default());

                // Bind group for blit pass (references resolve texture + sampler)
                let blit_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("visualizer blit bind group"),
                    layout: &pipeline.blit_bind_group_layout,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: wgpu::BindingResource::TextureView(&resolve_view),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: wgpu::BindingResource::Sampler(&pipeline.sampler),
                        },
                    ],
                });

                // --- Half-res ping-pong bloom targets + their bind groups ---
                let bw = (w / 2).max(1);
                let bh = (h / 2).max(1);
                let bloom_size = wgpu::Extent3d {
                    width: bw,
                    height: bh,
                    depth_or_array_layers: 1,
                };
                let bloom_desc = wgpu::TextureDescriptor {
                    label: Some("visualizer bloom texture"),
                    size: bloom_size,
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: pipeline.format,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                        | wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                };
                let bloom_a = device.create_texture(&bloom_desc);
                let bloom_a_view = bloom_a.create_view(&wgpu::TextureViewDescriptor::default());
                let bloom_b = device.create_texture(&bloom_desc);
                let bloom_b_view = bloom_b.create_view(&wgpu::TextureViewDescriptor::default());

                // Bind groups: bloom_bg_scene samples resolve, bg_a samples
                // bloom_a, bg_b samples bloom_b — all share the bloom uniform.
                let bloom_bg_scene = device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("visualizer bloom bg scene"),
                    layout: &pipeline.bloom_bind_group_layout,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: wgpu::BindingResource::TextureView(&resolve_view),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: wgpu::BindingResource::Sampler(&pipeline.sampler),
                        },
                        wgpu::BindGroupEntry {
                            binding: 2,
                            resource: pipeline.bloom_uniform_buffer.as_entire_binding(),
                        },
                    ],
                });
                let bloom_bg_a = device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("visualizer bloom bg a"),
                    layout: &pipeline.bloom_bind_group_layout,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: wgpu::BindingResource::TextureView(&bloom_a_view),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: wgpu::BindingResource::Sampler(&pipeline.sampler),
                        },
                        wgpu::BindGroupEntry {
                            binding: 2,
                            resource: pipeline.bloom_uniform_buffer.as_entire_binding(),
                        },
                    ],
                });
                let bloom_bg_b = device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("visualizer bloom bg b"),
                    layout: &pipeline.bloom_bind_group_layout,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: wgpu::BindingResource::TextureView(&bloom_b_view),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: wgpu::BindingResource::Sampler(&pipeline.sampler),
                        },
                        wgpu::BindGroupEntry {
                            binding: 2,
                            resource: pipeline.bloom_uniform_buffer.as_entire_binding(),
                        },
                    ],
                });

                // --- Persistent full-res trail accumulator + its blit bind group ---
                let trail_tex = device.create_texture(&wgpu::TextureDescriptor {
                    label: Some("visualizer trail texture"),
                    size: wgpu::Extent3d {
                        width: w,
                        height: h,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    // Float, NOT the 8-bit surface format — see TRAIL_FORMAT.
                    format: TRAIL_FORMAT,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                        | wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                });
                let trail_view = trail_tex.create_view(&wgpu::TextureViewDescriptor::default());
                let blit_bg_trail = device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("visualizer trail blit bind group"),
                    layout: &pipeline.blit_bind_group_layout,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: wgpu::BindingResource::TextureView(&trail_view),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: wgpu::BindingResource::Sampler(&pipeline.sampler),
                        },
                    ],
                });

                // --- Echo (Milkdrop feedback): accumulator + scratch + bgs ---
                let echo_size = wgpu::Extent3d {
                    width: w,
                    height: h,
                    depth_or_array_layers: 1,
                };
                let echo_tex = device.create_texture(&wgpu::TextureDescriptor {
                    label: Some("visualizer echo texture"),
                    size: echo_size,
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: TRAIL_FORMAT,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                        | wgpu::TextureUsages::TEXTURE_BINDING
                        | wgpu::TextureUsages::COPY_SRC,
                    view_formats: &[],
                });
                let echo_tex_view = echo_tex.create_view(&wgpu::TextureViewDescriptor::default());
                let echo_temp_tex = device.create_texture(&wgpu::TextureDescriptor {
                    label: Some("visualizer echo scratch"),
                    size: echo_size,
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: TRAIL_FORMAT,
                    usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                    view_formats: &[],
                });
                let echo_temp_view =
                    echo_temp_tex.create_view(&wgpu::TextureViewDescriptor::default());
                let echo_feedback_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("visualizer echo feedback bind group"),
                    layout: &pipeline.echo_bind_group_layout,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            // Ring only (not resolve): keeps particles out of the
                            // warp feedback. The ring-only pass in render() fills
                            // this every frame echo is active.
                            resource: wgpu::BindingResource::TextureView(&ring_only_view),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: wgpu::BindingResource::TextureView(&echo_temp_view),
                        },
                        wgpu::BindGroupEntry {
                            binding: 2,
                            resource: wgpu::BindingResource::Sampler(&pipeline.sampler),
                        },
                        wgpu::BindGroupEntry {
                            binding: 3,
                            resource: pipeline.echo_uniform_buffer.as_entire_binding(),
                        },
                    ],
                });
                let blit_bg_echo = device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("visualizer echo blit bind group"),
                    layout: &pipeline.blit_bind_group_layout,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: wgpu::BindingResource::TextureView(&echo_tex_view),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: wgpu::BindingResource::Sampler(&pipeline.sampler),
                        },
                    ],
                });

                pipeline.msaa_texture = Some((msaa_tex, msaa_view));
                pipeline.resolve_texture = Some((resolve_tex, resolve_view));
                pipeline.ring_only_texture = Some((ring_only_tex, ring_only_view));
                pipeline.blit_bind_group = Some(blit_bind_group);
                pipeline.bloom_texture_a = Some((bloom_a, bloom_a_view));
                pipeline.bloom_texture_b = Some((bloom_b, bloom_b_view));
                pipeline.bloom_bg_scene = Some(bloom_bg_scene);
                pipeline.bloom_bg_a = Some(bloom_bg_a);
                pipeline.bloom_bg_b = Some(bloom_bg_b);
                pipeline.trail_texture = Some((trail_tex, trail_view));
                pipeline.blit_bg_trail = Some(blit_bg_trail);
                pipeline.echo_texture = Some((echo_tex, echo_tex_view));
                pipeline.echo_temp = Some((echo_temp_tex, echo_temp_view));
                pipeline.echo_feedback_bg = Some(echo_feedback_bg);
                pipeline.blit_bg_echo = Some(blit_bg_echo);
                pipeline.msaa_size = (w, h);
            }
        }

        // The water below the cover is left to the spill layer, which draws
        // later in this frame from what this primitive renders now.
        pipeline.spill = if band.spill() > 0.0 && pipeline.blit_bind_group.is_some() {
            spill_scissor(bounds, band.spill(), scale, viewport.physical_size()).map(|scissor| {
                SpillPlan {
                    origin: spill_origin(bounds, scale),
                    scissor,
                    echo: self.echo_enabled,
                    trails: self.trails_enabled,
                    bloom: self.bloom_enabled,
                }
            })
        } else {
            None
        };

        // Refresh the bloom uniform every frame (intensity tracks config without
        // necessarily triggering a texture resize).
        if self.bloom_enabled {
            // Surge on bass drops specifically (bass weighted heavily) plus a
            // little any-transient beat, scaled by the user's beat reactivity.
            // At reactivity 0 the glow holds steady at the configured strength.
            let beat = self.state.current_beat_pulse();
            let (bass, _, _) = self.state.current_bands();
            let dip_base = 1.0 - self.beat_reactivity * (1.0 - BLOOM_DIP);
            let pump = (BLOOM_BEAT_GAIN * beat + BLOOM_BASS_GAIN * bass) * self.beat_reactivity;
            let intensity = self.bloom_intensity * (dip_base + pump);
            let bloom_params = BloomParams {
                intensity,
                threshold: self.bloom_threshold,
                _pad: [0.0; 2],
            };
            queue.write_buffer(
                &pipeline.bloom_uniform_buffer,
                0,
                bytemuck::bytes_of(&bloom_params),
            );
        }

        // Trails just turned on: the accumulator still holds whatever it had
        // when trails were last disabled (it's only reallocated on resize), so
        // tell the render trail-fade pass to clear it instead of loading —
        // otherwise the stale trail fades back in over ~1s on re-enable.
        pipeline.trail_needs_clear = self.trails_enabled && !pipeline.trails_were_active;
        pipeline.trails_were_active = self.trails_enabled;

        // Echo just turned on: clear the stale accumulator on the first frame
        // (decay = 0 below makes the feedback ignore the prev), same idea as
        // trails. Then refresh the echo uniform (warp pulses with bass/beat).
        pipeline.echo_needs_clear = self.echo_enabled && !pipeline.echo_were_active;
        pipeline.echo_were_active = self.echo_enabled;
        if self.echo_enabled {
            let beat = self.state.current_beat_pulse();
            let (bass, _, _) = self.state.current_bands();
            let react = self.beat_reactivity;
            let decay = if pipeline.echo_needs_clear {
                0.0
            } else {
                self.echo * ECHO_MAX_DECAY
            };
            let zoom = 1.0 + ECHO_BASE_ZOOM + bass * ECHO_BASS_ZOOM * react;
            let angle = ECHO_BASE_ROT + beat * ECHO_BEAT_ROT * react;
            let (sin_a, cos_a) = angle.sin_cos();
            let echo_params = EchoParams {
                decay,
                zoom,
                sin_a,
                cos_a,
            };
            queue.write_buffer(
                &pipeline.echo_uniform_buffer,
                0,
                bytemuck::bytes_of(&echo_params),
            );
        }

        // Refresh the CRT uniform (master amount + beat zoom-punch + time).
        if self.crt_enabled {
            let crt_params = CrtParams {
                amount: self.crt,
                beat: self.state.current_beat_pulse(),
                time: get_elapsed_time(),
                _pad: 0.0,
            };
            queue.write_buffer(
                &pipeline.crt_uniform_buffer,
                0,
                bytemuck::bytes_of(&crt_params),
            );
        }
    }

    fn draw(&self, pipeline: &VisualizerPipeline, render_pass: &mut wgpu::RenderPass<'_>) -> bool {
        let bar_count = self.config.bar_count;
        if bar_count == 0 {
            return true;
        }

        // Perspective/3D (MSAA), bloom, trails, and echo all need the offscreen
        // render() path (to sample/accumulate the scene).
        if self.draws_offscreen() {
            return false;
        }

        let scope_pipe = if self.scope_beam {
            &pipeline.scope_pipeline_beam
        } else {
            &pipeline.scope_pipeline
        };
        Self::draw_bars_and_lines(
            self.mode,
            &self.config,
            &pipeline.bind_group,
            &pipeline.bars_pipeline,
            &pipeline.lines_pipeline,
            scope_pipe,
            self.backdrop_pipe(pipeline, false),
            pipeline.band.rects(pipeline.canvas_px),
            render_pass,
        );
        Self::draw_particles(
            &pipeline.particle_pipeline,
            &pipeline.bind_group,
            self.particle_count,
            render_pass,
        );
        true
    }

    fn render(
        &self,
        pipeline: &VisualizerPipeline,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        clip_bounds: &Rectangle<u32>,
    ) {
        let bar_count = self.config.bar_count;
        if bar_count == 0 {
            return;
        }

        let width = clip_bounds.width;
        let height = clip_bounds.height;

        if width == 0 || height == 0 {
            return;
        }

        // Need all three: MSAA texture, resolve texture, and blit bind group
        let (msaa_view, resolve_view, blit_bg) = match (
            &pipeline.msaa_texture,
            &pipeline.resolve_texture,
            &pipeline.blit_bind_group,
        ) {
            (Some((_, mv)), Some((_, rv)), Some(bg)) => (mv, rv, bg),
            _ => return self.render_without_msaa(encoder, target, clip_bounds, pipeline),
        };

        // Pass 1: Render bars into MSAA texture, resolve into widget-sized resolve texture
        {
            let mut render_pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("visualizer MSAA render pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: msaa_view,
                    depth_slice: None,
                    resolve_target: Some(resolve_view),
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Discard,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });

            // The widget-sized texture (0,0 origin) down to the waterline.
            let (tex_w, tex_h) = pipeline.msaa_size;
            render_pass.set_scissor_rect(0, 0, tex_w, pipeline.band.rows(tex_h));

            let scope_pipe = if self.scope_beam {
                &pipeline.scope_pipeline_beam_msaa
            } else {
                &pipeline.scope_pipeline_msaa
            };
            Self::draw_bars_and_lines(
                self.mode,
                &self.config,
                &pipeline.bind_group,
                &pipeline.bars_pipeline_msaa,
                &pipeline.lines_pipeline_msaa,
                scope_pipe,
                self.backdrop_pipe(pipeline, true),
                pipeline.band.rects([0.0, 0.0, tex_w as f32, tex_h as f32]),
                &mut render_pass,
            );
            Self::draw_particles(
                &pipeline.particle_pipeline_msaa,
                &pipeline.bind_group,
                self.particle_count,
                &mut render_pass,
            );
        }

        // Pass 1b (echo only): render the RING ONLY into the ring-only resolve.
        // The echo feedback loop warps + persists this texture, so drawing the
        // ring without the particle field keeps the dust OUT of the warp (the
        // particles are re-drawn fresh on the display after the echo pass). The
        // MSAA scratch is reused (its store is Discard), so this just re-clears
        // and redraws the ring into it. No-op cost-wise when echo is off.
        if self.echo_enabled
            && let Some((_, ring_only_view)) = &pipeline.ring_only_texture
        {
            let mut ring_pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("visualizer ring-only (echo scene) pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: msaa_view,
                    depth_slice: None,
                    resolve_target: Some(ring_only_view),
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Discard,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });

            let (tex_w, tex_h) = pipeline.msaa_size;
            ring_pass.set_scissor_rect(0, 0, tex_w, pipeline.band.rows(tex_h));

            let scope_pipe = if self.scope_beam {
                &pipeline.scope_pipeline_beam_msaa
            } else {
                &pipeline.scope_pipeline_msaa
            };
            // Ring/bars/lines only — deliberately NO draw_particles here.
            Self::draw_bars_and_lines(
                self.mode,
                &self.config,
                &pipeline.bind_group,
                &pipeline.bars_pipeline_msaa,
                &pipeline.lines_pipeline_msaa,
                scope_pipe,
                self.echo_backdrop_pipe(pipeline, true),
                pipeline.band.rects([0.0, 0.0, tex_w as f32, tex_h as f32]),
                &mut ring_pass,
            );
        }

        if self.dims_scene() {
            self.dim_scene(encoder, resolve_view, pipeline);
            if self.echo_enabled
                && let Some((_, ring_only_view)) = &pipeline.ring_only_texture
            {
                self.dim_scene(encoder, ring_only_view, pipeline);
            }
        }

        // Bloom blur passes (BP1: resolve -> bloom_a with bright/H, BP2: bloom_a
        // -> bloom_b with V). The match result is Copy (all refs), so the same
        // handles drive the additive composite after the scene blit below.
        let bloom_views = match (
            self.bloom_enabled,
            &pipeline.bloom_texture_a,
            &pipeline.bloom_texture_b,
            &pipeline.bloom_bg_scene,
            &pipeline.bloom_bg_a,
            &pipeline.bloom_bg_b,
        ) {
            (true, Some((_, av)), Some((_, bv)), Some(bgs), Some(bga), Some(bgb)) => {
                Some((av, bv, bgs, bga, bgb))
            }
            _ => None,
        };

        if let Some((bloom_a_view, bloom_b_view, bg_scene, bg_a, bg_b)) = bloom_views {
            let bw = (pipeline.msaa_size.0 / 2).max(1);
            let bh = (pipeline.msaa_size.1 / 2).max(1);

            // Separable-blur ping-pong (allocation-free). Pass 0 is the bright/H
            // + soft-knee threshold extract (resolve -> a); thereafter odd passes
            // are a plain V blur (a -> b) and even passes a plain H blur (b -> a),
            // re-blurring the half-res buffer to widen the halo smoothly without
            // re-thresholding — the streak-free way to make a thin line reach far.
            // 2 passes per iteration; the result always ends in bloom_b (sampled by
            // the composite via bg_b).
            let total_passes = 2 * self.bloom_blur_iterations;
            for pass_i in 0..total_passes {
                let (label, view, blur_pipeline, bind_group) = if pass_i == 0 {
                    (
                        "visualizer bloom bright/H pass",
                        bloom_a_view,
                        &pipeline.bloom_bright_pipeline,
                        bg_scene,
                    )
                } else if pass_i % 2 == 1 {
                    (
                        "visualizer bloom blur V pass",
                        bloom_b_view,
                        &pipeline.bloom_blur_v_pipeline,
                        bg_a,
                    )
                } else {
                    (
                        "visualizer bloom blur H pass",
                        bloom_a_view,
                        &pipeline.bloom_blur_h_pipeline,
                        bg_b,
                    )
                };
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some(label),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                });
                pass.set_viewport(0.0, 0.0, bw as f32, bh as f32, 0.0, 1.0);
                pass.set_scissor_rect(0, 0, bw, bh);
                pass.set_pipeline(blur_pipeline);
                pass.set_bind_group(0, bind_group, &[]);
                pass.draw(0..3, 0..1);
            }
        }

        // Motion trails: fade the persistent accumulator (trail *= decay), then
        // max-blend the current scene onto it (trail = max(scene, faded trail)).
        // The accumulator (scene + fading history) then becomes what we display.
        // Refs are Copy, so the same handle drives the blit-source swap below.
        let trail_handles = match (
            self.trails_enabled,
            &pipeline.trail_texture,
            &pipeline.blit_bg_trail,
        ) {
            (true, Some((_, tv)), Some(bg)) => Some((tv, bg)),
            _ => None,
        };

        if let Some((trail_view, _)) = trail_handles {
            let (tex_w, tex_h) = pipeline.msaa_size;
            let decay = self.trails_decay as f64;

            // Fade pass: scale the accumulator by the decay blend constant. On
            // the frame trails turn back on, clear it instead of loading so a
            // stale trail from a prior session can't ghost back in (see
            // prepare(): trail_needs_clear).
            let fade_load = if pipeline.trail_needs_clear {
                wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT)
            } else {
                wgpu::LoadOp::Load
            };
            {
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("visualizer trail fade pass"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: trail_view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: fade_load,
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                });
                pass.set_viewport(0.0, 0.0, tex_w as f32, tex_h as f32, 0.0, 1.0);
                pass.set_scissor_rect(0, 0, tex_w, tex_h);
                pass.set_blend_constant(wgpu::Color {
                    r: decay,
                    g: decay,
                    b: decay,
                    a: decay,
                });
                pass.set_pipeline(&pipeline.trail_fade_pipeline);
                pass.set_bind_group(0, blit_bg, &[]); // ignored by fs_fade
                pass.draw(0..3, 0..1);
            }

            // Max pass: composite the current scene onto the faded trail.
            {
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("visualizer trail max pass"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: trail_view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Load,
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                });
                pass.set_viewport(0.0, 0.0, tex_w as f32, tex_h as f32, 0.0, 1.0);
                pass.set_scissor_rect(0, 0, tex_w, tex_h);
                pass.set_pipeline(&pipeline.trail_max_pipeline);
                pass.set_bind_group(0, blit_bg, &[]); // samples resolve (the scene)
                pass.draw(0..3, 0..1);
            }
        }

        // Echo (Milkdrop feedback): copy the accumulator into the scratch (so the
        // warped read can't alias the write), then run one feedback pass that
        // warps + fades the scratch and maxes the scene on top. Echo, when on,
        // takes over the display.
        let echo_handles = match (
            self.echo_enabled,
            &pipeline.echo_texture,
            &pipeline.echo_temp,
            &pipeline.echo_feedback_bg,
            &pipeline.blit_bg_echo,
        ) {
            (true, Some((etex, ev)), Some((ttex, _)), Some(fbg), Some(dbg)) => {
                Some((etex, ev, ttex, fbg, dbg))
            }
            _ => None,
        };

        if let Some((echo_tex, echo_view, echo_temp_tex, feedback_bg, _)) = echo_handles {
            let (tex_w, tex_h) = pipeline.msaa_size;
            encoder.copy_texture_to_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: echo_tex,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                wgpu::TexelCopyTextureInfo {
                    texture: echo_temp_tex,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                wgpu::Extent3d {
                    width: tex_w,
                    height: tex_h,
                    depth_or_array_layers: 1,
                },
            );

            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("visualizer echo feedback pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: echo_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        // REPLACE blend covers every texel, so the prior contents
                        // are never read — clear (matches the bloom blur passes).
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_viewport(0.0, 0.0, tex_w as f32, tex_h as f32, 0.0, 1.0);
            pass.set_scissor_rect(0, 0, tex_w, tex_h);
            pass.set_pipeline(&pipeline.echo_feedback_pipeline);
            pass.set_bind_group(0, feedback_bg, &[]);
            pass.draw(0..3, 0..1);
        }

        let display_bg = pipeline
            .display_bind_group(self.echo_enabled, self.trails_enabled)
            .unwrap_or(blit_bg);

        // Echo keeps the Scope Tunnel out of its feedback (see
        // `echo_backdrop_pipe`), so draw it fresh here, under the displayed
        // scene, where the main pass would have put it. Like the fresh dust it
        // skips the CRT composite.
        if self.echo_enabled && !self.tunnel_data.is_empty() {
            let mut tunnel_pass = Self::begin_overlay_pass(
                encoder,
                target,
                clip_bounds,
                pipeline.msaa_size,
                "visualizer echo fresh-tunnel pass",
            );
            tunnel_pass.set_pipeline(&pipeline.tunnel_pipeline);
            tunnel_pass.set_bind_group(0, &pipeline.bind_group, &[]);
            tunnel_pass.draw(0..3, 0..1);
        }

        // Pass 2: Blit the displayed scene onto the framebuffer with premultiplied alpha blending
        {
            let mut blit_pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("visualizer blit pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load, // Preserve existing framebuffer content
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });

            // Viewport positions the blit at the widget's location on the framebuffer
            let (tex_w, tex_h) = pipeline.msaa_size;
            blit_pass.set_viewport(
                clip_bounds.x as f32,
                clip_bounds.y as f32,
                tex_w as f32,
                tex_h as f32,
                0.0,
                1.0,
            );
            blit_pass.set_scissor_rect(clip_bounds.x, clip_bounds.y, width, height);

            // When CRT is on, the display blit runs through the CRT post-process
            // pipeline instead (same display texture at group 0, CrtParams at
            // group 1). Bloom still composites on top afterward.
            if self.crt_enabled {
                blit_pass.set_pipeline(&pipeline.crt_pipeline);
                blit_pass.set_bind_group(0, display_bg, &[]);
                blit_pass.set_bind_group(1, &pipeline.crt_uniform_bind_group, &[]);
            } else {
                blit_pass.set_pipeline(&pipeline.blit_pipeline);
                blit_pass.set_bind_group(0, display_bg, &[]);
            }
            blit_pass.draw(0..3, 0..1); // Single fullscreen triangle
        }

        // Echo redraws the particle field here, fresh on top of the warped
        // ring feedback. The echo scene is ring-only (Pass 1b), so the dust never
        // enters the warp loop; this pass puts it back on the display un-smeared.
        // Drawn before the bloom composite so the dust sits UNDER its own glow,
        // matching the non-echo layering (where particles live in the resolve the
        // bloom composites over). Gated on echo so the non-echo path is untouched
        // (particles already ride the resolve into the blit there).
        if self.echo_enabled && self.particle_count > 0 {
            let mut particle_pass = Self::begin_overlay_pass(
                encoder,
                target,
                clip_bounds,
                pipeline.msaa_size,
                "visualizer echo fresh-particle pass",
            );
            // Non-MSAA particle pipeline (targets the surface format) — the dust
            // is soft radial falloff, so it needs no multisampling.
            Self::draw_particles(
                &pipeline.particle_pipeline,
                &pipeline.bind_group,
                self.particle_count,
                &mut particle_pass,
            );
        }

        // Pass 3: the Reflection's water, then the bloom composited over the
        // scene and the water. A spilling Reflection's water below the cover
        // is the spill layer's (`draw_spill`), which repeats these over the
        // rows this clip leaves out.
        let water = self.reflection.then_some(display_bg);
        let glow = bloom_views.map(|(.., bg_bloom)| bg_bloom);
        if water.is_some() || glow.is_some() {
            let mut pass = Self::begin_overlay_pass(
                encoder,
                target,
                clip_bounds,
                pipeline.msaa_size,
                "visualizer water + bloom composite pass",
            );
            pipeline.record_water_and_glow(&mut pass, water, glow);
        }
    }
}

impl VisualizerPipeline {
    /// What the display passes show: the echo accumulator while echo is on,
    /// else the trail accumulator while trails are, else the resolve. `None`
    /// before the offscreen targets exist.
    fn display_bind_group(&self, echo: bool, trails: bool) -> Option<&wgpu::BindGroup> {
        let echo_bg = self.blit_bg_echo.as_ref().filter(|_| echo);
        let trail_bg = self.blit_bg_trail.as_ref().filter(|_| trails);
        echo_bg.or(trail_bg).or(self.blit_bind_group.as_ref())
    }

    /// The last display passes, into a pass whose viewport is the canvas:
    /// the Reflection's `water` (mirroring the displayed scene bound here),
    /// then the bloom `glow` additively over it, so the glow spills over the
    /// surface.
    fn record_water_and_glow(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        water: Option<&wgpu::BindGroup>,
        glow: Option<&wgpu::BindGroup>,
    ) {
        if let Some(display) = water {
            pass.set_pipeline(&self.reflection_pipeline);
            pass.set_bind_group(0, display, &[]);
            pass.set_bind_group(1, &self.reflection_uniform_bind_group, &[]);
            pass.draw(0..3, 0..1);
        }
        if let Some(bloom) = glow {
            pass.set_pipeline(&self.bloom_composite_pipeline);
            pass.set_bind_group(0, bloom, &[]);
            pass.draw(0..3, 0..1);
        }
    }

    /// The spill layer's draw: this frame's water below the cover (the
    /// scene's `prepare` planned it, its render filled the textures), into
    /// iced's pass over the rows the scene's clip left out. Nothing without
    /// a plan.
    fn draw_spill(&self, pass: &mut wgpu::RenderPass<'_>) {
        let Some(plan) = self.spill else {
            return;
        };
        let Some(display) = self.display_bind_group(plan.echo, plan.trails) else {
            return;
        };
        let (tex_w, tex_h) = self.msaa_size;
        let [x, y] = plan.origin;
        pass.set_viewport(x, y, tex_w as f32, tex_h as f32, 0.0, 1.0);
        let s = plan.scissor;
        pass.set_scissor_rect(s.x, s.y, s.width, s.height);
        let glow = self.bloom_bg_b.as_ref().filter(|_| plan.bloom);
        self.record_water_and_glow(pass, Some(display), glow);
    }
}

/// How long the visualizer may go undrawn before its offscreen targets are
/// released ([`VisualizerPipeline::release_targets`]). Long enough that a
/// quick trip to another view and back keeps the trails and echo it had.
const TARGETS_IDLE: Duration = Duration::from_secs(2);

/// Whether offscreen targets last drawn into at `last_prepared` have gone
/// unused for [`TARGETS_IDLE`].
fn targets_idle(last_prepared: Option<Instant>, now: Instant) -> bool {
    last_prepared.is_none_or(|drawn| now.saturating_duration_since(drawn) >= TARGETS_IDLE)
}

impl VisualizerPipeline {
    /// Let go of the offscreen targets (the 4x MSAA scene, its resolve, the
    /// bloom pair, the trail and echo accumulators) and what binds them.
    /// `prepare` builds them again, cleared, the next time a mode that
    /// needs them is drawn.
    ///
    /// They are sized to the widget, and nothing else ever freed them:
    /// Scope in fullscreen Theater at 2560x1440 left 352 MB of GPU memory
    /// allocated after the visualizer was switched off, where 160 MB came
    /// back the moment it was drawn again in the small panel (measured
    /// 2026-11-14). MilkDrop frees its renderer the same way
    /// (`MilkdropPipeline::trim`).
    fn release_targets(&mut self) {
        self.msaa_texture = None;
        self.resolve_texture = None;
        self.ring_only_texture = None;
        self.blit_bind_group = None;
        self.bloom_texture_a = None;
        self.bloom_texture_b = None;
        self.bloom_bg_scene = None;
        self.bloom_bg_a = None;
        self.bloom_bg_b = None;
        self.trail_texture = None;
        self.blit_bg_trail = None;
        self.echo_texture = None;
        self.echo_temp = None;
        self.echo_feedback_bg = None;
        self.blit_bg_echo = None;
        self.msaa_size = (0, 0);
        // The accumulators come back empty: start them as a first frame does.
        self.trails_were_active = false;
        self.echo_were_active = false;
    }
}

impl shader::Pipeline for VisualizerPipeline {
    fn new(device: &wgpu::Device, queue: &wgpu::Queue, format: wgpu::TextureFormat) -> Self {
        Self::new(device, queue, format)
    }

    /// iced trims every pipeline once a frame is drawn, mounted or not: the
    /// spill plan only ever describes the frame whose scene made it, and
    /// targets nothing has drawn into for [`TARGETS_IDLE`] are released
    /// (the visualizer was switched off, or its panel left the screen).
    fn trim(&mut self) {
        self.spill = None;
        if self.msaa_size != (0, 0) && targets_idle(self.last_prepared, Instant::now()) {
            self.release_targets();
        }
    }
}

/// Shader-based visualizer widget program
#[derive(Clone)]
pub(crate) struct ShaderVisualizer {
    state: VisualizerState,
    mode: VisualizationMode,
    params: ShaderParams,
}

impl ShaderVisualizer {
    /// Create a new shader visualizer with the given state, mode, and parameters
    pub(crate) fn new(
        state: VisualizerState,
        mode: VisualizationMode,
        params: ShaderParams,
    ) -> Self {
        Self {
            state,
            mode,
            params,
        }
    }
}

impl<Message> shader::Program<Message> for ShaderVisualizer {
    type State = ();
    type Primitive = VisualizerDraw;

    fn update(
        &self,
        _state: &mut Self::State,
        _event: &iced::Event,
        _bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Option<shader::Action<Message>> {
        // Request a redraw when the FFT thread has produced new data, OR (with
        // motion trails on) while the trail is still draining after audio
        // stopped — otherwise a paused trail freezes on screen instead of
        // fading out. Both conditions converge to false when nothing is
        // animating, so a paused/stopped visualizer still drops to near-zero
        // GPU once the trail has faded.
        let feedback_draining =
            (self.params.trails > 0.001 || self.params.echo > 0.001) && self.state.trail_draining();
        if self.state.is_dirty() || feedback_draining {
            Some(shader::Action::request_redraw())
        } else {
            None
        }
    }

    fn draw(
        &self,
        _state: &Self::State,
        _cursor: mouse::Cursor,
        bounds: Rectangle,
    ) -> Self::Primitive {
        // Convert thickness ratios to pixels and create adjusted params
        let mut adjusted_params = self.params.clone();
        // Sized off the band, not the canvas the Horizon's headroom adds to.
        // `prepare` gets the drawn bounds, so both are in drawn px.
        let scale = self.params.drawn_scale;
        let height = bounds.height * scale;
        adjusted_params.headroom = (self.params.headroom * scale).clamp(0.0, height);
        adjusted_params.line_thickness =
            self.params.line_thickness * (height - adjusted_params.headroom);
        // peak_thickness is a ratio (e.g., 0.66 = 66% of bar_width).
        // The WGSL shader multiplies by bar_width to get pixel height,
        // so we pass the ratio through directly (no bounds.height scaling).
        adjusted_params.peak_thickness = self.params.peak_thickness;

        VisualizerDraw::Scene(Box::new(VisualizerPrimitive::new(
            &self.state,
            self.mode,
            &adjusted_params,
        )))
    }
}

/// The Reflection's spill layer: a window-sized shader layer at the root of
/// the view (`Nokkvi::bottom_band_layers`), above everything the cover panel
/// sits among and below the modals, toasts and menus, that draws the water a
/// spilling over-cover Reflection hangs below the cover
/// ([`VisualizerDraw::Spill`]). It draws nothing in a frame whose scene did
/// not spill, and it is inert to events.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct ReflectionSpill;

impl<Message> shader::Program<Message> for ReflectionSpill {
    type State = ();
    type Primitive = VisualizerDraw;

    fn draw(
        &self,
        _state: &Self::State,
        _cursor: mouse::Cursor,
        _bounds: Rectangle,
    ) -> Self::Primitive {
        VisualizerDraw::Spill
    }
}

#[cfg(test)]
mod target_release_tests {
    use super::*;

    /// The targets stay while the visualizer draws, and through a short
    /// absence: a quick look at another view must not cost the trails.
    #[test]
    fn targets_are_kept_while_the_visualizer_is_drawn() {
        let drawn = Instant::now();
        assert!(!targets_idle(Some(drawn), drawn));
        assert!(!targets_idle(
            Some(drawn),
            drawn + Duration::from_millis(1900)
        ));
    }

    /// Scope in fullscreen Theater builds its targets at 2560x1440; with
    /// the visualizer switched off they stayed allocated until the app
    /// quit. Undrawn for the grace, they are released.
    #[test]
    fn targets_undrawn_for_the_grace_are_released() {
        let drawn = Instant::now();
        assert!(targets_idle(Some(drawn), drawn + TARGETS_IDLE));
        assert!(targets_idle(Some(drawn), drawn + Duration::from_secs(60)));
        assert!(targets_idle(None, drawn), "nothing ever drew into them");
    }
}

#[cfg(test)]
mod pixel_grid_tests {
    use super::*;

    /// A Bars config laid out in logical px the way `calculate_bar_layout`
    /// leaves it: whole-number sizes, a half-pixel edge.
    fn bars(count: u32, bar_width: f32, spacing: f32, border: f32, edge: f32) -> VisualizerConfig {
        let mut cfg: VisualizerConfig = bytemuck::Zeroable::zeroed();
        cfg.bar_count = count;
        cfg.bar_width = bar_width;
        cfg.bar_spacing = spacing;
        cfg.border_width = border;
        cfg.edge_spacing = edge;
        cfg.led_segment_height = 4.0;
        cfg
    }

    fn on_grid(value: f32, scale: f32) -> bool {
        let px = value * scale;
        (px - px.round()).abs() < 1e-3
    }

    /// At 160% zoom a 1 px border was 1.6 screen px and a 2 px gap 3.2, so
    /// every edge fell at a different fraction of a pixel and the borders
    /// and gaps drew a pixel wider on some bars than on others.
    #[test]
    fn bar_sizes_land_on_whole_screen_pixels() {
        let scale = 1.6;
        let canvas = 608.0 / scale;
        let (count, width, edge) = super::super::calculate_bar_layout(canvas, 9.0, 2.0, 1.0, 512);
        let mut cfg = bars(count as u32, width, 2.0, 1.0, edge);
        snap_bars_to_grid(&mut cfg, canvas, [scale, scale]);
        for (name, value) in [
            ("bar_width", cfg.bar_width),
            ("bar_spacing", cfg.bar_spacing),
            ("border_width", cfg.border_width),
            ("edge_spacing", cfg.edge_spacing),
            ("led_segment_height", cfg.led_segment_height),
        ] {
            assert!(on_grid(value, scale), "{name} = {} px", value * scale);
        }
        // Each size keeps the nearest whole pixel count to its scaled size.
        assert!((cfg.border_width * scale - 2.0).abs() < 1e-3);
        assert!((cfg.bar_spacing * scale - 3.0).abs() < 1e-3);
    }

    /// The snapped bars still fit the canvas: a bar rounded up gives the
    /// pixel back rather than push the last bar off the edge.
    #[test]
    fn snapped_bars_fit_the_canvas() {
        for scale in [1.0_f32, 1.25, 1.5, 1.6, 1.75, 2.0] {
            let canvas_px = 1000.0_f32;
            let canvas = canvas_px / scale;
            let (count, width, edge) =
                super::super::calculate_bar_layout(canvas, 9.0, 2.0, 1.0, 512);
            let mut cfg = bars(count as u32, width, 2.0, 1.0, edge);
            snap_bars_to_grid(&mut cfg, canvas, [scale, scale]);
            let n = cfg.bar_count as f32;
            let gap = cfg.bar_spacing + cfg.border_width;
            let used = cfg.edge_spacing * 2.0 + n * cfg.bar_width + (n - 1.0) * gap;
            assert!(
                used * scale <= canvas_px + 1e-3,
                "{scale}: {} px of {canvas_px}",
                used * scale
            );
            assert!(cfg.edge_spacing >= 0.0);
        }
    }

    /// At 100% a layout that is already whole pixels keeps its sizes.
    #[test]
    fn whole_pixel_sizes_are_kept_at_one_to_one() {
        // 3 + 40 * 12 + 39 * 3 + 3 = 603
        let mut cfg = bars(40, 12.0, 2.0, 1.0, 3.0);
        snap_bars_to_grid(&mut cfg, 603.0, [1.0, 1.0]);
        assert_eq!(
            (
                cfg.bar_width,
                cfg.bar_spacing,
                cfg.border_width,
                cfg.edge_spacing
            ),
            (12.0, 2.0, 1.0, 3.0)
        );
    }

    /// An LED is a share of the bars' height, so a window three times as
    /// tall draws LEDs three times as tall (the same count per column) where
    /// a fixed pixel height tripled the count, and each lands on whole
    /// screen px at any zoom.
    #[test]
    fn led_segments_keep_their_share_of_the_bars() {
        for scale in [1.0_f32, 1.25, 1.6, 2.0] {
            let sized = |scene_h: f32| {
                let mut cfg = bars(40, 12.0, 2.0, 1.0, 3.0);
                cfg.led_segment_height = led_segment_height(0.02, scene_h);
                snap_bars_to_grid(&mut cfg, 603.0, [scale, scale]);
                cfg.led_segment_height
            };
            let (small, large) = (sized(250.0), sized(750.0));
            assert!(on_grid(small, scale) && on_grid(large, scale), "{scale}");
            // 2% of 250 and of 750 px, each within half a screen px.
            assert!(
                (small - 5.0).abs() * scale <= 0.5 + 1e-3,
                "{scale}: {small}"
            );
            assert!(
                (large - 15.0).abs() * scale <= 0.5 + 1e-3,
                "{scale}: {large}"
            );
        }
        // A share of a sliver still draws one row.
        let mut cfg = bars(40, 12.0, 2.0, 1.0, 3.0);
        cfg.led_segment_height = led_segment_height(0.005, 20.0);
        snap_bars_to_grid(&mut cfg, 603.0, [1.0, 1.0]);
        assert_eq!(cfg.led_segment_height, 1.0);
    }

    /// A border stays at least one screen pixel at any zoom, and no border
    /// stays none.
    #[test]
    fn a_border_never_rounds_away() {
        let mut thin = bars(40, 12.0, 2.0, 1.0, 3.0);
        // 0.4 of a pixel would round to none.
        snap_bars_to_grid(&mut thin, 1200.0, [0.4, 0.4]);
        assert!((thin.border_width * 0.4 - 1.0).abs() < 1e-3);
        let mut none = bars(40, 12.0, 2.0, 0.0, 3.0);
        snap_bars_to_grid(&mut none, 600.0, [1.6, 1.6]);
        assert_eq!(none.border_width, 0.0);
    }
}

#[cfg(test)]
mod layout_tests {
    use super::*;

    #[test]
    fn config_size_and_alignment_are_pinned() {
        assert_eq!(core::mem::size_of::<VisualizerConfig>(), 8336);
        assert_eq!(core::mem::align_of::<VisualizerConfig>(), 16);
        assert_eq!(core::mem::size_of::<VisualizerConfig>() % 16, 0);
    }

    #[test]
    fn flash_data_is_sixteen_byte_aligned() {
        assert_eq!(core::mem::offset_of!(VisualizerConfig, scope_radius), 136);
        assert_eq!(core::mem::offset_of!(VisualizerConfig, flash_data) % 16, 0);
    }

    fn close(a: [f32; 4], b: [f32; 4]) -> bool {
        a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-3)
    }

    /// The Reflection with no room below the widget: its water stays in the band.
    const IN_BAND: Water = Water::Reflection { room: 0.0 };

    #[test]
    fn a_band_without_headroom_or_water_is_the_whole_canvas() {
        let canvas = [10.0, 20.0, 300.0, 100.0];
        let (backdrop, scene) = BandLayout::new(0.0, 100.0, Water::Dry).rects(canvas);
        assert!(close(backdrop, canvas) && close(scene, canvas));
        assert_eq!(
            BandLayout::default(),
            BandLayout::new(0.0, 100.0, Water::Dry)
        );
        assert_eq!(BandLayout::default().rows(57), 57);
    }

    /// The scene sits under the headroom and above the waterline; the
    /// backdrop (Horizon) covers both, down to the same waterline the
    /// Reflection mirrors about.
    #[test]
    fn headroom_lifts_the_backdrop_above_the_scene() {
        let canvas = [0.0, 0.0, 400.0, 125.0];
        let band = BandLayout::new(25.0, 125.0, IN_BAND);
        let (backdrop, scene) = band.rects(canvas);
        let scene_h = 100.0 * WATER_LINE;
        assert!(close(scene, [0.0, 25.0, 400.0, scene_h]));
        assert!(close(backdrop, [0.0, 0.0, 400.0, 25.0 + scene_h]));
        assert!((band.water_line() - (25.0 + scene_h) / 125.0).abs() < 1e-6);
        assert_eq!(band.rows(125), (25.0 + scene_h).round() as u32);
        assert_eq!(band.spill(), 0.0);

        let dry = BandLayout::new(25.0, 125.0, Water::Dry);
        assert!(close(dry.rects(canvas).1, [0.0, 25.0, 400.0, 100.0]));
        assert!((dry.water_line() - 1.0).abs() < 1e-6);
    }

    #[test]
    fn headroom_never_exceeds_the_canvas() {
        let band = BandLayout::new(500.0, 100.0, Water::Dry);
        let (backdrop, scene) = band.rects([0.0, 0.0, 50.0, 100.0]);
        assert!(scene[3].abs() < 1e-6 && backdrop[3] <= 100.0);
        assert_eq!(band.rows(100), 100);
    }

    /// Room below the widget lets the water hang out of it. The scene and
    /// the water keep the in-band proportions and share the band plus the
    /// room, so the waterline sinks as the room grows, meets the widget's
    /// bottom edge once the room holds a whole reflection (the scene then
    /// fills the band), and never sinks past it. The water always ends at
    /// the canvas bottom.
    #[test]
    fn room_below_the_widget_lets_the_water_hang_out_of_it() {
        let (headroom, canvas_h, w) = (25.0, 125.0, 400.0);
        let band_h = canvas_h - headroom;
        let whole = band_h * (1.0 - WATER_LINE) / WATER_LINE;
        let scene_of = |b: BandLayout| b.rects([0.0, 0.0, w, canvas_h + b.spill()]).1[3];

        let mut last_line = BandLayout::new(headroom, canvas_h, IN_BAND).water_line() * canvas_h;
        for room in [5.0, whole * 0.5, whole * 0.99] {
            let b = BandLayout::new(headroom, canvas_h, Water::Reflection { room });
            let total = canvas_h + b.spill();
            assert!(
                (b.spill() - room).abs() < 1e-3,
                "takes the room it is given"
            );
            let scene = scene_of(b);
            assert!((scene - (band_h + room) * WATER_LINE).abs() < 1e-3);
            let line = b.water_line() * total;
            assert!((line - (headroom + scene)).abs() < 1e-3);
            assert!(line > last_line, "the waterline sinks as the room grows");
            assert!(
                line < canvas_h,
                "short of a whole reflection it stays on the widget"
            );
            last_line = line;
            // The water below the line fills the rest of the canvas.
            assert!(((total - line) - scene * (1.0 - WATER_LINE) / WATER_LINE).abs() < 1e-2);
        }

        for room in [whole, whole * 3.0] {
            let b = BandLayout::new(headroom, canvas_h, Water::Reflection { room });
            assert!(
                (b.spill() - whole).abs() < 1e-3,
                "only a whole reflection hangs out"
            );
            assert!(
                (scene_of(b) - band_h).abs() < 1e-3,
                "the scene fills the band"
            );
            let line = b.water_line() * (canvas_h + b.spill());
            assert!(
                (line - canvas_h).abs() < 1e-3,
                "the waterline is the widget's edge"
            );
        }

        // A floor above the widget's edge is no room at all, and without
        // the Reflection there is no water to hang out.
        let squeezed = BandLayout::new(headroom, canvas_h, Water::Reflection { room: -40.0 });
        assert_eq!(squeezed, BandLayout::new(headroom, canvas_h, IN_BAND));
        let dry = BandLayout::new(headroom, canvas_h, Water::Dry);
        assert_eq!(dry.spill(), 0.0);
        assert!((scene_of(dry) - band_h).abs() < 1e-3);
    }

    /// The spill's scissor starts on the row where the scene's clip ends:
    /// iced snaps that clip from the widget's bounds (nudged, then rounded,
    /// `iced_wgpu::nudge`), and both halves of the canvas share one
    /// viewport origin, so the water meets itself at the cover's edge
    /// without a gap or a doubled row. It is clamped to the target.
    #[test]
    fn the_spill_scissor_meets_the_scenes_clip() {
        use iced::{Point, Size, Vector};

        for (bounds, scale) in [
            (
                Rectangle::new(Point::new(0.0, 33.0), Size::new(608.0, 243.2)),
                1.0,
            ),
            (
                Rectangle::new(Point::new(10.25, 5.25), Size::new(300.5, 100.25)),
                2.0,
            ),
            (
                Rectangle::new(Point::new(3.3, 7.7), Size::new(200.0, 80.4)),
                1.25,
            ),
        ] {
            let target = Size::new(4000, 4000);
            let clip = (bounds * scale + Vector::new(0.001, 0.001))
                .snap()
                .expect("a visible widget");
            let plan = spill_scissor(&bounds, 50.0, scale, target).expect("room below");
            assert_eq!(plan.x, clip.x);
            assert_eq!(plan.width, clip.width);
            assert_eq!(plan.y, clip.y + clip.height, "starts where the clip ends");
            assert_eq!(
                spill_origin(&bounds, scale),
                [clip.x as f32, clip.y as f32],
                "one viewport origin for both halves"
            );
        }

        let bounds = Rectangle::new(iced::Point::new(0.0, 900.0), iced::Size::new(400.0, 100.0));
        let clamped = spill_scissor(&bounds, 300.0, 1.0, iced::Size::new(300, 1080))
            .expect("partly on screen");
        assert_eq!((clamped.width, clamped.y, clamped.height), (300, 1000, 80));
        assert_eq!(
            spill_scissor(&bounds, 300.0, 1.0, iced::Size::new(300, 1000)),
            None,
            "entirely below the target"
        );
        assert_eq!(
            spill_scissor(&bounds, 0.0, 1.0, iced::Size::new(300, 1080)),
            None
        );
    }
}
