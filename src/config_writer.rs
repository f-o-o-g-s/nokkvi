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

/// Reset all `[visualizer]` settings to defaults while preserving user color
/// palettes (`bars.dark`, `bars.light`, `lines.dark`, `lines.light`).
pub(crate) fn reset_visualizer_defaults_preserving_colors() -> Result<()> {
    let config_path =
        nokkvi_data::utils::paths::get_config_path().context("Failed to get config path")?;
    edit_config_doc(&config_path, reset_visualizer_doc)
}

/// The document half of [`reset_visualizer_defaults_preserving_colors`]: every
/// setting the section names goes back to its default where it stands, so the
/// comments, the order and whatever nokkvi doesn't know (the color palettes)
/// stay. A setting it doesn't name is at its default already.
fn reset_visualizer_doc(doc: &mut DocumentMut) -> Result<()> {
    let defaults: DocumentMut =
        toml::to_string_pretty(&crate::visualizer_config::VisualizerConfig::default())
            .context("Failed to serialize default VisualizerConfig")?
            .parse()
            .context("Failed to parse default visualizer TOML")?;

    if let Some(section) = doc.get_mut("visualizer") {
        if let Some(table) = section.as_table_like_mut() {
            reset_to_defaults(table, defaults.as_table());
        } else {
            // Not a section at all: without it every setting is its default.
            doc.remove("visualizer");
        }
    }
    Ok(())
}

/// Put every key of `table` that `defaults` knows back to the value there,
/// through the sub-tables. A key that holds a table where a value belongs, or
/// the other way round, goes: an absent key reads as its default.
fn reset_to_defaults(table: &mut dyn toml_edit::TableLike, defaults: &toml_edit::Table) {
    for (key, default) in defaults {
        let Some(item) = table.get_mut(key) else {
            continue;
        };
        match (default, item.is_table_like()) {
            (Item::Table(default), true) => {
                if let Some(inner) = item.as_table_like_mut() {
                    reset_to_defaults(inner, default);
                }
            }
            (Item::Value(default), false) => {
                let mut value = default.clone();
                if let Some(old) = item.as_value() {
                    // The space and the comment around the old value.
                    *value.decor_mut() = old.decor().clone();
                }
                *item = Item::Value(value);
            }
            (Item::Table(_), false)
            | (Item::Value(_), true)
            // The serialized defaults hold neither of these.
            | (Item::ArrayOfTables(_) | Item::None, _) => {
                table.remove(key);
            }
        }
    }
}

/// Write full `[visualizer]` section to config.toml,
/// replacing it with a complete serialization of all behavior fields (excluding colors,
/// which now live in theme files).
///
/// Used when verbose_config mode is enabled so the user sees every configurable
/// value in config.toml as a human-readable template.
pub(crate) fn write_full_visualizer(
    visualizer_config: &crate::visualizer_config::VisualizerConfig,
) -> Result<()> {
    let config_path =
        nokkvi_data::utils::paths::get_config_path().context("Failed to get config path")?;
    edit_config_doc(&config_path, |doc| {
        // Serialize full visualizer config with current values
        let viz_toml = toml::to_string_pretty(visualizer_config)
            .context("Failed to serialize VisualizerConfig")?;
        let viz_doc: DocumentMut = viz_toml
            .parse::<DocumentMut>()
            .context("Failed to re-parse [visualizer] as toml_edit")?;

        doc.insert("visualizer", Item::Table(viz_doc.as_table().clone()));

        debug!(" [CONFIG WRITER] Wrote full [visualizer] (verbose mode)");
        Ok(())
    })
}

/// Strip `[visualizer]` section back to sparse mode by removing
/// keys whose values match the default configuration.
///
/// Used when verbose_config mode is disabled to clean up the config file. When
/// `clear_comments` is true (the `Clean` mode), the auto-added `# description`
/// comments above the surviving `[visualizer]` keys are also stripped, leaving
/// a bare key/value file the user can annotate themselves.
pub(crate) fn strip_to_sparse(clear_comments: bool) -> Result<()> {
    let config_path =
        nokkvi_data::utils::paths::get_config_path().context("Failed to get config path")?;

    // A missing config.toml is a no-op — routing through `edit_config_doc`
    // would create an empty config.toml on a fresh install.
    if !config_path.exists() {
        return Ok(());
    }

    edit_existing_config_doc(&config_path, |doc| strip_to_sparse_doc(doc, clear_comments))
}

