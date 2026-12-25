//! What config.toml's format has been: a stamp of the newest format that
//! wrote the file, and one table of the keys that were renamed or retired.
//!
//! The section writers patch a section key by key and leave every key they
//! don't know alone (`toml_settings_io::SectionWrite`), so a key written by a
//! newer nokkvi survives an older one's saves. The flip side is that a key
//! nokkvi itself stopped reading would also stay forever: a retired key has to
//! be listed in [`KEY_CHANGES`] to go. A renamed key is listed there too: the
//! readers take the old key's value under the new name while the file has
//! only the old one, and the writers drop the old key.
//!
//! [`CONFIG_FORMAT`] goes up when an entry needs to know whether a file was
//! written before it (a rename's `since`); a retirement doesn't, since a
//! build that knows the key is retired drops it whatever wrote the file. The
//! writers keep the higher of the file's stamp and this build's, so an older
//! nokkvi saving over a newer file never stamps it back down.

use toml_edit::DocumentMut;

/// The format this build writes. 1: the stamp itself (2026-12-12). 2:
/// `list_row_height` (2026-12-24).
pub const CONFIG_FORMAT: i64 = 2;

/// The top-level key that holds the stamp.
pub const FORMAT_KEY: &str = "config_format";

/// What happened to a key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    /// Nothing reads it any more: the writers drop it.
    Retired,
    /// Only a table under this name is retired; a plain value of the same
    /// name is current (the old `[theme]` table beside today's
    /// `theme = "name"`).
    RetiredTable,
    /// Read under the new dotted name while the file has only the old one
    /// and was stamped below `since`; the writers drop the old key.
    RenamedTo { key: &'static str, since: i64 },
}

/// One entry: a dotted key from the file's top level (`settings.foo`,
/// `visualizer.trails`, `theme`) and what happened to it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyChange {
    pub key: &'static str,
    pub change: Change,
}

/// Every key config.toml held that this build no longer reads under that
/// name. A key taken out of `TomlSettings`, `HotkeyConfig`'s map,
/// `TomlViewPreferences` or `VisualizerConfig` belongs here in the same
/// commit, or it stays in every file that has it.
pub const KEY_CHANGES: &[KeyChange] = &[
    // The Queue's own row height, unreleased: one height for every list.
    KeyChange {
        key: "settings.queue_row_height",
        change: Change::RenamedTo {
            key: "settings.list_row_height",
            since: 2,
        },
    },
    // Harbour Button at Start, unreleased: the nav order replaced it
    // (b584c587, 2026-12-04).
    KeyChange {
        key: "settings.nav_harbour_at_start",
        change: Change::Retired,
    },
    // All Mode Keys, unreleased: Card Mode Keys (`player_bar_card_keys`)
    // replaced the switch.
    KeyChange {
        key: "settings.player_bar_card_mode_keys",
        change: Change::Retired,
    },
    // The old on/off normalization, read by a migration shim until
    // d3e5a9d1 (2026-04-26); `volume_normalization_mode` replaced it.
    KeyChange {
        key: "settings.volume_normalization",
        change: Change::Retired,
    },
    // The one-shot Fade to Next hotkey (d538ef16, 2026-07-04).
    KeyChange {
        key: "hotkeys.fade_to_next",
        change: Change::Retired,
    },
    // The global trails / echo moved into the per-mode sub-tables.
    KeyChange {
        key: "visualizer.trails",
        change: Change::Retired,
    },
    KeyChange {
        key: "visualizer.echo",
        change: Change::Retired,
    },
    // LED Segment Height in pixels gave way to a share of the bars' height
    // (`led_segment_height_percent`), which keeps the LED count at any
    // window size; a pixel count has no share to carry over.
    KeyChange {
        key: "visualizer.bars.led_segment_height",
        change: Change::Retired,
    },
    // Themes moved to their own files; config.toml names one with
    // `theme = "name"`.
    KeyChange {
        key: "theme",
        change: Change::RetiredTable,
    },
];

/// The stamp a parsed file carries: 0 for one written before the stamp.
pub fn format_of(doc: &toml::Value) -> i64 {
    doc.get(FORMAT_KEY)
        .and_then(toml::Value::as_integer)
        .unwrap_or(0)
}

/// Take each renamed key's value under its new name, in a parsed file about
/// to be read, where the file has only the old key and was written before the
/// rename. The old key stays (the readers ignore it); the next write drops it.
pub fn apply_renames(doc: &mut toml::Value, changes: &[KeyChange]) {
    let format = format_of(doc);
    for change in changes {
        let Change::RenamedTo { key: to, since } = change.change else {
            continue;
        };
        if format >= since || get_path(doc, to).is_some() {
            continue;
        }
        if let Some(value) = get_path(doc, change.key).cloned() {
            set_path(doc, to, value);
        }
    }
}

/// The keys inside `section` that a write of it drops: the retired ones and
/// the old names of renamed ones, relative to the section (`trails`).
pub fn dropped_in<'a>(
    section: &'a str,
    changes: &'a [KeyChange],
) -> impl Iterator<Item = &'a str> + 'a {
    changes.iter().filter_map(move |change| {
        let rest = change.key.strip_prefix(section)?.strip_prefix('.')?;
        match change.change {
            Change::Retired | Change::RenamedTo { .. } => Some(rest),
            // A table-only retirement inside a section has no entry yet.
            Change::RetiredTable => None,
        }
    })
}

