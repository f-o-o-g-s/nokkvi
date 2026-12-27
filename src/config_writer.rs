//! Config writer — updates individual values in config.toml using toml_edit
//!
//! Uses `toml_edit` to preserve comments, formatting, and ordering when
//! modifying a single key. Edits route through the data crate's fail-loud
//! `edit_config_doc` / `edit_existing_config_doc`, which refuse to write when
//! the file can't be read or parsed, and write via `write_atomic` (atomic
//! temp + rename, recording the `(path, content-hash)` in the internal-write
//! registry so the config-watcher identity-matches and suppresses the
//! self-inflicted reload event).

use anyhow::{Context, Result};
use nokkvi_data::utils::paths::{edit_config_doc, edit_existing_config_doc};
use toml_edit::{DocumentMut, Item, Value};
use tracing::debug;

use crate::views::settings::items::SettingValue;

/// Typed config key — picks the correct writer at compile time.
///
/// Settings actions (`SettingsAction::WriteConfig`, `WriteColorEntry`) carry a
/// `ConfigKey` instead of a raw string so the dispatch handler matches on the
/// variant rather than sniffing prefixes (`key.starts_with("dark.")`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ConfigKey {
    /// Scalar value in config.toml (e.g. `general.scrobble_threshold`).
    AppScalar(String),
    /// Scalar value in the active theme file (e.g. `dark.background.hard`).
    Theme(String),
    /// Color array entry in the active theme file (e.g. `dark.background.gradient`).
    ThemeArrayEntry(String),
}

impl ConfigKey {
    /// Scalar value in the active theme file. Panics in debug builds if
    /// `key` does not start with `dark.` or `light.`.
    pub(crate) fn theme_scalar(key: String) -> Self {
        debug_assert_theme_path(&key);
        Self::Theme(key)
    }

    /// Color array entry in the active theme file. Panics in debug builds
    /// if `key` does not start with `dark.` or `light.`.
    pub(crate) fn theme_array(key: String) -> Self {
        debug_assert_theme_path(&key);
        Self::ThemeArrayEntry(key)
    }

    /// Scalar value in config.toml.
    pub(crate) fn app_scalar(key: String) -> Self {
        Self::AppScalar(key)
    }

    /// True when the key targets the active theme file (either scalar or array).
    /// Used by the dispatch handler to know when `reload_theme()` is required.
    pub(crate) fn is_theme(&self) -> bool {
        matches!(self, Self::Theme(_) | Self::ThemeArrayEntry(_))
    }

    /// Borrow the underlying TOML key path, regardless of variant.
    pub(crate) fn as_str(&self) -> &str {
        match self {
            Self::AppScalar(k) | Self::Theme(k) | Self::ThemeArrayEntry(k) => k,
        }
    }

    /// Write a scalar value through the writer that matches this key's variant.
    /// Returns an error when invoked on an array-entry variant — those callers
    /// must use `write_color` instead.
    pub(crate) fn write(&self, value: &SettingValue, comment: Option<&str>) -> Result<()> {
        match self {
            Self::AppScalar(k) => update_config_value(k, value, comment),
            Self::Theme(k) => update_theme_value(k, value),
            Self::ThemeArrayEntry(_) => {
                anyhow::bail!("ConfigKey::write requires a scalar variant; got {self:?}")
            }
        }
    }

    /// Write a color array entry through the writer that matches this key's
    /// variant. Returns an error when invoked on a scalar variant.
    pub(crate) fn write_color(&self, index: usize, hex_color: &str) -> Result<()> {
        match self {
            Self::ThemeArrayEntry(k) => update_theme_color_array_entry(k, index, hex_color),
            Self::AppScalar(_) | Self::Theme(_) => anyhow::bail!(
                "ConfigKey::write_color requires an array-entry variant; got {self:?}"
            ),
        }
    }
}

fn debug_assert_theme_path(key: &str) {
    debug_assert!(
        key.starts_with("dark.") || key.starts_with("light."),
        "theme key {key:?} missing dark./light. prefix — misroute risk"
    );
}

// The fail-loud read-edit-write skeleton (and why its two missing-file
// policies stay separate) lives in `nokkvi_data::utils::paths`:
// `edit_config_doc` for config.toml, `edit_existing_config_doc` for the
// active theme file.

