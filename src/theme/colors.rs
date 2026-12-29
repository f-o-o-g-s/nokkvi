//! Theme color accessors and color math — palette tokens, blending,
//! contrast helpers, accent-wash, and the derived highlight-fill family.

use iced::Color;
use nokkvi_data::types::theme_file::VisualizerColors;

use super::{is_light_mode, read_color};
use crate::theme_config::ResolvedTheme;

// ============================================================================
// Background Colors
// ============================================================================

#[inline]
pub(crate) fn bg0_hard() -> Color {
    read_color(|t| t.bg0_hard)
}
#[inline]
pub(crate) fn bg0() -> Color {
    read_color(|t| t.bg0)
}
#[inline]
pub(crate) fn bg0_soft() -> Color {
    read_color(|t| t.bg0_soft)
}
#[inline]
pub(crate) fn bg1() -> Color {
    read_color(|t| t.bg1)
}
#[inline]
pub(crate) fn bg2() -> Color {
    read_color(|t| t.bg2)
}
#[inline]
pub(crate) fn bg3() -> Color {
    read_color(|t| t.bg3)
}

// ============================================================================
// Foreground Colors
// ============================================================================

#[inline]
pub(crate) fn fg4() -> Color {
    read_color(|t| t.fg4)
}
#[inline]
pub(crate) fn fg3() -> Color {
    read_color(|t| t.fg3)
}
#[inline]
pub(crate) fn fg2() -> Color {
    read_color(|t| t.fg2)
}
#[inline]
pub(crate) fn fg1() -> Color {
    read_color(|t| t.fg1)
}
#[inline]
pub(crate) fn fg0() -> Color {
    read_color(|t| t.fg0)
}

// ============================================================================
// Accent Colors
// ============================================================================

#[inline]
pub(crate) fn accent() -> Color {
    read_color(|t| t.accent)
}
#[inline]
pub(crate) fn accent_bright() -> Color {
    read_color(|t| t.accent_bright)
}
#[inline]
pub(crate) fn accent_border_light() -> Color {
    read_color(|t| t.accent_border_light)
}

/// Loud accent for a FILLED surface: active mode toggle, selected pill,
/// progress fill, checked box, the now-playing row. (A nav's current tab is
/// quieter: [`quiet_tab`].) Equal to
/// `accent_bright()` on every theme; the dynamic accent moves it closer to the
/// cover, because a fill only has to stand out from the chrome while
/// `accent_bright()` must also read as text. Pair it with
/// [`on_accent_fill`] for anything drawn on top — never `bg0_hard()`.
#[inline]
pub(crate) fn accent_fill() -> Color {
    read_color(|t| t.roles.map_or(t.accent_bright, |r| r.accent_fill))
}

/// Calm counterpart of [`accent_fill`] (a theme's `accent()`): pressed pills,
/// the SFX slider, expanded-parent rows.
#[inline]
pub(crate) fn accent_fill_calm() -> Color {
    read_color(|t| t.roles.map_or(t.accent, |r| r.accent_fill_calm))
}

/// Ink for text and icons on [`accent_fill`] / [`accent_fill_calm`]. A theme's
/// `bg0_hard()`; under the dynamic accent, whatever clears 4.5:1 on both fills.
#[inline]
pub(crate) fn on_accent_fill() -> Color {
    read_color(|t| t.roles.map_or(t.bg0_hard, |r| r.on_accent_fill))
}

/// Filled rating stars: the theme's `star_bright`, or the accent while it
/// follows the cover (so stars match it instead of clashing with it).
#[inline]
pub(crate) fn rating_color() -> Color {
    read_color(|t| t.roles.map_or(t.star_bright, |r| r.rating))
}

/// Filled love hearts: the theme's `danger_bright`, or the accent while it
/// follows the cover.
#[inline]
pub(crate) fn love_color() -> Color {
    read_color(|t| t.roles.map_or(t.danger_bright, |r| r.love))
}

// The now-playing and selected slot highlights are no longer per-theme stored
// colors. They are derived from the live accent tokens with built-in contrast
// guards — see the "Highlight-fill family" section below
// (`playing_fill` / `selected_fill_resolved` / `legible_text_on`). The
// `accent.now_playing` / `accent.selected` TOML fields are still parsed for
// round-trip compatibility (the `star.base` precedent) but no longer consumed.

