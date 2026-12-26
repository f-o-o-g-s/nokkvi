//! Theme tab setting entries
//!
//! Builds the settings UI for the Theme tab. Theme COLORS are edited directly
//! in each theme's TOML file at `~/.config/nokkvi/themes/`, not in the GUI — the
//! tab exposes only the dark/light mode switch, the display knobs (including the
//! accent that follows the playing cover), and the theme picker. Creating a custom theme is the same file-based flow (drop a `.toml`
//! into that directory).

use nokkvi_data::types::{player_settings::RoundedMode, theme_file::ThemeFile};

use super::items::{ActivateKind, SettingItem, SettingMeta, SettingsEntry};
use crate::theme::CoverFollow;

/// Build settings entries for the Theme tab: the dark/light mode switch, the
/// chrome-shape + slot-fade display knobs, and the theme-picker opener. Per-color
/// editing was removed — colors are authored in the theme TOML file.
pub(crate) fn build_theme_items(
    theme: &ThemeFile,
    rounded_mode: RoundedMode,
    opacity_gradient: bool,
    dynamic_accent: bool,
    dynamic_visualizer: bool,
    is_light_mode: bool,
) -> Vec<SettingsEntry> {
    const MODE_ICON: &str = "assets/icons/monitor.svg";
    const DISPLAY_ICON: &str = "assets/icons/layout-grid.svg";
    const PR: &str = "assets/icons/swatch-book.svg";

    let mut e = Vec::new();
    // Written by hand, so each row resets to the shipped value here.
    let shipped = nokkvi_data::services::settings_tables::shipped_live_settings();

    // ── Mode ─────────────────────────────────────────────────────────
    e.push(SettingsEntry::Header {
        label: "Mode",
        icon: MODE_ICON,
    });
    let theme_val = if is_light_mode { "Light" } else { "Dark" };
    e.push(SettingItem::enum_val(
        SettingMeta::new("general.light_mode", "Theme Mode", "Mode")
            .with_subtitle("Switch between dark and light"),
        theme_val,
        "Dark",
        vec!["Dark", "Light"],
    ));

    // ── Display ──────────────────────────────────────────────────────
    e.push(SettingsEntry::Header {
        label: "Display",
        icon: DISPLAY_ICON,
    });
    e.push(SettingItem::enum_val(
        SettingMeta::new("general.rounded_mode", "Rounded Corners", "Display")
            .with_subtitle("On: the whole app · Player Only: the player's buttons and bars"),
        rounded_mode.as_label(),
        shipped.rounded_mode.as_label(),
        RoundedMode::LABELS.to_vec(),
    ));
    e.push(SettingItem::bool_val(
        SettingMeta::new("general.opacity_gradient", "Opacity Gradient", "Display")
            .with_subtitle("Fade non-center slots in list views"),
        opacity_gradient,
        shipped.opacity_gradient,
    ));
    e.push(SettingItem::bool_val(
        SettingMeta::new("general.dynamic_accent", "Accent From Album Art", "Display")
            .with_subtitle(
                "On: highlights, buttons and the progress bar take a color from the playing \
                 cover, adjusted to stay readable · Off: the theme's own accent",
            ),
        dynamic_accent,
        shipped.dynamic_accent,
    ));
    e.push(SettingItem::bool_val(
        SettingMeta::new(
            "general.dynamic_visualizer",
            "Visualizer From Album Art",
            "Display",
        )
        .with_subtitle(
            "On: the bars, lines, scope and nokkvi's MilkDrop presets take their gradient from \
             the playing cover's colors · Off: the theme's visualizer gradient",
        ),
        dynamic_visualizer,
        shipped.dynamic_visualizer,
    ));

    // ── Select Theme ─────────────────────────────────────────────────
    // Colors live in each theme's TOML file; the GUI only switches between
    // themes. The opener launches the modal swatch picker (its value shows the
    // current theme name).
    e.push(SettingsEntry::Header {
        label: "Select Theme",
        icon: PR,
    });
    // It also says what the album art stands in for: a picked theme's accent
    // would otherwise look wrong once a song plays.
    let follow = CoverFollow {
        accent: dynamic_accent,
        visualizer: dynamic_visualizer,
    };
    let subtitle = match follow.note() {
        Some(note) => format!("Preview and pick a theme · {note}"),
        None => "Preview and pick a theme".to_string(),
    };
    e.push(
        SettingItem::text(
            SettingMeta::new("__theme_picker", "Browse Themes…", "Select Theme")
                .with_subtitle(subtitle),
            &theme.name,
            &theme.name,
        )
        .with_enter_hint()
        .with_activate(ActivateKind::ThemePicker),
    );

    e
}