/// Thin parse wrapper over [`strip_to_sparse_doc`], kept for content-level
/// testing (e.g. corrupted-config input) — production routes through
/// `edit_existing_config_doc` above.
#[cfg(test)]
fn strip_to_sparse_content(content: &str, clear_comments: bool) -> Result<String> {
    let mut doc: DocumentMut = content
        .parse::<DocumentMut>()
        .context("Failed to parse config.toml as TOML")?;
    strip_to_sparse_doc(&mut doc, clear_comments)?;
    Ok(doc.to_string())
}

fn strip_to_sparse_doc(doc: &mut DocumentMut, clear_comments: bool) -> Result<()> {
    // Build default reference for visualizer (no theme — theme is separate files)
    let default_viz = crate::visualizer_config::VisualizerConfig::default();

    let viz_default_toml =
        toml::to_string_pretty(&default_viz).context("Failed to serialize default visualizer")?;

    let viz_default_doc: DocumentMut = viz_default_toml
        .parse::<DocumentMut>()
        .context("Failed to parse default visualizer")?;

    // Strip matching keys from [visualizer]
    strip_matching_keys(doc, "visualizer", viz_default_doc.as_table());

    // Remove the legacy global `visualizer.trails` / `visualizer.echo`
    // scalars. They moved into the per-mode sub-tables
    // (`[visualizer.bars]`/`[lines]`/`[scope]`), so any top-level copy left in a
    // user's config is an inert orphan — drop it so sparse configs stay clean.
    // (The per-mode keys live inside the sub-tables, so this only touches the
    // old top-level scalars.)
    if let Some(viz) = doc
        .get_mut("visualizer")
        .and_then(|v| v.as_table_like_mut())
    {
        for legacy in ["trails", "echo"] {
            if viz.remove(legacy).is_some() {
                debug!(" [CONFIG WRITER] Removed legacy global visualizer.{legacy} (now per-mode)");
            }
        }
    }

    // Remove any leftover [theme] TABLE section from pre-refactor configs.
    // The new architecture uses `theme = "name"` (a string key), NOT a [theme] table.
    // Guard: only remove if it's actually a table, not the string key we need.
    if doc
        .get("theme")
        .is_some_and(|v| v.is_table() || v.is_table_like())
    {
        doc.remove("theme");
        debug!(" [CONFIG WRITER] Removed leftover [theme] table section from config.toml");
    }

    if clear_comments {
        strip_visualizer_comments(doc)?;
    }

    debug!(" [CONFIG WRITER] Stripped [visualizer] to sparse (verbose off)");
    Ok(())
}

/// Remove the auto-added `# description` comments from inside the
/// `[visualizer]` section while preserving the key/value pairs that survived
/// the default-strip (non-default scalars, per-mode sub-tables, and any
/// user-added keys). Used by the `Clean` verbose-config mode.
///
/// Comments are stripped by round-tripping ONLY the `[visualizer]` item through
/// the plain `toml::Value` model — which carries no decor — and re-inserting
/// the cleanly re-serialized result. Scoping the round-trip to `[visualizer]`
/// (rather than the whole document) preserves any comments the user keeps in
/// other sections or at the top of the file. The original `[visualizer]` header
/// decor (a user comment written directly above the header, plus the blank-line
/// separator from the previous section) is captured and re-applied, since the
/// freshly-serialized replacement carries no leading decor of its own.
fn strip_visualizer_comments(doc: &mut DocumentMut) -> Result<()> {
    let Some(viz) = doc.get("visualizer").cloned() else {
        return Ok(());
    };

    // The whitespace/comment block ABOVE the `[visualizer]` header lives in the
    // header's leading decor prefix — NOT inside the section body — so the
    // value round-trip below would otherwise discard it. Capture it first.
    let header_prefix = viz.as_table().and_then(|t| t.decor().prefix()).cloned();

    // Isolate [visualizer] in its own document, render to text (comments
    // included), then parse as a decor-free `toml::Value` and re-serialize —
    // dropping every in-section comment while keeping the values and nested
    // tables.
    let mut isolated = DocumentMut::new();
    isolated.insert("visualizer", viz);
    let value: toml::Value = toml::from_str(&isolated.to_string())
        .context("re-parse [visualizer] for comment stripping")?;
    let clean_text =
        toml::to_string_pretty(&value).context("serialize comment-free [visualizer]")?;
    let clean_doc: DocumentMut = clean_text
        .parse()
        .context("parse comment-free [visualizer]")?;

    if let Some(clean_viz) = clean_doc.get("visualizer") {
        let mut new_item = clean_viz.clone();
        // Re-attach the original header decor so a user comment above
        // `[visualizer]` (and the section separator) survives.
        if let (Some(prefix), Some(tbl)) = (header_prefix, new_item.as_table_mut()) {
            tbl.decor_mut().set_prefix(prefix);
        }
        doc.insert("visualizer", new_item);
        debug!(" [CONFIG WRITER] Cleared [visualizer] comments (clean mode)");
    }
    Ok(())
}