/// Semi-transparent accent color for text input selection highlights.
///
/// Iced's `text_input::Style` has no `selected_text_color` field — the text
/// always renders with `style.value` color even during selection. Using an
/// opaque accent background makes text unreadable when theme foreground and
/// accent colors have poor contrast (e.g. peach text on green highlight).
/// A translucent tint lets the underlying background show through, keeping
/// the text readable across all theme combinations.
#[inline]
pub(crate) fn selection_color() -> Color {
    let mut c = accent_bright();
    c.a = 0.35;
    c
}

// ============================================================================
// Semantic Colors
// ============================================================================

#[inline]
pub(crate) fn danger() -> Color {
    read_color(|t| t.danger)
}
#[inline]
pub(crate) fn danger_bright() -> Color {
    read_color(|t| t.danger_bright)
}
#[inline]
pub(crate) fn success() -> Color {
    read_color(|t| t.success)
}
#[inline]
pub(crate) fn warning() -> Color {
    read_color(|t| t.warning)
}
#[inline]
pub(crate) fn warning_bright() -> Color {
    read_color(|t| t.warning_bright)
}
// Stars render through `rating_color()` (the accent role section above):
// a theme's `star_bright`, or the accent while it follows the cover. The base
// `palette.star.base` still lives in the TOML schema so existing themes
// round-trip without a migration.

// ============================================================================
// Chrome Border (1px hairline separators)
// ============================================================================

/// Hairline border color used by chrome dividers (between nav bars, list
/// rows, capsules). Per-theme in TOML, falls back to a darkened
/// `bg0_hard()` when unset. Replaces hard-coded `#1a2024`-style dividers.
#[inline]
pub(crate) fn border() -> Color {
    read_color(|t| t.border)
}

// ============================================================================
// Color Blending Helpers
// ============================================================================
// Used by `darken()` (the border-token fallback in theme_config and the
// `status_strip_bg` derivation), and by `slot_list`'s depth-darkening of
// now-playing rows. The flat redesign removed the 3D bevel chrome, taking
// the old `border_3d_*` / sRGB `lighten` helpers with it. `lighten_oklch()`
// is the perceptual replacement for "a brighter version of the same accent"
// (the now-playing glow lights), brightening without the sRGB-toward-white
// desaturation/hue-drift the old helper suffered.

/// Blend a color toward a target color by the given factor (0.0 = base, 1.0 = target).
#[inline]
pub(super) fn blend_toward(base: Color, target: Color, factor: f32) -> Color {
    Color {
        r: base.r + (target.r - base.r) * factor,
        g: base.g + (target.g - base.g) * factor,
        b: base.b + (target.b - base.b) * factor,
        a: base.a, // Keep original alpha
    }
}

/// Blend `color` toward the theme's brightest foreground (`fg0()`) by
/// `factor`: lighter on a dark palette, darker on a light one, so a highlight
/// built from it stands apart from `color` in both modes (the seek bar's
/// playhead cell and hovered played range).
#[inline]
pub(crate) fn toward_foreground(color: Color, factor: f32) -> Color {
    blend_toward(color, fg0(), factor)
}

/// Darken a color by blending it toward black.
#[inline]
pub(crate) fn darken(color: Color, amount: f32) -> Color {
    blend_toward(color, Color::BLACK, amount)
}

/// Lighten a color perceptually by lifting its Oklch lightness toward white by
/// `amount` (0.0 = unchanged, 1.0 = `l` driven to 1.0), holding hue and chroma.
///
/// The perceptual counterpart to `darken()` and the replacement for the removed
/// sRGB toward-white `lighten`. Naive sRGB lerp-toward-white desaturates as it
/// brightens (chroma collapses to 0 at white) and drifts hue through the blend,
/// so a saturated accent reads as a washed-out grey tint rather than a brighter
/// version of itself. Lifting Oklch `l` while keeping `c`/`h` yields a genuinely
/// brighter same-hue accent. Alpha is preserved (Oklch round-trips it). On a
/// low-chroma/near-white accent the lift is near a no-op, which is correct.
#[inline]
pub(crate) fn lighten_oklch(color: Color, amount: f32) -> Color {
    let mut oklch = color.into_oklch();
    oklch.l = (oklch.l + (1.0 - oklch.l) * amount).min(1.0);
    Color::from_oklch(oklch)
}

// ============================================================================
// Accent-wash family (single source of truth)
// ============================================================================
//
// The playlist / queue "Playing From" header banner and the `HoverOverlay`
// hover/press feedback are the same recipe — a faint pull of the live theme
// `accent()` over a surface. Both route through `accent_wash` / `hover_tint`
// so a 22nd theme or a new wash site inherits the look for free and cannot
// silently re-fork the recipe (the duplication this consolidated removed).

