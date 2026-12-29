//! TOML settings I/O — read/write `[settings]`, `[hotkeys]`, `[views]` and
//! `[visualizer]`
//!
//! All functions operate on the shared `config.toml` file. A write patches a
//! section key by key with `toml_edit` (`SectionWrite`): the keys memory
//! holds are written or dropped, everything else in the file (unknown keys,
//! comments, other sections, an inline layout) is left as it is. What the
//! format has been, and the keys it retired, live in
//! [`config_format`](crate::services::config_format).

use anyhow::{Context, Result};
use toml_edit::{DocumentMut, Item};
use tracing::debug;

use crate::{
    types::{
        hotkey_config::HotkeyConfig,
        library_lists::LibraryList,
        name_set::{NameSet, Named},
        toml_settings::TomlSettings,
        toml_views::TomlViewPreferences,
        visualizer_config::VisualizerConfig,
    },
    utils::paths::get_config_path,
};

// =============================================================================
// Readers
// =============================================================================

/// Parse config.toml's text, with each renamed key also under its new name
/// (`config_format::apply_renames`).
fn parse_config(content: &str) -> Result<toml::Value> {
    let mut doc: toml::Value = toml::from_str(content).context("Failed to parse config.toml")?;
    crate::services::config_format::apply_renames(
        &mut doc,
        crate::services::config_format::KEY_CHANGES,
    );
    Ok(doc)
}

/// Read one top-level section from config.toml and deserialize it into `T`.
/// Returns `Ok(None)` when the file or the section doesn't exist.
fn read_section<T: serde::de::DeserializeOwned>(section: &str) -> Result<Option<T>> {
    let config_path = get_config_path().context("Failed to get config path")?;
    read_section_at(&config_path, section)
}

/// [`read_section`] from the file at `config_path`.
fn read_section_at<T: serde::de::DeserializeOwned>(
    config_path: &std::path::Path,
    section: &str,
) -> Result<Option<T>> {
    if !config_path.exists() {
        return Ok(None);
    }

    let content = std::fs::read_to_string(config_path).context("Failed to read config.toml")?;
    let doc = parse_config(&content)?;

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
    let config_path = get_config_path().context("Failed to get config path")?;
    let read = read_toml_settings_over(&config_path, &TomlSettings::default())?;
    Ok(read.map(|(settings, _)| settings))
}

/// [`read_toml_settings`] from the file at `config_path`, a value that can't
/// be read taken from `current`. Also returns the keys of those.
pub fn read_toml_settings_over(
    config_path: &std::path::Path,
    current: &TomlSettings,
) -> Result<Option<(TomlSettings, Vec<String>)>> {
    let Some(value) = read_section_at::<toml::Value>(config_path, "settings")? else {
        return Ok(None);
    };
    section_leniently(TomlSection::Settings, &value, current)
        .map(Some)
        .context("Failed to deserialize [settings] section")
}

/// Read the `[visualizer]` section from config.toml, validated (range-clamped
/// via `VisualizerConfig::validate`). Returns `None` if the file or section
/// doesn't exist. A value that can't be read is its default
/// ([`section_leniently`]). The unmodeled color sub-tables are ignored by
/// serde and stay on disk (a write patches `[visualizer]` key by key).
pub fn read_toml_visualizer() -> Result<Option<VisualizerConfig>> {
    let Some(value) = read_section::<toml::Value>("visualizer")? else {
        return Ok(None);
    };
    let (mut visualizer, _) = section_leniently(
        TomlSection::Visualizer,
        &value,
        &VisualizerConfig::default(),
    )
    .context("Failed to deserialize [visualizer] section")?;
    visualizer.validate();
    Ok(Some(visualizer))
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

    /// The sentence for the first login of a launch, while anything couldn't
    /// be loaded: what is saved next replaces it in the file, so it is the
    /// user's last chance to see what they had written there.
    pub fn load_notice(&self) -> Option<String> {
        let problems = self.problems();
        (!problems.is_empty()).then(|| {
            format!(
                "Couldn't load {} from config.toml. Changing a setting writes over it.",
                problems.join(", ")
            )
        })
    }
}

/// The sentence for a config.toml that can't be read or parsed at all, at a
/// launch and at a hot reload alike.
pub fn unreadable_notice(error: &anyhow::Error) -> String {
    // The root cause's first line is the useful part ("TOML parse error at
    // line 3, column 9"); the rest is a multi-line snippet.
    let root_cause = error.root_cause().to_string();
    let reason = root_cause.lines().next().unwrap_or_default();
    format!("Couldn't reload config.toml, kept the current settings: {reason}")
}

/// The values in effect, which a value that can't be read falls back to.
#[derive(Debug, Default)]
pub struct CurrentSections {
    pub settings: TomlSettings,
    pub hotkeys: std::collections::BTreeMap<String, String>,
    pub views: TomlViewPreferences,
    pub visualizer: VisualizerConfig,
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
    let mut rejected = Vec::new();
    let usable = usable_part(
        table,
        current.as_ref(),
        "",
        &|table| toml::Value::Table(table).try_into::<T>().map(|_| ()),
        &mut rejected,
    );
    if rejected.is_empty() {
        return Err(whole);
    }
    for (key, e) in &rejected {
        tracing::warn!("Ignoring {section} {key} in config.toml: {e}");
    }
    let read = toml::Value::Table(usable).try_into::<T>()?;
    let keys = rejected.into_iter().map(|(key, _)| key);
    Ok((read, keys.map(|key| format!("{section} {key}")).collect()))
}

/// `table` with each entry that doesn't `read` replaced by its `current`
/// value, or left out where that has none. A table that doesn't read as a
/// whole (`[visualizer.bars]`) is taken entry by entry in turn, so one bad
/// value costs neither its neighbours nor its table. Each value replaced is
/// added to `rejected` by its dotted path under `path`.
fn usable_part(
    table: &toml::Table,
    current: Option<&toml::Value>,
    path: &str,
    reads: &dyn Fn(toml::Table) -> std::result::Result<(), toml::de::Error>,
    rejected: &mut Vec<(String, toml::de::Error)>,
) -> toml::Table {
    let mut usable = toml::Table::new();
    for (key, value) in table {
        let alone = |value: toml::Value| reads(toml::Table::from_iter([(key.clone(), value)]));
        let Err(e) = alone(value.clone()) else {
            usable.insert(key.clone(), value.clone());
            continue;
        };
        let path = if path.is_empty() {
            key.clone()
        } else {
            format!("{path}.{key}")
        };
        let current = current.and_then(|c| c.get(key));
        if let Some(inner) = value.as_table() {
            let before = rejected.len();
            let part = usable_part(
                inner,
                current,
                &path,
                &|table| alone(toml::Value::Table(table)),
                rejected,
            );
            let part = toml::Value::Table(part);
            if rejected.len() > before && alone(part.clone()).is_ok() {
                usable.insert(key.clone(), part);
                continue;
            }
            rejected.truncate(before);
        }
        rejected.push((path, e));
        if let Some(value) = current {
            usable.insert(key.clone(), value.clone());
        }
    }
    usable
}