/// Recursively remove keys from a section in `doc` that match the `defaults` table.
///
/// For nested tables (e.g. `theme.dark.background`), recurses and removes the
/// parent table if it becomes empty after stripping.
fn strip_matching_keys(doc: &mut DocumentMut, section_name: &str, defaults: &toml_edit::Table) {
    let Some(section) = doc.get_mut(section_name) else {
        return;
    };
    let Some(section_tbl) = section.as_table_like_mut() else {
        return;
    };

    // Collect keys to process (avoid borrow conflicts)
    let keys: Vec<String> = section_tbl.iter().map(|(k, _)| k.to_string()).collect();

    for key in &keys {
        let Some(default_val) = defaults.get(key) else {
            continue; // User-added key, keep it
        };

        let Some(current_val) = section_tbl.get(key) else {
            continue;
        };

        // Both are tables → recurse
        if let (Some(sub_defaults), Some(tbl)) = (default_val.as_table(), current_val.as_table()) {
            // Build a sub-document for recursive stripping
            let sub_doc_str = format!("[{key}]\n{}", toml_edit::DocumentMut::from(tbl.clone()));
            let mut sub_doc: DocumentMut = match sub_doc_str.parse::<DocumentMut>() {
                Ok(d) => d,
                Err(_) => continue,
            };

            strip_matching_keys(&mut sub_doc, key, sub_defaults);

            // If the sub-table is now empty, remove the entire key
            if let Some(sub_section) = sub_doc.get(key)
                && let Some(sub_tbl) = sub_section.as_table()
                && sub_tbl.is_empty()
            {
                section_tbl.remove(key);
            } else if let Some(sub_section) = sub_doc.get(key) {
                section_tbl.insert(key, sub_section.clone());
            }
        } else {
            // Scalar comparison — compare TOML string representation
            let cur_str = current_val.to_string();
            let def_str = default_val.to_string();
            if cur_str == def_str {
                section_tbl.remove(key);
            }
        }
    }

    // Remove the entire section if it's now empty
    if section_tbl.is_empty() {
        doc.remove(section_name);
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

    /// Parse a TOML string and build the defaults table from it.
    /// This ensures the formatting matches what `strip_matching_keys` compares.
    fn defaults_from_toml(section: &str, toml_str: &str) -> toml_edit::Table {
        let doc: DocumentMut = toml_str.parse().unwrap();
        doc[section].as_table().unwrap().clone()
    }

    // ══════════════════════════════════════════════════════════════════
    //  ConfigKey routing
    // ══════════════════════════════════════════════════════════════════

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

    // ══════════════════════════════════════════════════════════════════
    //  Strip Matching Keys (Sparse Mode)
    // ══════════════════════════════════════════════════════════════════

    #[test]
    fn strip_matching_keys_removes_defaults() {
        // Both doc and defaults must be parsed from TOML so formatting matches
        let mut doc: DocumentMut = "[viz]\ngap = 5\nbars = 30\n".parse().unwrap();
        let defaults = defaults_from_toml("viz", "[viz]\ngap = 5\nbars = 30\n");

        strip_matching_keys(&mut doc, "viz", &defaults);
        assert!(doc.get("viz").is_none(), "empty section must be removed");
    }

    #[test]
    fn strip_matching_keys_preserves_custom_values() {
        let mut doc: DocumentMut = "[viz]\ngap = 5\nbars = 50\n".parse().unwrap();
        let defaults = defaults_from_toml("viz", "[viz]\ngap = 5\nbars = 30\n");

        strip_matching_keys(&mut doc, "viz", &defaults);
        // gap matches default → removed; bars differs → kept
        assert!(doc["viz"].as_table().is_some());
        assert!(
            doc["viz"].get("gap").is_none(),
            "matching key must be stripped"
        );
        assert_eq!(
            doc["viz"]["bars"].as_integer().unwrap(),
            50,
            "non-matching key must be preserved"
        );
    }

    #[test]
    fn strip_matching_keys_recurses_into_subtables() {
        // Production config uses flat `[section]\nkey = value` format from
        // toml::to_string_pretty — not dotted headers like `[viz.sub]`.
        // The recursive path handles this by re-serializing the sub-table.
        let mut doc: DocumentMut = "[viz]\nval = 10\nname = \"test\"\n".parse().unwrap();
        let defaults = defaults_from_toml("viz", "[viz]\nval = 10\nname = \"test\"\n");

        strip_matching_keys(&mut doc, "viz", &defaults);
        assert!(
            doc.get("viz").is_none(),
            "section with all matching keys must be removed"
        );
    }

    #[test]
    fn strip_removes_empty_parent_table() {
        let toml_str = "[section]\nonly_key = 42\n";
        let mut doc: DocumentMut = toml_str.parse().unwrap();
        let defaults = defaults_from_toml("section", toml_str);

        strip_matching_keys(&mut doc, "section", &defaults);
        assert!(
            doc.get("section").is_none(),
            "section with only default keys must be removed entirely"
        );
    }

    #[test]
    fn test_sparse_strip_corrupted_config() {
        // If we feed corrupted config content directly to `strip_to_sparse_content`, it fails cleanly.
        let result = super::strip_to_sparse_content("garbage [ \0", false);
        assert!(
            result.is_err(),
            "Corrupted TOML string should return an error"
        );
    }

    /// Clean mode (`clear_comments = true`) must drop the auto-added
    /// `# description` comments above `[visualizer]` keys while preserving the
    /// non-default VALUES; Off mode (`clear_comments = false`) keeps them.
    #[test]
    fn clean_mode_strips_visualizer_comments_but_keeps_values() {
        let input = "\
[visualizer.bars]
# Trail persistence
trails = 0.6
";
        // Off mode: the comment survives alongside the value.
        let kept = super::strip_to_sparse_content(input, false).expect("strip (off)");
        assert!(kept.contains('#'), "Off mode must keep comments:\n{kept}");
        assert!(kept.contains("trails = 0.6"), "value preserved:\n{kept}");

        // Clean mode: comment gone, value intact, output still valid TOML.
        let cleaned = super::strip_to_sparse_content(input, true).expect("strip (clean)");
        assert!(
            !cleaned.contains('#'),
            "Clean mode must drop comments:\n{cleaned}"
        );
        let doc: DocumentMut = cleaned.parse().expect("clean output parses");
        assert_eq!(
            doc["visualizer"]["bars"]["trails"].as_float(),
            Some(0.6),
            "the non-default value must survive comment stripping:\n{cleaned}"
        );
    }

    /// Clean mode must preserve non-default scalars and user-added keys under
    /// `[visualizer]` while dropping only comments. (Color sub-tables that
    /// survive the default-strip are likewise carried through unchanged — see
    /// the dedicated array-preservation test below.)
    #[test]
    fn clean_mode_preserves_scalars_and_user_keys() {
        let input = "\
[visualizer.bars]
# auto comment on trails
trails = 0.6
custom_user_key = \"hello\"
";
        let cleaned = super::strip_to_sparse_content(input, true).expect("strip (clean)");
        assert!(!cleaned.contains('#'), "comments must be gone:\n{cleaned}");
        let doc: DocumentMut = cleaned.parse().expect("parses");
        assert_eq!(
            doc["visualizer"]["bars"]["trails"].as_float(),
            Some(0.6),
            "non-default scalar survives"
        );
        assert_eq!(
            doc["visualizer"]["bars"]["custom_user_key"].as_str(),
            Some("hello"),
            "user-added key survives"
        );
    }

    /// A color sub-table under `[visualizer]` that is NOT compared away by the
    /// default-strip (here a top-level user-added one) must keep its array
    /// intact through Clean's comment round-trip — only the comment is dropped.
    #[test]
    fn clean_mode_preserves_color_arrays() {
        let input = "\
[visualizer.palette]
# user palette
gradient = [\"#ff0000\", \"#00ff00\", \"#0000ff\"]
";
        let cleaned = super::strip_to_sparse_content(input, true).expect("strip (clean)");
        // The `#` in `#ff0000` hex literals is not a comment — assert against
        // the comment text specifically.
        assert!(
            !cleaned.contains("user palette"),
            "comment must be gone:\n{cleaned}"
        );
        let doc: DocumentMut = cleaned.parse().expect("parses");
        let arr = doc["visualizer"]["palette"]["gradient"]
            .as_array()
            .expect("gradient is array");
        assert_eq!(arr.len(), 3, "user color array preserved fully:\n{cleaned}");
    }

    /// Comment stripping is scoped to `[visualizer]` — comments the user keeps
    /// in OTHER sections (or at the top of the file) survive Clean mode, since
    /// those sections are never surgically commented by the GUI.
    #[test]
    fn clean_mode_preserves_comments_outside_visualizer() {
        let input = "\
# my hand-written note
[player]
foo = 1

[visualizer.bars]
# auto comment
trails = 0.6
";
        let cleaned = super::strip_to_sparse_content(input, true).expect("strip (clean)");
        assert!(
            cleaned.contains("# my hand-written note"),
            "user comments outside [visualizer] must survive:\n{cleaned}"
        );
        assert!(
            !cleaned.contains("# auto comment"),
            "the [visualizer] auto comment must be gone:\n{cleaned}"
        );
    }

    /// Regression: a user comment written on the line DIRECTLY above the
    /// `[visualizer]` header lives in that header's leading decor prefix (not in
    /// the section body), and Clean mode must keep it — only the auto-added
    /// in-section key comments are dropped. The blank-line separator from the
    /// previous section rides along in the same prefix and must also survive.
    #[test]
    fn clean_mode_preserves_comment_directly_above_visualizer_header() {
        let input = "\
[player]
foo = 1

# section: visualizer tuning
[visualizer]
waves = true
# auto comment on noise_reduction
noise_reduction = 0.42
";
        let cleaned = super::strip_to_sparse_content(input, true).expect("strip (clean)");
        assert!(
            cleaned.contains("# section: visualizer tuning"),
            "a user comment directly above [visualizer] must survive:\n{cleaned}"
        );
        assert!(
            !cleaned.contains("# auto comment"),
            "the in-section auto comment must be gone:\n{cleaned}"
        );
        // Values intact, output still valid TOML.
        let doc: DocumentMut = cleaned.parse().expect("parses");
        assert_eq!(doc["visualizer"]["noise_reduction"].as_float(), Some(0.42));
        assert_eq!(doc["visualizer"]["waves"].as_bool(), Some(true));
    }

    /// Legacy configs carried global `visualizer.trails` / `visualizer.echo`
    /// scalars. The knobs moved into the per-mode sub-tables, so a sparse strip
    /// must drop the now-inert top-level scalars while leaving the new per-mode
    /// key (`[visualizer.bars].trails`) untouched.
    #[test]
    fn strip_to_sparse_removes_legacy_global_trails_echo() {
        let input = "\
[visualizer]
trails = 0.5
echo = 0.3

[visualizer.bars]
trails = 0.6
";
        let stripped = super::strip_to_sparse_content(input, false).expect("strip must succeed");
        let doc: DocumentMut = stripped.parse().expect("stripped output must parse");
        let viz = doc["visualizer"]
            .as_table_like()
            .expect("[visualizer] table");

        assert!(
            viz.get("trails").is_none(),
            "legacy top-level visualizer.trails must be removed, got:\n{stripped}"
        );
        assert!(
            viz.get("echo").is_none(),
            "legacy top-level visualizer.echo must be removed, got:\n{stripped}"
        );
        assert_eq!(
            doc["visualizer"]["bars"]["trails"].as_float(),
            Some(0.6),
            "the per-mode visualizer.bars.trails must survive, got:\n{stripped}"
        );
    }

    // ══════════════════════════════════════════════════════════════════
    //  Restore Defaults ([visualizer])
    // ══════════════════════════════════════════════════════════════════

    /// The `[visualizer]` config `doc` holds, as the app reads it back.
    fn visualizer_in(doc: &DocumentMut) -> crate::visualizer_config::VisualizerConfig {
        let value: toml::Value = toml::from_str(&doc.to_string()).unwrap();
        value["visualizer"].clone().try_into().unwrap()
    }

    /// The default `[visualizer]` section with every value in it swapped for
    /// one that is no default.
    fn visualizer_with_nothing_at_its_default() -> DocumentMut {
        fn change(table: &mut dyn toml_edit::TableLike) {
            for (_, item) in table.iter_mut() {
                if let Some(inner) = item.as_table_like_mut() {
                    change(inner);
                } else {
                    *item = toml_edit::value("changed");
                }
            }
        }
        let defaults = crate::visualizer_config::VisualizerConfig::default();
        let mut section: DocumentMut = toml::to_string_pretty(&defaults).unwrap().parse().unwrap();
        change(section.as_table_mut());
        let mut doc = DocumentMut::new();
        doc.insert("visualizer", Item::Table(section.as_table().clone()));
        doc.to_string().parse().unwrap()
    }

    /// The button says every visualizer setting goes back: the per-mode
    /// tables (bars, lines, scope, milkdrop) as well as the general keys.
    #[test]
    fn restore_defaults_resets_every_mode() {
        let mut doc = visualizer_with_nothing_at_its_default();

        reset_visualizer_doc(&mut doc).unwrap();

        assert!(!doc.to_string().contains("changed"), "still set:\n{doc}");
        assert_eq!(
            visualizer_in(&doc),
            crate::visualizer_config::VisualizerConfig::default()
        );
    }

    #[test]
    fn restore_defaults_keeps_colors_comments_and_other_sections() {
        let mut doc: DocumentMut = "\
[settings]
volume = 1

# my look
[visualizer]
# how much it bounces
monstercat = 0.0

[visualizer.bars]
# wide ones
bar_width_max = 40

[visualizer.bars.dark]
border_color = \"#1d2021\"

[visualizer.lines.light]
border_color = \"#fbf1c7\"

[radio_scrobble]
lastfm_username = \"me\"
"
        .parse()
        .unwrap();

        reset_visualizer_doc(&mut doc).unwrap();

        let defaults = crate::visualizer_config::VisualizerConfig::default();
        let expected = format!(
            "\
[settings]
volume = 1

# my look
[visualizer]
# how much it bounces
monstercat = {:?}

[visualizer.bars]
# wide ones
bar_width_max = {:?}

[visualizer.bars.dark]
border_color = \"#1d2021\"

[visualizer.lines.light]
border_color = \"#fbf1c7\"

[radio_scrobble]
lastfm_username = \"me\"
",
            defaults.monstercat, defaults.bars.bar_width_max
        );
        assert_eq!(doc.to_string(), expected);
    }

    /// `bars = 3` makes the whole section unreadable, so every setting in it
    /// runs at its default already: the reset clears the bad value too.
    #[test]
    fn restore_defaults_clears_a_value_of_the_wrong_shape() {
        for broken in ["[visualizer]\nbars = 3\n", "visualizer = 3\n"] {
            let mut doc: DocumentMut = broken.parse().unwrap();

            reset_visualizer_doc(&mut doc).unwrap();

            assert!(!doc.to_string().contains('3'), "still there:\n{doc}");
        }
    }

    /// A section written inline (`bars = { .. }`) resets and stays inline.
    #[test]
    fn restore_defaults_resets_an_inline_mode_table() {
        let mut doc: DocumentMut = "[visualizer]\nbars = { bar_width_max = 40 }\n"
            .parse()
            .unwrap();

        reset_visualizer_doc(&mut doc).unwrap();

        let defaults = crate::visualizer_config::VisualizerConfig::default();
        assert_eq!(visualizer_in(&doc), defaults);
        assert_eq!(doc.to_string().lines().count(), 2, "{doc}");
    }
}