/// Faint accent-wash factor for the playlist / queue "Playing From" header
/// banner — `bg0_soft()` lerped this far toward `accent()`.
pub(crate) const HEADER_WASH: f32 = 0.07;

/// Blend `base` toward the active theme `accent()` by `factor` (0.0 = base,
/// 1.0 = pure accent). Preserves `base`'s alpha (opaque base → opaque wash).
/// The single home for the accent-wash family.
#[inline]
pub(crate) fn accent_wash(base: Color, factor: f32) -> Color {
    blend_toward(base, accent(), factor)
}

/// Alpha `HoverOverlay` deposits its pigment at under the pointer: subtle on
/// any ground. [`resolve_quiet_tab`] keeps its contrast floors under it.
pub(crate) const HOVER_ALPHA: f32 = 0.10;

/// Opaque pigment the hover/press overlay deposits over a NEUTRAL surface.
///
/// `HoverOverlay` applies its own hover/press alpha on top, so the live
/// src-over composite equals `lerp(surface, this, alpha)` — the same
/// accent wash as the header, viewed at the overlay's alpha. Light mode
/// pulls toward `accent()`; dark toward the brighter `accent_bright()` so it
/// still reads over dark chrome. Fixes the pre-redesign light-mode no-op
/// (a near-black tint at 10% over a near-`bg0_hard()` surface was invisible).
#[inline]
pub(crate) fn hover_tint() -> Color {
    if is_light_mode() {
        accent()
    } else {
        accent_bright()
    }
}

/// Hover/press pigment for a surface that is ALREADY filled with
/// `accent_fill()`: an active player mode toggle, a lit chip. (A nav's current
/// tab is no such surface: its [`QuietTab`] fill takes the plain wash.)
///
/// Depositing the accent wash there is a near-no-op (accent over accent), so
/// these surfaces get a CONTRASTING neutral pull instead: whichever of
/// `bg0_hard()` / `fg0()` stands further from the fill. Measured rather than
/// keyed on the mode, because a fill can sit on either side of mid-grey in
/// either mode — a cover-derived accent on a dark palette is light, where the
/// mode-keyed `fg0()` pull would be light on light. Call sites opt in via
/// [`HoverOverlay::on_accent_surface`] with their own active flag.
///
/// [`HoverOverlay::on_accent_surface`]: crate::widgets::hover_overlay::HoverOverlay::on_accent_surface
#[inline]
pub(crate) fn hover_tint_on_accent() -> Color {
    let fill = accent_fill();
    let (chrome, ink) = (bg0_hard(), fg0());
    if contrast_ratio(fill, chrome) >= contrast_ratio(fill, ink) {
        chrome
    } else {
        ink
    }
}

// ============================================================================
// Contrast helpers
// ============================================================================
//
// Several shipped light-mode palettes tune `accent.now_playing` / `selected`
// to muted, low-saturation hues that match the surrounding chrome aesthetic.
// When those colors are reused as *text* (metadata strip title/artist), the
// luminance ends up too close to `bg0_hard()` and the text becomes unreadable
// even though the same accent reads fine as a fill or border. The helpers
// below let a render path nudge such a color back into a legible band
// without disturbing dark-mode behavior or the original theme palette.

