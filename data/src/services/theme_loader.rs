//! Theme loader — seeding, discovery, and I/O for theme files.
//!
//! Built-in themes are compiled into the binary via `include_str!` and seeded
//! to `~/.config/nokkvi/themes/` on first run. All runtime I/O reads/writes
//! from the user's themes directory.

use std::{collections::HashMap, path::PathBuf};

use anyhow::{Context, Result};
use tracing::{debug, info, warn};

use crate::{types::theme_file::ThemeFile, utils::paths::get_themes_dir};

// ============================================================================
// Built-in theme registry (compiled into the binary)
// ============================================================================

/// A built-in theme: (filename stem, display name, TOML content).
struct BuiltinTheme {
    stem: &'static str,
    content: &'static str,
}

/// All built-in themes. Order matters — first is the default.
const BUILTIN_THEMES: &[BuiltinTheme] = &[
    BuiltinTheme {
        stem: "svalbard",
        content: include_str!("../../../themes/svalbard.toml"),
    },
    BuiltinTheme {
        stem: "everforest",
        content: include_str!("../../../themes/everforest.toml"),
    },
    BuiltinTheme {
        stem: "adwaita",
        content: include_str!("../../../themes/adwaita.toml"),
    },
    BuiltinTheme {
        stem: "bio_luminal_swamplab",
        content: include_str!("../../../themes/bio_luminal_swamplab.toml"),
    },
    BuiltinTheme {
        stem: "catppuccin_frappe",
        content: include_str!("../../../themes/catppuccin_frappe.toml"),
    },
    BuiltinTheme {
        stem: "catppuccin_macchiato",
        content: include_str!("../../../themes/catppuccin_macchiato.toml"),
    },
    BuiltinTheme {
        stem: "catppuccin",
        content: include_str!("../../../themes/catppuccin.toml"),
    },
    BuiltinTheme {
        stem: "cryo",
        content: include_str!("../../../themes/cryo.toml"),
    },
    BuiltinTheme {
        stem: "dracula",
        content: include_str!("../../../themes/dracula.toml"),
    },
    BuiltinTheme {
        stem: "ember",
        content: include_str!("../../../themes/ember.toml"),
    },
    BuiltinTheme {
        stem: "enthroned",
        content: include_str!("../../../themes/enthroned.toml"),
    },
    BuiltinTheme {
        stem: "firmium",
        content: include_str!("../../../themes/firmium.toml"),
    },
    BuiltinTheme {
        stem: "ferra",
        content: include_str!("../../../themes/ferra.toml"),
    },
    BuiltinTheme {
        stem: "gruvbox",
        content: include_str!("../../../themes/gruvbox.toml"),
    },
    BuiltinTheme {
        stem: "iced",
        content: include_str!("../../../themes/iced.toml"),
    },
    BuiltinTheme {
        stem: "kanagawa",
        content: include_str!("../../../themes/kanagawa.toml"),
    },
    BuiltinTheme {
        stem: "moonfly",
        content: include_str!("../../../themes/moonfly.toml"),
    },
    BuiltinTheme {
        stem: "nightfly",
        content: include_str!("../../../themes/nightfly.toml"),
    },
    BuiltinTheme {
        stem: "nord",
        content: include_str!("../../../themes/nord.toml"),
    },
    BuiltinTheme {
        stem: "oxocarbon",
        content: include_str!("../../../themes/oxocarbon.toml"),
    },
    BuiltinTheme {
        stem: "solarized",
        content: include_str!("../../../themes/solarized.toml"),
    },
    BuiltinTheme {
        stem: "tokyo_night_storm",
        content: include_str!("../../../themes/tokyo_night_storm.toml"),
    },
    BuiltinTheme {
        stem: "tokyo_night",
        content: include_str!("../../../themes/tokyo_night.toml"),
    },
];

