//! UI font configuration — independent of theme, stored in config.toml.

use std::{collections::HashMap, sync::LazyLock};

use iced::{Font, font::Weight};
use nokkvi_data::services::font_discovery::{is_system_font_key, system_sans_family};
use parking_lot::RwLock;

use crate::per_thread::per_thread;

// ============================================================================
// Font Configuration (independent of theme — stored in config.toml)
// ============================================================================

per_thread! {
    /// Font family name, stored separately from themes so theme switches
    /// don't change the user's font preference.
    static FONT_FAMILY: LazyLock<RwLock<String>> = LazyLock::new(|| RwLock::new(String::new()));
}

per_thread! {
    /// Cached font storage to avoid leaking memory on every reload.
    /// Stores (font_name, resolved_font) pairs.
    static FONT_CACHE: LazyLock<RwLock<(String, Font)>> =
        LazyLock::new(|| RwLock::new((String::new(), Font::DEFAULT)));
}

/// The line height of every text site. iced's own widgets read it from the
/// daemon `Settings` (set in `main`); nokkvi's custom text widgets name it
/// directly, because iced's `LineHeight::default()` no longer follows it.
///
/// iced 0.15 raised its default line height to `1.375`. nokkvi keeps `1.3`,
/// the value its row heights and text metrics are tuned against.
pub(crate) const UI_LINE_HEIGHT: iced::widget::text::LineHeight =
    iced::widget::text::LineHeight::Relative(1.3);

/// The UI font: the family the user picked in config.toml (hot-reloadable),
/// or iced's bundled Fira Sans (`Font::DEFAULT`) when none is set.
#[inline]
pub(crate) fn ui_font() -> Font {
    let current_family = resolved_font_family();

    // Fast path: check if cached font matches current config
    {
        let cache = FONT_CACHE.read();
        if cache.0 == current_family {
            return cache.1;
        }
    }

    // Slow path: font changed, update cache
    let new_font = if current_family.is_empty() {
        Font::DEFAULT
    } else {
        // Family::name() interns the string in a global FxHashSet (leaked once, deduped)
        Font::with_family(iced::font::Family::name(&current_family))
    };

    let mut cache = FONT_CACHE.write();
    *cache = (current_family, new_font);

    new_font
}

/// The family text is drawn in: the configured value, with the System Font
/// choice (`font_discovery::SYSTEM_FONT_KEY`) resolved to the desktop's
/// sans-serif family. Empty means the bundled Fira Sans, as does a System
/// Font fontconfig can't resolve.
fn resolved_font_family() -> String {
    resolve_family(&FONT_FAMILY.read(), system_sans_family)
}

/// [`resolved_font_family`] with the fontconfig lookup passed in, so tests
/// don't depend on the runner's fonts.
fn resolve_family(configured: &str, system_sans: impl FnOnce() -> Option<String>) -> String {
    if is_system_font_key(configured) {
        system_sans().unwrap_or_default()
    } else {
        configured.to_string()
    }
}

/// Set the font family (called on startup and when changed in settings).
pub(crate) fn set_font_family(family: String) {
    // Warm the available-weights cache off the render path so the first frame
    // after a font change doesn't pay the font-introspection cost.
    let resolved = resolve_family(&family, system_sans_family);
    if !resolved.is_empty() {
        let _ = available_weights(&resolved);
    }
    *FONT_FAMILY.write() = family;
}

/// How the Settings row and the font picker name a stored `font_family`
/// value: the bundled default, the System Font choice with the family it
/// resolves to, or the family itself.
pub(crate) fn font_family_label(value: &str) -> String {
    font_family_label_with(value, system_sans_family())
}

fn font_family_label_with(value: &str, system_sans: Option<String>) -> String {
    if value.trim().is_empty() {
        BUILT_IN_FONT_LABEL.to_string()
    } else if is_system_font_key(value) {
        match system_sans {
            Some(family) => format!("System Font ({family})"),
            None => "System Font".to_string(),
        }
    } else {
        value.to_string()
    }
}

