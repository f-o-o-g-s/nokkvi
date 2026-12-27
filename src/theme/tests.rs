//! Shared regression tests for the theme module — contrast math, highlight
//! fills, strip banding, radius gating, and the atomic_u8_enum round-trips.

use std::{sync::atomic::Ordering, time::Instant};

use iced::{Color, Widget as _};
use nokkvi_data::types::player_settings::{
    ArtworkColumnMode, ArtworkStretchFit, NavDisplayMode, NavLayout, RoundedMode, SlotRowHeight,
    StripClickAction, StripSeparator, TrackInfoDisplay,
};

use super::*;
use crate::{
    atomic_u8_enum::AtomicU8Enum,
    theme_config::{ResolvedDualTheme, ResolvedTheme},
};

/// Micro-bench: measures cumulative cost of `theme::fg0()` over 10,000
/// calls. Numbers print to stderr (use `cargo test -- --nocapture` to view).
///
/// Recorded baselines (release build, this machine):
/// - Pre-2A `RwLock<ResolvedDualTheme>` + 352-byte struct clone: ~13.1 ns/call.
/// - Post-2A `ArcSwap<ResolvedDualTheme>` + lock-free Guard load: ~12.5 ns/call.
///
/// The raw per-call delta is small because both paths bottleneck on a few
/// atomic ops; the durable win of 2A is **lock-freedom** — the visualizer
/// FFT thread no longer competes with the render thread for a theme lock.
/// The upper bound is generous (regression net, not wall-clock guarantee).
#[test]
fn theme_accessor_microbench_fg0_x10000() {
    // Touch the theme once so any first-call setup (DUAL_THEME LazyLock
    // init, builtin theme seeding) is excluded from the measurement.
    let _warm = fg0();

    let iters = 10_000;
    let start = Instant::now();
    let mut acc_r = 0.0f32;
    for _ in 0..iters {
        // Use the result so the optimizer can't dead-code the call.
        acc_r += fg0().r;
    }
    let elapsed = start.elapsed();

    eprintln!(
        "theme::fg0() x{iters} = {:?} ({:.1} ns/call), accumulator={acc_r}",
        elapsed,
        (elapsed.as_nanos() as f64) / (iters as f64)
    );

    assert!(
        elapsed.as_millis() < 1_000,
        "fg0() x{iters} unexpectedly slow: {elapsed:?}"
    );
}

/// The lock is each test's own and can be taken again: no test waits for
/// another one's look, and a helper that takes it cannot hang a test that
/// holds it.
#[test]
fn no_test_waits_for_the_theme_lock() {
    let _held = THEME_MODE_LOCK.lock();
    assert!(THEME_MODE_LOCK.try_lock().is_some(), "by a helper it calls");
    let beside = std::thread::spawn(|| THEME_MODE_LOCK.try_lock().is_some());
    assert!(beside.join().expect("the other test"), "by another test");
}

// ------------------------------------------------------------------------
// Contrast helpers — luminance/contrast math + the light-mode darkening
// routine that keeps muted theme accents readable as strip text.
// ------------------------------------------------------------------------

/// Harbour starlight (stars + moon face) must stay the palette's lightest
/// peak color whatever order the theme lists its peaks in: Svalbard's dark
/// peaks run dark-to-light, so taking the FIRST stop turned the night sky's
/// stars and moon dark teal.
#[test]
fn brightest_peak_color_ignores_order_and_bad_hex() {
    let viz = |peaks: &[&str]| nokkvi_data::types::theme_file::VisualizerColors {
        peak_gradient_colors: peaks.iter().map(|s| (*s).to_string()).collect(),
        ..Default::default()
    };
    let ramp = viz(&["#5E887F", "#6D9A94", "not-a-color", "#BFD0CA", "#92B7B2"]);
    assert_eq!(
        brightest_peak_color(&ramp),
        crate::theme_config::parse_hex_color("#BFD0CA"),
    );
    assert_eq!(brightest_peak_color(&viz(&[])), None);
    assert_eq!(brightest_peak_color(&viz(&["garbage"])), None);
}

#[test]
fn relative_luminance_at_endpoints() {
    assert!((relative_luminance(Color::WHITE) - 1.0).abs() < 0.001);
    assert!(relative_luminance(Color::BLACK).abs() < 0.001);
}

#[test]
fn contrast_ratio_extremes() {
    assert!((contrast_ratio(Color::WHITE, Color::BLACK) - 21.0).abs() < 0.1);
    assert!((contrast_ratio(Color::BLACK, Color::WHITE) - 21.0).abs() < 0.1);
    assert!((contrast_ratio(Color::WHITE, Color::WHITE) - 1.0).abs() < 0.001);
}

fn rgb(r: u8, g: u8, b: u8) -> Color {
    Color::from_rgb(r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0)
}

/// A shipped theme's own visualizer colors for one mode (`"dark"` /
/// `"light"`), from the embedded built-in TOML.
pub(super) fn builtin_visualizer(
    stem: &str,
    mode: &str,
) -> nokkvi_data::types::theme_file::VisualizerColors {
    let tf = nokkvi_data::services::theme_loader::load_builtin_theme(stem)
        .unwrap_or_else(|| panic!("built-in theme {stem} must parse"));
    if mode == "light" {
        tf.light.visualizer
    } else {
        tf.dark.visualizer
    }
}

/// Every shipped palette as `(name, mode, ResolvedTheme)` — for theme-wide
/// contrast guards. Reads embedded built-in TOML; no disk, no global theme
/// state, so these sweeps are deterministic and lock-free.
pub(crate) fn all_builtin_palettes() -> Vec<(String, &'static str, ResolvedTheme)> {
    let mut out = Vec::new();
    for stem in nokkvi_data::services::theme_loader::builtin_theme_stems() {
        let tf = nokkvi_data::services::theme_loader::load_builtin_theme(stem)
            .unwrap_or_else(|| panic!("built-in theme {stem} must parse"));
        let dual = ResolvedDualTheme::from_theme_file(&tf);
        out.push((stem.to_string(), "dark", dual.dark));
        out.push((stem.to_string(), "light", dual.light));
    }
    out
}