/// Stamp `doc` with this build's format (never lowering a newer file's) and
/// drop the retired top-level tables. Every from-memory write runs it.
pub fn stamp(doc: &mut DocumentMut, changes: &[KeyChange]) {
    for change in changes {
        if change.change == Change::RetiredTable
            && !change.key.contains('.')
            && doc
                .get(change.key)
                .is_some_and(toml_edit::Item::is_table_like)
        {
            doc.remove(change.key);
            tracing::debug!(
                " [CONFIG FORMAT] Dropped the retired [{}] table",
                change.key
            );
        }
    }
    let on_file = doc
        .get(FORMAT_KEY)
        .and_then(toml_edit::Item::as_integer)
        .unwrap_or(0);
    if on_file < CONFIG_FORMAT {
        doc.insert(FORMAT_KEY, toml_edit::value(CONFIG_FORMAT));
    }
}

/// Remove the dotted `path` (relative to `table`) if it is there.
pub(crate) fn remove_path(table: &mut dyn toml_edit::TableLike, path: &str) -> bool {
    match path.split_once('.') {
        None => table.remove(path).is_some(),
        Some((head, rest)) => table
            .get_mut(head)
            .and_then(toml_edit::Item::as_table_like_mut)
            .is_some_and(|inner| remove_path(inner, rest)),
    }
}

fn get_path<'a>(doc: &'a toml::Value, path: &str) -> Option<&'a toml::Value> {
    path.split('.').try_fold(doc, |value, part| value.get(part))
}

fn set_path(doc: &mut toml::Value, path: &str, value: toml::Value) {
    let mut parts = path.split('.').peekable();
    let mut table = doc;
    while let Some(part) = parts.next() {
        let Some(inner) = table.as_table_mut() else {
            return;
        };
        if parts.peek().is_none() {
            inner.insert(part.to_owned(), value);
            return;
        }
        table = inner
            .entry(part.to_owned())
            .or_insert_with(|| toml::Value::Table(toml::Table::new()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RENAMED: &[KeyChange] = &[KeyChange {
        key: "settings.old_name",
        change: Change::RenamedTo {
            key: "settings.new_name",
            since: 2,
        },
    }];

    fn parsed(text: &str) -> toml::Value {
        toml::from_str(text).expect("test TOML")
    }

    #[test]
    fn a_renamed_key_is_read_under_its_new_name() {
        let mut doc = parsed("[settings]\nold_name = 7\n");
        apply_renames(&mut doc, RENAMED);
        assert_eq!(
            doc.get("settings").and_then(|s| s.get("new_name")),
            Some(&toml::Value::Integer(7))
        );
    }

    /// A file that has the new key, or was written by a build that knew the
    /// rename, keeps what it says under the new name.
    #[test]
    fn a_renamed_key_never_overrides_the_new_one() {
        for text in [
            "[settings]\nold_name = 7\nnew_name = 3\n",
            "config_format = 2\n[settings]\nold_name = 7\n",
        ] {
            let mut doc = parsed(text);
            apply_renames(&mut doc, RENAMED);
            let new = doc.get("settings").and_then(|s| s.get("new_name"));
            assert_ne!(new, Some(&toml::Value::Integer(7)), "{text}");
        }
    }

    #[test]
    fn a_write_drops_retired_keys_and_old_names_of_its_section() {
        let mut changes = KEY_CHANGES.to_vec();
        changes.extend_from_slice(RENAMED);
        let dropped: Vec<&str> = dropped_in("settings", &changes).collect();
        assert!(dropped.contains(&"nav_harbour_at_start"));
        assert!(dropped.contains(&"old_name"));
        assert!(!dropped.contains(&"theme"));
        let visualizer: Vec<&str> = dropped_in("visualizer", &changes).collect();
        assert_eq!(visualizer, ["trails", "echo", "bars.led_segment_height"]);
    }

    /// A retired key in a sub-table (`[visualizer.bars]`) goes too, and the
    /// rest of that sub-table stays.
    #[test]
    fn a_retired_key_leaves_its_sub_table() {
        let mut doc: DocumentMut = "[visualizer]\nopacity = 0.5\n\n[visualizer.bars]\nled_segment_height = 7.0\nled_bars = true\n"
            .parse()
            .expect("doc");
        let table = doc["visualizer"].as_table_like_mut().expect("table");
        for key in dropped_in("visualizer", KEY_CHANGES) {
            remove_path(table, key);
        }
        let bars = &doc["visualizer"]["bars"];
        assert!(bars.get("led_segment_height").is_none());
        assert_eq!(bars["led_bars"].as_bool(), Some(true));
        assert_eq!(doc["visualizer"]["opacity"].as_float(), Some(0.5));
    }

    /// The stamp never goes down, and a `[theme]` table goes while the
    /// `theme = "name"` pointer stays.
    #[test]
    fn the_stamp_keeps_the_newer_format_and_drops_the_old_theme_table() {
        let mut doc: DocumentMut = "theme = \"svalbard\"\n".parse().expect("doc");
        stamp(&mut doc, KEY_CHANGES);
        assert_eq!(doc[FORMAT_KEY].as_integer(), Some(CONFIG_FORMAT));
        assert_eq!(doc["theme"].as_str(), Some("svalbard"));

        let mut newer: DocumentMut = "config_format = 9\n[theme]\nname = \"old\"\n"
            .parse()
            .expect("doc");
        stamp(&mut newer, KEY_CHANGES);
        assert_eq!(newer[FORMAT_KEY].as_integer(), Some(9));
        assert!(newer.get("theme").is_none());
    }
}