/// Lazy map from stem → TOML content for O(1) lookup.
/// Built once (on first access) via `LazyLock` to avoid reconstructing the
/// `HashMap` every time `load_builtin_theme()` or `discover_theme_files()` is called.
fn builtin_registry() -> &'static HashMap<&'static str, &'static str> {
    use std::sync::LazyLock;
    static REGISTRY: LazyLock<HashMap<&'static str, &'static str>> =
        LazyLock::new(|| BUILTIN_THEMES.iter().map(|t| (t.stem, t.content)).collect());
    &REGISTRY
}

// ============================================================================
// Public info type
// ============================================================================

/// Metadata about a discovered theme.
#[derive(Debug, Clone)]
pub struct ThemeInfo {
    /// Filename stem (e.g., "everforest")
    pub stem: String,
    /// Human-readable display name from the theme file
    pub display_name: String,
    /// Full path on disk
    pub path: PathBuf,
    /// Whether this theme has a built-in counterpart
    pub is_builtin: bool,
}

// ============================================================================
// Seeding
// ============================================================================

/// Seed any missing built-in themes to the user's themes directory.
///
/// Only writes files that don't already exist — never overwrites user edits.
/// Called once at startup. Routes through `write_atomic` so the startup-time
/// seed writes are recorded in the internal-write registry, suppressing any
/// spurious `ThemeConfigReloaded` events the file watcher would have fired for
/// the new theme files.
pub fn seed_builtin_themes() -> Result<()> {
    let themes_dir = get_themes_dir()?;

    for builtin in BUILTIN_THEMES {
        let path = themes_dir.join(format!("{}.toml", builtin.stem));
        if !path.exists() {
            crate::utils::paths::write_atomic(&path, builtin.content).with_context(|| {
                format!(
                    "Failed to seed theme '{}' to {}",
                    builtin.stem,
                    path.display()
                )
            })?;
            info!(theme = builtin.stem, "Seeded built-in theme");
        }
    }

    Ok(())
}

// ============================================================================
// Discovery
// ============================================================================

/// Scan the themes directory and return metadata **plus the parsed `ThemeFile`**
/// for every readable `.toml`, sorted alphabetically by display name.
///
/// Each file is read and parsed exactly once. The theme picker pairs each
/// theme's metadata with its palette for the swatch preview; resolving the two
/// separately (discovery for names, then a follow-up [`load_theme`] per stem)
/// would read and parse every file a second time.
pub fn discover_theme_files() -> Result<Vec<(ThemeInfo, ThemeFile)>> {
    let themes_dir = get_themes_dir()?;
    let registry = builtin_registry();
    let mut themes = Vec::new();

    let entries = std::fs::read_dir(&themes_dir)
        .with_context(|| format!("Failed to read themes directory: {}", themes_dir.display()))?;

    for entry in entries {
        let entry = entry?;
        let path = entry.path();

        if path.extension().and_then(|e| e.to_str()) != Some("toml") {
            continue;
        }

        let stem = match path.file_stem().and_then(|s| s.to_str()) {
            Some(s) => s.to_string(),
            None => continue,
        };

        let file = match std::fs::read_to_string(&path) {
            Ok(content) => match ThemeFile::load(&content) {
                Ok(tf) => tf,
                Err(e) => {
                    warn!(theme = %stem, error = %e, "Skipping malformed theme file");
                    continue;
                }
            },
            Err(e) => {
                warn!(theme = %stem, error = %e, "Failed to read theme file");
                continue;
            }
        };

        let info = ThemeInfo {
            is_builtin: registry.contains_key(stem.as_str()),
            display_name: file.name.clone(),
            stem,
            path,
        };
        themes.push((info, file));
    }

    themes.sort_by(|(a, _), (b, _)| {
        a.display_name
            .to_lowercase()
            .cmp(&b.display_name.to_lowercase())
    });
    Ok(themes)
}

// ============================================================================
// Load / Save
// ============================================================================