/// `legible_text_on` is provably ≥ 4.58:1 against any fill (the black/white
/// contrast curves cross at luminance ≈ 0.179). Spot-check the hardest fills
/// near the crossover plus the real problem colors.
#[test]
fn legible_text_on_is_always_legible() {
    let samples = [
        Color::BLACK,
        Color::WHITE,
        Color::from_rgb(0.5, 0.5, 0.5),
        Color::from_rgb(0.45, 0.45, 0.45),
        Color::from_rgb(0.40, 0.40, 0.40),
        rgb(0x22, 0x32, 0x49), // a dark-navy accent (near-black legibility hard case)
        rgb(0x93, 0xB2, 0x59), // Everforest light accent_bright
        rgb(0xA6, 0xB0, 0xA0), // Everforest light old `selected` grey
    ];
    for fill in samples {
        let cr = contrast_ratio(fill, legible_text_on(fill));
        assert!(
            cr >= LEGIBLE_TEXT_CONTRAST,
            "forced text on {fill:?} only reached {cr:.2}:1"
        );
    }
}

/// The forced row text reads against BOTH derived highlight fills on every
/// shipped theme/mode — the systemic fix for the unreadable Everforest-light
/// selection and other near-bg now-playing rows.
#[test]
fn forced_text_reads_on_every_highlight_fill() {
    for (name, mode, t) in all_builtin_palettes() {
        let (play, sel) = resolve_highlight_fills(t.accent, t.accent_bright, t.bg0_hard);
        for (which, fill) in [("playing", play), ("selected", sel)] {
            let cr = contrast_ratio(fill, legible_text_on(fill));
            assert!(
                cr >= LEGIBLE_TEXT_CONTRAST,
                "{name}/{mode} {which} fill forced-text contrast {cr:.2}:1 below AA"
            );
        }
    }
}

/// The two derived highlight fills stay perceptibly distinct on every shipped
/// theme/mode, so a now-playing row (`selected_fill_resolved`) and an expanded-parent
/// header (`playing_fill`) are tellable apart when nested together. (In-list
/// selection is border-only now and uses neither fill.)
#[test]
fn playing_and_selected_fills_stay_distinct() {
    for (name, mode, t) in all_builtin_palettes() {
        let (play, sel) = resolve_highlight_fills(t.accent, t.accent_bright, t.bg0_hard);
        let cr = contrast_ratio(play, sel);
        assert!(
            cr >= FILL_DISTINCT_CONTRAST,
            "{name}/{mode} playing-vs-selected contrast {cr:.2}:1 < {FILL_DISTINCT_CONTRAST}"
        );
    }
}

/// The distinctness separator never inverts the hierarchy: when playing
/// starts darker than selected, the resolved playing fill stays no lighter
/// than the resolved selected fill (now-playing = loud/bright, expanded-parent
/// header = ambient).
#[test]
fn playing_fill_does_not_invert_hierarchy() {
    for (name, mode, t) in all_builtin_palettes() {
        if relative_luminance(t.accent) < relative_luminance(t.accent_bright) {
            let (play, sel) = resolve_highlight_fills(t.accent, t.accent_bright, t.bg0_hard);
            assert!(
                relative_luminance(play) <= relative_luminance(sel) + 1e-4,
                "{name}/{mode} playing fill became lighter than selected (hierarchy inverted)"
            );
        }
    }
}

/// The highlight border is perceptible against its fill. Production passes
/// `strength` 1.0 (now-playing / expanded-parent rows + the drag-preview ghost);
/// the lower-strength case is a generic mid-strength sanity check on the helper.
/// (Regression for the old center-slot border that matched the fill 1:1 on the
/// 17 themes that didn't customize `selected`.)
#[test]
fn highlight_border_contrasts_its_fill() {
    for (name, mode, t) in all_builtin_palettes() {
        let (play, sel) = resolve_highlight_fills(t.accent, t.accent_bright, t.bg0_hard);
        for (which, fill) in [("playing", play), ("selected", sel)] {
            assert!(
                contrast_ratio(highlight_border(fill, 1.0), fill) > 1.3,
                "{name}/{mode} {which} max-strength border indistinct from fill"
            );
            assert!(
                contrast_ratio(highlight_border(fill, 0.55), fill) > 1.05,
                "{name}/{mode} {which} subtle border indistinct from fill"
            );
        }
    }
}

/// The in-list selection RING clears the UI-component contrast floor against the
/// row background at every depth on every shipped theme/mode. A border-only
/// selection has no fill or text fallback, so an invisible ring would mean an
/// invisible selection — this is the systemic guard (cf. the near-bg accent on
/// Firmium light that a raw-accent ring would hide).
#[test]
fn selection_ring_clears_contrast_floor_on_every_theme() {
    for (name, mode, t) in all_builtin_palettes() {
        for (depth, bg) in [("bg0", t.bg0), ("bg1", t.bg1), ("bg2", t.bg2)] {
            let ring = selection_ring(t.accent_bright, bg);
            let cr = contrast_ratio(ring, bg);
            assert!(
                cr >= SELECTION_RING_MIN_CONTRAST - 1e-3,
                "{name}/{mode} selection ring on {depth} only reached {cr:.2}:1 \
                 (floor {SELECTION_RING_MIN_CONTRAST})"
            );
        }
    }
}

/// The grounds a cell of the nav is on and what it must keep there: the label
/// text on its ground, and the line on the raised fill and on the bar, at rest
/// and under the pointer's wash.
fn assert_quiet_tab_reads(name: &str, mode: &str, t: &ResolvedTheme) {
    let light = mode == "light";
    assert_quiet_cell_reads(name, mode, t, resolve_quiet_tab(t, light), t.bg0_hard);
    // A row of an open menu, on the menu's own ground.
    let row = resolve_quiet_menu_row(t, light);
    assert_quiet_cell_reads(&format!("{name} menu"), mode, t, row, t.bg1);
}