/// The name of the bundled default font (`font_family` empty).
pub(crate) const BUILT_IN_FONT_LABEL: &str = "Built-in (Fira Sans)";

/// Get the current font family name (for settings UI display).
pub(crate) fn font_family() -> String {
    FONT_FAMILY.read().clone()
}

// ----------------------------------------------------------------------------
// Weight-aware font construction
//
// A custom family that ships only a subset of weights (the common case for
// pixel fonts — e.g. Departure Mono ships only `Regular`) must not be asked for
// a weight it lacks: iced's cosmic-text stack responds to a weight miss by
// abandoning the family and falling back to a generic serif/sans rather than
// reusing the in-family face. We therefore down-grade every weighted request to
// the nearest weight the active family actually provides.
//
// A style miss needs no such guard, so italic text asks for `Style::Italic`
// on `ui_font()` directly (the login subtitle, the About etymology). At the
// pinned cosmic-text rev the family's default face is picked by weight alone
// (`FontFallbackIter::default_font_match_key`), so a family with no italic
// keeps its upright face, and `override_fake_italic` slants it (a 14 degree
// skew, `CacheKeyFlags::FAKE_ITALIC`).
// ----------------------------------------------------------------------------

/// Per-family cache of available weights (CSS hundreds), memoized to avoid
/// re-introspecting font files. An empty vector means "unknown family" — treat
/// it as "all weights allowed" and honor the request unchanged.
static FAMILY_WEIGHTS: LazyLock<RwLock<HashMap<String, Vec<u16>>>> =
    LazyLock::new(|| RwLock::new(HashMap::new()));

fn weight_to_css(weight: Weight) -> u16 {
    match weight {
        Weight::Thin => 100,
        Weight::ExtraLight => 200,
        Weight::Light => 300,
        Weight::Normal => 400,
        Weight::Medium => 500,
        Weight::Semibold => 600,
        Weight::Bold => 700,
        Weight::ExtraBold => 800,
        Weight::Black => 900,
    }
}

fn css_to_weight(css: u16) -> Weight {
    match css {
        100 => Weight::Thin,
        200 => Weight::ExtraLight,
        300 => Weight::Light,
        500 => Weight::Medium,
        600 => Weight::Semibold,
        700 => Weight::Bold,
        800 => Weight::ExtraBold,
        900 => Weight::Black,
        // 400, and any weight off the CSS scale.
        _ => Weight::Normal,
    }
}

/// Pick the available weight numerically closest to `requested`; ties resolve to
/// the lighter weight. Returns `requested` when `available` is empty.
fn nearest_available_weight(available: &[u16], requested: u16) -> u16 {
    available
        .iter()
        .copied()
        .min_by_key(|w| (w.abs_diff(requested), *w))
        .unwrap_or(requested)
}

/// Available weights for `family` (memoized). Empty = unknown/undetectable.
fn available_weights(family: &str) -> Vec<u16> {
    if let Some(weights) = FAMILY_WEIGHTS.read().get(family) {
        return weights.clone();
    }
    let weights = nokkvi_data::services::font_discovery::family_weights(family);
    FAMILY_WEIGHTS
        .write()
        .insert(family.to_string(), weights.clone());
    weights
}

/// Map `requested` to the nearest weight `family` actually ships, so the
/// in-family face is kept instead of falling back to a generic typeface.
/// Returns `requested` unchanged when the family's weights are unknown.
fn effective_weight(family: &str, requested: Weight) -> Weight {
    let weights = available_weights(family);
    if weights.is_empty() {
        return requested;
    }
    let req = weight_to_css(requested);
    if weights.contains(&req) {
        return requested;
    }
    css_to_weight(nearest_available_weight(&weights, req))
}