/// Load a theme by stem name from `~/.config/nokkvi/themes/{name}.toml`.
///
/// Falls back to the Everforest default if the file is missing or corrupt.
pub fn load_theme(name: &str) -> ThemeFile {
    match try_load_theme(name) {
        Ok(theme) => theme,
        Err(e) => {
            warn!(
                theme = name,
                error = %e,
                "Failed to load theme, falling back to Everforest default"
            );
            ThemeFile::default()
        }
    }
}

/// Try to load a theme, returning an error on failure.
fn try_load_theme(name: &str) -> Result<ThemeFile> {
    let themes_dir = get_themes_dir()?;
    let path = themes_dir.join(format!("{name}.toml"));

    let content = std::fs::read_to_string(&path)
        .with_context(|| format!("Theme file not found: {}", path.display()))?;

    ThemeFile::load(&content)
        .with_context(|| format!("Failed to parse theme file: {}", path.display()))
}

/// Load the original default values for a built-in theme by stem name.
/// Returns `None` if the theme is not built-in or fails to parse.
pub fn load_builtin_theme(name: &str) -> Option<ThemeFile> {
    builtin_registry()
        .get(name)
        .and_then(|content| ThemeFile::load(content).ok())
}

/// Stems of every built-in theme, in declaration order (first is the default).
/// Reads the embedded table, so callers (e.g. theme-wide contrast guard tests)
/// can sweep all shipped palettes without touching disk or drifting out of
/// sync with the `themes/` directory.
pub fn builtin_theme_stems() -> Vec<&'static str> {
    BUILTIN_THEMES.iter().map(|t| t.stem).collect()
}

// ============================================================================
// Config.toml helpers
// ============================================================================

/// Default theme name when none is configured.
pub const DEFAULT_THEME: &str = "svalbard";

/// Read the `theme = "..."` key from config.toml.
///
/// Returns [`DEFAULT_THEME`] if the key is missing or the file can't be read.
pub fn read_theme_name_from_config() -> String {
    match try_read_theme_name() {
        Ok(name) => name,
        Err(e) => {
            debug!(error = %e, "Could not read theme name from config, using default");
            DEFAULT_THEME.to_string()
        }
    }
}

fn try_read_theme_name() -> Result<String> {
    let config_path = crate::utils::paths::get_config_path()?;
    let content = std::fs::read_to_string(&config_path)
        .with_context(|| format!("Failed to read config.toml: {}", config_path.display()))?;

    extract_theme_name_from_toml(&content)
}

fn extract_theme_name_from_toml(content: &str) -> Result<String> {
    // Quick parse: just extract the top-level `theme` key
    let doc: toml::Table =
        toml::from_str(content).context("Failed to parse config.toml for theme key")?;

    match doc.get("theme").and_then(|v| v.as_str()) {
        Some(name) if !name.is_empty() => Ok(name.to_string()),
        _ => Ok(DEFAULT_THEME.to_string()),
    }
}

/// Write the `theme = "..."` key to config.toml using toml_edit (preserves
/// structure). An unreadable or unparseable config.toml returns `Err` and is
/// left untouched (see `edit_config_doc`).
pub fn write_theme_name_to_config(name: &str) -> Result<()> {
    write_theme_name_to_config_at(&crate::utils::paths::get_config_path()?, name)
}

fn write_theme_name_to_config_at(config_path: &std::path::Path, name: &str) -> Result<()> {
    crate::utils::paths::edit_config_doc(config_path, |doc| {
        doc["theme"] = toml_edit::value(name);
        Ok(())
    })?;

    info!(theme = name, "Updated theme name in config.toml");
    Ok(())
}

// ============================================================================
// Tests
// ============================================================================

#[cfg(test)]
mod tests {
    use std::{collections::BTreeSet, fs};

    use tempfile::TempDir;

    use super::*;

