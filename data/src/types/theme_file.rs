//! Theme file types — color palettes and visualizer colors.
//!
//! A theme file contains ONLY aesthetic data: palette colors, visualizer colors,
//! and font family. All behavioral settings remain in `config.toml`.
//!
//! Theme files are stored at `~/.config/nokkvi/themes/{name}.toml` and are
//! always written in full (verbose mode). Built-in themes are compiled into
//! the binary and seeded to the user's themes directory on first run.

use serde::{Deserialize, Serialize};

// ============================================================================
// Theme File (top-level)
// ============================================================================

/// Bundled Everforest theme TOML. Everforest is no longer the first-run
/// default — that is Svalbard, via `DEFAULT_THEME` in `theme_loader.rs`. This
/// const remains the schema-evolution baseline and the deep corrupt-file
/// fallback (`ThemeFile::default`). Pulled into a module-level constant so the
/// parse test (`everforest_toml_parses_cleanly`) and the `Default` impl share
/// the same string.
const EVERFOREST_TOML: &str = include_str!("../../../themes/everforest.toml");

/// Complete theme file — the root struct for `{name}.toml`.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(default = "theme_file_everforest_fallback")]
pub struct ThemeFile {
    /// Human-readable theme name (shown in the UI picker)
    pub name: String,
    /// Dark mode palette + visualizer colors
    pub dark: ThemePalette,
    /// Light mode palette + visualizer colors
    pub light: ThemePalette,
}

/// Serde fallback for a theme file missing its top-level `name` / `dark` /
/// `light` keys. Returns an Everforest-named scaffold with palette defaults.
///
/// Cannot route through `ThemeFile::default()` — that parses the bundled
/// Everforest TOML, and `#[serde(default = ...)]` re-enters during the
/// parse, which would recurse forever.
fn theme_file_everforest_fallback() -> ThemeFile {
    ThemeFile {
        name: "Everforest".to_string(),
        dark: ThemePalette::default(),
        light: ThemePalette::light_default(),
    }
}

impl Default for ThemeFile {
    fn default() -> Self {
        toml::from_str(EVERFOREST_TOML).unwrap_or_else(|_| theme_file_everforest_fallback())
    }
}

impl ThemeFile {
    /// Parse a theme file from TOML content.
    pub fn load(content: &str) -> Result<Self, toml::de::Error> {
        toml::from_str(content)
    }

    /// Serialize into a TOML string.
    pub fn save(&self) -> Result<String, toml::ser::Error> {
        toml::to_string_pretty(self)
    }
}

// ============================================================================
// Palette (one per mode: dark / light)
// ============================================================================

/// A complete palette for one mode (dark or light).
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(default)]
pub struct ThemePalette {
    /// Background colors
    pub background: BackgroundConfig,
    /// Foreground colors
    pub foreground: ForegroundConfig,
    /// Primary accent colors
    pub accent: AccentConfig,
    /// Danger/error state colors (e.g. error text, conflict badges)
    pub danger: SemanticColorConfig,
    /// Success state colors (e.g. enabled indicators, toast success)
    pub success: SemanticColorConfig,
    /// Warning state colors (e.g. capture prompts, toast warnings)
    pub warning: SemanticColorConfig,
    /// Star rating fill colors
    pub star: SemanticColorConfig,
    /// Visualizer bar/peak/border colors
    pub visualizer: VisualizerColors,
    /// Hairline border color for chrome separators (1px lines between nav
    /// bars, list rows, capsules). When empty, the runtime derives a value
    /// by darkening `background.hard` by 30 %.
    #[serde(default)]
    pub border: String,
}

impl Default for ThemePalette {
    fn default() -> Self {
        Self {
            background: BackgroundConfig::default(),
            foreground: ForegroundConfig::default(),
            accent: AccentConfig::default(),
            danger: SemanticColorConfig::default(),
            success: SemanticColorConfig {
                base: "#33d17a".to_string(),
                bright: "#8ff0a4".to_string(),
            },
            warning: SemanticColorConfig {
                base: "#f6d32d".to_string(),
                bright: "#f9f06b".to_string(),
            },
            star: SemanticColorConfig {
                base: "#f6d32d".to_string(),
                bright: "#f9f06b".to_string(),
            },
            visualizer: VisualizerColors::default(),
            border: String::new(),
        }
    }
}

