//! TOML settings I/O — read/write [settings], [hotkeys], and [views] sections
//!
//! All functions operate on the shared `config.toml` file using `toml_edit`
//! for surgical section replacement that preserves comments and formatting
//! in other sections.

use anyhow::{Context, Result};
use toml_edit::{DocumentMut, Item};
use tracing::debug;

use crate::{
    types::{
        hotkey_config::HotkeyConfig, toml_settings::TomlSettings, toml_views::TomlViewPreferences,
        visualizer_config::VisualizerConfig,
    },
    utils::paths::get_config_path,
};

// =============================================================================
// Readers
// =============================================================================

/// Read one top-level section from config.toml and deserialize it into `T`.
/// Returns `Ok(None)` when the file or the section doesn't exist.
fn read_section<T: serde::de::DeserializeOwned>(section: &str) -> Result<Option<T>> {
    let config_path = get_config_path().context("Failed to get config path")?;
    if !config_path.exists() {
        return Ok(None);
    }

    let content = std::fs::read_to_string(&config_path).context("Failed to read config.toml")?;
    let doc: toml::Value = toml::from_str(&content).context("Failed to parse config.toml")?;

    doc.get(section)
        .map(|s| {
            s.clone()
                .try_into()
                .with_context(|| format!("Failed to deserialize [{section}] section"))
        })
        .transpose()
}

/// Read the `[settings]` section from config.toml.
/// Returns `None` if the file or section doesn't exist. A value that can't be
/// read is its default ([`section_leniently`]): one typo must not turn light
/// mode off with it.
pub fn read_toml_settings() -> Result<Option<TomlSettings>> {
    let Some(value) = read_section::<toml::Value>("settings")? else {
        return Ok(None);
    };
    let (settings, _) = section_leniently(TomlSection::Settings, &value, &TomlSettings::default())
        .context("Failed to deserialize [settings] section")?;
    Ok(Some(settings))
}

/// Read the `[visualizer]` section from config.toml, validated (range-clamped
/// via `VisualizerConfig::validate`). Returns `None` if the file or section
/// doesn't exist. The unmodeled color sub-tables are ignored by serde and
/// preserved on disk (writes to `[visualizer]` are surgical).
pub fn read_toml_visualizer() -> Result<Option<VisualizerConfig>> {
    Ok(
        read_section::<VisualizerConfig>("visualizer")?.map(|mut v| {
            v.validate();
            v
        }),
    )
}

/// All four config.toml sections, from ONE file read + ONE parse.
///
/// The per-section readers above each re-read and re-parse the whole file —
/// fine for a single-section consumer, wasteful when the caller wants
/// everything (SettingsManager startup phase 1 and `reload_from_toml`).
/// The top-level config.toml sections `SettingsManager` loads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TomlSection {
    Settings,
    Hotkeys,
    Views,
    Visualizer,
}

impl TomlSection {
    /// The table name as it appears in config.toml.
    pub fn table_name(self) -> &'static str {
        match self {
            Self::Settings => "settings",
            Self::Hotkeys => "hotkeys",
            Self::Views => "views",
            Self::Visualizer => "visualizer",
        }
    }
}

impl std::fmt::Display for TomlSection {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "[{}]", self.table_name())
    }
}

#[derive(Debug, Default)]
pub struct TomlSections {
    pub settings: Option<TomlSettings>,
    pub hotkeys: Option<HotkeyConfig>,
    /// Whether loading `[hotkeys]` had to bring the file's layout up to date
    /// (see `HotkeyConfig::normalize`). Startup rewrites the section once when
    /// this is true so the file stops naming a default that has moved; the
    /// hot-reload path ignores it — writing from there would re-trigger the
    /// config watcher.
    pub hotkeys_normalized: bool,
    pub views: Option<TomlViewPreferences>,
    /// Validated (range-clamped), same contract as [`read_toml_visualizer`].
    pub visualizer: Option<VisualizerConfig>,
    /// Sections that are present but could not be read at all (each already
    /// warn-logged with its error). Their field above is `None`, which on its
    /// own would read the same as an absent section.
    pub malformed: Vec<TomlSection>,
    /// Single values that could not be read, as `[section] key` (each already
    /// warn-logged). They keep the current value; the rest of their section
    /// loaded.
    pub rejected: Vec<String>,
}

impl TomlSections {
    /// What the user is told could not be loaded: whole sections, then values.
    pub fn problems(&self) -> Vec<String> {
        self.malformed
            .iter()
            .map(ToString::to_string)
            .chain(self.rejected.iter().cloned())
            .collect()
    }
}

/// The values in effect, which a value that can't be read falls back to.
#[derive(Debug, Default)]
pub struct CurrentSections {
    pub settings: TomlSettings,
    pub hotkeys: std::collections::BTreeMap<String, String>,
    pub views: TomlViewPreferences,
}

/// Deserialize a section, value by value when it fails as a whole: one wrongly
/// typed value must cost that value only. The section is written back whole on
/// the next save, so dropping it would take every other hand edit with it.
/// A rejected key takes its value from `current`. Returns the rejected keys, or
/// `Err` when nothing in it can be used.
fn section_leniently<T>(
    section: TomlSection,
    value: &toml::Value,
    current: &T,
) -> std::result::Result<(T, Vec<String>), toml::de::Error>
where
    T: serde::de::DeserializeOwned + serde::Serialize,
{
    let whole = match value.clone().try_into::<T>() {
        Ok(read) => return Ok((read, Vec::new())),
        Err(e) => e,
    };
    let Some(table) = value.as_table() else {
        return Err(whole);
    };
    let current = toml::Value::try_from(current).ok();
    let mut usable = toml::Table::new();
    let mut rejected = Vec::new();
    for (key, value) in table {
        let alone = toml::Table::from_iter([(key.clone(), value.clone())]);
        match toml::Value::Table(alone).try_into::<T>() {
            Ok(_) => {
                usable.insert(key.clone(), value.clone());
            }
            Err(e) => {
                tracing::warn!("Ignoring {section} {key} in config.toml: {e}");
                rejected.push(format!("{section} {key}"));
                if let Some(value) = current.as_ref().and_then(|c| c.get(key)) {
                    usable.insert(key.clone(), value.clone());
                }
            }
        }
    }
    if rejected.is_empty() {
        return Err(whole);
    }
    Ok((toml::Value::Table(usable).try_into::<T>()?, rejected))
}

/// Read config.toml once and extract all four sections. Returns all-`None`
/// sections when the file doesn't exist; errors only on a read failure or a
/// file-level parse failure (which would have failed every per-section
/// reader identically).
pub fn read_all_toml_sections(current: &CurrentSections) -> Result<TomlSections> {
    let config_path = get_config_path().context("Failed to get config path")?;
    if !config_path.exists() {
        crate::utils::paths::record_loaded(&config_path, "");
        return Ok(TomlSections::default());
    }
    let content = std::fs::read_to_string(&config_path).context("Failed to read config.toml")?;
    let doc: toml::Value = toml::from_str(&content).context("Failed to parse config.toml")?;
    // The caller puts these sections in memory: from here a file that reads
    // differently holds an edit memory has not taken in (`SectionWrite`).
    crate::utils::paths::record_loaded(&config_path, &content);
    Ok(sections_from_value(&doc, current))
}