/// Update a single value in config.toml, preserving all other content.
///
/// # Arguments
/// * `toml_key` — Dotted key path, e.g. "visualizer.bars.border_width"
/// * `value` — The new value to write
/// * `comment` — Optional description comment added above newly created keys
///
/// If the key doesn't exist yet, it will be created (including parent tables).
pub(crate) fn update_config_value(
    toml_key: &str,
    value: &SettingValue,
    comment: Option<&str>,
) -> Result<()> {
    #[cfg(test)]
    crate::test_helpers::ConfigFile::assert_held();
    let config_path =
        nokkvi_data::utils::paths::get_config_path().context("Failed to get config path")?;
    edit_config_doc(&config_path, |doc| {
        set_dotted_value(doc, toml_key, value, comment)?;
        debug!(" [CONFIG WRITER] Updated {toml_key} in config.toml");
        Ok(())
    })
}

/// Update a single value in the active theme file, preserving all other content.
///
/// Reads `theme = "name"` from config.toml, resolves the path
/// `~/.config/nokkvi/themes/{name}.toml`, and edits in-place.
pub(crate) fn update_theme_value(toml_key: &str, value: &SettingValue) -> Result<()> {
    let theme_path = get_active_theme_path()?;
    edit_existing_config_doc(&theme_path, |doc| {
        set_dotted_value(doc, toml_key, value, None)?;
        debug!(" [CONFIG WRITER] Updated {toml_key} in theme file");
        Ok(())
    })
}

/// Update a color in a color array at a specific index inside the active theme file.
pub(crate) fn update_theme_color_array_entry(
    toml_key: &str,
    index: usize,
    hex_color: &str,
) -> Result<()> {
    let theme_path = get_active_theme_path()?;
    edit_existing_config_doc(&theme_path, |doc| {
        let parts: Vec<&str> = toml_key.split('.').collect();
        let item = navigate_to_item_mut(doc, &parts)?;

        let Some(arr) = item.as_array_mut() else {
            anyhow::bail!("{toml_key} is not an array");
        };
        if index >= arr.len() {
            anyhow::bail!(
                "Index {index} out of bounds for array {toml_key} (len={})",
                arr.len()
            );
        }
        arr.replace(index, hex_color);
        debug!(" [CONFIG WRITER] Updated {toml_key}[{index}] = {hex_color} in theme file");
        Ok(())
    })
}

/// Resolve the filesystem path to the active theme file.
fn get_active_theme_path() -> Result<std::path::PathBuf> {
    // Both callers are about to write that file, which the tests share too.
    #[cfg(test)]
    crate::test_helpers::ConfigFile::assert_held();
    let name = nokkvi_data::services::theme_loader::read_theme_name_from_config();
    let themes_dir =
        nokkvi_data::utils::paths::get_themes_dir().context("Failed to get themes dir")?;
    Ok(themes_dir.join(format!("{name}.toml")))
}

/// Navigate a dotted key path and set the final value.
/// When `comment` is `Some` and the key doesn't already exist, adds a
/// `# description` comment above the new key.
fn set_dotted_value(
    doc: &mut DocumentMut,
    key: &str,
    value: &SettingValue,
    comment: Option<&str>,
) -> Result<()> {
    let parts: Vec<&str> = key.split('.').collect();
    if parts.is_empty() {
        anyhow::bail!("Empty key path");
    }

    let (table_parts, field_name) = parts.split_at(parts.len() - 1);
    let field_name = field_name[0];

    // Navigate/create intermediate tables
    let mut current: &mut toml_edit::Table = doc.as_table_mut();
    for &part in table_parts {
        // If the key doesn't exist at all, create an implicit table
        if !current.contains_key(part) {
            current.insert(part, Item::Table(toml_edit::Table::new()));
        }
        current = current[part]
            .as_table_mut()
            .with_context(|| format!("{part} is not a table in config.toml"))?;
    }

    // Set the value
    let toml_value = setting_value_to_toml(value);
    current.insert(field_name, toml_value);

    // Add a description comment above the key when one is provided.
    // Uses the key's leaf_decor prefix — this is the whitespace/comment area
    // above the key line, NOT the value's decor (which sits after `=`).
    // Multi-line descriptions are split on '\n' with each line prefixed by '# '.
    if let Some(desc) = comment
        && let Some(mut key) = current.key_mut(field_name)
    {
        let prefix: String = desc.lines().map(|line| format!("# {line}\n")).collect();
        key.leaf_decor_mut().set_prefix(prefix);
    }

    Ok(())
}