impl ThemePalette {
    /// Adwaita light mode defaults.
    pub(crate) fn light_default() -> Self {
        Self {
            background: BackgroundConfig {
                hard: "#ffffff".to_string(),
                default: "#fafafb".to_string(),
                soft: "#ebebed".to_string(),
                level1: "#ebebed".to_string(),
                level2: "#deddda".to_string(),
                level3: "#c0bfbc".to_string(),
            },
            foreground: ForegroundConfig {
                bright: "#000000".to_string(),
                level1: "#241f31".to_string(),
                level2: "#3d3846".to_string(),
                level3: "#5e5c64".to_string(),
                level4: "#77767b".to_string(),
            },
            accent: AccentConfig {
                primary: "#3584e4".to_string(),
                bright: "#62a0ea".to_string(),
                border_light: "#99c1f1".to_string(),
                now_playing: "#1c71d8".to_string(),
                selected: "#3584e4".to_string(),
            },
            danger: SemanticColorConfig {
                base: "#c01c28".to_string(),
                bright: "#ed333b".to_string(),
            },
            success: SemanticColorConfig {
                base: "#26a269".to_string(),
                bright: "#33d17a".to_string(),
            },
            warning: SemanticColorConfig {
                base: "#e5a50a".to_string(),
                bright: "#f6d32d".to_string(),
            },
            star: SemanticColorConfig {
                base: "#e5a50a".to_string(),
                bright: "#f6d32d".to_string(),
            },
            visualizer: VisualizerColors::light_default(),
            border: String::new(),
        }
    }
}

// ============================================================================
// Color group structs
// ============================================================================

/// Background colors (6 levels from darkest to lightest).
///
/// `background.level4` was removed once nothing consumed it (it never
/// reached `ResolvedTheme`). Legacy TOMLs that still carry the line keep
/// deserializing (serde's default behavior ignores unknown fields); the
/// line is simply dropped on re-save — full removal, unlike the
/// parsed-for-round-trip `star.base` precedent.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(default)]
pub struct BackgroundConfig {
    /// Darkest background
    pub hard: String,
    /// Default background
    pub default: String,
    /// Soft background
    pub soft: String,
    /// Background level 1
    pub level1: String,
    /// Background level 2
    pub level2: String,
    /// Background level 3
    pub level3: String,
}

impl Default for BackgroundConfig {
    fn default() -> Self {
        Self {
            hard: "#1d1d20".to_string(),
            default: "#222226".to_string(),
            soft: "#2e2e32".to_string(),
            level1: "#2e2e32".to_string(),
            level2: "#36363a".to_string(),
            level3: "#3d3846".to_string(),
        }
    }
}

/// Foreground colors (5 levels).
///
/// `foreground.gray` was removed once nothing consumed it (it never reached
/// `ResolvedTheme`). Legacy TOMLs that still carry the line keep
/// deserializing (serde's default behavior ignores unknown fields); the
/// line is simply dropped on re-save — full removal, unlike the
/// parsed-for-round-trip `star.base` precedent. `foreground.level4` IS
/// consumed (resolved as `fg4`) and must stay.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(default)]
pub struct ForegroundConfig {
    /// Brightest foreground
    pub bright: String,
    /// Level 1 foreground
    pub level1: String,
    /// Level 2 foreground
    pub level2: String,
    /// Level 3 foreground
    pub level3: String,
    /// Level 4 foreground
    pub level4: String,
}

impl Default for ForegroundConfig {
    fn default() -> Self {
        Self {
            bright: "#ffffff".to_string(),
            level1: "#f6f5f4".to_string(),
            level2: "#deddda".to_string(),
            level3: "#c0bfbc".to_string(),
            level4: "#9a9996".to_string(),
        }
    }
}

/// Accent colors (primary UI accent, borders, highlights).
///
/// `accent.border_dark` was removed during the redesign cleanup — its
/// only consumer was the pre-redesign 3D bevel. Legacy TOMLs that still
/// carry the line keep deserializing (serde's default behavior ignores
/// unknown fields); the line is simply dropped on re-save.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(default)]
pub struct AccentConfig {
    /// Primary accent
    pub primary: String,
    /// Bright accent
    pub bright: String,
    /// Light border accent
    pub border_light: String,
    /// Now-playing slot highlight. DERIVED, not consumed: the now-playing /
    /// expanded slot fill is computed from `primary` + `bright` with a
    /// contrast guard (`theme::playing_fill`). Retained so existing theme
    /// files round-trip without migration (the `star.base` precedent).
    #[serde(default)]
    pub now_playing: String,
    /// Selected/center slot highlight. DERIVED, not consumed: the selected
    /// slot fill is computed from `bright` with a contrast guard
    /// (`theme::selected_fill_resolved`). Retained for round-trip
    /// compatibility (the `star.base` precedent).
    #[serde(default)]
    pub selected: String,
}

impl Default for AccentConfig {
    fn default() -> Self {
        Self {
            primary: "#3584e4".to_string(),
            bright: "#62a0ea".to_string(),
            border_light: "#1c71d8".to_string(),
            now_playing: "#3584e4".to_string(),
            selected: "#3584e4".to_string(),
        }
    }
}

/// A semantic color pair (base + bright variant).
/// Used for danger, success, warning, star.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(default)]
pub struct SemanticColorConfig {
    /// Base variant
    pub base: String,
    /// Bright variant
    pub bright: String,
}

impl Default for SemanticColorConfig {
    fn default() -> Self {
        // Generic fallback — matches Adwaita danger
        Self {
            base: "#e01b24".to_string(),
            bright: "#f66151".to_string(),
        }
    }
}