/// Pure section extraction from an already-parsed document. A value that can't
/// be read keeps its `current` one ([`section_leniently`]); a SECTION that can't
/// degrades to `None`. Both warn, and neither poisons anything else.
/// `[visualizer]` is read whole: its writers edit single keys, so what it holds
/// is never written over.
fn sections_from_value(doc: &toml::Value, current: &CurrentSections) -> TomlSections {
    fn extract<T: serde::de::DeserializeOwned + serde::Serialize>(
        doc: &toml::Value,
        section: TomlSection,
        current: &T,
        into: &mut TomlSections,
    ) -> Option<T> {
        match section_leniently(section, doc.get(section.table_name())?, current) {
            Ok((read, rejected)) => {
                into.rejected.extend(rejected);
                Some(read)
            }
            Err(e) => {
                tracing::warn!("Error deserializing {section} from config.toml: {e}");
                into.malformed.push(section);
                None
            }
        }
    }

    let mut sections = TomlSections::default();
    sections.settings = extract(doc, TomlSection::Settings, &current.settings, &mut sections);
    if let Some(map) = extract(doc, TomlSection::Hotkeys, &current.hotkeys, &mut sections) {
        let (config, normalized) = HotkeyConfig::from_toml_map_reporting(&map);
        sections.hotkeys = Some(config);
        sections.hotkeys_normalized = normalized;
    }
    sections.views = extract(doc, TomlSection::Views, &current.views, &mut sections);
    if let Some(value) = doc.get(TomlSection::Visualizer.table_name()) {
        match value.clone().try_into::<VisualizerConfig>() {
            Ok(mut visualizer) => {
                visualizer.validate();
                sections.visualizer = Some(visualizer);
            }
            Err(e) => {
                let section = TomlSection::Visualizer;
                tracing::warn!("Error deserializing {section} from config.toml: {e}");
                sections.malformed.push(section);
            }
        }
    }
    sections
}

// =============================================================================
// Writers
// =============================================================================

/// `[settings]`, `[hotkeys]` and `[views]` with every key, defaults included,
/// as the settings in memory hold them. The manager keeps the images from when
/// memory last matched the file (a load, or its own last write): a key that
/// reads differently at the next write is one the app itself changed since.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct SectionImages {
    pub settings: Option<toml::Value>,
    pub hotkeys: Option<toml::Value>,
    pub views: Option<toml::Value>,
}

impl SectionImages {
    pub fn of(
        settings: &TomlSettings,
        hotkeys: &HotkeyConfig,
        views: &TomlViewPreferences,
    ) -> Self {
        Self {
            settings: toml::Value::try_from(settings).ok(),
            hotkeys: toml::Value::try_from(hotkeys.to_toml_map(true)).ok(),
            views: toml::Value::try_from(views).ok(),
        }
    }
}

/// One section about to be written from memory.
struct SectionWrite<'a> {
    name: &'static str,
    /// The section as a write over a file memory matches leaves it: pruned of
    /// defaults unless `verbose`.
    whole: toml::Value,
    /// Every key as memory holds it now.
    full: toml::Value,
    /// Every key at its default.
    defaults: toml::Value,
    verbose: bool,
    /// Keys written even at their default.
    keep: &'static [&'static str],
    /// Every key as memory held it when it last matched the file.
    loaded: Option<&'a toml::Value>,
}

impl SectionWrite<'_> {
    fn settings<'a>(
        settings: &TomlSettings,
        verbose: bool,
        loaded: Option<&'a toml::Value>,
    ) -> Result<SectionWrite<'a>> {
        Ok(SectionWrite {
            name: "settings",
            whole: settings_value(settings, verbose)?,
            full: toml::Value::try_from(settings)?,
            defaults: toml::Value::try_from(TomlSettings::default())?,
            verbose,
            keep: SETTINGS_ANCHOR,
            loaded,
        })
    }

    fn hotkeys<'a>(
        hotkeys: &HotkeyConfig,
        verbose: bool,
        loaded: Option<&'a toml::Value>,
    ) -> Result<SectionWrite<'a>> {
        Ok(SectionWrite {
            name: "hotkeys",
            whole: toml::Value::try_from(hotkeys.to_toml_map(verbose))?,
            full: toml::Value::try_from(hotkeys.to_toml_map(true))?,
            defaults: toml::Value::try_from(HotkeyConfig::default().to_toml_map(true))?,
            verbose,
            keep: &[],
            loaded,
        })
    }

    fn views<'a>(
        views: &TomlViewPreferences,
        verbose: bool,
        loaded: Option<&'a toml::Value>,
    ) -> Result<SectionWrite<'a>> {
        Ok(SectionWrite {
            name: "views",
            whole: views_value(views, verbose)?,
            full: toml::Value::try_from(views)?,
            defaults: toml::Value::try_from(TomlViewPreferences::default())?,
            verbose,
            keep: &[],
            loaded,
        })
    }

    /// Put the section in `doc`. Over a file memory matches, the whole
    /// section is replaced. `unloaded_edit` says the file holds an edit from
    /// outside that memory has not loaded: what memory holds for the keys the
    /// app did not touch is then older than the file, so only the keys the
    /// app changed since `loaded` are written and the rest of the section
    /// stands as the file has it (the reload that follows brings it in).
    fn write_into(&self, doc: &mut DocumentMut, unloaded_edit: bool) -> Result<()> {
        if unloaded_edit
            && let Some(loaded) = self.loaded
            && let Some(section) = doc.get_mut(self.name)
        {
            let inline = section.is_inline_table();
            if let Some(on_file) = section.as_table_like_mut() {
                return self.write_changed_keys(on_file, inline, loaded);
            }
        }
        insert_section(doc, self.name, &self.whole)
    }

    fn write_changed_keys(
        &self,
        on_file: &mut dyn toml_edit::TableLike,
        inline: bool,
        loaded: &toml::Value,
    ) -> Result<()> {
        let keys: std::collections::BTreeSet<&String> = [&self.full, loaded]
            .into_iter()
            .filter_map(toml::Value::as_table)
            .flat_map(toml::Table::keys)
            .collect();
        for key in keys {
            let now = self.full.get(key);
            if now == loaded.get(key) {
                continue;
            }
            match now {
                Some(value)
                    if self.verbose
                        || self.keep.contains(&key.as_str())
                        || self.defaults.get(key) != Some(value) =>
                {
                    set_key_keeping_comments(on_file, inline, key, key_item(key, value)?);
                }
                Some(_) | None => {
                    on_file.remove(key);
                }
            }
        }
        debug!(
            " [TOML I/O] [{}] was edited from outside: wrote only the keys changed here",
            self.name
        );
        Ok(())
    }
}

/// Set `key` in `table` to `item`. A key already there keeps its place and
/// the comments around it: the line above, and one after a plain value (a
/// plain value that becomes a list of tables is a new key instead). In an
/// inline table (`settings = { ... }`) everything is a plain value, so a list
/// of tables goes in as an inline array.
fn set_key_keeping_comments(
    table: &mut dyn toml_edit::TableLike,
    inline: bool,
    key: &str,
    item: Item,
) {
    let Some(existing) = table.get_mut(key) else {
        table.insert(key, item);
        return;
    };
    let Some(decor) = existing.as_value().map(|value| value.decor().clone()) else {
        *existing = item;
        return;
    };
    if !item.is_value() && !inline {
        // `eq_bands = []` becoming `[[settings.eq_bands]]`: a fresh key, or
        // the header would keep the old key's spacing (`eq_bands ]]`).
        table.remove(key);
        table.insert(key, item);
        return;
    }
    match item.into_value() {
        Ok(mut value) => {
            *value.decor_mut() = decor;
            *existing = Item::Value(value);
        }
        Err(item) => *existing = item,
    }
}