/// WCAG 2.1 relative luminance.
#[inline]
pub(super) fn relative_luminance(c: Color) -> f32 {
    let channel = |v: f32| {
        if v <= 0.03928 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * channel(c.r) + 0.7152 * channel(c.g) + 0.0722 * channel(c.b)
}

/// The lightest parseable peak color in a visualizer palette — the Harbour
/// scene's starlight (stars + moon face). Picked by luminance rather than
/// position so a theme's peak ORDER (which drives the visualizer's height and
/// cycle modes) can't turn the night sky's light sources dark.
pub(crate) fn brightest_peak_color(viz: &VisualizerColors) -> Option<Color> {
    viz.peak_gradient_colors
        .iter()
        .filter_map(|hex| crate::theme_config::parse_hex_color(hex))
        .max_by(|a, b| relative_luminance(*a).total_cmp(&relative_luminance(*b)))
}

/// WCAG contrast ratio between two colors. Result is in `[1.0, 21.0]`.
#[inline]
pub(crate) fn contrast_ratio(a: Color, b: Color) -> f32 {
    let la = relative_luminance(a);
    let lb = relative_luminance(b);
    let (light, dark) = if la >= lb { (la, lb) } else { (lb, la) };
    (light + 0.05) / (dark + 0.05)
}

/// Minimum contrast we aim for when used as small (10 px) UI text — WCAG AA
/// for normal text.
pub(super) const LEGIBLE_TEXT_CONTRAST: f32 = 4.5;

/// Push `color` toward whichever pure extreme (black or white) maximizes its
/// WCAG contrast against `reference`, stopping as soon as the contrast clears
/// `floor` (or at a near-full blend, which is guaranteed to clear ~4.58:1).
///
/// Bidirectional and surface-aware: the target extreme is the one farthest in
/// luminance from `reference` (= [`legible_text_on`] of the reference), so a
/// too-light color over a light surface darkens, and a too-dark color over a
/// dark surface lightens. This single primitive backs legible strip / chrome
/// text in BOTH modes — it replaces the old light-only `darken_until_legible`,
/// which could not lift a too-dark color on a dark theme.
pub(super) fn legible_against(color: Color, reference: Color, floor: f32) -> Color {
    push_until(color, legible_text_on(reference), |candidate| {
        contrast_ratio(candidate, reference) >= floor
    })
}

/// `color`, or its first blend toward `target` (in steps of 5%) that `clears`;
/// a near-full blend where none does.
fn push_until(color: Color, target: Color, clears: impl Fn(Color) -> bool) -> Color {
    if clears(color) {
        return color;
    }
    let mut adjusted = color;
    let mut amount: f32 = 0.05;
    while amount < 0.99 {
        adjusted = blend_toward(color, target, amount);
        if clears(adjusted) {
            return adjusted;
        }
        amount += 0.05;
    }
    adjusted
}

/// Make `color` legible as small strip / chrome text over the surface it is
/// ACTUALLY painted on (`status_strip_bg()` for the status strip, `bg0_hard()`
/// for the nav bar / mini-player). Surface-aware and bidirectional — fixes
/// both the old dark-mode no-op and the wrong-surface measurement.
#[inline]
pub(crate) fn legible_strip_text(color: Color, surface: Color) -> Color {
    legible_against(color, surface, LEGIBLE_TEXT_CONTRAST)
}

// ============================================================================
// Highlight-fill family (single source of truth)
// ============================================================================
//
// Selected/center and now-playing/expanded slots render as OPAQUE accent fills
// with the row text forced to a guaranteed-legible color. Unlike the
// translucent hover wash (which leaves the row's own text untouched), the
// readability of a fill is governed by its FORCED TEXT, so this family pairs a
// derived fill with `legible_text_on`. Both fills are derived from the live
// accent tokens — the per-theme `now_playing` / `selected` TOML values are no
// longer consumed — so a new theme inherits readable, mutually-distinct
// highlights for free instead of hand-tuning two colors that could (and did,
// e.g. Everforest light) land unreadable.

/// Minimum WCAG contrast kept between the now-playing fill and the selected
/// fill, so the playing row stays distinguishable from the keyboard-cursor row
/// when both are visible at once.
pub(super) const FILL_DISTINCT_CONTRAST: f32 = 1.5;

/// Pick pure black or white as the forced text/ink for an opaque highlight
/// `fill`, choosing whichever yields more WCAG contrast. Provably ≥ 4.58:1
/// against ANY fill (the black/white contrast curves cross at luminance
/// ≈ 0.179, where both equal 4.58), so the forced text always clears AA — even
/// for a future low-contrast accent.
#[inline]
pub(crate) fn legible_text_on(fill: Color) -> Color {
    if contrast_ratio(fill, Color::BLACK) >= contrast_ratio(fill, Color::WHITE) {
        Color::BLACK
    } else {
        Color::WHITE
    }
}

/// A visible ring for an opaque highlight chip: blends `fill` toward its own
/// forced text color (the guaranteed-contrasting extreme), so the border is
/// always perceptible against the fill regardless of theme. Every current caller
/// (the now-playing / expanded-parent rows and the drag-preview ghost) passes
/// `strength` 1.0 for a max-contrast ring; lower strengths give a subtler ring.
/// In-list selection no longer uses this — it is border-only over the plain row
/// bg, with a contrast-floored accent ring (see [`selection_ring_on`]).
#[inline]
pub(crate) fn highlight_border(fill: Color, strength: f32) -> Color {
    blend_toward(fill, legible_text_on(fill), strength)
}

/// Minimum WCAG non-text / UI-component contrast (3:1) kept between the in-list
/// selection ring and the row background it is drawn on. A border-only selection
/// has no fill swap or text recolor to fall back on, so the ring is the SOLE cue
/// and must clear this floor on every theme — unlike the theme picker swatch list
/// it mirrors, which leans on an always-visible swatch + center-anchor + hint.
pub(super) const SELECTION_RING_MIN_CONTRAST: f32 = 3.0;

/// Resolve the in-list selection ring color for a row whose background is `bg`.
/// Starts from `accent_bright` (so the ring reads as "the theme accent", exactly
/// like the theme picker swatch list) and only nudges it toward `bg`'s
/// contrasting extreme when the raw accent sits too close to `bg` to register as
/// a thin 2 px ring — so a selection is never invisible on a low-contrast theme
/// (e.g. Firmium light's near-bg gold). On
/// the great majority of themes the accent already clears the floor and is
/// returned unchanged. Pure in its inputs so the all-themes gauntlet can sweep
/// it; [`selection_ring_on`] is the live-theme wrapper.
pub(super) fn selection_ring(accent_bright: Color, bg: Color) -> Color {
    legible_against(accent_bright, bg, SELECTION_RING_MIN_CONTRAST)
}

/// Live-theme [`selection_ring`]: the contrast-floored accent ring for a selected
/// slot drawn over background `bg` (the row's per-depth `bg0`/`bg1`/`bg2`).
#[inline]
pub(crate) fn selection_ring_on(bg: Color) -> Color {
    selection_ring(accent_bright(), bg)
}

/// The colours of a navigation's cells (the top bar, the sidebar, a
/// Navigation pane, a pane's own tabs): the current view's is a raised fill
/// with a line of the accent along one edge, quieter than the playing row,
/// which wears the accent as its whole fill.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct QuietTab {
    /// The raised ground of the current cell, and of an open menu's button.
    pub fill: Color,
    /// The label or icon on `fill`.
    pub ink: Color,
    /// The accent line that marks the current cell.
    pub line: Color,
    /// The label or icon of any other cell, on the bar itself.
    pub idle_ink: Color,
}