    /// Palette keys a bundled theme MAY omit. This list must contain ONLY the
    /// three dead round-trip keys (per mode): `accent.now_playing`,
    /// `accent.selected`, and `star.base` are parsed for round-trip
    /// compatibility but never resolved into the UI crate's `ResolvedTheme`
    /// (the slot highlights are derived from the accent tokens; only
    /// `star.bright` is consumed). Putting a CONSUMED key here would recreate
    /// the silent fan-out hole `all_builtin_themes_define_every_palette_key`
    /// exists to close — a theme omitting it would quietly inherit the serde
    /// default instead of failing this test.
    const INTENTIONAL_INHERIT_ALLOWLIST: &[&str] = &[
        "dark.accent.now_playing",
        "dark.accent.selected",
        "dark.star.base",
        "light.accent.now_playing",
        "light.accent.selected",
        "light.star.base",
    ];

    /// Recursively record the dotted path of every non-table leaf in `value`.
    /// Arrays and floats are leaves (`visualizer.bar_gradient_colors`,
    /// `visualizer.border_opacity`) — presence is checked type-agnostically,
    /// so no float comparisons are involved.
    fn collect_leaf_paths(value: &toml::Value, prefix: &str, out: &mut BTreeSet<String>) {
        if let toml::Value::Table(table) = value {
            for (key, child) in table {
                let path = if prefix.is_empty() {
                    key.clone()
                } else {
                    format!("{prefix}.{key}")
                };
                collect_leaf_paths(child, &path, out);
            }
        } else {
            out.insert(prefix.to_string());
        }
    }

    /// Every bundled theme must define every key the `ThemeFile` schema
    /// serializes (minus the documented dead-key allowlist).
    ///
    /// Why: every struct level carries `#[serde(default)]`, so a theme that
    /// omits a consumed key parses fine and silently inherits the
    /// GNOME-blue/Adwaita defaults — zero signal at load time. This pins the
    /// fan-out: adding a field to `ThemePalette` (or any nested config)
    /// extends the requirement automatically because the required set is
    /// DERIVED from the serialized schema, never hand-listed. NOTE: that
    /// derivation assumes serialization emits every field — a future
    /// `#[serde(skip_serializing_if)]` on a palette field would silently
    /// remove it from the requirement.
    #[test]
    fn all_builtin_themes_define_every_palette_key() {
        let serialized = ThemeFile::default()
            .save()
            .expect("ThemeFile::default() must serialize");
        let schema: toml::Value =
            toml::from_str(&serialized).expect("serialized schema must reparse as raw TOML");
        let mut required = BTreeSet::new();
        collect_leaf_paths(&schema, "", &mut required);
        for allowed in INTENTIONAL_INHERIT_ALLOWLIST {
            assert!(
                required.remove(*allowed),
                "allowlist entry '{allowed}' is not in the serialized schema — \
                 stale allowlist (was the field removed from ThemePalette?)"
            );
        }

        for builtin in BUILTIN_THEMES {
            // Parse as RAW toml::Value — loading through ThemeFile would fill
            // serde defaults and mask exactly the omissions we hunt.
            let raw: toml::Value = toml::from_str(builtin.content).unwrap_or_else(|e| {
                panic!(
                    "built-in theme '{}' must parse as raw TOML: {e}",
                    builtin.stem
                )
            });
            let mut actual = BTreeSet::new();
            collect_leaf_paths(&raw, "", &mut actual);

            let missing: Vec<&String> = required.difference(&actual).collect();
            assert!(
                missing.is_empty(),
                "built-in theme '{}' is missing required palette keys (absent keys \
                 silently inherit the serde defaults instead of the theme's look): {missing:?}",
                builtin.stem
            );
        }
    }

    /// Companion drift guard: a `.toml` file added to `themes/` without an
    /// `include_str!` entry in `BUILTIN_THEMES` would never be seeded or
    /// discovered as built-in — and the completeness test above would never
    /// see it. Pin the directory count to the registry length.
    #[test]
    fn bundled_theme_dir_matches_builtin_registry() {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../themes");
        let count = fs::read_dir(dir)
            .expect("themes/ directory must exist at the workspace root")
            .filter_map(Result::ok)
            .filter(|e| e.path().extension().and_then(|x| x.to_str()) == Some("toml"))
            .count();
        assert_eq!(
            count,
            BUILTIN_THEMES.len(),
            "themes/*.toml count must match the BUILTIN_THEMES include_str! registry"
        );
    }