/// Read config.toml once and extract all four sections. Returns all-`None`
/// sections when the file doesn't exist; errors only on a read failure or a
/// file-level parse failure (which would have failed every per-section
/// reader identically). Whatever the file holds after such a failure is then
/// an edit memory has not loaded.
pub fn read_all_toml_sections(
    config_path: &std::path::Path,
    current: &CurrentSections,
) -> Result<TomlSections> {
    read_and_record_sections(config_path, current)
        .inspect_err(|_| crate::utils::paths::record_unreadable(config_path))
}

fn read_and_record_sections(
    config_path: &std::path::Path,
    current: &CurrentSections,
) -> Result<TomlSections> {
    if !config_path.exists() {
        crate::utils::paths::record_loaded(config_path, "");
        return Ok(TomlSections::default());
    }
    let content = std::fs::read_to_string(config_path).context("Failed to read config.toml")?;
    let doc = parse_config(&content)?;
    let format = crate::services::config_format::format_of(&doc);
    if format > crate::services::config_format::CONFIG_FORMAT {
        tracing::info!(
            "config.toml was written by a newer nokkvi (format {format}); keys this build \
             doesn't know are kept as they are"
        );
    }
    // The caller puts these sections in memory: from here a file that reads
    // differently holds an edit memory has not taken in (`SectionWrite`).
    crate::utils::paths::record_loaded(config_path, &content);
    Ok(sections_from_value(&doc, current))
}

/// What the log says about the names in `library_lists` that are no view's.
/// They do nothing and stay in the file, where a newer build may have put
/// them, so nobody would find a misspelt one.
fn unknown_lists(doc: &toml::Value) -> Option<String> {
    let section = TomlSection::Settings;
    // The file's own list. One that can't be read is told as such.
    let lists = doc.get(section.table_name())?.get("library_lists")?;
    let lists = lists.clone().try_into::<NameSet>().ok()?;
    let unknown: Vec<_> = (lists.unknown::<LibraryList>())
        .map(|name| format!("{name:?}"))
        .collect();
    let names: Vec<_> = LibraryList::ALL.iter().map(|list| list.key()).collect();
    (!unknown.is_empty()).then(|| {
        format!(
            "Ignoring {} in {section} library_lists in config.toml: not the name of a view. \
             The names are {}",
            unknown.join(", "),
            names.join(", ")
        )
    })
}

/// Pure section extraction from an already-parsed document. A value that can't
/// be read keeps its `current` one ([`section_leniently`]); a SECTION that can't
/// degrades to `None`. Both warn, and neither poisons anything else.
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

    if let Some(line) = unknown_lists(doc) {
        tracing::warn!("{line}");
    }
    let mut sections = TomlSections::default();
    sections.settings = extract(doc, TomlSection::Settings, &current.settings, &mut sections);
    if let Some(map) = extract(doc, TomlSection::Hotkeys, &current.hotkeys, &mut sections) {
        let (config, normalized) = HotkeyConfig::from_toml_map_reporting(&map);
        sections.hotkeys = Some(config);
        sections.hotkeys_normalized = normalized;
    }
    sections.views = extract(doc, TomlSection::Views, &current.views, &mut sections);
    sections.visualizer = extract(
        doc,
        TomlSection::Visualizer,
        &current.visualizer,
        &mut sections,
    )
    .map(|mut visualizer| {
        visualizer.validate();
        visualizer
    });
    sections
}

// =============================================================================
// Writers
// =============================================================================

/// `[settings]`, `[hotkeys]`, `[views]` and `[visualizer]` with every key,
/// defaults included, as the settings in memory hold them. The manager keeps the images from when
/// memory last matched the file (a load, or its own last write): a key that
/// reads differently at the next write is one the app itself changed since.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct SectionImages {
    pub settings: Option<toml::Value>,
    pub hotkeys: Option<toml::Value>,
    pub views: Option<toml::Value>,
    pub visualizer: Option<toml::Value>,
}

impl SectionImages {
    pub fn of(
        settings: &TomlSettings,
        hotkeys: &HotkeyConfig,
        views: &TomlViewPreferences,
        visualizer: &VisualizerConfig,
    ) -> Self {
        // Tidied as the writes' own `full` is, so a float compares equal.
        Self {
            settings: toml::Value::try_from(settings).ok().map(tidy_floats),
            hotkeys: toml::Value::try_from(hotkeys.to_toml_map(true)).ok(),
            views: toml::Value::try_from(views).ok().map(tidy_floats),
            visualizer: toml::Value::try_from(visualizer).ok().map(tidy_floats),
        }
    }
}

/// One section about to be written from memory.
struct SectionWrite<'a> {
    name: &'static str,
    /// Every key as memory holds it now.
    full: toml::Value,
    /// Every key at its default.
    defaults: toml::Value,
    verbose: bool,
    /// Keys written even at their default.
    keep: &'static [&'static str],
    /// Every key as memory held it when it last matched the file.
    loaded: Option<&'a toml::Value>,
    /// The section goes when the write leaves it empty: `[visualizer]`,
    /// where an absent section reads as every default.
    drop_empty: bool,
    /// A `# description` above one key, when this write adds it: its dotted
    /// path inside the section and the text.
    describe: Option<(&'a str, &'a str)>,
}