/// `value` as the `toml_edit` item that `key = value` parses to (a plain
/// value, a table, or an array of tables), formatted as a whole section's
/// write formats it.
fn key_item(key: &str, value: &toml::Value) -> Result<Item> {
    let alone = toml::Table::from_iter([(key.to_string(), value.clone())]);
    let mut doc: DocumentMut = toml::to_string_pretty(&alone)
        .with_context(|| format!("Failed to serialize {key}"))?
        .parse()
        .with_context(|| format!("Failed to re-parse {key} as toml_edit"))?;
    let mut item = doc
        .remove(key)
        .with_context(|| format!("{key} did not serialize to a key"))?;
    follow_the_parent(&mut item);
    Ok(item)
}

/// Forget where `item`'s tables sat in the document they were parsed from, so
/// that each prints after the table before it in its new document: a list of
/// tables straight under its section, a band list under its profile.
/// `toml_edit` prints tables in the order of the position they were parsed
/// at, and one copied in from another document keeps that document's
/// numbers: the third table of a pasted `[settings]` printed after whichever
/// table came third in config.toml, so a saved EQ profile left `[hotkeys]`
/// between the profile and its bands until the next save.
fn follow_the_parent(item: &mut Item) {
    fn table(table: &mut toml_edit::Table) {
        table.set_position(None);
        for (_, child) in table.iter_mut() {
            follow_the_parent(child);
        }
    }
    match item {
        Item::Table(inner) => table(inner),
        Item::ArrayOfTables(list) => list.iter_mut().for_each(table),
        Item::None | Item::Value(_) => {}
    }
}