/// The bundled Fira Sans face for `requested`: the nearest of the three that
/// ship, and Bold for a Semibold, which sits between two of them. A Semibold
/// is there to stand out, and Medium barely does.
fn bundled_weight(requested: Weight) -> Weight {
    match requested {
        Weight::Thin | Weight::ExtraLight | Weight::Light | Weight::Normal => Weight::Normal,
        Weight::Medium => Weight::Medium,
        Weight::Semibold | Weight::Bold | Weight::ExtraBold | Weight::Black => Weight::Bold,
    }
}

/// [`ui_font`] at `weight`, down-graded to the nearest weight the active family
/// actually provides. Use this for every weighted UI text run in place of
/// `Font { weight, ..ui_font() }` so single-weight custom fonts render in their
/// own face instead of a generic fallback.
pub(crate) fn weighted_ui_font(weight: Weight) -> Font {
    let family = resolved_font_family();
    if family.is_empty() {
        // No custom font: iced's bundled Fira Sans plus nokkvi's Medium and
        // Bold faces. A weight between them would leave the family too.
        return Font {
            weight: bundled_weight(weight),
            ..Font::DEFAULT
        };
    }
    Font {
        weight: effective_weight(&family, weight),
        ..ui_font()
    }
}

/// Like [`weighted_ui_font`] but for an explicit `family` — the font picker
/// preview draws each row in its own typeface, so it must down-grade against the
/// previewed family rather than the active one.
pub(crate) fn weighted_font_for_family(family: &str, weight: Weight) -> Font {
    Font {
        weight: effective_weight(family, weight),
        ..Font::with_family(iced::font::Family::name(family))
    }
}

// ----------------------------------------------------------------------------
// Title font (independent of body font — supports italic/serif title
// typefaces like IBM Plex Sans without affecting JetBrains-Mono-style body text)
// ----------------------------------------------------------------------------

// Title-font family was intended to give L1 hero titles + active-breadcrumb
// segments a typographic distinction from the body font, but the
// `set_title_font_family` setter never landed (the L5 settings lane it was
// dead-coded for was descoped). Every `theme::title_font()` call therefore
// returned the body font, shipping the design's distinction disabled. The
// machinery (`TITLE_FONT_FAMILY` static + `TITLE_FONT_CACHE` + the public
// readers) was removed — callers now use `ui_font()` directly. If a future
// design re-introduces the distinction, the simpler shape is a config-side
// `theme.title_font_family` field threaded through `ResolvedTheme` rather
// than a global mutable static.

#[cfg(test)]
mod tests {
    use iced::font::Weight;

    use super::{
        BUILT_IN_FONT_LABEL, FAMILY_WEIGHTS, bundled_weight, css_to_weight, effective_weight,
        font_family, font_family_label_with, nearest_available_weight, resolve_family,
        set_font_family, ui_font, weight_to_css, weighted_ui_font,
    };

    /// The picked family is the one text asks for, at every weight, and going
    /// back to the built-in font takes only the weights that one ships.
    #[test]
    fn text_is_drawn_in_the_picked_font() {
        let _lock = crate::theme::THEME_MODE_LOCK.lock();
        let before = font_family();
        // No font of the machine's: its family is only ever asked for.
        let picked = "nokkvi test family";
        set_font_family(picked.to_string());
        let (body, title) = (ui_font(), weighted_ui_font(Weight::Semibold));
        set_font_family(String::new());
        let (built_in, its_title) = (ui_font(), weighted_ui_font(Weight::Semibold));
        set_font_family(before);
        let family = iced::font::Family::name(picked);
        assert_eq!((body.family, title.family), (family, family));
        assert_eq!(built_in, iced::Font::DEFAULT);
        assert_eq!(its_title.family, iced::Font::DEFAULT.family);
        assert_eq!(its_title.weight, Weight::Bold);
    }

    #[test]
    fn system_choice_resolves_to_the_desktop_sans_serif() {
        let noto = || Some("Noto Sans".to_string());
        assert_eq!(resolve_family("system", noto), "Noto Sans");
        assert_eq!(resolve_family("System", noto), "Noto Sans");
        // A named family and the built-in default pass through untouched.
        assert_eq!(resolve_family("Inter", noto), "Inter");
        assert_eq!(resolve_family("", noto), "");
    }