impl SectionWrite<'_> {
    fn settings<'a>(
        settings: &TomlSettings,
        verbose: bool,
        loaded: Option<&'a toml::Value>,
    ) -> Result<SectionWrite<'a>> {
        Ok(SectionWrite {
            name: "settings",
            full: tidy_floats(toml::Value::try_from(settings)?),
            defaults: tidy_floats(toml::Value::try_from(TomlSettings::default())?),
            verbose,
            keep: SETTINGS_ANCHOR,
            loaded,
            drop_empty: false,
            describe: None,
        })
    }

    fn hotkeys<'a>(
        hotkeys: &HotkeyConfig,
        verbose: bool,
        loaded: Option<&'a toml::Value>,
    ) -> Result<SectionWrite<'a>> {
        Ok(SectionWrite {
            name: "hotkeys",
            full: toml::Value::try_from(hotkeys.to_toml_map(true))?,
            defaults: toml::Value::try_from(HotkeyConfig::default().to_toml_map(true))?,
            verbose,
            keep: &[],
            loaded,
            drop_empty: false,
            describe: None,
        })
    }

    fn views<'a>(
        views: &TomlViewPreferences,
        verbose: bool,
        loaded: Option<&'a toml::Value>,
    ) -> Result<SectionWrite<'a>> {
        Ok(SectionWrite {
            name: "views",
            full: tidy_floats(toml::Value::try_from(views)?),
            defaults: tidy_floats(toml::Value::try_from(TomlViewPreferences::default())?),
            verbose,
            keep: &[],
            loaded,
            drop_empty: false,
            describe: None,
        })
    }

    fn visualizer<'a>(
        visualizer: &VisualizerConfig,
        verbose: bool,
        loaded: Option<&'a toml::Value>,
    ) -> Result<SectionWrite<'a>> {
        Ok(SectionWrite {
            name: "visualizer",
            full: tidy_floats(toml::Value::try_from(visualizer)?),
            defaults: tidy_floats(toml::Value::try_from(VisualizerConfig::default())?),
            verbose,
            keep: &[],
            loaded,
            drop_empty: true,
            describe: None,
        })
    }

    /// Put the section in `doc`, key by key. A key memory holds is written
    /// where the file has it (its comments and place stay), or goes when it
    /// is back at its default outside verbose; a key it holds as the file
    /// does is left as written; a key nokkvi doesn't know stays, unless
    /// `config_format::KEY_CHANGES` retired it. A section the file lacks is
    /// written whole.
    ///
    /// `unloaded_edit` says the file holds an edit from outside that memory
    /// has not loaded: what memory holds for the keys the app did not touch
    /// is then older than the file, so only the keys the app changed since
    /// `loaded` are written and the rest stands as the file has it (the
    /// reload that follows brings it in).
    fn write_into(&self, doc: &mut DocumentMut, unloaded_edit: bool) -> Result<()> {
        let loaded = self.loaded.filter(|_| unloaded_edit);
        let described = self
            .describe
            .filter(|(path, _)| !has_path(doc, self.name, path));
        match doc.get_mut(self.name) {
            Some(section) if section.is_table_like() => {
                let inline = section.is_inline_table();
                let on_file = item_value(section);
                let Some(table) = section.as_table_like_mut() else {
                    anyhow::bail!("[{}] is not a table", self.name);
                };
                let patch = Patch {
                    verbose: self.verbose,
                    keep: self.keep,
                };
                patch.table(
                    table,
                    inline,
                    &self.full,
                    Some(&self.defaults),
                    on_file.as_ref(),
                    loaded,
                )?;
                for key in crate::services::config_format::dropped_in(
                    self.name,
                    crate::services::config_format::KEY_CHANGES,
                ) {
                    if crate::services::config_format::remove_path(table, key) {
                        debug!(" [TOML I/O] Dropped retired [{}] {key}", self.name);
                    }
                }
                if self.drop_empty && table.is_empty() {
                    doc.remove(self.name);
                } else if let Some(section) = doc.get_mut(self.name) {
                    hide_a_bare_header(section);
                }
            }
            Some(_) | None => {
                let whole = if self.verbose {
                    Some(self.full.clone())
                } else {
                    pruned(&self.full, Some(&self.defaults), self.keep)
                };
                match whole {
                    Some(whole) => insert_section(doc, self.name, &whole)?,
                    None if self.drop_empty => {
                        doc.remove(self.name);
                    }
                    None => {
                        insert_section(doc, self.name, &toml::Value::Table(toml::Table::new()))?;
                    }
                }
            }
        }
        if let Some((path, text)) = described {
            describe_key(doc, self.name, path, text);
        }
        if unloaded_edit && loaded.is_some() {
            debug!(
                " [TOML I/O] [{}] was edited from outside: wrote only the keys changed here",
                self.name
            );
        }
        Ok(())
    }
}

/// How a write treats the keys it knows.
struct Patch {
    /// Every key is written, the defaults too.
    verbose: bool,
    /// Keys at the section's top that are written even at their default.
    keep: &'static [&'static str],
}

impl Patch {
    /// Patch `on_file` (a table, or an inline one when `inline`) to hold
    /// `now`. `defaults` is the same table at its defaults, `file` what
    /// `on_file` holds as data, and `loaded` (set only over an unloaded edit)
    /// what memory held at the last load or write: a key that reads as it
    /// did then is left to the file. A table that both sides hold as a table
    /// is patched inside, so a hand edit or a comment in `[visualizer.bars]`
    /// stays.
    fn table(
        &self,
        on_file: &mut dyn toml_edit::TableLike,
        inline: bool,
        now: &toml::Value,
        defaults: Option<&toml::Value>,
        file: Option<&toml::Value>,
        loaded: Option<&toml::Value>,
    ) -> Result<()> {
        let keys: std::collections::BTreeSet<&String> = [Some(now), loaded]
            .into_iter()
            .flatten()
            .filter_map(toml::Value::as_table)
            .flat_map(toml::Table::keys)
            .collect();
        for key in keys {
            let target = now.get(key);
            if let Some(loaded) = loaded
                && target == loaded.get(key)
            {
                continue;
            }
            let Some(value) = target else {
                on_file.remove(key);
                continue;
            };
            let default = defaults.and_then(|d| d.get(key));
            let file_value = file.and_then(|f| f.get(key));
            if value.is_table()
                && let Some(item) = on_file.get_mut(key)
                && item.is_table_like()
            {
                let child_inline = inline || item.is_inline_table();
                if let Some(child) = item.as_table_like_mut() {
                    let nested = Self {
                        verbose: self.verbose,
                        keep: &[],
                    };
                    nested.table(
                        child,
                        child_inline,
                        value,
                        default,
                        file_value,
                        loaded.and_then(|l| l.get(key)),
                    )?;
                    if child.is_empty() && !self.verbose {
                        on_file.remove(key);
                    } else if let Some(item) = on_file.get_mut(key) {
                        hide_a_bare_header(item);
                    }
                }
                continue;
            }
            let want = if self.verbose || self.keep.contains(&key.as_str()) {
                Some(value.clone())
            } else {
                pruned(value, default, &[])
            };
            match want {
                None => {
                    on_file.remove(key);
                }
                Some(want) if file_value == Some(&want) => {}
                Some(want) => set_key_keeping_comments(on_file, inline, key, key_item(key, &want)?),
            }
        }
        Ok(())
    }
}

/// `value` with every float that came from an `f32` field written as that
/// `f32` prints (`0.6`, not `0.6000000238418579`). A float that doesn't
/// survive the trip through `f32` exactly is an `f64` and stays as it is. A
/// file's `0.6` then compares equal to memory's and is left as written.
pub(crate) fn tidy_floats(value: toml::Value) -> toml::Value {
    match value {
        toml::Value::Float(x) => {
            let narrow = x as f32;
            if f64::from(narrow) == x
                && let Ok(short) = narrow.to_string().parse::<f64>()
            {
                return toml::Value::Float(short);
            }
            toml::Value::Float(x)
        }
        toml::Value::Array(items) => {
            toml::Value::Array(items.into_iter().map(tidy_floats).collect())
        }
        toml::Value::Table(table) => toml::Value::Table(
            table
                .into_iter()
                .map(|(key, value)| (key, tidy_floats(value)))
                .collect(),
        ),
        other @ (toml::Value::String(_)
        | toml::Value::Integer(_)
        | toml::Value::Boolean(_)
        | toml::Value::Datetime(_)) => other,
    }
}

/// Print no header for a table that holds only other tables and has no
/// comment above it: a sparse save that empties `[visualizer]` around the
/// old `[visualizer.bars.dark]` palette left two empty headers standing.
/// `toml_edit` prints an implicit table's header again once it holds a value.
fn hide_a_bare_header(item: &mut Item) {
    let Item::Table(table) = item else {
        return;
    };
    let only_tables = !table.is_empty()
        && table
            .iter()
            .all(|(_, child)| child.is_table() || child.is_array_of_tables());
    let commented = table
        .decor()
        .prefix()
        .and_then(toml_edit::RawString::as_str)
        .is_some_and(|prefix| prefix.contains('#'));
    if only_tables && !commented {
        table.set_implicit(true);
    }
}