fn assert_quiet_cell_reads(
    name: &str,
    mode: &str,
    t: &ResolvedTheme,
    tab: super::colors::QuietTab,
    bar: Color,
) {
    let pigment = if mode == "light" {
        t.accent
    } else {
        t.accent_bright
    };
    let hovered = |color| blend_toward(color, pigment, HOVER_ALPHA);
    let text = LEGIBLE_TEXT_CONTRAST;
    let shape = SELECTION_RING_MIN_CONTRAST;
    for (what, ink, ground, floor) in [
        ("idle label", tab.idle_ink, bar, text),
        ("hovered idle label", tab.idle_ink, hovered(bar), text),
        ("current label", tab.ink, tab.fill, text),
        ("hovered current label", tab.ink, hovered(tab.fill), text),
        (
            "fill on the bar",
            tab.fill,
            bar,
            super::colors::RAISED_FILL_MIN_CONTRAST,
        ),
        ("line on the fill", tab.line, tab.fill, shape),
        ("line beside the bar", tab.line, bar, shape),
        (
            "hovered line on the fill",
            hovered(tab.line),
            hovered(tab.fill),
            shape,
        ),
        ("hovered line beside the bar", hovered(tab.line), bar, shape),
    ] {
        let cr = contrast_ratio(ink, ground);
        assert!(cr >= floor, "{name}/{mode} {what}: {cr:.2}:1 < {floor}");
    }
    // The current label never looks the dimmer one, and it keeps the theme's
    // own ink wherever that reads (a push toward black greys a navy label
    // among navy ones).
    let on_bar = |ink| contrast_ratio(ink, bar);
    assert!(
        on_bar(tab.ink) >= on_bar(tab.idle_ink),
        "{name}/{mode}: the current label is the fainter ink ({:.2}:1 against {:.2}:1)",
        on_bar(tab.ink),
        on_bar(tab.idle_ink)
    );
    let own = if on_bar(t.fg0) >= on_bar(tab.idle_ink) {
        t.fg0
    } else {
        tab.idle_ink
    };
    if [tab.fill, hovered(tab.fill)]
        .into_iter()
        .all(|ground| contrast_ratio(own, ground) >= text)
    {
        assert_eq!(
            tab.ink, own,
            "{name}/{mode}: the current label left the theme's ink"
        );
    }
    assert_ne!(
        tab.line, tab.fill,
        "{name}/{mode}: the current cell has no line"
    );
}

/// The nav's current tab has no accent fill to fall back on, so its labels and
/// its line keep their floors on every shipped theme. As the palettes ship,
/// Everforest light's `fg0` on `bg1` is 4.29:1, its `fg2` on `bg0_hard` 3.41:1,
/// and nine light themes' accents are under 3:1 on their own bar.
#[test]
fn the_quiet_tab_reads_on_every_theme_at_rest_and_under_the_pointer() {
    for (name, mode, t) in all_builtin_palettes() {
        assert_quiet_tab_reads(&name, mode, &t);
    }
}

/// And with the accent taken from a cover, whatever its hue: the accent is the
/// line and the pointer's wash.
#[test]
fn the_quiet_tab_reads_under_a_covers_accent() {
    for hue in 0..6 {
        for (lightness, chroma) in [(0.25, 0.08), (0.6, 0.2), (0.9, 0.12), (0.5, 0.0)] {
            let seed = AccentSeed {
                lightness,
                chroma,
                hue: hue as f32,
            };
            for (name, mode, t) in all_builtin_palettes() {
                let mut shown = ResolvedDualTheme {
                    dark: t.clone(),
                    light: t,
                };
                super::dynamic_accent::apply(seed, &mut shown);
                assert_quiet_tab_reads(&name, mode, &shown.dark);
            }
        }
    }
}

/// The lyric glyph halo (`widgets/lyrics_viewport.rs`) draws every lyric fill
/// over a near-opaque `bg0_hard` rim, so the active line's legibility formally
/// leans on the `(accent_bright, bg0_hard)` pair — and every line on
/// `(fg0, bg0_hard)`. Gauntlet-pin both across all shipped themes/modes so a
/// future palette can't silently break lyrics over art (cf. the selection-ring
/// guard above for the same failure class).
#[test]
fn lyric_halo_ink_contrasts_bg0_hard_on_every_theme() {
    for (name, mode, t) in all_builtin_palettes() {
        let ink = resolve_lyrics_accent(t.accent_bright, t.bg0_hard);
        let accent_cr = contrast_ratio(ink, t.bg0_hard);
        assert!(
            accent_cr >= SELECTION_RING_MIN_CONTRAST - 1e-3,
            "{name}/{mode} lyric accent ink on bg0_hard only reached {accent_cr:.2}:1 \
             (floor {SELECTION_RING_MIN_CONTRAST}) — the active lyric line rides this pair"
        );
        let fg_cr = contrast_ratio(t.fg0, t.bg0_hard);
        assert!(
            fg_cr >= 4.5 - 1e-3,
            "{name}/{mode} fg0 on bg0_hard only reached {fg_cr:.2}:1 \
             (AA text floor 4.5) — every lyric line rides this pair"
        );
    }
}

/// Every shipped theme marks its active lyric line by hue (its accent is no
/// lighter than the dimmed lines around it). A cover too grey to do that
/// hands the line back to this accent, so every theme must clear the floor.
#[test]
fn every_theme_marks_the_lyric_line_by_hue() {
    for (name, mode, t) in all_builtin_palettes() {
        let ink = resolve_lyrics_accent(t.accent_bright, t.bg0_hard);
        let hue = lyric_line_hue(ink, t.fg0);
        assert!(
            hue >= LYRICS_HUE_SEPARATION,
            "{name}/{mode} lyric accent marks the line by only {hue:.3} of hue \
             (floor {LYRICS_HUE_SEPARATION})"
        );
    }
}