/// How far the current cell's fill stands off the bar, at least. In 17 of the 46
/// shipped palettes `bg1` is closer than this (1.03:1 at the least), and in 11
/// of those the labels are no help: `fg0` is no stronger than `fg2`. 1.15 is
/// about Svalbard dark's own step, where the cell is found at a glance.
pub(super) const RAISED_FILL_MIN_CONTRAST: f32 = 1.15;

/// Resolve [`QuietTab`] for one palette (`light` picks the hover pigment, as
/// [`hover_tint`] does). Every pair keeps its floor at rest and under the
/// pointer, whose wash tints the ground and the line but not the glyphs over
/// them:
/// - the fill is `bg1`, off the bar by [`RAISED_FILL_MIN_CONTRAST`];
/// - the inks read at [`LEGIBLE_TEXT_CONTRAST`]. The current one is `fg0`, or the
///   idle ink where `fg0` is the fainter of the two (Kanagawa light), so the
///   current label never looks the dimmer one;
/// - the line shows at [`SELECTION_RING_MIN_CONTRAST`] on the fill and on the
///   bar beside it. It starts from the fill shade, as every filled surface
///   does: under a cover's accent that is the playing row's own colour, where
///   the text shade beside it read as another one.
pub(super) fn resolve_quiet_tab(t: &ResolvedTheme, light: bool) -> QuietTab {
    resolve_quiet_cell(t, light, t.bg0_hard, t.bg1)
}

/// [`resolve_quiet_tab`] for the rows of an open menu, whose ground is `bg1`:
/// the current row is raised from that by the same step, to `bg2`, and every
/// pair keeps the same floors.
pub(super) fn resolve_quiet_menu_row(t: &ResolvedTheme, light: bool) -> QuietTab {
    resolve_quiet_cell(t, light, t.bg1, t.bg2)
}