/// `value` without what equals `defaults`: `None` for a value at its default
/// or a table left empty. Tables are pruned inside; `keep` names top-level
/// keys that stay at their default.
fn pruned(
    value: &toml::Value,
    defaults: Option<&toml::Value>,
    keep: &[&str],
) -> Option<toml::Value> {
    let toml::Value::Table(table) = value else {
        return (defaults != Some(value)).then(|| value.clone());
    };
    let defaults = defaults.and_then(toml::Value::as_table);
    let kept: toml::Table = table
        .iter()
        .filter_map(|(key, value)| {
            if keep.contains(&key.as_str()) {
                return Some((key.clone(), value.clone()));
            }
            pruned(value, defaults.and_then(|d| d.get(key)), &[]).map(|v| (key.clone(), v))
        })
        .collect();
    (!kept.is_empty()).then_some(toml::Value::Table(kept))
}

/// What `item` holds, as data (comments and layout gone).
fn item_value(item: &Item) -> Option<toml::Value> {
    let mut alone = DocumentMut::new();
    alone.insert("item", item.clone());
    let mut table: toml::Table = toml::from_str(&alone.to_string()).ok()?;
    table.remove("item")
}

/// Whether `doc` has the dotted `path` inside `section`.
fn has_path(doc: &DocumentMut, section: &str, path: &str) -> bool {
    let mut item = doc.get(section);
    for part in path.split('.') {
        item = item.and_then(Item::as_table_like).and_then(|t| t.get(part));
    }
    item.is_some()
}

/// Put `text` as a `# ` comment above the key at `path` inside `section`.
fn describe_key(doc: &mut DocumentMut, section: &str, path: &str, text: &str) {
    let (parents, leaf) = path.rsplit_once('.').map_or(("", path), |(p, l)| (p, l));
    let mut table = doc.get_mut(section).and_then(Item::as_table_like_mut);
    for part in parents.split('.').filter(|p| !p.is_empty()) {
        table = table
            .and_then(|t| t.get_mut(part))
            .and_then(Item::as_table_like_mut);
    }
    if let Some(mut key) = table.and_then(|t| t.key_mut(leaf)) {
        let prefix: String = text.lines().map(|line| format!("# {line}\n")).collect();
        key.leaf_decor_mut().set_prefix(prefix);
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
        crate::services::config_format::stamp(doc, crate::services::config_format::KEY_CHANGES);
        Ok(())
    })
}

/// Give a config.toml without `[settings]` the section as `live` has it, for a
/// writer of one key: a section holding that key alone would say that every
/// other one is as it was before new installs got their own look. The same goes
/// for `[visualizer]`, which would stay out for good once `[settings]` is
/// there. A file that has `[settings]` is left alone.
pub fn ensure_settings_section(
    config_path: &std::path::Path,
    live: &crate::types::player_settings::LivePlayerSettings,
) -> Result<()> {
    let content = match std::fs::read_to_string(config_path) {
        Ok(content) => content,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e).context("Failed to read config.toml"),
    };
    let on_file = parse_config(&content)?;
    if on_file.get("settings").is_some() {
        return Ok(());
    }
    let settings = TomlSettings::from_player_settings_with_existing(live, None);
    let verbose = live.verbose_config == crate::types::player_settings::VerboseConfig::On;
    let mut sections = vec![SectionWrite::settings(&settings, verbose, None)?];
    if on_file.get("visualizer").is_none() {
        sections.push(SectionWrite::visualizer(&live.visualizer, verbose, None)?);
    }
    write_sections(config_path, &sections)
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

/// Write the `[visualizer]` section to config.toml, preserving all other
/// content: what nokkvi doesn't model there (the old color palettes) and every
/// comment stay. `describe` puts a `# description` above one key (its dotted
/// path inside the section) when this write adds it. `loaded` and the return
/// value as for [`write_toml_settings`].
pub fn write_toml_visualizer(
    config_path: &std::path::Path,
    visualizer: &VisualizerConfig,
    verbose: bool,
    loaded: Option<&toml::Value>,
    describe: Option<(&str, &str)>,
) -> Result<toml::Value> {
    let mut section = SectionWrite::visualizer(visualizer, verbose, loaded)?;
    section.describe = describe;
    write_sections(config_path, std::slice::from_ref(&section))?;
    Ok(section.full)
}

/// `[settings]` keeps this key even at its default, as the section's anchor:
/// a fully-default `[settings]` would otherwise strip to nothing, drop the
/// section, and re-trigger the full-dump migration (`needs_migration` in
/// `SettingsManager::new`) on next launch.
const SETTINGS_ANCHOR: &[&str] = &["verbose_config"];

/// `[settings]` as a write of the whole section leaves it outside Verbose On:
/// pruned of defaults (all but the anchor).
#[cfg(test)]
fn settings_value(settings: &TomlSettings) -> Result<toml::Value> {
    let full = toml::Value::try_from(settings)?;
    let defaults = toml::Value::try_from(TomlSettings::default())?;
    Ok(pruned(&full, Some(&defaults), SETTINGS_ANCHOR)
        .unwrap_or_else(|| toml::Value::Table(toml::Table::new())))
}

/// `[views]` as a write of the whole section leaves it. No anchor is needed:
/// the migration gate keys on `[settings]`, so an all-default (empty)
/// `[views]` reads back as the default without re-triggering anything.
#[cfg(test)]
fn views_value(views: &TomlViewPreferences) -> Result<toml::Value> {
    let full = toml::Value::try_from(views)?;
    let defaults = toml::Value::try_from(TomlViewPreferences::default())?;
    Ok(pruned(&full, Some(&defaults), &[])
        .unwrap_or_else(|| toml::Value::Table(toml::Table::new())))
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

/// Write `[settings]`, `[hotkeys]`, `[views]` and, when given, `[visualizer]`
/// in one edit of config.toml (the migration, and a change of
/// `verbose_config`). `loaded` and the return value as for
/// [`write_toml_settings`], for all four.
pub fn write_all_toml_sections(
    config_path: &std::path::Path,
    sections: AllSections<'_>,
    loaded: &SectionImages,
) -> Result<SectionImages> {
    let AllSections {
        settings,
        hotkeys,
        views,
        visualizer,
        verbose,
        clear_visualizer_comments,
    } = sections;
    let writes = [
        SectionWrite::settings(settings, verbose, loaded.settings.as_ref())?,
        SectionWrite::hotkeys(hotkeys, verbose, loaded.hotkeys.as_ref())?,
        SectionWrite::views(views, verbose, loaded.views.as_ref())?,
    ];
    let visualizer = visualizer
        .map(|v| SectionWrite::visualizer(v, verbose, loaded.visualizer.as_ref()))
        .transpose()?;
    crate::utils::paths::edit_config_doc_from_memory(config_path, |doc, unloaded_edit| {
        for section in writes.iter().chain(&visualizer) {
            section.write_into(doc, unloaded_edit)?;
        }
        if visualizer.is_some() && clear_visualizer_comments {
            clear_section_comments(doc, "visualizer")?;
        }
        crate::services::config_format::stamp(doc, crate::services::config_format::KEY_CHANGES);
        debug!(" [TOML I/O] Wrote every section of config.toml");
        Ok(())
    })?;
    let [settings, hotkeys, views] = writes;
    Ok(SectionImages {
        settings: Some(settings.full),
        hotkeys: Some(hotkeys.full),
        views: Some(views.full),
        visualizer: visualizer.map_or_else(|| loaded.visualizer.clone(), |v| Some(v.full)),
    })
}

/// What [`write_all_toml_sections`] writes.
pub struct AllSections<'a> {
    pub settings: &'a TomlSettings,
    pub hotkeys: &'a HotkeyConfig,
    pub views: &'a TomlViewPreferences,
    /// `None` leaves `[visualizer]` as the file has it (the startup
    /// migration of someone's settings, which only exports what redb holds).
    pub visualizer: Option<&'a VisualizerConfig>,
    pub verbose: bool,
    /// The `Clean` mode: the comments inside `[visualizer]` go too (the
    /// `# description` lines nokkvi adds above the keys it writes there).
    pub clear_visualizer_comments: bool,
}