/// Navigate to an item at a dotted path, returning a mutable reference.
fn navigate_to_item_mut<'a>(doc: &'a mut DocumentMut, parts: &[&str]) -> Result<&'a mut Item> {
    if parts.is_empty() {
        anyhow::bail!("Empty key path");
    }

    let (table_parts, field_parts) = parts.split_at(parts.len() - 1);
    let field_name = field_parts[0];

    let mut current: &mut toml_edit::Table = doc.as_table_mut();
    for &part in table_parts {
        current = current[part]
            .as_table_mut()
            .with_context(|| format!("{part} is not a table in config.toml"))?;
    }

    current
        .get_mut(field_name)
        .with_context(|| format!("{field_name} not found in config.toml"))
}

/// Convert a SettingValue to a toml_edit::Item for insertion.
fn setting_value_to_toml(value: &SettingValue) -> Item {
    match value {
        SettingValue::Float { val, .. } => {
            // Round to 6 decimal places to eliminate f32→f64 precision noise
            // (e.g. 0.046_f32 as f64 = 0.04600000075995922 → 0.046)
            let rounded = format!("{val:.6}").parse::<f64>().unwrap_or(*val);
            Item::Value(Value::Float(toml_edit::Formatted::new(rounded)))
        }
        SettingValue::Int { val, .. } => {
            Item::Value(Value::Integer(toml_edit::Formatted::new(*val)))
        }
        SettingValue::Bool(v) => Item::Value(Value::Boolean(toml_edit::Formatted::new(*v))),
        SettingValue::Enum { val, .. } => {
            Item::Value(Value::String(toml_edit::Formatted::new(val.clone())))
        }
        SettingValue::HexColor(hex) => {
            Item::Value(Value::String(toml_edit::Formatted::new(hex.clone())))
        }
        SettingValue::ColorArray(colors) => {
            let mut arr = toml_edit::Array::new();
            for color in colors {
                arr.push(color.as_str());
            }
            Item::Value(Value::Array(arr))
        }
        SettingValue::Text(t) => Item::Value(Value::String(toml_edit::Formatted::new(t.clone()))),
        // Hotkeys and ToggleSet are stored in redb, not TOML — these branches should never be reached
        SettingValue::Hotkey(_) | SettingValue::ToggleSet(_) => Item::None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::views::settings::items::SettingValue;

    /// Round-trip helper: set a value via `set_dotted_value` and return the
    /// serialized TOML string.
    fn write_value(key: &str, value: &SettingValue, comment: Option<&str>) -> String {
        let mut doc: DocumentMut = "".parse().unwrap();
        set_dotted_value(&mut doc, key, value, comment).unwrap();
        doc.to_string()
    }

    /// Write a value and re-parse the output, returning the document for typed access.
    fn write_and_reparse(key: &str, value: &SettingValue) -> DocumentMut {
        let toml = write_value(key, value, None);
        toml.parse().unwrap()
    }

    // ══════════════════════════════════════════════════════════════════
    //  ConfigKey routing
    // ══════════════════════════════════════════════════════════════════

    /// A theme's colours go into the active theme's file and a setting into
    /// config.toml, each leaving the other file as it was. A colour written
    /// to config.toml is lost at the next theme load and leaves a junk key.
    #[test]
    fn a_colour_goes_to_the_theme_file_and_a_setting_to_config_toml() {
        use nokkvi_data::{
            services::theme_loader::{seed_builtin_themes, write_theme_name_to_config},
            utils::paths::{get_config_path, get_themes_dir},
        };

        crate::test_helpers::ConfigFile::hold();
        let _guard = crate::theme::THEME_MODE_LOCK.lock();
        seed_builtin_themes().unwrap();
        let config = get_config_path().unwrap();
        let config_before = std::fs::read_to_string(&config).ok();
        let theme = get_themes_dir().unwrap().join("config-writer-test.toml");
        std::fs::copy(theme.with_file_name("everforest.toml"), &theme).unwrap();
        write_theme_name_to_config("config-writer-test").unwrap();
        let both = || [&config, &theme].map(|file| std::fs::read_to_string(file).unwrap());

        let [config_was, _] = both();
        ConfigKey::theme_scalar("dark.background.hard".into())
            .write(&SettingValue::HexColor("#010203".into()), None)
            .unwrap();
        ConfigKey::theme_array("dark.visualizer.bar_gradient_colors".into())
            .write_color(1, "#040506")
            .unwrap();
        let [config_is, theme_was] = both();
        assert_eq!(config_is, config_was, "a colour leaves config.toml alone");
        let saved: DocumentMut = theme_was.parse().unwrap();
        assert_eq!(
            saved["dark"]["background"]["hard"].as_str(),
            Some("#010203")
        );
        assert_eq!(
            saved["dark"]["visualizer"]["bar_gradient_colors"][1].as_str(),
            Some("#040506")
        );

        ConfigKey::app_scalar("visualizer.bars.max_bars".into())
            .write(
                &SettingValue::Int {
                    val: 77,
                    min: 1,
                    max: 512,
                    step: 1,
                    unit: "",
                },
                None,
            )
            .unwrap();
        let [config_is, theme_is] = both();
        assert_eq!(theme_is, theme_was, "a setting leaves the theme alone");
        let saved: DocumentMut = config_is.parse().unwrap();
        assert_eq!(
            saved["visualizer"]["bars"]["max_bars"].as_integer(),
            Some(77)
        );

        match config_before {
            Some(text) => std::fs::write(&config, text).unwrap(),
            None => std::fs::remove_file(&config).unwrap(),
        }
        std::fs::remove_file(&theme).unwrap();
    }

    /// Every test shares one config.toml. A test that saves to it without
    /// holding it (`ConfigFile::hold`) would do so in the middle of another
    /// one's save, and fail that one, once in a while: it fails itself.
    #[test]
    fn a_test_that_does_not_hold_config_toml_cannot_write_it() {
        let elsewhere = std::thread::spawn(|| {
            ConfigKey::app_scalar("unheld.write".to_string()).write(&SettingValue::Bool(true), None)
        });
        assert!(elsewhere.join().is_err(), "the write went through");
    }

    /// What a test saves goes with it: a setting left in config.toml failed
    /// whichever tests came after.
    #[test]
    fn a_test_leaves_config_toml_as_it_found_it() {
        let another_test = std::thread::spawn(|| {
            crate::test_helpers::ConfigFile::hold();
            ConfigKey::app_scalar("left.behind".to_string())
                .write(&SettingValue::Bool(true), None)
                .expect("saved");
            let path = nokkvi_data::utils::paths::get_config_path().expect("a path");
            std::fs::read_to_string(path).expect("the file")
        });
        assert!(
            another_test
                .join()
                .expect("saves")
                .contains("behind = true")
        );

        crate::test_helpers::ConfigFile::hold();
        let path = nokkvi_data::utils::paths::get_config_path().expect("a path");
        let now = std::fs::read_to_string(path).unwrap_or_default();
        assert!(!now.contains("behind"), "{now}");
    }

    /// Caller discipline guard — every config-write must funnel through the
    /// typed `ConfigKey` API (`ConfigKey::app_scalar(...).write(...)`,
    /// `ConfigKey::theme_scalar(...).write(...)`, or
    /// `ConfigKey::theme_array(...).write_color(...)`). The raw free
    /// functions `update_config_value`, `update_theme_value`, and
    /// `update_theme_color_array_entry` are private writer impls and must
    /// only be invoked from within `config_writer.rs`. A clippy
    /// `disallowed-methods` lint in `clippy.toml` provides belt-and-suspenders
    /// for `pub(crate)` lookups, but this filesystem-walking test is the
    /// load-bearing enforcement.
    #[test]
    fn raw_config_write_fns_have_no_callers_outside_module() {
        use std::{fs, path::Path};

        let mut offenders: Vec<String> = Vec::new();

        fn walk(dir: &Path, offenders: &mut Vec<String>) {
            let Ok(entries) = fs::read_dir(dir) else {
                return;
            };
            for entry in entries.flatten() {
                let p = entry.path();
                if p.is_dir() {
                    walk(&p, offenders);
                    continue;
                }
                if p.extension().and_then(|s| s.to_str()) != Some("rs") {
                    continue;
                }
                if p.file_name().and_then(|s| s.to_str()) == Some("config_writer.rs") {
                    continue;
                }
                let body = fs::read_to_string(&p).unwrap_or_default();
                for (lineno, raw_line) in body.lines().enumerate() {
                    // Strip line comments so prose like
                    // `// routed via update_theme_value()` doesn't trip the
                    // detector. Block comments (`/* ... */`) are not used
                    // for these references in this codebase, so the simple
                    // `//` split is sufficient.
                    let line = raw_line.split("//").next().unwrap_or("");
                    for needle in [
                        "update_config_value(",
                        "update_theme_value(",
                        "update_theme_color_array_entry(",
                    ] {
                        if line.contains(needle) {
                            offenders.push(format!("{}:{}: {needle}", p.display(), lineno + 1));
                        }
                    }
                }
            }
        }

        let src_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        walk(&src_root, &mut offenders);

        assert!(
            offenders.is_empty(),
            "raw free-fn callers found (use ConfigKey API instead):\n{}",
            offenders.join("\n")
        );
    }

    #[test]
    fn config_key_named_constructors_produce_correct_variants() {
        assert!(matches!(
            ConfigKey::theme_scalar("dark.background.hard".to_string()),
            ConfigKey::Theme(k) if k == "dark.background.hard"
        ));
        assert!(matches!(
            ConfigKey::theme_scalar("light.foreground.bright".to_string()),
            ConfigKey::Theme(k) if k == "light.foreground.bright"
        ));
        assert!(matches!(
            ConfigKey::app_scalar("visualizer.bars.gap".to_string()),
            ConfigKey::AppScalar(k) if k == "visualizer.bars.gap"
        ));
        assert!(matches!(
            ConfigKey::app_scalar("general.scrobble_threshold".to_string()),
            ConfigKey::AppScalar(k) if k == "general.scrobble_threshold"
        ));
    }

    #[test]
    fn config_key_array_constructors_produce_correct_variants() {
        assert!(matches!(
            ConfigKey::theme_array("dark.background.gradient".to_string()),
            ConfigKey::ThemeArrayEntry(k) if k == "dark.background.gradient"
        ));
        assert!(matches!(
            ConfigKey::theme_array("light.visualizer.bar_gradient_colors".to_string()),
            ConfigKey::ThemeArrayEntry(k) if k == "light.visualizer.bar_gradient_colors"
        ));
    }

    #[test]
    fn config_key_is_theme_predicate() {
        assert!(ConfigKey::Theme("dark.x".into()).is_theme());
        assert!(ConfigKey::ThemeArrayEntry("light.x".into()).is_theme());
        assert!(!ConfigKey::AppScalar("general.x".into()).is_theme());
    }

    #[test]
    fn config_key_write_rejects_array_variant() {
        let key = ConfigKey::ThemeArrayEntry("dark.visualizer.x".into());
        let err = key.write(&SettingValue::Bool(true), None).unwrap_err();
        assert!(
            err.to_string().contains("requires a scalar variant"),
            "got: {err}"
        );
    }

    #[test]
    fn config_key_write_color_rejects_scalar_variant() {
        let key = ConfigKey::AppScalar("visualizer.x".into());
        let err = key.write_color(0, "#ff0000").unwrap_err();
        assert!(
            err.to_string().contains("requires an array-entry variant"),
            "got: {err}"
        );
    }

    // ══════════════════════════════════════════════════════════════════
    //  Value Round-Trip Tests
    // ══════════════════════════════════════════════════════════════════

    #[test]
    fn float_roundtrip_eliminates_precision_noise() {
        // f32→f64 conversion of 0.046 produces 0.04600000075995922
        // The writer must round to 6 decimal places.
        let val = SettingValue::Float {
            val: 0.046_f32 as f64,
            min: 0.0,
            max: 1.0,
            step: 0.001,
            unit: "",
        };
        let doc = write_and_reparse("test.float_val", &val);
        let written = doc["test"]["float_val"].as_float().unwrap();
        assert!(
            (written - 0.046).abs() < 1e-9,
            "f32 precision noise must be eliminated, got {written}"
        );
    }

    #[test]
    fn int_roundtrip() {
        let val = SettingValue::Int {
            val: 42,
            min: 0,
            max: 100,
            step: 1,
            unit: "px",
        };
        let doc = write_and_reparse("test.int_val", &val);
        assert_eq!(doc["test"]["int_val"].as_integer().unwrap(), 42);
    }

    #[test]
    fn bool_roundtrip() {
        let val = SettingValue::Bool(true);
        let doc = write_and_reparse("test.enabled", &val);
        assert!(doc["test"]["enabled"].as_bool().unwrap());
    }

    #[test]
    fn enum_roundtrip() {
        let val = SettingValue::Enum {
            val: "horizontal".to_string(),
            options: vec!["horizontal", "vertical"],
        };
        let doc = write_and_reparse("test.direction", &val);
        assert_eq!(doc["test"]["direction"].as_str().unwrap(), "horizontal");
    }

    #[test]
    fn hex_color_roundtrip() {
        let val = SettingValue::HexColor("#458588".to_string());
        let doc = write_and_reparse("palette.accent", &val);
        assert_eq!(doc["palette"]["accent"].as_str().unwrap(), "#458588");
    }

    #[test]
    fn color_array_roundtrip() {
        let val = SettingValue::ColorArray(vec![
            "#ff0000".to_string(),
            "#00ff00".to_string(),
            "#0000ff".to_string(),
        ]);
        let doc = write_and_reparse("viz.gradient", &val);
        let arr = doc["viz"]["gradient"].as_array().unwrap();
        assert_eq!(arr.len(), 3);
        assert_eq!(arr.get(0).unwrap().as_str().unwrap(), "#ff0000");
        assert_eq!(arr.get(2).unwrap().as_str().unwrap(), "#0000ff");
    }

    // ══════════════════════════════════════════════════════════════════
    //  Dotted Key Navigation
    // ══════════════════════════════════════════════════════════════════

    #[test]
    fn set_dotted_value_creates_intermediate_tables() {
        let val = SettingValue::Int {
            val: 5,
            min: 0,
            max: 10,
            step: 1,
            unit: "",
        };
        let doc = write_and_reparse("visualizer.bars.gap", &val);
        assert!(doc["visualizer"].is_table());
        assert!(doc["visualizer"]["bars"].is_table());
        assert_eq!(doc["visualizer"]["bars"]["gap"].as_integer().unwrap(), 5);
    }

    #[test]
    fn set_dotted_value_preserves_existing_keys() {
        let mut doc: DocumentMut = "[test]\nexisting = true\n".parse().unwrap();
        let val = SettingValue::Int {
            val: 99,
            min: 0,
            max: 100,
            step: 1,
            unit: "",
        };
        set_dotted_value(&mut doc, "test.new_key", &val, None).unwrap();

        assert!(
            doc["test"]["existing"].as_bool().unwrap(),
            "existing key must be preserved"
        );
        assert_eq!(
            doc["test"]["new_key"].as_integer().unwrap(),
            99,
            "new key must be added"
        );
    }

    /// M3 invariant: the surgical per-key `[visualizer]` write must preserve
    /// the color sub-tables (`[visualizer.bars.dark]` etc.) that
    /// `VisualizerConfig` does not model — a whole-section replace would
    /// delete them.
    #[test]
    fn color_subtables_survive_visualizer_write() {
        let mut doc: DocumentMut = "[visualizer]\nwaves = true\nmonstercat = 1.0\n\n[visualizer.bars.dark]\nborder_color = \"#1d2021\"\nbar_gradient_colors = [\"#458588\", \"#83a598\"]\n\n[visualizer.lines.light]\nborder_color = \"#fbf1c7\"\n"
            .parse()
            .unwrap();

        set_dotted_value(
            &mut doc,
            "visualizer.waves",
            &SettingValue::Bool(false),
            None,
        )
        .unwrap();
        set_dotted_value(
            &mut doc,
            "visualizer.monstercat",
            &SettingValue::Float {
                val: 0.0,
                min: 0.0,
                max: 10.0,
                step: 0.1,
                unit: "",
            },
            None,
        )
        .unwrap();

        assert!(!doc["visualizer"]["waves"].as_bool().unwrap());
        assert_eq!(
            doc["visualizer"]["bars"]["dark"]["border_color"]
                .as_str()
                .unwrap(),
            "#1d2021",
            "dark color sub-table must survive the surgical write"
        );
        assert_eq!(
            doc["visualizer"]["bars"]["dark"]["bar_gradient_colors"]
                .as_array()
                .unwrap()
                .len(),
            2
        );
        assert_eq!(
            doc["visualizer"]["lines"]["light"]["border_color"]
                .as_str()
                .unwrap(),
            "#fbf1c7",
            "light color sub-table must survive the surgical write"
        );
    }

    #[test]
    fn set_dotted_value_adds_comment_on_new_key() {
        let mut doc: DocumentMut = "".parse().unwrap();
        let val = SettingValue::Bool(true);
        set_dotted_value(
            &mut doc,
            "general.verbose",
            &val,
            Some("Enable verbose output"),
        )
        .unwrap();

        let output = doc.to_string();
        assert!(
            output.contains("# Enable verbose output"),
            "comment must appear in output: {output}"
        );
    }
}