fn resolve_quiet_cell(t: &ResolvedTheme, light: bool, bar: Color, raised: Color) -> QuietTab {
    let fill = push_until(raised, legible_text_on(bar), |fill| {
        contrast_ratio(fill, bar) >= RAISED_FILL_MIN_CONTRAST
    });
    let pigment = if light { t.accent } else { t.accent_bright };
    let hovered = |color| blend_toward(color, pigment, HOVER_ALPHA);
    let reads = |ink, ground, floor| {
        contrast_ratio(ink, ground) >= floor && contrast_ratio(ink, hovered(ground)) >= floor
    };

    let idle_ink = push_until(t.fg2, legible_text_on(bar), |ink| {
        reads(ink, bar, LEGIBLE_TEXT_CONTRAST)
    });
    let stronger = if contrast_ratio(t.fg0, bar) >= contrast_ratio(idle_ink, bar) {
        t.fg0
    } else {
        idle_ink
    };
    let ink = push_until(stronger, legible_text_on(fill), |ink| {
        reads(ink, fill, LEGIBLE_TEXT_CONTRAST)
    });
    let accent = t.roles.map_or(t.accent_bright, |roles| roles.accent_fill);
    let line = push_until(accent, legible_text_on(fill), |line| {
        [
            (line, fill),
            (line, bar),
            (hovered(line), hovered(fill)),
            (hovered(line), bar),
        ]
        .into_iter()
        .all(|(line, ground)| contrast_ratio(line, ground) >= SELECTION_RING_MIN_CONTRAST)
    });
    QuietTab {
        fill,
        ink,
        line,
        idle_ink,
    }
}

/// What [`resolve_quiet_tab`] reads of a palette.
#[derive(Clone, Copy, PartialEq)]
struct QuietTabInputs {
    bar: Color,
    bg1: Color,
    fg0: Color,
    fg2: Color,
    accent: Color,
    accent_bright: Color,
    accent_fill: Option<Color>,
    light: bool,
}

impl QuietTabInputs {
    fn of(t: &ResolvedTheme, light: bool) -> Self {
        Self {
            bar: t.bg0_hard,
            bg1: t.bg1,
            fg0: t.fg0,
            fg2: t.fg2,
            accent: t.accent,
            accent_bright: t.accent_bright,
            accent_fill: t.roles.map(|roles| roles.accent_fill),
            light,
        }
    }
}

thread_local! {
    /// The last palette's [`QuietTab`]. Every tab asks for it two or three
    /// times a frame, and its contrast search changes only with the palette.
    static QUIET_TAB: std::cell::Cell<Option<(QuietTabInputs, QuietTab)>> =
        const { std::cell::Cell::new(None) };
}

/// The live theme's [`QuietTab`], solved once per palette.
pub(crate) fn quiet_tab() -> QuietTab {
    let light = is_light_mode();
    read_color(|t| {
        let inputs = QuietTabInputs::of(t, light);
        QUIET_TAB.with(|memo| match memo.get() {
            Some((seen, tab)) if seen == inputs => tab,
            Some(_) | None => {
                let tab = resolve_quiet_tab(t, light);
                memo.set(Some((inputs, tab)));
                tab
            }
        })
    })
}

/// The live theme's [`resolve_quiet_menu_row`]. Asked for only while a menu
/// that marks its current row is open, so it is solved each time.
pub(crate) fn quiet_menu_row() -> QuietTab {
    let light = is_light_mode();
    read_color(|t| resolve_quiet_menu_row(t, light))
}

/// Resolve the lyric active-line ink for the glyph-halo surface. The lyric
/// viewport backs every glyph with a near-opaque `bg0_hard` halo, so the
/// arrived active line formally rides the `(accent_bright, bg0_hard)` pair —
/// which is NOT guaranteed legible on every theme (Svalbard light's raw
/// accent reaches only 2.61:1 there). Starts from `accent_bright` so the line
/// still reads as "the theme accent" and only nudges toward the contrasting
/// extreme when the raw accent sits under the UI-component floor.
///
/// The floor is deliberately 3.0, not the 4.5 body-text floor, although the
/// line is 16 px text: measured across all 46 shipped variants, a 4.5 floor
/// would recolor the accent on 20 of them — including four DARK modes (iced
/// 4.26, solarized 3.75, enthroned 4.43, frappé 4.39) whose active-line hue
/// is signed-off aesthetic. 3.0 engages on only the 9 genuinely broken pairs
/// (all light modes, 1.60–2.71). The line also arrives by fading FROM `fg0`
/// (which is gauntlet-pinned ≥ 4.5 on `bg0_hard`), so sub-4.5 exposure is
/// only at full arrival. Raising the floor to 4.5 is a one-constant owner
/// call, not a redesign. Pure in its inputs so the all-themes gauntlet can
/// sweep it; [`lyrics_accent`] is the live-theme wrapper.
pub(super) fn resolve_lyrics_accent(accent_bright: Color, bg0_hard: Color) -> Color {
    legible_against(accent_bright, bg0_hard, SELECTION_RING_MIN_CONTRAST)
}