/// Remove every comment inside `section` while keeping its keys and values,
/// what nokkvi doesn't model included. The section is round-tripped through
/// the plain `toml::Value` model, which carries no comments; what sits above
/// its header (a user's comment, the blank line before it) stays, and so does
/// every other section.
fn clear_section_comments(doc: &mut DocumentMut, section: &str) -> Result<()> {
    let Some(item) = doc.get(section) else {
        return Ok(());
    };
    let header = item.as_table().and_then(|t| t.decor().prefix()).cloned();
    let Some(value) = item_value(item) else {
        anyhow::bail!("[{section}] could not be read back to clear its comments");
    };
    let clean: DocumentMut =
        toml::to_string_pretty(&toml::Table::from_iter([(section.to_owned(), value)]))
            .with_context(|| format!("serialize comment-free [{section}]"))?
            .parse()
            .with_context(|| format!("parse comment-free [{section}]"))?;
    if let Some(clean) = clean.get(section) {
        let place = doc
            .get(section)
            .and_then(Item::as_table)
            .and_then(toml_edit::Table::position);
        let mut item = clean.clone();
        follow_the_parent(&mut item);
        if let Item::Table(table) = &mut item {
            table.set_position(place);
            if let Some(prefix) = header {
                table.decor_mut().set_prefix(prefix);
            }
        }
        doc.insert(section, item);
    }
    Ok(())
}

#[cfg(test)]
mod tests {

    // -- Sparse-config (verbose-off) pruning --------------------------------
    //
    // These exercise the pure `settings_value` / `views_value` helpers (no I/O)
    // a write with Verbose Config off prunes like. The companion round-trip exactness
    // guard lives in `toml_settings::tests::empty_table_deserializes_to_struct_default`.