/// `legible_against` is bidirectional: too-dark text on a dark surface is
/// LIFTED (the old `darken_until_legible` could not), and too-light text on
/// a light surface is darkened — both reaching WCAG AA.
#[test]
fn legible_against_is_bidirectional() {
    // A dark-navy accent used as text over a near-black strip.
    let navy = rgb(0x22, 0x32, 0x49);
    let dark_surface = rgb(0x0f, 0x0e, 0x0e);
    let lifted = legible_against(navy, dark_surface, LEGIBLE_TEXT_CONTRAST);
    assert!(
        contrast_ratio(lifted, dark_surface) >= LEGIBLE_TEXT_CONTRAST,
        "dark text on dark surface should reach AA"
    );
    assert!(
        relative_luminance(lifted) > relative_luminance(navy),
        "dark-on-dark fix must LIGHTEN (the old light-only path could not)"
    );

    // Everforest light: muted green text over cream chrome.
    let green = rgb(0x93, 0xB2, 0x59);
    let light_surface = rgb(0xEF, 0xEB, 0xD4);
    let darkened = legible_against(green, light_surface, LEGIBLE_TEXT_CONTRAST);
    assert!(
        contrast_ratio(darkened, light_surface) >= LEGIBLE_TEXT_CONTRAST,
        "light-ish text on a light surface should reach AA"
    );
    assert!(
        relative_luminance(darkened) < relative_luminance(green),
        "a fix on a light surface must DARKEN"
    );
}

/// `legible_against` is a no-op when the input already clears the floor.
#[test]
fn legible_against_returns_input_when_already_legible() {
    let r = legible_against(Color::BLACK, Color::WHITE, LEGIBLE_TEXT_CONTRAST);
    assert_eq!((r.r, r.g, r.b), (0.0, 0.0, 0.0));
}

/// The light-mode status strip is a perceptible band on every light palette
/// (the old fixed darken-toward-black muddied warm cream into dingy grey).
#[test]
fn light_status_strip_band_separates_from_chrome() {
    for (name, mode, t) in all_builtin_palettes() {
        if mode != "light" {
            continue;
        }
        let band = strip_band_toward_ink(t.bg0_hard, t.fg0, STRIP_BAND_DELTA);
        let delta = (relative_luminance(band) - relative_luminance(t.bg0_hard)).abs();
        assert!(
            delta >= STRIP_BAND_DELTA - 1e-3,
            "{name}/{mode} status strip band only Δ{delta:.4} from chrome"
        );
    }
}

/// Strip text tiers (`fg2`/`fg3`) made legible over the painted strip
/// surface clear WCAG AA on every theme/mode, where the old
/// now_playing/selected-as-text path could be unreadable.
#[test]
fn strip_text_tiers_read_on_their_surface() {
    for (name, mode, t) in all_builtin_palettes() {
        let surface = if mode == "light" {
            strip_band_toward_ink(t.bg0_hard, t.fg0, STRIP_BAND_DELTA)
        } else {
            darken(t.bg0_hard, 0.17)
        };
        for (tier, color) in [("fg2", t.fg2), ("fg3", t.fg3)] {
            let txt = legible_strip_text(color, surface);
            let cr = contrast_ratio(txt, surface);
            assert!(
                cr >= LEGIBLE_TEXT_CONTRAST,
                "{name}/{mode} strip {tier} text only {cr:.2}:1 over its surface"
            );
        }
    }
}

/// `hover_tint()` must read against the neutral chrome surface it sits over
/// (`bg0_hard()`) in both modes — the fix for the pre-redesign light-mode
/// no-op where a near-black tint at 10% over a near-`bg0_hard()` surface
/// was effectively invisible.
#[test]
fn hover_tint_reads_over_neutral_chrome() {
    let _guard = THEME_MODE_LOCK.lock();
    let saved = UI_MODE.light_mode.load(Ordering::Relaxed);

    for light in [true, false] {
        set_light_mode(light);
        let delta = (relative_luminance(hover_tint()) - relative_luminance(bg0_hard())).abs();
        assert!(
            delta > 0.02,
            "hover_tint() must differ perceptibly from neutral chrome (light={light}); \
             luminance delta={delta:.4}"
        );
    }

    UI_MODE.light_mode.store(saved, Ordering::Relaxed);
}

/// Regression guard for the accent-on-accent no-op. An accent-derived hover
/// over a surface already filled with `accent_bright()` (an active mode
/// toggle) is a near-no-op — in dark mode `accent_bright()` over
/// `accent_bright()` is exactly zero. `hover_tint_on_accent()` must instead
/// contrast against the accent fill so hovering an active toggle still reads.
#[test]
fn hover_tint_on_accent_contrasts_with_accent_fill() {
    let _guard = THEME_MODE_LOCK.lock();
    let saved = UI_MODE.light_mode.load(Ordering::Relaxed);

    for light in [true, false] {
        set_light_mode(light);
        let delta = (relative_luminance(hover_tint_on_accent())
            - relative_luminance(accent_bright()))
        .abs();
        assert!(
            delta > 0.02,
            "hover_tint_on_accent() must contrast with the accent_bright() fill \
             (light={light}); luminance delta={delta:.4}"
        );
    }

    UI_MODE.light_mode.store(saved, Ordering::Relaxed);
}

// ------------------------------------------------------------------------
// Radius helpers — every `ui_radius_*` / `ui_border_radius*` helper now
// delegates to `gated_radius`. Sweep all three RoundedMode states and pin
// each helper's gate predicate + value, so a wrong gate or a forked
// non-zero fallback in a future hand-added `_player` variant breaks here.
// ------------------------------------------------------------------------