    /// Held by the tests that use the themes folder (the test process's own).
    static THEMES_FOLDER: parking_lot::Mutex<()> = parking_lot::Mutex::new(());

    #[test]
    fn test_all_builtin_themes_parse() {
        let registry = builtin_registry();
        assert_eq!(registry.len(), 23, "Expected 23 built-in themes");

        for builtin in BUILTIN_THEMES {
            let theme = ThemeFile::load(builtin.content).unwrap_or_else(|e| {
                panic!("Failed to parse built-in theme '{}': {}", builtin.stem, e);
            });
            assert!(
                !theme.name.is_empty(),
                "Theme '{}' has empty display name",
                builtin.stem
            );
            assert!(
                !theme.dark.background.hard.is_empty(),
                "Theme '{}' missing dark.background.hard",
                builtin.stem
            );
            assert!(
                !theme.light.background.hard.is_empty(),
                "Theme '{}' missing light.background.hard",
                builtin.stem
            );
        }
    }

    /// A launch puts every shipped theme in the folder, each under its own
    /// name, and the picker finds them all there with the user's own.
    #[test]
    fn test_seed_and_discover() {
        let _folder = THEMES_FOLDER.lock();
        seed_builtin_themes().expect("seed");
        let themes = discover_theme_files().expect("discover");
        assert_eq!(themes.iter().filter(|(t, _)| t.is_builtin).count(), 23);

        for builtin in BUILTIN_THEMES {
            let shipped = load_builtin_theme(builtin.stem).expect("parses");
            let (info, file) = themes
                .iter()
                .find(|(info, _)| info.stem == builtin.stem)
                .unwrap_or_else(|| panic!("{} is not in the picker", builtin.stem));
            assert_eq!(info.display_name, shipped.name);
            assert_eq!(file.dark.background.hard, shipped.dark.background.hard);
            assert_eq!(load_theme(builtin.stem).name, shipped.name);
        }
    }

    /// The next launch leaves a shipped theme the user edited as it is.
    #[test]
    fn seeding_keeps_an_edited_theme() {
        let _folder = THEMES_FOLDER.lock();
        seed_builtin_themes().expect("seed");
        let path = get_themes_dir().expect("themes dir").join("nord.toml");
        let shipped = fs::read_to_string(&path).expect("read");
        let edited = format!("# my nord\n{shipped}");
        fs::write(&path, &edited).expect("edit");

        seed_builtin_themes().expect("seed again");
        let after = fs::read_to_string(&path);
        fs::write(&path, &shipped).expect("put it back");
        assert_eq!(after.expect("read"), edited);
    }

    /// What `theme = "<name>"` in config.toml names, and the file it is in.
    /// A renamed one is gone for whoever uses it: they get the fallback.
    #[test]
    fn the_shipped_themes_names_are_pinned() {
        assert_eq!(
            builtin_theme_stems(),
            [
                "svalbard",
                "everforest",
                "adwaita",
                "bio_luminal_swamplab",
                "catppuccin_frappe",
                "catppuccin_macchiato",
                "catppuccin",
                "cryo",
                "dracula",
                "ember",
                "enthroned",
                "firmium",
                "ferra",
                "gruvbox",
                "iced",
                "kanagawa",
                "moonfly",
                "nightfly",
                "nord",
                "oxocarbon",
                "solarized",
                "tokyo_night_storm",
                "tokyo_night",
            ]
        );
    }