    #[test]
    fn sparse_default_settings_keeps_only_verbose_config_anchor() {
        use crate::types::toml_settings::TomlSettings;
        let v = super::settings_value(&TomlSettings::default()).expect("settings_value");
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

    /// Verbose Config On writes every key with its default, into a file that
    /// has no `[settings]` yet and into one that has a few keys of it.
    #[test]
    fn verbose_settings_keeps_every_key() {
        use crate::types::toml_settings::TomlSettings;
        let _guard = crate::utils::paths::INTERNAL_WRITE_TEST_LOCK.lock();
        let every_key = toml::Table::try_from(TomlSettings::default()).expect("a table");
        assert!(every_key.len() > 50, "{}", every_key.len());
        for before in ["", "[settings]\nauto_follow_playing = false\n"] {
            let dir = tempfile::tempdir().expect("tempdir");
            let path = dir.path().join("config.toml");
            std::fs::write(&path, before).expect("seed");
            super::write_toml_settings(&path, &TomlSettings::default(), true, None).expect("write");
            let written: toml::Table =
                toml::from_str(&std::fs::read_to_string(&path).expect("read")).expect("parse");
            let settings = written["settings"].as_table().expect("[settings]");
            let missing: Vec<&String> = every_key
                .keys()
                .filter(|key| !settings.contains_key(*key))
                .collect();
            assert!(missing.is_empty(), "over {before:?}: {missing:?} left out");
        }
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
        let sparse = super::settings_value(&s).expect("sparse");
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
        let empty = super::views_value(&TomlViewPreferences::default()).expect("views");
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
        let sparse = super::views_value(&v).expect("views");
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

        let broken: toml::Value = toml::from_str("views = 5\nvisualizer = \"loud\"\n").unwrap();
        let sections = super::sections_from_value(&broken, &Default::default());
        assert!(sections.visualizer.is_none());
        assert_eq!(
            sections.malformed,
            vec![super::TomlSection::Views, super::TomlSection::Visualizer]
        );
    }

    /// A name in `library_lists` that is no view's is told once for the whole
    /// list, with the names there are. A list with none says nothing.
    #[test]
    fn a_misspelt_view_in_library_lists_is_told() {
        use crate::types::{library_lists::LibraryList, name_set::Named};
        let told = |lists: &str| {
            let text = format!("[settings]\nlibrary_lists = {lists}\n");
            super::unknown_lists(&toml::from_str(&text).unwrap())
        };
        assert_eq!(told(r#"["albums", "playlist_editor"]"#), None);
        assert_eq!(told("[]"), None);
        assert_eq!(
            told(r#""albums""#),
            None,
            "told as a value that can't be read"
        );
        assert_eq!(super::unknown_lists(&toml::from_str("").unwrap()), None);

        let line = told(r#"["Albums", "songs", "podcasts"]"#).expect("a line");
        assert!(line.contains(r#""Albums", "podcasts""#), "{line}");
        assert!(!line.contains(r#""songs""#), "{line}");
        for list in LibraryList::ALL {
            assert!(line.contains(list.key()), "{line}");
        }
    }

    /// A launch names every value it left out, in all four sections: the next
    /// save writes over them.
    #[test]
    fn a_launch_names_the_values_it_left_out() {
        let notice = |text: &str| {
            let doc: toml::Value = toml::from_str(text).unwrap();
            super::sections_from_value(&doc, &Default::default()).load_notice()
        };
        assert_eq!(notice("[settings]\nstart_view = \"Queue\"\n"), None);
        let named = notice(
            "views = 5\n[settings]\nseek_step_secs = \"ten\"\n\
             [visualizer.bars]\nled_bars = \"many\"\n",
        )
        .expect("three to name");
        for what in [
            "[views]",
            "[settings] seek_step_secs",
            "[visualizer] bars.led_bars",
        ] {
            assert!(named.contains(what), "{what}: {named}");
        }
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

    /// The same for `[visualizer]`, one table deeper too: read whole, one bad
    /// value left the defaults in memory at startup, and the next write put
    /// those over everything else the section held.
    #[test]
    fn a_bad_visualizer_value_costs_that_value_only() {
        let doc: toml::Value = toml::from_str(
            "[visualizer]\nopacity = 0.5\ncard_height_percent = \"70%\"\n\n\
             [visualizer.bars]\nmax_bars = 24\ntrails = \"long\"\n\n\
             [visualizer.lines]\nhorizon = true\n\n\
             [visualizer.scope]\nradius = []\n",
        )
        .unwrap();
        let mut current = super::CurrentSections::default();
        current.visualizer.card_height_percent = 0.45;
        current.visualizer.bars.trails = 0.3;
        let sections = super::sections_from_value(&doc, &current);

        let read = sections.visualizer.as_ref().expect("[visualizer]");
        assert_eq!(read.opacity, 0.5);
        assert_eq!(read.bars.max_bars, 24);
        assert!(read.lines.horizon);
        assert_eq!(read.card_height_percent, 0.45, "keeps the current value");
        assert_eq!(read.bars.trails, 0.3, "keeps the current value");
        assert_eq!(read.scope, current.visualizer.scope);
        assert!(sections.malformed.is_empty());
        assert_eq!(
            sections.problems(),
            vec![
                "[visualizer] bars.trails",
                "[visualizer] card_height_percent",
                "[visualizer] scope.radius",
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
        let v = super::settings_value(&TomlSettings::default()).expect("settings_value");
        let tbl = v.as_table().expect("table");
        assert!(!tbl.contains_key("eq_mode"), "default mode pruned");
        assert!(!tbl.contains_key("eq_bands"), "empty band list pruned");

        let s = parametric_settings();
        let sparse = super::settings_value(&s).expect("sparse");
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
            &super::settings_value(&s).expect("value"),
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
            &super::settings_value(&back).expect("value"),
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
        let v = super::settings_value(&TomlSettings::default()).expect("settings_value");
        let tbl = v.as_table().expect("table");
        assert!(
            !tbl.contains_key("eq_profiles"),
            "empty profile list pruned"
        );

        let s = profile_settings();
        let sparse = super::settings_value(&s).expect("sparse");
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
            &super::settings_value(&s).expect("value"),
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
            &super::settings_value(&back).expect("value"),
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

            // Over a file memory matches, every key reads as memory holds it,
            // and the note stays above its key.
            let mut doc: DocumentMut = file.parse().expect("parse");
            write.write_into(&mut doc, false).expect("write");
            let on_file = settings_on_file(&doc);
            assert_eq!(on_file.artwork_cover, ArtworkCover::HideInTheater);
            assert_eq!(on_file.pane_layout, "row(40, main, queue)");
            assert!(
                doc.to_string()
                    .contains("# my own note\nartwork_cover = \"hide_in_theater\""),
                "{doc}"
            );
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

    // ══════════════════════════════════════════════════════════════════
    //  An everyday save, over a file memory matches
    // ══════════════════════════════════════════════════════════════════

    mod a_save_patches_by_key {
        use toml_edit::DocumentMut;

        use super::super::{SectionWrite, write_sections};
        use crate::types::toml_settings::TomlSettings;

        fn image(settings: &TomlSettings) -> toml::Value {
            toml::Value::try_from(settings).expect("serialize [settings]")
        }

        fn saved(file: &str, now: &TomlSettings, verbose: bool) -> String {
            let mut doc: DocumentMut = file.parse().expect("parse");
            SectionWrite::settings(now, verbose, Some(&image(&TomlSettings::default())))
                .expect("section")
                .write_into(&mut doc, false)
                .expect("write");
            doc.to_string()
        }

        fn moved_layout() -> TomlSettings {
            TomlSettings {
                pane_layout: "row(40, main, queue)".to_string(),
                ..TomlSettings::default()
            }
        }

        /// A key this build doesn't know (one a newer nokkvi wrote, or a hand
        /// note) stays, with its comments. A save replaced the whole section
        /// until 2026-12-12, so an older nokkvi deleted every newer key.
        #[test]
        fn a_key_it_does_not_know_stays_with_its_comments() {
            let file = "[settings]\n# from a newer nokkvi\nfuture_key = 5 # keep me\nverbose_config = \"clean\"\n";
            let text = saved(file, &moved_layout(), false);
            assert!(
                text.contains("# from a newer nokkvi\nfuture_key = 5 # keep me\n"),
                "{text}"
            );
            assert!(
                text.contains("pane_layout = \"row(40, main, queue)\""),
                "{text}"
            );
        }

        /// A key the save leaves as it is keeps its place, its comments and
        /// how it was written.
        #[test]
        fn an_unchanged_key_is_left_as_written() {
            let now = TomlSettings {
                start_view: "Albums".to_string(),
                ..moved_layout()
            };
            let file = "[settings]\n# where I start\nstart_view   =   \"Albums\"   # mine\nverbose_config = \"clean\"\n";
            let text = saved(file, &now, false);
            assert!(
                text.starts_with(
                    "[settings]\n# where I start\nstart_view   =   \"Albums\"   # mine\nverbose_config = \"clean\"\n"
                ),
                "{text}"
            );
        }

        /// A section written inline stays inline.
        #[test]
        fn an_inline_section_stays_inline() {
            let file = "settings = { future_key = 5, verbose_config = \"clean\" }\n";
            let text = saved(file, &moved_layout(), false);
            assert!(text.starts_with("settings = {"), "{text}");
            assert!(text.contains("future_key = 5"), "{text}");
            assert!(
                text.contains("pane_layout = \"row(40, main, queue)\""),
                "{text}"
            );
            assert!(!text.contains("[settings]"), "{text}");
        }

        /// Outside verbose, a key back at its default goes; the anchor stays.
        #[test]
        fn a_key_back_at_its_default_goes() {
            let file = "[settings]\nstart_view = \"Albums\"\nverbose_config = \"clean\"\n";
            let text = saved(file, &TomlSettings::default(), false);
            assert_eq!(text, "[settings]\nverbose_config = \"clean\"\n");
        }

        /// A retired key goes on the next save (`config_format::KEY_CHANGES`).
        #[test]
        fn a_retired_key_goes() {
            let file = "[settings]\nnav_harbour_at_start = true\nverbose_config = \"clean\"\n";
            let text = saved(file, &TomlSettings::default(), false);
            assert!(!text.contains("nav_harbour_at_start"), "{text}");
        }

        /// A one-key write into a file without `[settings]` starts from what is
        /// on screen, so the next launch looks the same; a section that is
        /// there stays as written.
        #[test]
        fn a_section_made_for_one_key_holds_the_look_on_screen() {
            let _guard = crate::utils::paths::INTERNAL_WRITE_TEST_LOCK.lock();
            let dir = tempfile::TempDir::new().expect("tempdir");
            let path = dir.path().join("config.toml");
            let live = crate::services::settings_tables::shipped_live_settings();

            std::fs::write(&path, "theme = \"svalbard\"\n").expect("seed");
            super::super::ensure_settings_section(&path, &live).expect("write");
            let text = std::fs::read_to_string(&path).expect("read");
            assert!(text.starts_with("theme = \"svalbard\"\n"), "{text}");
            let doc: toml::Table = toml::from_str(&text).expect("parse");
            let read: TomlSettings = doc["settings"].clone().try_into().expect("settings");
            assert_eq!(read.pane_layout, live.pane_layout);
            assert_eq!(read.rounded_mode, live.rounded_mode);
            let bars: crate::types::visualizer_config::VisualizerConfig =
                doc["visualizer"].clone().try_into().expect("bars");
            assert_eq!(bars, live.visualizer);

            // A `[visualizer]` of theirs is not written over.
            let theirs = "[visualizer]\nopacity = 0.4\n";
            std::fs::write(&path, theirs).expect("seed");
            super::super::ensure_settings_section(&path, &live).expect("write");
            let text = std::fs::read_to_string(&path).expect("read");
            let doc: toml::Table = toml::from_str(&text).expect("parse");
            assert_eq!(doc["visualizer"].as_table().map(toml::Table::len), Some(1));

            let theirs = "[settings]\nseek_step_secs = 12\n";
            std::fs::write(&path, theirs).expect("seed");
            super::super::ensure_settings_section(&path, &live).expect("write");
            assert_eq!(std::fs::read_to_string(&path).expect("read"), theirs);
        }

        /// Every save stamps the file with the format it follows, and never
        /// lowers a newer file's stamp.
        #[test]
        fn a_save_stamps_the_format() {
            let _guard = crate::utils::paths::INTERNAL_WRITE_TEST_LOCK.lock();
            let dir = tempfile::TempDir::new().expect("tempdir");
            let path = dir.path().join("config.toml");
            std::fs::write(&path, "theme = \"svalbard\"\n").expect("seed");
            let write = SectionWrite::settings(&moved_layout(), false, None).expect("section");
            write_sections(&path, std::slice::from_ref(&write)).expect("write");
            let text = std::fs::read_to_string(&path).expect("read");
            let format = crate::services::config_format::CONFIG_FORMAT;
            assert!(
                text.starts_with(&format!("theme = \"svalbard\"\nconfig_format = {format}\n")),
                "{text}"
            );

            std::fs::write(&path, "config_format = 7\n").expect("seed");
            write_sections(&path, std::slice::from_ref(&write)).expect("write");
            let text = std::fs::read_to_string(&path).expect("read");
            assert!(text.starts_with("config_format = 7\n"), "{text}");
        }
    }

    // ══════════════════════════════════════════════════════════════════
    //  [visualizer] through the same writer
    // ══════════════════════════════════════════════════════════════════

    mod visualizer_section {
        use toml_edit::{DocumentMut, Item};

        use super::super::{AllSections, SectionImages, SectionWrite, write_all_toml_sections};
        use crate::types::{
            hotkey_config::HotkeyConfig, toml_settings::TomlSettings,
            toml_views::TomlViewPreferences, visualizer_config::VisualizerConfig,
        };

        fn written(file: &str, visualizer: &VisualizerConfig, verbose: bool) -> DocumentMut {
            let mut doc: DocumentMut = file.parse().expect("parse");
            SectionWrite::visualizer(visualizer, verbose, None)
                .expect("section")
                .write_into(&mut doc, false)
                .expect("write");
            doc
        }

        fn visualizer_in(doc: &DocumentMut) -> VisualizerConfig {
            let value: toml::Value = toml::from_str(&doc.to_string()).expect("parses");
            value
                .get("visualizer")
                .cloned()
                .map_or_else(VisualizerConfig::default, |v| v.try_into().expect("reads"))
        }

        /// The default `[visualizer]` section with every value in it swapped
        /// for one that is no default.
        fn visualizer_with_nothing_at_its_default() -> String {
            fn change(table: &mut dyn toml_edit::TableLike) {
                for (_, item) in table.iter_mut() {
                    if let Some(inner) = item.as_table_like_mut() {
                        change(inner);
                    } else {
                        *item = toml_edit::value("changed");
                    }
                }
            }
            let mut section: DocumentMut = toml::to_string_pretty(&VisualizerConfig::default())
                .expect("serialize")
                .parse()
                .expect("parse");
            change(section.as_table_mut());
            let mut doc = DocumentMut::new();
            doc.insert("visualizer", Item::Table(section.as_table().clone()));
            doc.to_string()
        }

        /// Restore Defaults: every visualizer setting goes back, the per-mode
        /// tables (bars, lines, scope, milkdrop) as well as the general keys,
        /// in every verbose mode.
        #[test]
        fn restore_defaults_resets_every_mode() {
            for verbose in [false, true] {
                let doc = written(
                    &visualizer_with_nothing_at_its_default(),
                    &VisualizerConfig::default(),
                    verbose,
                );
                assert!(!doc.to_string().contains("changed"), "still set:\n{doc}");
                assert_eq!(visualizer_in(&doc), VisualizerConfig::default());
            }
        }

        const LOOK: &str = "\
[settings]
volume = 1

# my look
[visualizer]
# how much it bounces
monstercat = 3.0

[visualizer.bars]
# wide ones
bar_width_max = 40

[visualizer.bars.dark]
border_color = \"#1d2021\"

[visualizer.lines.light]
border_color = \"#fbf1c7\"

[radio_scrobble]
lastfm_username = \"me\"
";

        /// What nokkvi doesn't model (the old color palettes), the comment
        /// above the section and the other sections stay through a reset. A
        /// key back at its default goes outside verbose, as in every save.
        #[test]
        fn restore_defaults_keeps_colors_comments_and_other_sections() {
            let text = written(LOOK, &VisualizerConfig::default(), false).to_string();
            for kept in [
                "[settings]\nvolume = 1\n",
                "# my look\n[visualizer]\n",
                "[visualizer.bars.dark]\nborder_color = \"#1d2021\"\n",
                "[visualizer.lines.light]\nborder_color = \"#fbf1c7\"\n",
                "[radio_scrobble]\nlastfm_username = \"me\"\n",
            ] {
                assert!(text.contains(kept), "{kept:?} is gone:\n{text}");
            }
            assert!(!text.contains("monstercat"), "{text}");
            assert!(!text.contains("bar_width_max"), "{text}");
        }

        /// Verbose writes every key, so a reset sets each where it stands and
        /// the comments above them stay.
        #[test]
        fn a_verbose_reset_keeps_each_key_where_it_stands() {
            let defaults = VisualizerConfig::default();
            let text = written(LOOK, &defaults, true).to_string();
            assert!(
                text.contains(&format!(
                    "# how much it bounces\nmonstercat = {:?}\n",
                    defaults.monstercat
                )),
                "{text}"
            );
            assert!(
                text.contains(&format!(
                    "# wide ones\nbar_width_max = {:?}\n",
                    defaults.bars.bar_width_max
                )),
                "{text}"
            );
            assert!(text.contains("[visualizer.bars.dark]"), "{text}");
        }

        /// A table left holding only other tables prints no header of its own:
        /// a reset over the old palettes leaves `[visualizer.bars.dark]`, not
        /// an empty `[visualizer]` and `[visualizer.bars]` above it. A header
        /// with a comment above it stays, comment and all.
        #[test]
        fn a_table_left_with_only_tables_prints_no_empty_header() {
            let file = "[visualizer]\nopacity = 0.5\n\n[visualizer.bars]\nbar_width_max = 40\n\n[visualizer.bars.dark]\nborder_color = \"#1d2021\"\n";
            let text = written(file, &VisualizerConfig::default(), false).to_string();
            // The blank line is the palette header's own separator.
            assert_eq!(
                text.trim_start(),
                "[visualizer.bars.dark]\nborder_color = \"#1d2021\"\n"
            );

            let text = written(
                &format!("# mine\n{file}"),
                &VisualizerConfig::default(),
                false,
            )
            .to_string();
            assert!(text.starts_with("# mine\n[visualizer]\n"), "{text}");
            assert!(!text.contains("[visualizer.bars]\n"), "{text}");
        }

        /// `bars = 3` makes the whole section unreadable, so every setting in
        /// it runs at its default already: the reset clears the bad value too.
        #[test]
        fn restore_defaults_clears_a_value_of_the_wrong_shape() {
            for broken in ["[visualizer]\nbars = 3\n", "visualizer = 3\n"] {
                let doc = written(broken, &VisualizerConfig::default(), false);
                assert!(!doc.to_string().contains('3'), "still there:\n{doc}");
            }
        }

        /// A mode table written inline (`bars = { .. }`) stays inline.
        #[test]
        fn an_inline_mode_table_stays_inline() {
            let mut visualizer = VisualizerConfig::default();
            visualizer.bars.bar_width_max = 30.0;
            let file = "[visualizer]\nbars = { bar_width_max = 40, mine = 1 }\n";
            let doc = written(file, &visualizer, false);
            let text = doc.to_string();
            assert!(!text.contains("[visualizer.bars]"), "{text}");
            assert!(text.contains("mine = 1"), "{text}");
            assert!((visualizer_in(&doc).bars.bar_width_max - 30.0).abs() < f32::EPSILON);
        }

        /// The global trails / echo moved into the mode tables: a save drops
        /// the old top-level keys and leaves the mode's own.
        #[test]
        fn the_old_global_trails_and_echo_go() {
            let mut visualizer = VisualizerConfig::default();
            visualizer.bars.trails = 0.6;
            let file =
                "[visualizer]\ntrails = 0.5\necho = 0.3\n\n[visualizer.bars]\ntrails = 0.6\n";
            let doc = written(file, &visualizer, false);
            let viz = doc["visualizer"].as_table_like().expect("[visualizer]");
            assert!(viz.get("trails").is_none(), "{doc}");
            assert!(viz.get("echo").is_none(), "{doc}");
            assert_eq!(doc["visualizer"]["bars"]["trails"].as_float(), Some(0.6));
        }

        /// A key this write adds gets its description above it; a key the
        /// file has keeps what it has.
        #[test]
        fn a_new_key_gets_its_description() {
            let mut visualizer = VisualizerConfig::default();
            visualizer.bars.bar_spacing = 7.0;
            let mut doc: DocumentMut = "[visualizer]\n".parse().expect("parse");
            let mut write = SectionWrite::visualizer(&visualizer, false, None).expect("section");
            write.describe = Some(("bars.bar_spacing", "Gap between bars\nin pixels"));
            write.write_into(&mut doc, false).expect("write");
            let text = doc.to_string();
            assert!(
                text.contains("# Gap between bars\n# in pixels\nbar_spacing = 7"),
                "{text}"
            );

            visualizer.bars.bar_spacing = 8.0;
            let mut write = SectionWrite::visualizer(&visualizer, false, None).expect("section");
            write.describe = Some(("bars.bar_spacing", "Another text"));
            write.write_into(&mut doc, false).expect("write");
            let text = doc.to_string();
            assert!(!text.contains("Another text"), "{text}");
            assert!(text.contains("# in pixels\nbar_spacing = 8"), "{text}");
        }

        /// Verbose On over a file with sections after `[visualizer]`: the
        /// mode tables print under their section, not after the next one
        /// (`follow_the_parent`; the old whole-section writer pasted them
        /// with another document's positions).
        #[test]
        fn verbose_on_prints_the_mode_tables_under_the_section() {
            let _guard = crate::utils::paths::INTERNAL_WRITE_TEST_LOCK.lock();
            let dir = tempfile::TempDir::new().expect("tempdir");
            let path = dir.path().join("config.toml");
            std::fs::write(
                &path,
                "[settings]\nverbose_config = \"on\"\n\n[visualizer]\nopacity = 0.5\n\n[hotkeys]\n\n[views]\n",
            )
            .expect("seed");
            let visualizer = VisualizerConfig {
                opacity: 0.5,
                ..VisualizerConfig::default()
            };
            write_all_toml_sections(
                &path,
                AllSections {
                    settings: &TomlSettings::default(),
                    hotkeys: &HotkeyConfig::default(),
                    views: &TomlViewPreferences::default(),
                    visualizer: Some(&visualizer),
                    verbose: true,
                    clear_visualizer_comments: false,
                },
                &SectionImages::default(),
            )
            .expect("write");
            let text = std::fs::read_to_string(&path).expect("read");
            let headers: Vec<&str> = text.lines().filter(|l| l.starts_with('[')).collect();
            let at = |h: &str| headers.iter().position(|x| *x == h).unwrap_or(usize::MAX);
            for mode in [
                "[visualizer.bars]",
                "[visualizer.lines]",
                "[visualizer.scope]",
                "[visualizer.milkdrop]",
            ] {
                assert!(
                    at("[visualizer]") < at(mode) && at(mode) < at("[hotkeys]"),
                    "{headers:?}"
                );
            }
        }

        /// `Clean` clears the comments inside `[visualizer]` and keeps every
        /// value, what nokkvi doesn't model included; a comment above the
        /// section and the other sections' comments stay. `Off` keeps them.
        #[test]
        fn clean_clears_the_visualizer_comments_only() {
            let _guard = crate::utils::paths::INTERNAL_WRITE_TEST_LOCK.lock();
            let dir = tempfile::TempDir::new().expect("tempdir");
            let path = dir.path().join("config.toml");
            let seed = "\
# my hand-written note
[settings]
verbose_config = \"clean\"

# section: visualizer tuning
[visualizer]
# auto comment on noise_reduction
noise_reduction = 0.42

[visualizer.palette]
# user palette
gradient = [\"#ff0000\", \"#00ff00\", \"#0000ff\"]
";
            let visualizer = VisualizerConfig {
                noise_reduction: 0.42,
                ..VisualizerConfig::default()
            };
            for clean in [false, true] {
                std::fs::write(&path, seed).expect("seed");
                write_all_toml_sections(
                    &path,
                    AllSections {
                        settings: &TomlSettings::default(),
                        hotkeys: &HotkeyConfig::default(),
                        views: &TomlViewPreferences::default(),
                        visualizer: Some(&visualizer),
                        verbose: false,
                        clear_visualizer_comments: clean,
                    },
                    &SectionImages::default(),
                )
                .expect("write");
                let text = std::fs::read_to_string(&path).expect("read");
                assert!(text.contains("# my hand-written note"), "{text}");
                assert!(
                    text.contains("# section: visualizer tuning\n[visualizer]"),
                    "{text}"
                );
                assert_eq!(text.contains("# auto comment"), !clean, "{text}");
                assert_eq!(text.contains("# user palette"), !clean, "{text}");
                let doc: DocumentMut = text.parse().expect("parses");
                assert_eq!(doc["visualizer"]["noise_reduction"].as_float(), Some(0.42));
                assert_eq!(
                    doc["visualizer"]["palette"]["gradient"]
                        .as_array()
                        .map(toml_edit::Array::len),
                    Some(3)
                );
            }
        }
    }
}