/// The active lyric line's ink: [`resolve_lyrics_accent`] of the theme's
/// accent, or the cover's while the accent follows it.
#[inline]
pub(crate) fn lyrics_accent() -> Color {
    read_color(|t| {
        t.roles.map_or_else(
            || resolve_lyrics_accent(t.accent_bright, t.bg0_hard),
            |r| r.lyrics,
        )
    })
}

/// `ink` moved away from the background, its hue and as much of its color as
/// sRGB holds kept, until it stands out there like a headline (10:1): the sung
/// line beside the cover in Theater Mode, over a light of the same colors.
pub(crate) fn ink_that_stands_out(ink: Color) -> Color {
    const FLOOR: f32 = 10.0;
    const STEP: f32 = 0.02;
    let ground = bg0_hard();
    let seed = super::AccentSeed::from_color(ink);
    let step = if legible_text_on(ground) == Color::WHITE {
        STEP
    } else {
        -STEP
    };
    let mut l = seed.lightness;
    let mut out = ink;
    while contrast_ratio(out, ground) < FLOOR && (0.12..0.96).contains(&l) {
        l += step;
        out = seed.shade(l, seed.chroma);
    }
    out
}

/// Least [`lyric_line_hue`] the active lyric line keeps. Every shipped theme
/// marks that line by hue, not by lightness: its accent sits at or below the
/// lightness of the dimmed lines around it. The weakest of the 46 variants is
/// Svalbard's muted teal (0.033 light, 0.035 dark, from `fg0`; every shipped
/// accent carries at least 0.041 chroma). The accent from a black, white or
/// grey cover has no chroma, and its active line reads as a dimmed one.
pub(super) const LYRICS_HUE_SEPARATION: f32 = 0.03;

/// How well `line` marks the active lyric line by hue: the smaller of its
/// [`hue_separation`] from the lyric ink `fg0` and its own chroma (its
/// separation from grey). Both count because a grey line on a tinted `fg0`
/// (Everforest's cream, Gruvbox, Catppuccin) still sits fg0's whole chroma
/// away from it in the a/b plane, 0.04 to 0.08, and drew as a dimmed line.
pub(super) fn lyric_line_hue(line: Color, fg0: Color) -> f32 {
    hue_separation(line, fg0).min(line.into_oklch().c)
}

/// The active lyric line's ink while the accent follows the cover: the
/// cover's own `cover_bright` while its [`lyric_line_hue`] clears
/// [`LYRICS_HUE_SEPARATION`], else the theme's own `theme_bright`, so a cover
/// with no hue to give (black, white, grey, a faint tint) leaves the line
/// marked. A custom theme whose accent marks it even less keeps the cover's.
/// Both go through [`resolve_lyrics_accent`] first.
pub(super) fn resolve_cover_lyrics_accent(
    cover_bright: Color,
    theme_bright: Color,
    fg0: Color,
    bg0_hard: Color,
) -> Color {
    let cover = resolve_lyrics_accent(cover_bright, bg0_hard);
    let cover_hue = lyric_line_hue(cover, fg0);
    if cover_hue >= LYRICS_HUE_SEPARATION {
        return cover;
    }
    let theme = resolve_lyrics_accent(theme_bright, bg0_hard);
    if lyric_line_hue(theme, fg0) > cover_hue {
        theme
    } else {
        cover
    }
}

/// How far apart two colors' hue and chroma are, lightness aside: their
/// distance in the Oklab a/b plane.
pub(super) fn hue_separation(a: Color, b: Color) -> f32 {
    let (a, b) = (a.into_oklch(), b.into_oklch());
    let (a_sin, a_cos) = a.h.sin_cos();
    let (b_sin, b_cos) = b.h.sin_cos();
    (a.c * a_cos - b.c * b_cos).hypot(a.c * a_sin - b.c * b_sin)
}