/// Write `sections` to config.toml through the shared fail-loud
/// `edit_config_doc_from_memory` (temp + rename, watcher suppression, no
/// write on a read/parse error). Comments, formatting and ordering in every
/// other section are preserved.
fn write_sections(config_path: &std::path::Path, sections: &[SectionWrite<'_>]) -> Result<()> {
    crate::utils::paths::edit_config_doc_from_memory(config_path, |doc, unloaded_edit| {
        for section in sections {
            section.write_into(doc, unloaded_edit)?;
            debug!(" [TOML I/O] Updated [{}] in config.toml", section.name);
        }
        Ok(())
    })
}

/// Write the `[settings]` section to config.toml, preserving all other content.
///
/// When `verbose` is false, only non-default keys are written (plus the
/// `verbose_config` anchor); when true, every field is written. `loaded` is
/// the section's image from when memory last matched the file
/// ([`SectionImages`]); the image to keep from now on is returned.
pub fn write_toml_settings(
    config_path: &std::path::Path,
    settings: &TomlSettings,
    verbose: bool,
    loaded: Option<&toml::Value>,
) -> Result<toml::Value> {
    let section = SectionWrite::settings(settings, verbose, loaded)?;
    write_sections(config_path, std::slice::from_ref(&section))?;
    Ok(section.full)
}

/// Write the `[hotkeys]` section to config.toml, preserving all other content.
/// If `verbose` is true, all bindings are written; otherwise, only non-default
/// bindings. `loaded` and the return value as for [`write_toml_settings`].
pub fn write_toml_hotkeys(
    config_path: &std::path::Path,
    hotkeys: &HotkeyConfig,
    verbose: bool,
    loaded: Option<&toml::Value>,
) -> Result<toml::Value> {
    let section = SectionWrite::hotkeys(hotkeys, verbose, loaded)?;
    write_sections(config_path, std::slice::from_ref(&section))?;
    Ok(section.full)
}

/// Write the `[views]` section to config.toml, preserving all other content.
///
/// When `verbose` is false, only non-default sort keys are written; when true,
/// every field is written. `loaded` and the return value as for
/// [`write_toml_settings`].
pub fn write_toml_views(
    config_path: &std::path::Path,
    views: &TomlViewPreferences,
    verbose: bool,
    loaded: Option<&toml::Value>,
) -> Result<toml::Value> {
    let section = SectionWrite::views(views, verbose, loaded)?;
    write_sections(config_path, std::slice::from_ref(&section))?;
    Ok(section.full)
}

/// `[settings]` keeps this key even at its default, as the section's anchor
/// ([`settings_value`]).
const SETTINGS_ANCHOR: &[&str] = &["verbose_config"];

/// Serialize `[settings]` to a TOML value, pruning default-valued keys when
/// `verbose` is false. `verbose_config` is always retained as a section anchor:
/// a fully-default `[settings]` would otherwise strip to nothing, drop the
/// section, and re-trigger the full-dump migration (the `has_toml` gate in
/// `SettingsManager::new`) on next launch.
fn settings_value(settings: &TomlSettings, verbose: bool) -> Result<toml::Value> {
    let full = toml::Value::try_from(settings)?;
    if verbose {
        return Ok(full);
    }
    let defaults = toml::Value::try_from(TomlSettings::default())?;
    Ok(prune_default_keys(full, &defaults, SETTINGS_ANCHOR))
}

/// Serialize `[views]` to a TOML value, pruning default-valued keys when
/// `verbose` is false. No anchor is needed — the migration gate keys on
/// `[settings]`, so an all-default (empty) `[views]` reads back as the default
/// without re-triggering anything.
fn views_value(views: &TomlViewPreferences, verbose: bool) -> Result<toml::Value> {
    let full = toml::Value::try_from(views)?;
    if verbose {
        return Ok(full);
    }
    let defaults = toml::Value::try_from(TomlViewPreferences::default())?;
    Ok(prune_default_keys(full, &defaults, &[]))
}

/// Remove every top-level key whose value equals the same key in `defaults`,
/// except keys listed in `keep`. `full` and `defaults` must be produced by the
/// same serializer so float rounding etc. compares equal.
///
/// Round-trip safety (an omitted key reads back as its struct default) is
/// pinned by the `empty_table_deserializes_to_struct_default` guards on
/// `TomlSettings` / `TomlViewPreferences`.
fn prune_default_keys(full: toml::Value, defaults: &toml::Value, keep: &[&str]) -> toml::Value {
    let toml::Value::Table(mut table) = full else {
        return full;
    };
    if let Some(defaults) = defaults.as_table() {
        let mut to_remove: Vec<String> = Vec::new();
        for (key, value) in &table {
            if keep.contains(&key.as_str()) {
                continue;
            }
            if defaults.get(key.as_str()) == Some(value) {
                to_remove.push(key.clone());
            }
        }
        for key in to_remove {
            table.remove(key.as_str());
        }
    }
    toml::Value::Table(table)
}

/// Serialize `value` to a TOML string, re-parse it as a `toml_edit` table (so
/// we get properly formatted table entries), and insert it into `doc` as the
/// top-level section `name`, replacing any existing section.
fn insert_section(doc: &mut DocumentMut, name: &str, value: &toml::Value) -> Result<()> {
    let section_toml =
        toml::to_string_pretty(value).with_context(|| format!("Failed to serialize [{name}]"))?;
    let section_doc: DocumentMut = section_toml
        .parse::<DocumentMut>()
        .with_context(|| format!("Failed to re-parse [{name}] as toml_edit"))?;
    // The section stays where the file has it, and its own tables follow it
    // (`follow_the_parent`).
    let place = doc
        .get(name)
        .and_then(Item::as_table)
        .and_then(toml_edit::Table::position);
    let mut section = Item::Table(section_doc.as_table().clone());
    follow_the_parent(&mut section);
    if let Item::Table(table) = &mut section {
        table.set_position(place);
    }
    doc.insert(name, section);
    Ok(())
}

/// Write `[settings]`, `[hotkeys]` and `[views]` in one edit of config.toml
/// (the migration, and a change of `verbose_config`). `loaded` and the return
/// value as for [`write_toml_settings`], for all three.
pub fn write_all_toml_sections(
    config_path: &std::path::Path,
    settings: &TomlSettings,
    hotkeys: &HotkeyConfig,
    views: &TomlViewPreferences,
    verbose: bool,
    loaded: &SectionImages,
) -> Result<SectionImages> {
    let sections = [
        SectionWrite::settings(settings, verbose, loaded.settings.as_ref())?,
        SectionWrite::hotkeys(hotkeys, verbose, loaded.hotkeys.as_ref())?,
        SectionWrite::views(views, verbose, loaded.views.as_ref())?,
    ];
    write_sections(config_path, &sections)?;
    let [settings, hotkeys, views] = sections;
    Ok(SectionImages {
        settings: Some(settings.full),
        hotkeys: Some(hotkeys.full),
        views: Some(views.full),
    })
}

#[cfg(test)]
mod tests {

    // -- Sparse-config (verbose-off) pruning --------------------------------
    //
    // These exercise the pure `settings_value` / `views_value` helpers (no I/O)
    // that the `verbose` flag routes through. The companion round-trip exactness
    // guard lives in `toml_settings::tests::empty_table_deserializes_to_struct_default`.

    #[test]
    fn sparse_default_settings_keeps_only_verbose_config_anchor() {
        use crate::types::toml_settings::TomlSettings;
        let v = super::settings_value(&TomlSettings::default(), false).expect("settings_value");
        let tbl = v.as_table().expect("table");
        assert_eq!(
            tbl.len(),
            1,
            "all-default [settings] must prune to just the verbose_config anchor, got: {tbl:?}"
        );
        assert!(
            tbl.contains_key("verbose_config"),
            "anchor must be retained"
        );
    }

    #[test]
    fn verbose_settings_keeps_every_key() {
        use crate::types::toml_settings::TomlSettings;
        let full = super::settings_value(&TomlSettings::default(), true).expect("verbose");
        assert!(
            full.as_table().expect("table").len() > 50,
            "verbose must keep the full settings table (no pruning)"
        );
    }

    #[test]
    fn sparse_settings_roundtrip_preserves_nondefault_and_restores_default() {
        use crate::types::{
            player_settings::StripSeparator, toml_settings::TomlSettings, view_columns::ViewColumns,
        };
        let s = TomlSettings {
            crossfade_duration_secs: 10, // default 7
            light_mode: true,            // default false
            view_columns: ViewColumns {
                queue_show_album: false, // default true
                ..ViewColumns::default()
            },
            strip_separator: StripSeparator::Dot, // default Slash
            ..TomlSettings::default()
        };
        let sparse = super::settings_value(&s, false).expect("sparse");
        let tbl = sparse.as_table().expect("table");
        assert!(
            tbl.contains_key("crossfade_duration_secs"),
            "non-default kept"
        );
        assert!(tbl.contains_key("strip_separator"), "non-default kept");
        assert!(tbl.contains_key("verbose_config"), "anchor kept");
        assert!(!tbl.contains_key("auto_follow_playing"), "default pruned");
        assert!(!tbl.contains_key("scrobble_threshold"), "default pruned");

        // The sparse table must deserialize back to exactly `s` (non-defaults
        // preserved, omitted keys restored to their struct defaults).
        let back: TomlSettings = sparse.try_into().expect("deserialize sparse");
        assert_eq!(
            toml::to_string_pretty(&back).unwrap(),
            toml::to_string_pretty(&s).unwrap(),
            "sparse round-trip must preserve non-defaults and restore defaults exactly"
        );
    }

    #[test]
    fn sparse_views_default_strips_empty_and_nondefault_roundtrips() {
        use crate::types::toml_views::TomlViewPreferences;
        // All-default views prune to an empty table (no anchor — the migration
        // gate keys on [settings], so an empty [views] reads back as default).
        let empty = super::views_value(&TomlViewPreferences::default(), false).expect("views");
        assert!(
            empty.as_table().expect("table").is_empty(),
            "all-default [views] must prune to nothing"
        );

        // A non-default sort survives and round-trips.
        let v = TomlViewPreferences {
            queue_sort: "rating".to_string(), // default "album"
            queue_ascending: false,           // default true
            ..TomlViewPreferences::default()
        };
        let sparse = super::views_value(&v, false).expect("views");
        let tbl = sparse.as_table().expect("table");
        assert!(tbl.contains_key("queue_sort"));
        assert!(tbl.contains_key("queue_ascending"));
        assert!(!tbl.contains_key("albums_sort"), "default sort pruned");
        let back: TomlViewPreferences = sparse.try_into().expect("deserialize");
        assert_eq!(
            toml::to_string_pretty(&back).unwrap(),
            toml::to_string_pretty(&v).unwrap(),
        );
    }

    /// One file read + ONE parse yields all four sections (review #10: the
    /// per-section readers each re-read and re-parsed the whole file, 3-4x
    /// per hot-reload/startup).
    #[test]
    fn sections_from_value_extracts_all_four_from_one_parse() {
        let doc: toml::Value = toml::from_str(
            "[settings]\nstart_view = \"Albums\"\n\n[hotkeys]\nswitch_to_settings = \"F1\"\n\n[views]\nqueue_sort = \"rating\"\n\n[visualizer]\nnoise_reduction = 0.42\n",
        )
        .unwrap();
        let sections = super::sections_from_value(&doc, &Default::default());
        assert_eq!(sections.settings.expect("settings").start_view, "Albums");
        assert!(sections.hotkeys.is_some());
        assert_eq!(sections.views.expect("views").queue_sort, "rating");
        let viz = sections.visualizer.expect("visualizer");
        assert_eq!(viz.noise_reduction, 0.42);
        // The visualizer section arrives validated (same contract as
        // read_toml_visualizer).
        assert!(viz.higher_cutoff_freq >= viz.lower_cutoff_freq);
    }

    /// Missing sections extract to None; a malformed SECTION degrades to
    /// None (warn) without poisoning its siblings.
    #[test]
    fn sections_from_value_tolerates_missing_and_malformed_sections() {
        let doc: toml::Value = toml::from_str("[settings]\nstart_view = \"Queue\"\n").unwrap();
        let sections = super::sections_from_value(&doc, &Default::default());
        assert!(sections.settings.is_some());
        assert!(sections.hotkeys.is_none());
        assert!(sections.views.is_none());
        assert!(sections.visualizer.is_none());

        // settings malformed (wrong type), visualizer fine.
        let doc: toml::Value =
            toml::from_str("settings = 5\n\n[visualizer]\nopacity = 0.5\n").unwrap();
        let sections = super::sections_from_value(&doc, &Default::default());
        assert!(
            sections.settings.is_none(),
            "malformed [settings] degrades to None"
        );
        assert_eq!(sections.visualizer.expect("visualizer").opacity, 0.5);
        assert_eq!(sections.malformed, vec![super::TomlSection::Settings]);
    }

    /// A present-but-malformed section is reported, so the hot-reload can tell
    /// it apart from an absent one (both leave the field `None`).
    #[test]
    fn sections_from_value_reports_malformed_sections_only() {
        let absent: toml::Value = toml::from_str("[settings]\nstart_view = \"Queue\"\n").unwrap();
        assert!(
            super::sections_from_value(&absent, &Default::default())
                .malformed
                .is_empty()
        );

        let broken: toml::Value =
            toml::from_str("views = 5\n\n[visualizer]\nopacity = \"loud\"\n").unwrap();
        let sections = super::sections_from_value(&broken, &Default::default());
        assert!(sections.visualizer.is_none());
        assert_eq!(
            sections.malformed,
            vec![super::TomlSection::Views, super::TomlSection::Visualizer]
        );
    }

    /// The reproduced bug: one wrongly typed value failed all of `[settings]`,
    /// which startup then read as missing and wrote over.
    #[test]
    fn a_value_that_cant_be_read_costs_that_value_only() {
        use crate::types::toml_settings::TomlSettings;

        let doc: toml::Value = toml::from_str(
            "[settings]\ncrossfade_duration_secs = 11\nseek_step_secs = \"ten\"\n\
             start_view = \"Albums\"\n\n\
             [hotkeys]\nswitch_to_settings = \"F1\"\nswitch_to_queue = 3\n\n\
             [views]\nalbums_ascending = \"yes\"\nqueue_sort = \"rating\"\n",
        )
        .unwrap();
        let current = super::CurrentSections {
            settings: TomlSettings {
                seek_step_secs: 42,
                crossfade_duration_secs: 3,
                ..Default::default()
            },
            ..Default::default()
        };
        let sections = super::sections_from_value(&doc, &current);

        let settings = sections.settings.as_ref().expect("[settings]");
        assert_eq!(settings.crossfade_duration_secs, 11);
        assert_eq!(settings.start_view, "Albums");
        assert_eq!(settings.seek_step_secs, 42, "keeps the current value");
        assert_eq!(
            sections.views.as_ref().expect("[views]").queue_sort,
            "rating"
        );
        assert!(sections.hotkeys.is_some());
        assert!(sections.malformed.is_empty());
        assert_eq!(
            sections.problems(),
            vec![
                "[settings] seek_step_secs",
                "[hotkeys] switch_to_queue",
                "[views] albums_ascending"
            ]
        );
    }

    #[test]
    fn test_hotkeys_parsing() {
        let toml_str = r#"[hotkeys]
switch_to_settings = "F1"
"#;
        let doc: toml::Value = toml::from_str(toml_str).unwrap();
        let section = doc.get("hotkeys").unwrap();
        let map: std::collections::BTreeMap<String, String> = section.clone().try_into().unwrap();
        assert_eq!(map.get("switch_to_settings").unwrap(), "F1");

        let config = crate::types::hotkey_config::HotkeyConfig::from_toml_map(&map);
        let action = crate::types::hotkey_config::HotkeyAction::SwitchToSettings;
        let binding = config.get_binding(&action);

        assert_eq!(format!("{binding}"), "F1");
    }

    #[test]
    fn test_settings_parsing() {
        let toml_str = r#"[settings]
auto_follow_playing = true
crossfade_duration_secs = 12
crossfade_enabled = true
custom_eq_presets = []
enter_behavior = "play_all"
enter_shuffle = false
eq_enabled = true
eq_gains = [
    4.0,
    3.5,
    1.5,
    0.0,
    -1.5,
    -0.5,
    0.5,
    2.0,
    3.5,
    4.0,
]
horizontal_volume = false
light_mode = false
local_music_path = "/music/Library"
mini_player_show_modes = true
mini_player_show_volume = true
nav_display_mode = "text_only"
nav_layout = "top"
normalization_level = "normal"
opacity_gradient = false
quick_add_to_playlist = false
rounded_mode = true
scrobble_threshold = 0.8999999761581421
scrobbling_enabled = true
sfx_volume = 0.3758544921875
slot_row_height = "compact"
sound_effects_enabled = false
stable_viewport = true
start_view = "Queue"
strip_click_action = "go_to_queue"
strip_show_album = true
strip_show_artist = true
strip_show_format_info = true
strip_show_title = true
track_info_display = "top_bar"
verbose_config = true
visualization_mode = "lines"
volume_normalization = true
"#;
        let doc: toml::Value = toml::from_str(toml_str).unwrap();
        let section = doc.get("settings").unwrap();
        let settings: crate::types::toml_settings::TomlSettings =
            section.clone().try_into().unwrap();
        // `verbose_config = true` in the input loads via the bool-compat shim.
        assert_eq!(
            settings.verbose_config,
            crate::types::player_settings::VerboseConfig::On
        );
    }

    #[test]
    fn test_hotkeys_roundtrip_verbose() {
        use std::str::FromStr;

        use crate::types::hotkey_config::{HotkeyAction, HotkeyConfig, KeyCombo};

        // Custom binding: SwitchToSettings → F1
        let mut config = HotkeyConfig::default();
        config.set_binding(
            HotkeyAction::SwitchToSettings,
            KeyCombo::from_str("F1").unwrap(),
        );

        // Verbose mode: all bindings serialized
        let map = config.to_toml_map(true);
        assert!(map.len() > 1, "verbose mode should serialize all bindings");
        assert_eq!(map.get("switch_to_settings").unwrap(), "F1");

        // Round-trip: deserialize back and verify
        let roundtrip = HotkeyConfig::from_toml_map(&map);
        assert_eq!(
            format!("{}", roundtrip.get_binding(&HotkeyAction::SwitchToSettings)),
            "F1"
        );

        // Sparse mode: only non-default bindings
        let sparse = config.to_toml_map(false);
        assert_eq!(
            sparse.get("switch_to_settings").unwrap(),
            "F1",
            "non-default binding should always appear"
        );
        assert!(
            sparse.len() < map.len(),
            "sparse mode should have fewer entries than verbose"
        );
    }

    #[test]
    fn test_settings_roundtrip_verbose_config_flag() {
        use crate::types::{player_settings::VerboseConfig, toml_settings::TomlSettings};

        let settings = TomlSettings {
            verbose_config: VerboseConfig::On,
            ..Default::default()
        };

        // Serialize → parse → verify the mode survives the enum wire round-trip.
        let toml_str = toml::to_string_pretty(&settings).unwrap();
        let roundtrip: TomlSettings = toml::from_str(&toml_str).unwrap();
        assert_eq!(roundtrip.verbose_config, VerboseConfig::On);
    }

    fn parametric_settings() -> crate::types::toml_settings::TomlSettings {
        use crate::audio::eq::{EqBand, EqBandKind, EqMode};
        crate::types::toml_settings::TomlSettings {
            eq_mode: EqMode::Parametric,
            eq_bands: vec![
                EqBand::new(EqBandKind::Peak, 1000.0, -3.25, 2.0),
                EqBand {
                    enabled: false,
                    ..EqBand::new(EqBandKind::HighShelf, 10_000.0, 2.5, 0.707)
                },
            ],
            ..crate::types::toml_settings::TomlSettings::default()
        }
    }

    /// The sparse writer drops a default layout (Graphic, no bands) like any
    /// other default key, and keeps a Parametric one whole.
    #[test]
    fn sparse_settings_prunes_a_default_eq_mode_and_empty_band_list() {
        use crate::types::toml_settings::TomlSettings;
        let v = super::settings_value(&TomlSettings::default(), false).expect("settings_value");
        let tbl = v.as_table().expect("table");
        assert!(!tbl.contains_key("eq_mode"), "default mode pruned");
        assert!(!tbl.contains_key("eq_bands"), "empty band list pruned");

        let s = parametric_settings();
        let sparse = super::settings_value(&s, false).expect("sparse");
        let tbl = sparse.as_table().expect("table");
        assert!(tbl.contains_key("eq_mode"), "non-default mode kept");
        assert_eq!(
            tbl.get("eq_bands")
                .and_then(toml::Value::as_array)
                .map(Vec::len),
            Some(2),
            "every band kept"
        );
        assert!(
            !tbl.contains_key("eq_gains"),
            "the default sliders stay pruned"
        );
        let back: TomlSettings = sparse.try_into().expect("deserialize sparse");
        assert_eq!(back.eq_mode, s.eq_mode);
        assert_eq!(back.eq_bands, s.eq_bands);
    }

    /// The config.toml shape: `eq_mode = "parametric"` plus one
    /// `[[settings.eq_bands]]` table per band, read back by the real section
    /// loader, and written again unchanged.
    #[test]
    fn parametric_eq_writes_as_an_array_of_tables_under_settings() {
        use toml_edit::DocumentMut;
        let s = parametric_settings();
        let mut doc = DocumentMut::new();
        super::insert_section(
            &mut doc,
            "settings",
            &super::settings_value(&s, false).expect("value"),
        )
        .expect("insert");
        let text = doc.to_string();
        assert!(text.contains("eq_mode = \"parametric\""), "{text}");
        assert_eq!(text.matches("[[settings.eq_bands]]").count(), 2, "{text}");
        assert!(text.contains("kind = \"peak\""), "{text}");
        assert!(text.contains("kind = \"high_shelf\""), "{text}");

        let parsed: toml::Value = toml::from_str(&text).expect("parse file");
        let sections = super::sections_from_value(&parsed, &Default::default());
        assert!(sections.malformed.is_empty());
        let back = sections.settings.expect("[settings] read");
        assert_eq!(back.eq_mode, s.eq_mode);
        assert_eq!(back.eq_bands, s.eq_bands);

        let mut again = DocumentMut::new();
        super::insert_section(
            &mut again,
            "settings",
            &super::settings_value(&back, false).expect("value"),
        )
        .expect("insert");
        assert_eq!(again.to_string(), text, "a re-save is the same text");
    }

    fn profile_settings() -> crate::types::toml_settings::TomlSettings {
        use crate::audio::eq::{EqBand, EqBandKind, EqProfile};
        crate::types::toml_settings::TomlSettings {
            eq_profiles: vec![EqProfile {
                name: "HD 650".to_string(),
                bands: vec![
                    EqBand::new(EqBandKind::LowShelf, 105.0, 6.5, 0.7),
                    EqBand::new(EqBandKind::Peak, 2263.0, -3.1, 0.85),
                ],
            }],
            ..crate::types::toml_settings::TomlSettings::default()
        }
    }

    /// The sparse writer drops an empty profile list like any other default
    /// key and keeps a saved one whole.
    #[test]
    fn sparse_settings_prunes_an_empty_profile_list() {
        use crate::types::toml_settings::TomlSettings;
        let v = super::settings_value(&TomlSettings::default(), false).expect("settings_value");
        let tbl = v.as_table().expect("table");
        assert!(
            !tbl.contains_key("eq_profiles"),
            "empty profile list pruned"
        );

        let s = profile_settings();
        let sparse = super::settings_value(&s, false).expect("sparse");
        let tbl = sparse.as_table().expect("table");
        let profiles = tbl
            .get("eq_profiles")
            .and_then(toml::Value::as_array)
            .expect("saved profiles kept");
        assert_eq!(profiles.len(), 1);
        assert_eq!(
            profiles[0]
                .get("bands")
                .and_then(toml::Value::as_array)
                .map(Vec::len),
            Some(2),
            "every band kept"
        );
        let back: TomlSettings = sparse.try_into().expect("deserialize sparse");
        assert_eq!(back.eq_profiles, s.eq_profiles);
    }

    /// The config.toml shape: one `[[settings.eq_profiles]]` table per
    /// profile with its `[[settings.eq_profiles.bands]]`, read back by the
    /// real section loader, and written again unchanged.
    #[test]
    fn eq_profiles_write_as_nested_arrays_of_tables_under_settings() {
        use toml_edit::DocumentMut;
        let s = profile_settings();
        let mut doc = DocumentMut::new();
        super::insert_section(
            &mut doc,
            "settings",
            &super::settings_value(&s, false).expect("value"),
        )
        .expect("insert");
        let text = doc.to_string();
        assert_eq!(
            text.matches("[[settings.eq_profiles]]").count(),
            1,
            "{text}"
        );
        assert_eq!(
            text.matches("[[settings.eq_profiles.bands]]").count(),
            2,
            "{text}"
        );
        assert!(text.contains("name = \"HD 650\""), "{text}");

        let parsed: toml::Value = toml::from_str(&text).expect("parse file");
        let sections = super::sections_from_value(&parsed, &Default::default());
        assert!(sections.malformed.is_empty());
        let back = sections.settings.expect("[settings] read");
        assert_eq!(back.eq_profiles, s.eq_profiles);

        let mut again = DocumentMut::new();
        super::insert_section(
            &mut again,
            "settings",
            &super::settings_value(&back, false).expect("value"),
        )
        .expect("insert");
        assert_eq!(again.to_string(), text, "a re-save is the same text");
    }

    // ══════════════════════════════════════════════════════════════════
    //  A write over an edit from outside that memory has not loaded
    // ══════════════════════════════════════════════════════════════════

    mod over_an_unloaded_edit {
        use toml_edit::DocumentMut;

        use super::{
            super::{SectionWrite, write_sections},
            parametric_settings,
        };
        use crate::types::{
            hotkey_config::HotkeyConfig, player_settings::ArtworkCover, toml_settings::TomlSettings,
        };

        fn image(settings: &TomlSettings) -> toml::Value {
            toml::Value::try_from(settings).expect("serialize [settings]")
        }

        fn settings_on_file(doc: &DocumentMut) -> TomlSettings {
            let whole: toml::Value = toml::from_str(&doc.to_string()).expect("written file parses");
            whole
                .get("settings")
                .expect("[settings] is there")
                .clone()
                .try_into()
                .expect("[settings] deserializes")
        }

        /// The owner's case (2026-12-10): `artwork_cover` edited in the file, and
        /// a layout saved before the watcher's reload. The layout is the app's
        /// change; the cover is not, though memory still holds its old value.
        #[test]
        fn a_write_over_an_unloaded_edit_changes_only_the_keys_the_app_changed() {
            let loaded = TomlSettings {
                pane_layout: "row(50, main, queue)".to_string(),
                artwork_cover: ArtworkCover::HideInTheater,
                ..TomlSettings::default()
            };
            let now = TomlSettings {
                pane_layout: "row(40, main, queue)".to_string(),
                ..loaded.clone()
            };
            let file = "[settings]\n# my own note\nartwork_cover = \"hide_everywhere\"\npane_layout = \"row(50, main, queue)\"\nverbose_config = \"clean\"\n\n[visualizer]\nopacity = 0.5\n";
            let loaded = image(&loaded);
            let write = SectionWrite::settings(&now, false, Some(&loaded)).expect("section");

            let mut doc: DocumentMut = file.parse().expect("parse");
            write.write_into(&mut doc, true).expect("write");
            let on_file = settings_on_file(&doc);
            assert_eq!(on_file.artwork_cover, ArtworkCover::HideEverywhere);
            assert_eq!(on_file.pane_layout, "row(40, main, queue)");
            let text = doc.to_string();
            assert!(text.contains("# my own note"), "{text}");
            assert!(text.contains("[visualizer]\nopacity = 0.5"), "{text}");

            // Over a file memory matches, the section is memory's, whole.
            let mut doc: DocumentMut = file.parse().expect("parse");
            write.write_into(&mut doc, false).expect("write");
            let on_file = settings_on_file(&doc);
            assert_eq!(on_file.artwork_cover, ArtworkCover::HideInTheater);
            assert_eq!(on_file.pane_layout, "row(40, main, queue)");
            assert!(!doc.to_string().contains("# my own note"));
        }

        #[test]
        fn a_key_the_app_set_back_to_its_default_leaves_a_sparse_file() {
            let loaded = TomlSettings {
                artwork_cover: ArtworkCover::HideEverywhere,
                ..TomlSettings::default()
            };
            let now = TomlSettings::default();
            let file = "[settings]\nartwork_cover = \"hide_everywhere\"\nstart_view = \"Albums\"\n";
            let loaded = image(&loaded);

            let mut doc: DocumentMut = file.parse().expect("parse");
            SectionWrite::settings(&now, false, Some(&loaded))
                .expect("section")
                .write_into(&mut doc, true)
                .expect("write");
            let text = doc.to_string();
            assert!(!text.contains("artwork_cover"), "{text}");
            assert!(text.contains("start_view = \"Albums\""), "{text}");

            // A verbose file names every key, the default too.
            let mut doc: DocumentMut = file.parse().expect("parse");
            SectionWrite::settings(&now, true, Some(&loaded))
                .expect("section")
                .write_into(&mut doc, true)
                .expect("write");
            let text = doc.to_string();
            assert!(text.contains("artwork_cover = \"show\""), "{text}");
            assert!(text.contains("start_view = \"Albums\""), "{text}");
        }

        /// The EQ's bands are an array of tables under `[settings]`: changed by
        /// the app, they replace the file's, and read back as written.
        #[test]
        fn changed_eq_bands_are_written_over_an_unloaded_edit() {
            let loaded = TomlSettings::default();
            let now = parametric_settings();
            let file = "[settings]\nstart_view = \"Albums\"\n\n[[settings.eq_bands]]\nkind = \"peaking\"\nfreq = 50.0\ngain_db = 1.0\nq = 1.0\n\n[hotkeys]\n";
            let loaded = image(&loaded);

            let mut doc: DocumentMut = file.parse().expect("parse");
            SectionWrite::settings(&now, false, Some(&loaded))
                .expect("section")
                .write_into(&mut doc, true)
                .expect("write");
            let on_file = settings_on_file(&doc);
            assert_eq!(on_file.eq_bands, now.eq_bands, "{doc}");
            assert_eq!(on_file.eq_mode, now.eq_mode);
            assert_eq!(on_file.start_view, "Albums", "the outside edit stands");
            assert!(
                doc.to_string().contains("[[settings.eq_bands]]"),
                "a list of tables stays one: {doc}"
            );
        }

        #[test]
        fn a_rebind_over_an_unloaded_edit_leaves_the_files_other_bindings() {
            use crate::types::hotkey_config::{HotkeyAction, KeyCombo};
            let loaded = HotkeyConfig::default();
            let mut now = loaded.clone();
            let rebound = HotkeyAction::ALL[0];
            let other = HotkeyAction::ALL[1];
            let combo = "Ctrl+Alt+F9".parse::<KeyCombo>().expect("combo");
            now.set_binding(rebound, combo.clone());
            let file = format!("[hotkeys]\n{} = \"Ctrl+Alt+F10\"\n", other.to_toml_key());
            let loaded = toml::Value::try_from(loaded.to_toml_map(true)).expect("image");

            let mut doc: DocumentMut = file.parse().expect("parse");
            SectionWrite::hotkeys(&now, false, Some(&loaded))
                .expect("section")
                .write_into(&mut doc, true)
                .expect("write");
            let text = doc.to_string();
            assert!(
                text.contains(&format!("{} = \"Ctrl+Alt+F10\"", other.to_toml_key())),
                "{text}"
            );
            assert!(
                text.contains(&format!("{} = \"{combo}\"", rebound.to_toml_key())),
                "{text}"
            );
        }

        /// The whole path: the loader's read, an edit from outside, and a write
        /// from memory before any reload. The edit stands, the app's key is
        /// written, and the write is left for the watcher to reload from.
        #[test]
        fn a_save_before_the_reload_keeps_the_outside_edit_and_asks_for_the_reload() {
            use crate::utils::paths::{hash_config_bytes, record_loaded, was_internal_write};
            let _guard = crate::utils::paths::INTERNAL_WRITE_TEST_LOCK.lock();
            let dir = tempfile::TempDir::new().expect("tempdir");
            let path = dir.path().join("config.toml");
            let loaded_text =
                "[settings]\nartwork_cover = \"hide_in_theater\"\nverbose_config = \"clean\"\n";
            std::fs::write(&path, loaded_text).expect("seed");
            record_loaded(&path, loaded_text);
            let memory = TomlSettings {
                artwork_cover: ArtworkCover::HideInTheater,
                ..TomlSettings::default()
            };
            let loaded = image(&memory);

            // Outside: the cover. Then the app: the layout.
            std::fs::write(
                &path,
                loaded_text.replace("hide_in_theater", "hide_everywhere"),
            )
            .expect("outside edit");
            let now = TomlSettings {
                pane_layout: "row(40, main, queue)".to_string(),
                ..memory
            };
            let write = SectionWrite::settings(&now, false, Some(&loaded)).expect("section");
            write_sections(&path, std::slice::from_ref(&write)).expect("write");

            let text = std::fs::read_to_string(&path).expect("read");
            assert!(
                text.contains("artwork_cover = \"hide_everywhere\""),
                "{text}"
            );
            assert!(
                text.contains("pane_layout = \"row(40, main, queue)\""),
                "{text}"
            );
            assert!(
                !was_internal_write(&path, hash_config_bytes(text.as_bytes())),
                "the watcher must reload: memory has not seen the outside edit"
            );

            // A second save before the reload: still only its own key.
            let loaded = image(&now);
            let now = TomlSettings {
                start_view: "Albums".to_string(),
                ..now
            };
            let write = SectionWrite::settings(&now, false, Some(&loaded)).expect("section");
            write_sections(&path, std::slice::from_ref(&write)).expect("write");
            let text = std::fs::read_to_string(&path).expect("read");
            assert!(
                text.contains("artwork_cover = \"hide_everywhere\""),
                "{text}"
            );
            assert!(text.contains("start_view = \"Albums\""), "{text}");

            // The reload: memory matches the file again, and a save is whole and
            // the app's own.
            record_loaded(&path, &text);
            let memory = TomlSettings {
                artwork_cover: ArtworkCover::HideEverywhere,
                ..now
            };
            let loaded = image(&memory);
            let write = SectionWrite::settings(&memory, false, Some(&loaded)).expect("section");
            write_sections(&path, std::slice::from_ref(&write)).expect("write");
            let text = std::fs::read_to_string(&path).expect("read");
            assert!(
                text.contains("artwork_cover = \"hide_everywhere\""),
                "{text}"
            );
            assert!(was_internal_write(
                &path,
                hash_config_bytes(text.as_bytes())
            ));
        }

        /// A key the app changes keeps the comment above it and the one after
        /// its value: the owner's notes in the file are theirs.
        #[test]
        fn a_changed_key_keeps_its_comments() {
            let loaded = image(&TomlSettings {
                pane_layout: "row(50, main, queue)".to_string(),
                ..TomlSettings::default()
            });
            let now = TomlSettings {
                pane_layout: "row(40, main, queue)".to_string(),
                ..TomlSettings::default()
            };
            let file = "[settings]\n# why I set this\npane_layout = \"row(50, main, queue)\" # trailing\nstart_view = \"Albums\"\n";

            let mut doc: DocumentMut = file.parse().expect("parse");
            SectionWrite::settings(&now, false, Some(&loaded))
                .expect("section")
                .write_into(&mut doc, true)
                .expect("write");
            assert_eq!(
                doc.to_string(),
                "[settings]\n# why I set this\npane_layout = \"row(40, main, queue)\" # trailing\nstart_view = \"Albums\"\n"
            );
        }

        /// A section written as an inline table is patched in place like any
        /// other, so the hand edit in it stands.
        #[test]
        fn an_inline_section_is_patched_in_place() {
            let loaded = image(&TomlSettings::default());
            let now = TomlSettings {
                pane_layout: "row(40, main, queue)".to_string(),
                eq_bands: parametric_settings().eq_bands,
                ..TomlSettings::default()
            };
            let file =
                "settings = { start_view = \"Albums\", pane_layout = \"row(50, main, queue)\" }\n";

            let mut doc: DocumentMut = file.parse().expect("parse");
            SectionWrite::settings(&now, false, Some(&loaded))
                .expect("section")
                .write_into(&mut doc, true)
                .expect("write");
            assert!(doc.to_string().starts_with("settings = {"), "{doc}");
            let on_file = settings_on_file(&doc);
            assert_eq!(on_file.start_view, "Albums", "the outside edit stands");
            assert_eq!(on_file.pane_layout, "row(40, main, queue)");
            assert_eq!(on_file.eq_bands, now.eq_bands);
        }

        fn headers(doc: &DocumentMut) -> Vec<String> {
            doc.to_string()
                .lines()
                .filter(|line| line.starts_with('['))
                .map(str::to_string)
                .collect()
        }

        /// A file laid out as the app writes it, `[settings]` first with one
        /// EQ band, and settings in memory with two bands and a profile.
        fn file_and_settings_with_more_tables() -> (&'static str, TomlSettings) {
            let mut now = parametric_settings();
            now.eq_profiles = super::profile_settings().eq_profiles;
            (
                "[settings]\nstart_view = \"Albums\"\n\n[[settings.eq_bands]]\nkind = \"peak\"\nfreq = 50.0\ngain = 1.0\nq = 1.0\nenabled = true\n\n[hotkeys]\nx = \"y\"\n\n[views]\nalbums_sort = \"name\"\n\n[visualizer]\nopacity = 0.5\n\n[visualizer.bars]\nled_bars = true\n",
                now,
            )
        }

        const TABLES_IN_ORDER: [&str; 10] = [
            "[settings]",
            "[[settings.eq_bands]]",
            "[[settings.eq_bands]]",
            "[[settings.eq_profiles]]",
            "[[settings.eq_profiles.bands]]",
            "[[settings.eq_profiles.bands]]",
            "[hotkeys]",
            "[views]",
            "[visualizer]",
            "[visualizer.bars]",
        ];

        /// A save that adds tables to `[settings]` (a band, a profile) keeps
        /// them under `[settings]`. They used to print by the place they had
        /// in the section's own serialization, which left `[hotkeys]` and
        /// `[views]` between a profile and its bands until the next save.
        #[test]
        fn a_save_with_more_tables_keeps_them_under_their_section() {
            let (file, now) = file_and_settings_with_more_tables();
            let loaded = image(&TomlSettings::default());
            for unloaded_edit in [false, true] {
                let mut doc: DocumentMut = file.parse().expect("parse");
                SectionWrite::settings(&now, false, Some(&loaded))
                    .expect("section")
                    .write_into(&mut doc, unloaded_edit)
                    .expect("write");
                assert_eq!(
                    headers(&doc),
                    TABLES_IN_ORDER,
                    "unloaded_edit {unloaded_edit}"
                );
                let on_file = settings_on_file(&doc);
                assert_eq!(on_file.eq_bands, now.eq_bands);
                assert_eq!(on_file.eq_profiles, now.eq_profiles);
            }
        }

        /// `[settings]` further down the file stays there, tables and all.
        #[test]
        fn a_section_further_down_the_file_is_saved_where_it_is() {
            let (_, now) = file_and_settings_with_more_tables();
            let loaded = image(&TomlSettings::default());
            let file = "[visualizer]\nopacity = 0.5\n\n[settings]\nstart_view = \"Albums\"\neq_bands = [] # none yet\n\n[hotkeys]\nx = \"y\"\n";
            for unloaded_edit in [false, true] {
                let mut doc: DocumentMut = file.parse().expect("parse");
                SectionWrite::settings(&now, false, Some(&loaded))
                    .expect("section")
                    .write_into(&mut doc, unloaded_edit)
                    .expect("write");
                assert_eq!(
                    headers(&doc),
                    [
                        "[visualizer]",
                        "[settings]",
                        "[[settings.eq_bands]]",
                        "[[settings.eq_bands]]",
                        "[[settings.eq_profiles]]",
                        "[[settings.eq_profiles.bands]]",
                        "[[settings.eq_profiles.bands]]",
                        "[hotkeys]",
                    ],
                    "unloaded_edit {unloaded_edit}"
                );
                assert_eq!(settings_on_file(&doc).eq_bands, now.eq_bands);
            }
        }

        /// The uncovered corner of an inline section: a list that is there
        /// already, as a plain value, takes the new list as one.
        #[test]
        fn an_inline_sections_list_is_replaced_inline() {
            let (_, now) = file_and_settings_with_more_tables();
            let loaded = image(&TomlSettings::default());
            let file = "settings = { start_view = \"Albums\", eq_bands = [] }\n";
            let mut doc: DocumentMut = file.parse().expect("parse");
            SectionWrite::settings(&now, false, Some(&loaded))
                .expect("section")
                .write_into(&mut doc, true)
                .expect("write");
            assert!(headers(&doc).is_empty(), "{doc}");
            let on_file = settings_on_file(&doc);
            assert_eq!(on_file.eq_bands, now.eq_bands);
            assert_eq!(on_file.eq_profiles, now.eq_profiles);
            assert_eq!(on_file.start_view, "Albums");
        }
    }
}