#[test]
fn radius_helpers_gate_and_value_across_modes() {
    let _guard = THEME_MODE_LOCK.lock();
    let saved = UI_MODE.rounded_mode.load(Ordering::Relaxed);

    // Flatten a Radius to its four corners; the `f32 -> Radius` `From` sets
    // all four equal, so one expected value covers them all.
    let corners = |radius: iced::border::Radius| {
        [
            radius.top_left,
            radius.top_right,
            radius.bottom_right,
            radius.bottom_left,
        ]
    };
    let all = |v: f32| [v, v, v, v];

    // Off: every helper is square (0.0), player variants included.
    set_rounded_mode(RoundedMode::Off);
    for got in [
        ui_border_radius(),
        ui_border_radius_player(),
        ui_radius_xs(),
        ui_radius_sm(),
        ui_radius_md(),
        ui_radius_lg(),
        ui_radius_pill(),
        ui_radius_sm_player(),
        ui_radius_pill_player(),
    ] {
        assert_eq!(corners(got), all(0.0), "Off mode must be square");
    }

    // On: every helper returns its scale value.
    set_rounded_mode(RoundedMode::On);
    assert_eq!(corners(ui_border_radius()), all(ROUNDED_RADIUS));
    assert_eq!(corners(ui_border_radius_player()), all(ROUNDED_RADIUS));
    assert_eq!(corners(ui_radius_xs()), all(R_XS));
    assert_eq!(corners(ui_radius_sm()), all(R_SM));
    assert_eq!(corners(ui_radius_md()), all(R_MD));
    assert_eq!(corners(ui_radius_lg()), all(R_LG));
    assert_eq!(corners(ui_radius_pill()), all(R_PILL));
    assert_eq!(corners(ui_radius_sm_player()), all(R_SM));
    assert_eq!(corners(ui_radius_pill_player()), all(R_PILL));

    // PlayerOnly: only the `_player` (is_rounded_for_player) helpers round;
    // the global `is_rounded_mode` helpers stay square.
    set_rounded_mode(RoundedMode::PlayerOnly);
    assert_eq!(corners(ui_border_radius()), all(0.0));
    assert_eq!(corners(ui_radius_xs()), all(0.0));
    assert_eq!(corners(ui_radius_sm()), all(0.0));
    assert_eq!(corners(ui_radius_md()), all(0.0));
    assert_eq!(corners(ui_radius_lg()), all(0.0));
    assert_eq!(corners(ui_radius_pill()), all(0.0));
    assert_eq!(corners(ui_border_radius_player()), all(ROUNDED_RADIUS));
    assert_eq!(corners(ui_radius_sm_player()), all(R_SM));
    assert_eq!(corners(ui_radius_pill_player()), all(R_PILL));

    UI_MODE.rounded_mode.store(saved, Ordering::Relaxed);
}

// ------------------------------------------------------------------------
// atomic_u8_enum! macro — verifies that the loader/store impls emitted
// for every `UiModeFlags` enum round-trip each variant through its
// declaration discriminant, and that unknown bytes fall back to the
// declared default variant. The bytes are a transient in-process cache
// encoding (nothing persists them — persistence is serde wire strings),
// so the fallback is purely defensive.
// ------------------------------------------------------------------------

/// Roundtrip every variant of two enums (one with a small variant set, one
/// with a larger one) through `to_u8` / `from_u8`. Exercising the macro
/// expansion twice guarantees we're testing the macro itself, not just one
/// hand-written impl.
#[test]
fn atomic_u8_enum_macro_emits_roundtrip() {
    // NavLayout: 3 variants, declaration discriminants {0,1,2}.
    for (byte, variant) in [
        (0u8, NavLayout::Top),
        (1u8, NavLayout::Side),
        (2u8, NavLayout::None),
    ] {
        assert_eq!(
            NavLayout::from_u8(byte),
            variant,
            "NavLayout::from_u8({byte})"
        );
        assert_eq!(variant.to_u8(), byte, "NavLayout::{variant:?}.to_u8()");
    }

    // StripSeparator: 6 variants, declaration discriminants {0..=5}.
    // Exercises a larger variant list so we catch any macro misexpansion
    // that only manifests with more arms.
    for (byte, variant) in [
        (0u8, StripSeparator::Dot),
        (1u8, StripSeparator::Bullet),
        (2u8, StripSeparator::Pipe),
        (3u8, StripSeparator::EmDash),
        (4u8, StripSeparator::Slash),
        (5u8, StripSeparator::Bar),
    ] {
        assert_eq!(
            StripSeparator::from_u8(byte),
            variant,
            "StripSeparator::from_u8({byte})"
        );
        assert_eq!(variant.to_u8(), byte, "StripSeparator::{variant:?}.to_u8()");
    }
}

/// An unknown stored byte MUST decode to the declared default variant.
/// This is purely defensive: the bytes live only inside the in-process
/// `UI_MODE` atomics (nothing persists them), so an unknown byte can only
/// come from a corrupted atomic — the fallback keeps the render thread
/// from ever panicking on one.
#[test]
fn atomic_u8_enum_unknown_byte_falls_back_to_default() {
    // TrackInfoDisplay default = Off.
    assert_eq!(TrackInfoDisplay::from_u8(255), TrackInfoDisplay::Off);
    assert_eq!(TrackInfoDisplay::from_u8(99), TrackInfoDisplay::Off);
    // Also verify a byte just past the highest known variant (5) falls back.
    assert_eq!(TrackInfoDisplay::from_u8(6), TrackInfoDisplay::Off);
    // StripSeparator default is Slash (byte 4); unknown bytes fall back to it.
    assert_eq!(StripSeparator::from_u8(255), StripSeparator::Slash);
    assert_eq!(StripSeparator::from_u8(6), StripSeparator::Slash);
}