    #[test]
    fn unresolvable_system_choice_falls_back_to_the_built_in_font() {
        assert_eq!(resolve_family("system", || None), "");
    }

    #[test]
    fn font_labels_name_what_draws() {
        let noto = Some("Noto Sans".to_string());
        assert_eq!(
            font_family_label_with("", noto.clone()),
            BUILT_IN_FONT_LABEL
        );
        assert_eq!(
            font_family_label_with("system", noto),
            "System Font (Noto Sans)"
        );
        assert_eq!(font_family_label_with("system", None), "System Font");
        assert_eq!(font_family_label_with("Inter", None), "Inter");
    }

    #[test]
    fn weight_css_round_trips() {
        for w in [
            Weight::Thin,
            Weight::ExtraLight,
            Weight::Light,
            Weight::Normal,
            Weight::Medium,
            Weight::Semibold,
            Weight::Bold,
            Weight::ExtraBold,
            Weight::Black,
        ] {
            assert_eq!(css_to_weight(weight_to_css(w)), w);
        }
    }

    /// The built-in font has three faces, and a weight without one leaves the
    /// family for whatever the system falls back to: the Now Playing card's
    /// song title asked for Semibold and came out in another typeface.
    #[test]
    fn the_built_in_font_is_only_asked_for_weights_it_ships() {
        let shipped = [Weight::Normal, Weight::Medium, Weight::Bold];
        for css in (100..=900).step_by(100) {
            let weight = css_to_weight(css);
            assert!(shipped.contains(&bundled_weight(weight)), "{weight:?}");
        }
        for weight in shipped {
            assert_eq!(bundled_weight(weight), weight);
        }
        assert_eq!(bundled_weight(Weight::Semibold), Weight::Bold);
    }

    #[test]
    fn nearest_picks_closest_with_lighter_tie_break() {
        assert_eq!(nearest_available_weight(&[400], 700), 400);
        assert_eq!(nearest_available_weight(&[400, 700], 600), 700);
        assert_eq!(nearest_available_weight(&[400, 700], 500), 400);
        assert_eq!(nearest_available_weight(&[300, 500], 400), 300); // tie → lighter
        assert_eq!(nearest_available_weight(&[], 700), 700); // unknown → unchanged
    }

    #[test]
    fn single_weight_family_downgrades_all_to_regular() {
        FAMILY_WEIGHTS
            .write()
            .insert("FakeRegularOnly".to_string(), vec![400]);
        assert_eq!(
            effective_weight("FakeRegularOnly", Weight::Bold),
            Weight::Normal
        );
        assert_eq!(
            effective_weight("FakeRegularOnly", Weight::Medium),
            Weight::Normal
        );
        assert_eq!(
            effective_weight("FakeRegularOnly", Weight::Normal),
            Weight::Normal
        );
    }

    #[test]
    fn multi_weight_family_keeps_present_weight() {
        FAMILY_WEIGHTS
            .write()
            .insert("FakeMulti".to_string(), vec![400, 500, 700]);
        assert_eq!(effective_weight("FakeMulti", Weight::Bold), Weight::Bold);
        assert_eq!(
            effective_weight("FakeMulti", Weight::Medium),
            Weight::Medium
        );
        // Semibold(600) absent → nearest of {400,500,700}: |600-500|==|600-700| → lighter 500.
        assert_eq!(
            effective_weight("FakeMulti", Weight::Semibold),
            Weight::Medium
        );
    }

    #[test]
    fn unknown_family_trusts_requested_weight() {
        FAMILY_WEIGHTS
            .write()
            .insert("FakeEmpty".to_string(), Vec::new());
        assert_eq!(effective_weight("FakeEmpty", Weight::Bold), Weight::Bold);
    }
}