// ============================================================================
// Visualizer colors (per mode)
// ============================================================================

/// Default border opacity for serde fallback. Used by both `[dark.visualizer]`
/// and `[light.visualizer]` — partial light themes inherit 1.0 even though
/// shipped light palettes typically use 0.0 / 0.50.
fn default_border_opacity() -> f32 {
    1.0
}

/// Visualizer bar/peak/border colors for one mode.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(default)]
pub struct VisualizerColors {
    /// Border color as hex string
    pub border_color: String,
    /// Border opacity for regular bars (0.0–1.0)
    #[serde(default = "default_border_opacity")]
    pub border_opacity: f32,
    /// Border opacity in LED mode (0.0–1.0)
    #[serde(default = "default_border_opacity")]
    pub led_border_opacity: f32,
    /// Gradient colors for bars (hex strings, 1–8 entries)
    pub bar_gradient_colors: Vec<String>,
    /// Gradient colors for peaks (hex strings, 1–8 entries)
    pub peak_gradient_colors: Vec<String>,
}

impl Default for VisualizerColors {
    fn default() -> Self {
        Self {
            border_color: "#1d1d20".to_string(),
            border_opacity: 1.0,
            led_border_opacity: 1.0,
            bar_gradient_colors: vec![
                "#3584e4".to_string(),
                "#1c71d8".to_string(),
                "#62a0ea".to_string(),
            ],
            peak_gradient_colors: vec![
                "#ed333b".to_string(),
                "#ff7800".to_string(),
                "#f6d32d".to_string(),
            ],
        }
    }
}

impl VisualizerColors {
    /// Adwaita light mode default colors.
    pub(crate) fn light_default() -> Self {
        Self {
            border_color: "#ffffff".to_string(),
            border_opacity: 0.0,
            led_border_opacity: 0.0,
            bar_gradient_colors: vec![
                "#3584e4".to_string(),
                "#1a5fb4".to_string(),
                "#1c71d8".to_string(),
            ],
            peak_gradient_colors: vec![
                "#e66100".to_string(),
                "#f5c211".to_string(),
                "#ff7800".to_string(),
            ],
        }
    }
}

// ============================================================================
// Tests
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_default_round_trip() {
        let theme = ThemeFile::default();
        let toml_str = theme.save().expect("serialize");
        let parsed = ThemeFile::load(&toml_str).expect("deserialize");
        assert_eq!(parsed.name, "Everforest");
        assert_eq!(parsed.dark.background.hard, "#232A2E");
        assert_eq!(parsed.light.background.hard, "#EFEBD4");
        assert_eq!(parsed.dark.visualizer.bar_gradient_colors.len(), 6);
        assert_eq!(parsed.light.visualizer.border_opacity, 0.50);
    }

    #[test]
    fn test_partial_theme_uses_defaults() {
        let partial = r##"
            name = "Minimal"
            [dark.background]
            hard = "#000000"
        "##;
        let theme = ThemeFile::load(partial).expect("parse partial");
        assert_eq!(theme.name, "Minimal");
        assert_eq!(theme.dark.background.hard, "#000000");
        // Missing fields fall back to ThemePalette::default() (GNOME-blue palette,
        // independent of which theme is the conceptual default at the ThemeFile level)
        assert_eq!(theme.dark.background.default, "#222226");
        assert_eq!(theme.dark.foreground.bright, "#ffffff");
        assert_eq!(theme.dark.accent.primary, "#3584e4");
    }

    #[test]
    fn the_default_visualizer_colors_have_borders_in_the_dark_only() {
        let colors = VisualizerColors::default();
        assert_eq!(colors.bar_gradient_colors.len(), 3);
        assert_eq!(colors.peak_gradient_colors.len(), 3);
        assert_eq!(colors.border_opacity, 1.0);
        assert_eq!(colors.led_border_opacity, 1.0);

        let light = VisualizerColors::light_default();
        assert_eq!(light.border_opacity, 0.0);
        assert_eq!(light.led_border_opacity, 0.0);
    }

    #[test]
    fn test_semantic_color_default() {
        let palette = ThemePalette::default();
        assert_eq!(palette.danger.base, "#e01b24");
        assert_eq!(palette.success.base, "#33d17a");
        assert_eq!(palette.warning.base, "#f6d32d");
        assert_eq!(palette.star.base, "#f6d32d");
        assert_eq!(palette.star.bright, "#f9f06b");
    }

    /// The bundled `everforest.toml` (the schema-evolution baseline theme) must
    /// always parse cleanly against the current `ThemeFile` schema. If a future
    /// refactor renames a field or changes a serde shape, this test fails at
    /// the source instead of at user-startup time.
    #[test]
    fn everforest_toml_parses_cleanly() {
        let parsed: ThemeFile =
            toml::from_str(EVERFOREST_TOML).expect("bundled EVERFOREST_TOML must parse");
        assert_eq!(parsed.name, "Everforest");
    }
}