/// Every strip mode says which edge of the player bar's control row carries
/// the strip, if any: `PlayerBar` hangs it below the controls,
/// `PlayerBarAbove` stacks it over them, and every other mode leaves the
/// player bar without one. `show_player_bar_strip` (which sizes the bar)
/// agrees with the edge.
#[test]
fn player_bar_strip_edge_follows_the_strip_mode() {
    let _guard = THEME_MODE_LOCK.lock();
    let saved = track_info_display();

    let table = [
        (TrackInfoDisplay::Off, None),
        (TrackInfoDisplay::PlayerBar, Some(PlayerBarStripEdge::Below)),
        (
            TrackInfoDisplay::PlayerBarAbove,
            Some(PlayerBarStripEdge::Above),
        ),
        (TrackInfoDisplay::TopBar, None),
        (TrackInfoDisplay::TopBarUnder, None),
        (TrackInfoDisplay::MiniPlayer, None),
    ];
    let mut got = Vec::new();
    for (mode, _) in table {
        set_track_info_display(mode);
        got.push((mode, player_bar_strip_edge(), show_player_bar_strip()));
    }
    set_track_info_display(saved);

    for ((mode, edge), (_, got_edge, shown)) in table.into_iter().zip(got) {
        assert_eq!(got_edge, edge, "{mode:?}: player-bar strip edge");
        assert_eq!(shown, edge.is_some(), "{mode:?}: show_player_bar_strip");
    }
}

/// `ArtworkColumnMode` is the largest enum behind a `UI_MODE` atomic —
/// round-trip every variant through `to_u8` / `from_u8` and pin that each
/// byte equals the variant's declaration discriminant. The bytes are an
/// in-memory cache encoding only (persistence is serde wire strings), so
/// the discriminants are free to follow declaration order; this test
/// catches a macro misexpansion that maps a variant to the wrong byte.
#[test]
fn artwork_column_mode_encoding_roundtrips_every_variant() {
    // {declaration discriminant → variant}, in declaration order.
    let table = [
        (0u8, ArtworkColumnMode::Auto),
        (1u8, ArtworkColumnMode::AlwaysNative),
        (2u8, ArtworkColumnMode::AlwaysStretched),
        (3u8, ArtworkColumnMode::AlwaysVerticalNative),
        (4u8, ArtworkColumnMode::AlwaysVerticalStretched),
        (5u8, ArtworkColumnMode::Never),
    ];

    for (byte, variant) in table {
        assert_eq!(
            ArtworkColumnMode::from_u8(variant.to_u8()),
            variant,
            "ArtworkColumnMode::{variant:?} must survive a to_u8/from_u8 roundtrip"
        );
        assert_eq!(
            variant.to_u8(),
            byte,
            "ArtworkColumnMode::{variant:?} must encode to its declaration discriminant {byte}"
        );
        assert_eq!(
            ArtworkColumnMode::from_u8(byte),
            variant,
            "ArtworkColumnMode byte {byte} must decode to {variant:?}"
        );
    }
}

/// End-to-end test through the actual `Theme` get/set helpers (not just
/// the macro impls in isolation): write a known variant via `set_*`,
/// then read it back via the matching getter and confirm the variant
/// survives a full store-then-load cycle through the live `AtomicU8`.
/// Exercises every migrated site at least once.
#[test]
fn store_then_load_preserves_variant_per_enum() {
    let _guard = THEME_MODE_LOCK.lock();

    // Snapshot every UI_MODE u8 we're about to mutate so neighboring
    // tests don't observe leaked state.
    let saved_tid = UI_MODE.track_info_display.load(Ordering::Relaxed);
    let saved_nav = UI_MODE.nav_layout.load(Ordering::Relaxed);
    let saved_ndm = UI_MODE.nav_display_mode.load(Ordering::Relaxed);
    let saved_srh = UI_MODE.slot_row_height.load(Ordering::Relaxed);
    let saved_sca = UI_MODE.strip_click_action.load(Ordering::Relaxed);
    let saved_sep = UI_MODE.strip_separator.load(Ordering::Relaxed);
    let saved_acm = UI_MODE.artwork_column_mode.load(Ordering::Relaxed);
    let saved_asf = UI_MODE.artwork_column_stretch_fit.load(Ordering::Relaxed);

    set_track_info_display(TrackInfoDisplay::TopBar);
    assert_eq!(track_info_display(), TrackInfoDisplay::TopBar);

    set_nav_layout(NavLayout::Side);
    assert!(is_side_nav());
    assert!(!is_top_nav());

    set_nav_display_mode(NavDisplayMode::IconsOnly);
    assert_eq!(nav_display_mode(), NavDisplayMode::IconsOnly);

    set_slot_row_height(SlotRowHeight::Spacious);
    assert_eq!(slot_row_height_variant(), SlotRowHeight::Spacious);

    set_strip_click_action(StripClickAction::CopyTrackInfo);
    assert_eq!(strip_click_action(), StripClickAction::CopyTrackInfo);

    set_strip_separator(StripSeparator::EmDash);
    assert_eq!(strip_separator(), StripSeparator::EmDash);

    // Hit the non-contiguous slot specifically.
    set_artwork_column_mode(ArtworkColumnMode::AlwaysVerticalStretched);
    assert_eq!(
        artwork_column_mode(),
        ArtworkColumnMode::AlwaysVerticalStretched
    );

    set_artwork_column_stretch_fit(ArtworkStretchFit::Fill);
    assert_eq!(artwork_column_stretch_fit(), ArtworkStretchFit::Fill);

    // Restore every mutated atomic so the next test sees the baseline state.
    UI_MODE
        .track_info_display
        .store(saved_tid, Ordering::Relaxed);
    UI_MODE.nav_layout.store(saved_nav, Ordering::Relaxed);
    UI_MODE.nav_display_mode.store(saved_ndm, Ordering::Relaxed);
    UI_MODE.slot_row_height.store(saved_srh, Ordering::Relaxed);
    UI_MODE
        .strip_click_action
        .store(saved_sca, Ordering::Relaxed);
    UI_MODE.strip_separator.store(saved_sep, Ordering::Relaxed);
    UI_MODE
        .artwork_column_mode
        .store(saved_acm, Ordering::Relaxed);
    UI_MODE
        .artwork_column_stretch_fit
        .store(saved_asf, Ordering::Relaxed);
}