    #[test]
    fn test_round_trip_all_themes() {
        for builtin in BUILTIN_THEMES {
            let theme = ThemeFile::load(builtin.content).unwrap();
            let serialized = theme.save().unwrap();
            let reparsed = ThemeFile::load(&serialized).unwrap_or_else(|e| {
                panic!(
                    "Round-trip failed for '{}': {}\n\nSerialized:\n{}",
                    builtin.stem, e, serialized
                );
            });
            assert_eq!(
                theme.name, reparsed.name,
                "Name mismatch for {}",
                builtin.stem
            );
            assert_eq!(
                theme.dark.background.hard, reparsed.dark.background.hard,
                "dark.background.hard mismatch for {}",
                builtin.stem
            );
            assert_eq!(
                theme.dark.visualizer.bar_gradient_colors.len(),
                reparsed.dark.visualizer.bar_gradient_colors.len(),
                "dark.visualizer.bar_gradient_colors length mismatch for {}",
                builtin.stem
            );
        }
    }

    #[test]
    fn builtin_registry_holds_shipped_themes_only() {
        let registry = builtin_registry();
        assert!(registry.contains_key("gruvbox"));
        assert!(registry.contains_key("everforest"));
        assert!(!registry.contains_key("nonexistent"));
    }

    #[test]
    fn test_default_theme_name() {
        assert_eq!(DEFAULT_THEME, "svalbard");
    }

    #[test]
    fn test_read_theme_config_missing_key() {
        // Simulate a config.toml where the theme key doesn't exist at all
        let content = "[visualizer]\nbars = 10\n";
        let name = extract_theme_name_from_toml(content).expect("Should parse cleanly");
        assert_eq!(
            name, DEFAULT_THEME,
            "Missing key should fallback to default theme"
        );
    }

    #[test]
    fn test_read_theme_config_malformed() {
        // Simulate a totally malformed config.toml
        let content = "this is garbage [[[\0";
        let result = extract_theme_name_from_toml(content);
        assert!(
            result.is_err(),
            "Garbage should fail to parse, triggering the outer fallback"
        );
    }

    /// A theme file with a mistake in it (a hand edit) or none at all loads
    /// as Everforest, name included, and the picker leaves it out.
    #[test]
    fn test_corrupted_theme_fallback() {
        let _folder = THEMES_FOLDER.lock();
        let path = get_themes_dir().expect("themes dir").join("mine.toml");
        fs::write(
            &path,
            "name = \"MyTheme\"\n[dark\nbackground = { hard = \"#fff\" }",
        )
        .expect("write");
        let (broken, listed) = (load_theme("mine"), discover_theme_files());
        fs::remove_file(&path).expect("clean up");

        assert_eq!(broken.name, "Everforest");
        assert!(!broken.dark.background.hard.is_empty());
        assert!(
            listed
                .expect("discover")
                .iter()
                .all(|(t, _)| t.stem != "mine")
        );
        assert_eq!(load_theme("no_such_theme").name, "Everforest");
    }

    /// A read error (here: a stray non-UTF-8 byte) must not be treated as an
    /// empty file — picking a theme would otherwise rewrite config.toml with
    /// only `theme = ...`.
    #[test]
    fn write_theme_name_refuses_to_rewrite_an_unreadable_config() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("config.toml");
        let original: &[u8] = b"server_url = \"https://x\"\nusername = \"caf\xe9\"\n";
        fs::write(&path, original).unwrap();

        let result = write_theme_name_to_config_at(&path, "svalbard");

        assert!(
            result.is_err(),
            "a read error must surface, not be papered over"
        );
        assert_eq!(
            fs::read(&path).unwrap(),
            original,
            "config.toml must be left exactly as it was"
        );
    }

    #[test]
    fn write_theme_name_creates_a_missing_config_and_preserves_an_existing_one() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("config.toml");

        write_theme_name_to_config_at(&path, "svalbard").unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "theme = \"svalbard\"\n");

        fs::write(&path, "# notes\ntheme = \"svalbard\"\nusername = \"bob\"\n").unwrap();
        write_theme_name_to_config_at(&path, "cryo").unwrap();
        let on_disk = fs::read_to_string(&path).unwrap();
        assert!(on_disk.contains("# notes"));
        assert!(on_disk.contains("theme = \"cryo\""));
        assert!(on_disk.contains("username = \"bob\""));
    }
}