/// Resolve the `(now_playing, selected)` fill pair from the accent tokens,
/// applying the distinctness separator once so the pair is always mutually
/// consistent. `selected` anchors on the louder `accent_bright`; `playing` is
/// the calmer `accent`, receded toward `bg` if needed to clear
/// [`FILL_DISTINCT_CONTRAST`] WITHOUT crossing selected's luminance (crossing
/// would invert the "cursor is loud, playing is ambient" hierarchy). If
/// receding stalls (accent and accent_bright sit at near-equal luminance),
/// `selected` is pushed toward the extreme farthest from `playing`
/// ([`legible_text_on`] of playing) instead — which always reaches the floor.
pub(super) fn resolve_highlight_fills(
    accent: Color,
    accent_bright: Color,
    bg: Color,
) -> (Color, Color) {
    let sel = accent_bright;
    let mut play = accent;
    if contrast_ratio(play, sel) >= FILL_DISTINCT_CONTRAST {
        return (play, sel);
    }
    let l_sel = relative_luminance(sel);
    let started_below = relative_luminance(play) < l_sel;
    // Step A: recede playing toward the chrome bg, never crossing selected.
    let mut amount: f32 = 0.05;
    let mut best = play;
    while amount < 0.90 {
        let candidate = blend_toward(play, bg, amount);
        let l_c = relative_luminance(candidate);
        let crossed = if started_below {
            l_c >= l_sel
        } else {
            l_c <= l_sel
        };
        if crossed {
            break;
        }
        best = candidate;
        if contrast_ratio(best, sel) >= FILL_DISTINCT_CONTRAST {
            return (best, sel);
        }
        amount += 0.05;
    }
    play = best;
    // Step B: receding stalled — push selected farther from playing in the
    // direction that PRESERVES the hierarchy (lighter stays lighter, darker
    // stays darker), so the separator never inverts "cursor loud / playing
    // ambient". Saturated accent pairs have ample headroom toward their nearer
    // extreme; the distinctness guard test catches any palette that doesn't.
    let target = if relative_luminance(sel) >= relative_luminance(play) {
        Color::WHITE
    } else {
        Color::BLACK
    };
    let mut s = sel;
    let mut sa: f32 = 0.05;
    while sa < 0.99 {
        s = blend_toward(sel, target, sa);
        if contrast_ratio(s, play) >= FILL_DISTINCT_CONTRAST {
            break;
        }
        sa += 0.05;
    }
    (play, s)
}

/// Now-playing / expanded-parent slot fill — derived, distinctness-resolved.
#[inline]
pub(crate) fn playing_fill() -> Color {
    resolve_highlight_fills(accent_fill_calm(), accent_fill(), bg0_hard()).0
}

/// Loud accent fill for the now-playing row and the drag-preview ghost —
/// derived, distinctness-resolved. (Despite the historical name, in-list
/// selection is now border-only and does NOT use this; see
/// [`selection_ring_on`].)
#[inline]
pub(crate) fn selected_fill_resolved() -> Color {
    resolve_highlight_fills(accent_fill_calm(), accent_fill(), bg0_hard()).1
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A clearly chromatic mid-blue, so hue/chroma assertions are meaningful.
    fn accent_sample() -> Color {
        Color::from_rgb(0.20, 0.45, 0.85)
    }

    #[test]
    fn lighten_oklch_zero_is_identity() {
        let c = accent_sample();
        let out = lighten_oklch(c, 0.0);
        // Oklch round-trip is not bit-exact; a small epsilon is expected.
        assert!((out.r - c.r).abs() < 1e-3);
        assert!((out.g - c.g).abs() < 1e-3);
        assert!((out.b - c.b).abs() < 1e-3);
    }

    #[test]
    fn lighten_oklch_raises_perceptual_lightness() {
        let c = accent_sample();
        assert!(lighten_oklch(c, 0.5).into_oklch().l > c.into_oklch().l);
    }

    #[test]
    fn lighten_oklch_is_monotonic_in_amount() {
        let c = accent_sample();
        assert!(lighten_oklch(c, 0.7).into_oklch().l > lighten_oklch(c, 0.3).into_oklch().l);
    }

    #[test]
    fn lighten_oklch_preserves_hue_and_chroma_in_gamut() {
        // Both are held in Oklch; drift only comes from sRGB clamping an
        // out-of-gamut lift. A deep red has the room to be lifted by a quarter.
        // A blend toward white would keep its hue and wash the color out.
        let deep_red = Color::from_rgb(0.5, 0.1, 0.1);
        let (from, to) = (
            deep_red.into_oklch(),
            lighten_oklch(deep_red, 0.25).into_oklch(),
        );
        assert!(from.c > 0.12, "precondition: a strong color, {}", from.c);
        assert!((to.h - from.h).abs() < 1e-2, "hue: {} -> {}", from.h, to.h);
        assert!(
            (to.c - from.c).abs() < 1e-2,
            "chroma: {} -> {}",
            from.c,
            to.c
        );
    }

    #[test]
    fn lighten_oklch_preserves_alpha() {
        let c = Color {
            a: 0.5,
            ..accent_sample()
        };
        assert!((lighten_oklch(c, 0.4).a - 0.5).abs() < 1e-3);
    }
}