// ------------------------------------------------------------------------
// Modal separator helpers — pin that the consolidated helpers still
// compile and produce real Elements. The row-vs-header alpha pair is
// documented in the helper bodies; the consolidation kept those values
// intact, so the regression risk we guard against here is "future agent
// accidentally swaps axes or returns the wrong type."
// ------------------------------------------------------------------------

/// Both modal separator helpers must produce real `Element`s — a
/// characterization that the consolidation kept the lambdas building
/// elements that wire into a `Column`. Regression risk we guard: a
/// future refactor accidentally changes the return type to e.g. `Rule`
/// (which has different default styling).
#[test]
fn modal_separators_produce_elements() {
    let _row: iced::Element<'_, ()> = modal_row_separator();
    let _header: iced::Element<'_, ()> = modal_header_separator();
}

/// `modal_scaffold` must accept any `M: Clone` and return an Element of
/// the same message type. Pin the type-level contract so a future
/// refactor of the scaffold helper can't accidentally drop the
/// generic-message parameter (the audit explicitly calls out that
/// each modal uses a different `Message::Close` / `Message::Cancel`).
#[test]
fn modal_scaffold_threads_message_type_through() {
    use iced::widget::Space;

    #[derive(Debug, Clone, PartialEq)]
    enum FakeMsg {
        Closed,
    }
    let dialog: iced::Element<'_, FakeMsg> =
        iced::Element::from(Space::new().width(100.0).height(60.0).boxed());
    let _scaffold: iced::Element<'_, FakeMsg> =
        modal_scaffold(dialog, FakeMsg::Closed, MODAL_BACKDROP_ALPHA);
}

/// A press beside a dialog closes it, one on the dialog does not.
#[tokio::test]
async fn a_press_beside_a_dialog_closes_it() {
    let renderer = crate::test_helpers::software_renderer().await;
    let _guard = THEME_MODE_LOCK.lock();
    let dialog = iced::widget::Space::new().width(100.0).height(60.0).boxed();
    let modal = modal_scaffold(dialog, "close", MODAL_BACKDROP_ALPHA);
    let mut hand = crate::test_helpers::Hand::new(&renderer, modal, (400.0, 300.0));
    let press = iced::mouse::Event::ButtonPressed(iced::mouse::Button::Left);
    for (x, y) in [(20.0, 150.0), (380.0, 150.0), (200.0, 20.0), (200.0, 280.0)] {
        let sent = hand.gesture(&[(press, iced::Point::new(x, y))]);
        assert_eq!(sent, ["close"], "at {x}, {y}");
    }
    assert!(hand.click().is_empty(), "the dialog's own middle");
}

/// The visualizer draws in the colors the theme gives the mode on screen.
#[test]
fn the_visualizer_takes_the_colors_of_the_mode_on_screen() {
    let _guard = THEME_MODE_LOCK.lock();
    let was_light = is_light_mode();
    let colors = |light| {
        set_light_mode(light);
        format!("{:?}", get_visualizer_colors())
    };
    let (dark, light) = (colors(false), colors(true));
    set_light_mode(was_light);
    assert_eq!(dark, format!("{:?}", get_visualizer_colors_dark()));
    // The default theme fades the bars' border on a light window.
    assert_ne!(light, dark, "the light mode's colors are its own");
}

// ------------------------------------------------------------------------
// Dynamic accent overlay — the cover-derived accent laid over the theme.
// The fit and the extraction are pinned in `dynamic_accent.rs`; these cover
// the global state around them.
// ------------------------------------------------------------------------

fn cover_seed() -> AccentSeed {
    AccentSeed {
        lightness: 0.6,
        chroma: 0.2,
        hue: 0.5,
    }
}

/// The overlay recolors the accent tokens and nothing else, in both modes,
/// and `None` restores the theme file's own accent exactly.
#[test]
fn dynamic_accent_overrides_only_the_accent_tokens() {
    let _guard = THEME_MODE_LOCK.lock();
    let saved = UI_MODE.light_mode.load(Ordering::Relaxed);
    set_dynamic_accent(None);

    for light in [false, true] {
        set_light_mode(light);
        let before = (accent(), accent_bright(), accent_border_light());
        let neutrals = (bg0_hard(), bg1(), fg0(), danger(), success(), warning());

        set_dynamic_accent(Some(cover_seed()));
        assert_ne!(
            accent(),
            before.0,
            "light={light}: accent follows the cover"
        );
        assert_ne!(accent_bright(), before.1);
        assert_eq!(
            (bg0_hard(), bg1(), fg0(), danger(), success(), warning()),
            neutrals,
            "light={light}: only the accent tokens move"
        );
        for token in [accent(), accent_bright(), accent_border_light()] {
            assert!(
                contrast_ratio(token, bg0_hard()) >= LEGIBLE_TEXT_CONTRAST,
                "light={light}: a live accent token misses the text floor"
            );
        }

        for fill in [accent_fill(), accent_fill_calm()] {
            assert!(
                contrast_ratio(on_accent_fill(), fill) >= LEGIBLE_TEXT_CONTRAST,
                "light={light}: fill ink misses the text floor"
            );
        }

        set_dynamic_accent(None);
        assert_eq!((accent(), accent_bright(), accent_border_light()), before);
        assert_eq!(
            (accent_fill(), accent_fill_calm(), on_accent_fill()),
            (accent_bright(), accent(), bg0_hard()),
            "light={light}: a static theme's roles are its own colors"
        );
    }

    UI_MODE.light_mode.store(saved, Ordering::Relaxed);
}

/// The logo and themed MilkDrop presets read the theme's own dark palette:
/// a cover accent must not recolor the mark or rebuild a preset per track.
#[test]
fn dynamic_accent_leaves_the_base_dark_palette_alone() {
    let _guard = THEME_MODE_LOCK.lock();
    set_dynamic_accent(None);
    let base = (
        read_dark_color(|t| t.accent),
        read_dark_color(|t| t.accent_bright),
        logo_shields(),
    );
    set_dynamic_accent(Some(cover_seed()));
    assert_eq!(
        (
            read_dark_color(|t| t.accent),
            read_dark_color(|t| t.accent_bright),
            logo_shields(),
        ),
        base
    );
    set_dynamic_accent(None);
}

