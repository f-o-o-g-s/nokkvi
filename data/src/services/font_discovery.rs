//! System font discovery using fontconfig (via font-kit)
//!
//! Provides a cached list of all installed font family names on the system.
//! Used by the settings GUI font picker to populate the selection slot list.

use std::sync::LazyLock;

use tracing::{debug, warn};

/// Lazily discovered and cached system font families
static SYSTEM_FONTS: LazyLock<Vec<String>> =
    LazyLock::new(
        || match font_kit::source::SystemSource::new().all_families() {
            Ok(mut families) => {
                families.sort_unstable_by_key(|f| f.to_lowercase());
                families.dedup();
                debug!("Discovered {} system font families", families.len());
                families
            }
            Err(e) => {
                warn!("Failed to discover system fonts: {e}");
                Vec::new()
            }
        },
    );

/// Return all installed system font families (cached after first call).
pub fn discover_system_fonts() -> Vec<String> {
    SYSTEM_FONTS.clone()
}

/// The `font_family` value that follows the desktop's sans-serif font
/// (`fc-match sans-serif`) instead of naming a family.
///
/// The text stack cannot follow it on its own: cosmic-text overwrites the
/// sans-serif alias fontdb reads from fontconfig with a hardcoded family, and
/// iced then sets it to its bundled Fira Sans, so `Family::SansSerif` is always
/// Fira Sans. The UI resolves this value to a family name instead.
pub const SYSTEM_FONT_KEY: &str = "system";

/// Whether a stored `font_family` value asks for the desktop's sans-serif font.
pub fn is_system_font_key(value: &str) -> bool {
    value.trim().eq_ignore_ascii_case(SYSTEM_FONT_KEY)
}

/// The family fontconfig resolves `sans-serif` to, resolved once per run.
static SYSTEM_SANS_FAMILY: LazyLock<Option<String>> = LazyLock::new(|| {
    let source = font_kit::source::SystemSource::new();
    let handle = match source.select_best_match(
        &[font_kit::family_name::FamilyName::SansSerif],
        &font_kit::properties::Properties::new(),
    ) {
        Ok(handle) => handle,
        Err(e) => {
            warn!("Failed to resolve the system sans-serif font: {e}");
            return None;
        }
    };
    match handle.load() {
        Ok(font) => {
            let family = font.family_name();
            debug!("System sans-serif font: {family}");
            Some(family).filter(|f| !f.trim().is_empty())
        }
        Err(e) => {
            warn!("Failed to load the system sans-serif font: {e}");
            None
        }
    }
});

/// The desktop's sans-serif family (what `fc-match sans-serif` names), or
/// `None` when fontconfig can't answer.
pub fn system_sans_family() -> Option<String> {
    SYSTEM_SANS_FAMILY.clone()
}

/// Return the distinct font weights available for `family`, each rounded to the
/// nearest CSS hundred and clamped to `100..=900` (e.g. `[400]` for a
/// Regular-only family, `[400, 500, 700]` for a multi-weight one). Returns an
/// empty vector when the family is unknown or cannot be introspected, which
/// callers treat as "trust the requested weight", and for a variable font
/// with a weight axis: its one OS/2 header reads 400 for every instance
/// fontconfig lists, yet cosmic-text draws any weight on the axis
/// (Inter Variable, Adwaita Sans, Fedora's Noto Sans).
///
/// The UI font layer uses this to down-grade weighted text (Bold/Medium/…) to a
/// weight the family actually ships. Single-weight fonts such as pixel fonts
/// (e.g. Departure Mono, which ships only `Regular`) otherwise fall back to a
/// generic serif/sans for every non-Normal weight: iced's cosmic-text stack
/// drops a family entirely on a weight miss instead of reusing the in-family
/// face.
pub fn family_weights(family: &str) -> Vec<u16> {
    let handle = match font_kit::source::SystemSource::new().select_family_by_name(family) {
        Ok(handle) => handle,
        Err(e) => {
            debug!("font weights: family '{family}' not introspectable: {e}");
            return Vec::new();
        }
    };

    let faces: Vec<_> = handle
        .fonts()
        .iter()
        .filter_map(|face| face.load().ok())
        .collect();
    if faces.iter().any(|face| {
        face.load_font_table(u32::from_be_bytes(*b"fvar"))
            .is_some_and(|fvar| has_weight_axis(&fvar))
    }) {
        return Vec::new();
    }
    let mut weights: Vec<u16> = faces
        .iter()
        .map(|face| round_css_weight(face.properties().weight.0))
        .collect();
    weights.sort_unstable();
    weights.dedup();
    weights
}

/// Whether an OpenType `fvar` table lists a `wght` axis (pure). The header
/// gives the axis array's offset (bytes 4..6), the axis count (8..10) and
/// each record's size (10..12); every record starts with its 4-byte tag.
fn has_weight_axis(fvar: &[u8]) -> bool {
    let read = |at: usize| -> Option<usize> {
        Some(u16::from_be_bytes([*fvar.get(at)?, *fvar.get(at + 1)?]) as usize)
    };
    let (Some(offset), Some(count), Some(size)) = (read(4), read(8), read(10)) else {
        return false;
    };
    (0..count).any(|i| {
        let at = offset + i * size;
        fvar.get(at..at + 4) == Some(b"wght".as_slice())
    })
}

/// Round a raw CSS weight (e.g. `400.0`, `372.0`) to the nearest hundred,
/// clamped to the `100..=900` range iced's `Weight` enum can express.
fn round_css_weight(weight: f32) -> u16 {
    let hundreds = (weight / 100.0).round().clamp(1.0, 9.0) as u16;
    hundreds * 100
}

#[cfg(test)]
mod tests {
    use super::{has_weight_axis, is_system_font_key, round_css_weight};

    /// An `fvar` table with the given axis tags (20-byte axis records).
    fn fvar(tags: &[&[u8; 4]]) -> Vec<u8> {
        let mut t = vec![0, 1, 0, 0, 0, 16, 0, 2];
        t.extend_from_slice(&(tags.len() as u16).to_be_bytes());
        t.extend_from_slice(&[0, 20, 0, 0, 0, 0]);
        for tag in tags {
            t.extend_from_slice(*tag);
            t.extend_from_slice(&[0; 16]);
        }
        t
    }

    #[test]
    fn finds_a_weight_axis_in_fvar() {
        assert!(has_weight_axis(&fvar(&[b"wght"])));
        assert!(has_weight_axis(&fvar(&[b"opsz", b"wght"])));
        assert!(!has_weight_axis(&fvar(&[b"wdth"])));
        assert!(!has_weight_axis(&fvar(&[])));
        // A truncated table reads as no axis, never a panic.
        assert!(!has_weight_axis(&fvar(&[b"wght"])[..18]));
        assert!(!has_weight_axis(&[0, 1]));
    }

    #[test]
    fn system_font_key_matches_loosely() {
        assert!(is_system_font_key("system"));
        assert!(is_system_font_key("System"));
        assert!(is_system_font_key(" SYSTEM "));
        assert!(!is_system_font_key(""));
        assert!(!is_system_font_key("System Sans"));
        assert!(!is_system_font_key("Noto Sans"));
    }

    #[test]
    fn rounds_css_weight_to_hundreds() {
        assert_eq!(round_css_weight(400.0), 400);
        assert_eq!(round_css_weight(372.0), 400);
        assert_eq!(round_css_weight(449.0), 400);
        assert_eq!(round_css_weight(451.0), 500);
        assert_eq!(round_css_weight(50.0), 100); // clamp low
        assert_eq!(round_css_weight(1000.0), 900); // clamp high
    }
}