/// A black-and-white cover greys the accent, but the active lyric line keeps
/// the theme's own (grey would read as a dimmed line), in both modes; a
/// colored cover takes the line with it.
#[test]
fn a_grey_cover_leaves_the_lyric_line_on_the_theme_accent() {
    let _guard = THEME_MODE_LOCK.lock();
    let saved = UI_MODE.light_mode.load(Ordering::Relaxed);
    set_dynamic_accent(None);
    let grey = AccentSeed {
        lightness: 0.6,
        chroma: 0.0,
        hue: 0.0,
    };

    for light in [false, true] {
        set_light_mode(light);
        let own = lyrics_accent();

        set_dynamic_accent(Some(grey));
        assert!(
            accent_bright().into_oklch().c < 0.01,
            "light={light}: fixture: the accent goes grey"
        );
        assert_eq!(
            lyrics_accent(),
            own,
            "light={light}: the line keeps the theme's"
        );

        set_dynamic_accent(Some(cover_seed()));
        assert_eq!(
            lyrics_accent(),
            resolve_lyrics_accent(accent_bright(), bg0_hard()),
            "light={light}: a colored cover takes the line"
        );
        set_dynamic_accent(None);
    }

    UI_MODE.light_mode.store(saved, Ordering::Relaxed);
}

/// A change advances the theme generation (theme-derived caches rebuild);
/// re-setting the same seed is a no-op, so the tick may level-set it.
#[test]
fn dynamic_accent_bumps_the_generation_only_on_change() {
    let _guard = THEME_MODE_LOCK.lock();
    set_dynamic_accent(None);
    let start = theme_generation();
    set_dynamic_accent(None);
    assert_eq!(theme_generation(), start, "None over None is a no-op");
    set_dynamic_accent(Some(cover_seed()));
    let changed = theme_generation();
    assert!(changed > start);
    set_dynamic_accent(Some(cover_seed()));
    assert_eq!(theme_generation(), changed, "the same seed is a no-op");
    set_dynamic_accent(None);
    assert!(theme_generation() > changed);
}

/// A theme reload (file edit, theme switch) keeps the cover accent and refits
/// it to the reloaded palette.
#[test]
fn dynamic_accent_survives_a_theme_reload() {
    let _guard = THEME_MODE_LOCK.lock();
    set_dynamic_accent(Some(cover_seed()));
    reload_theme();
    assert_eq!(dynamic_accent_seed(), Some(cover_seed()));
    assert!(contrast_ratio(accent_bright(), bg0_hard()) >= LEGIBLE_TEXT_CONTRAST);
    set_dynamic_accent(None);
}

/// Hovering an accent-filled control (an active mode toggle) must read
/// against a cover accent too. On a dark palette the fitted fill can be
/// light, where the old mode-keyed `fg0()` pull was light on light.
#[test]
fn hover_tint_on_accent_contrasts_with_a_dynamic_accent_fill() {
    let _guard = THEME_MODE_LOCK.lock();
    let saved = UI_MODE.light_mode.load(Ordering::Relaxed);

    for light in [true, false] {
        set_light_mode(light);
        for seed in [
            cover_seed(),
            AccentSeed::from_color(rgb(0xf2, 0xd0, 0x20)),
            AccentSeed::from_color(rgb(0x10, 0x18, 0x40)),
        ] {
            set_dynamic_accent(Some(seed));
            let cr = contrast_ratio(hover_tint_on_accent(), accent_fill());
            assert!(
                cr >= SELECTION_RING_MIN_CONTRAST,
                "light={light} {seed:?}: hover pigment only {cr:.2}:1 against the fill"
            );
        }
    }

    set_dynamic_accent(None);
    UI_MODE.light_mode.store(saved, Ordering::Relaxed);
}

/// The live quiet tab is solved once per palette: a palette change (light
/// mode here) gets the new palette's answer, never the last one's.
#[test]
fn the_live_quiet_tab_follows_the_palette() {
    let _guard = THEME_MODE_LOCK.lock();
    let saved = UI_MODE.light_mode.load(Ordering::Relaxed);
    for light in [false, true, false] {
        set_light_mode(light);
        let solved = read_color(|t| resolve_quiet_tab(t, light));
        assert_eq!(quiet_tab(), solved, "light={light}");
        assert_eq!(quiet_tab(), solved, "the second ask, light={light}");
    }
    UI_MODE.light_mode.store(saved, Ordering::Relaxed);
}

/// The app menu's button wears the longship in its own colours on every
/// ground it is drawn on (`widgets::app_logo`): the pale sail and hull read
/// against the logo's outline, and one of the two reads against the ground.
/// The logo takes its fills from the dark palette in both modes.
#[test]
fn the_logo_reads_on_every_ground_of_every_theme() {
    let outline = crate::theme_config::parse_hex_color(crate::embedded_svg::LOGO_TOKEN_OUTLINE)
        .expect("a hex colour");
    let palettes = all_builtin_palettes();
    for pair in palettes.chunks(2) {
        let body = pair[0].2.fg0;
        assert_eq!(pair[0].1, "dark");
        assert!(contrast_ratio(body, outline) >= 4.5, "{}", pair[0].0);
        for (name, mode, t) in pair {
            let raised = resolve_quiet_tab(t, *mode == "light").fill;
            for (ground, what) in [
                (t.bg0_hard, "a bar"),
                (raised, "its open button"),
                (t.accent_bright, "an open button off a bar"),
                (t.bg1, "the card"),
            ] {
                let reads = contrast_ratio(body, ground).max(contrast_ratio(outline, ground));
                assert!(reads >= 3.0, "{name} {mode}: {reads:.2} on {what}");
            }
        }
    }
}
