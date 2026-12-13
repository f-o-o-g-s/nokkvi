//! Saved state in app.redb that this build can't read.
//!
//! The queue and the settings are whole blobs under fixed keys, and the next
//! save replaces them. So one that can't be decoded (a newer nokkvi wrote it,
//! or the file is damaged) is copied to a key of its own before anything is
//! saved over it, and the user is told. The notice is stored in the same
//! write as the copy: the blobs are read by the backend every login attempt
//! builds, and one that ends in a wrong password has no home screen to show
//! it on. The next login that stands takes it ([`take_notices`]).

use anyhow::Result;
use serde_json::Value;
use tracing::warn;

use super::{state_storage::StateStorage, storage_keys::UNREADABLE_NOTICES};

/// Copy what is stored under each first key to its second one, and keep
/// `notice` for the user. All in one write; an `Err` means nothing was kept,
/// so the caller leaves the original where it is.
pub(crate) fn set_aside(
    storage: &StateStorage,
    copies: &[(&str, &str)],
    notice: Option<String>,
) -> Result<()> {
    storage.transact(|txn| {
        for (from, to) in copies {
            match txn.get(from)? {
                Some(bytes) => txn.put(to, &bytes)?,
                None => txn.remove(to)?,
            }
        }
        if let Some(notice) = notice {
            let mut notices: Vec<String> = txn.get_json(UNREADABLE_NOTICES)?.unwrap_or_default();
            if !notices.contains(&notice) {
                notices.push(notice);
                txn.put_json(UNREADABLE_NOTICES, &notices)?;
            }
        }
        Ok(())
    })
}

/// What the user has not been told yet, each a full sentence. Handed out
/// once.
pub fn take_notices(storage: &StateStorage) -> Vec<String> {
    let taken = match storage.load::<Vec<String>>(UNREADABLE_NOTICES) {
        Ok(None) => return Vec::new(),
        Ok(Some(notices)) => Ok(notices),
        Err(e) => Err(e),
    };
    if let Err(e) = storage.remove(UNREADABLE_NOTICES) {
        warn!("Could not clear the notices about unreadable saved state: {e:#}");
    }
    taken.unwrap_or_else(|e| {
        warn!("Could not read the notices about unreadable saved state: {e:#}");
        Vec::new()
    })
}

/// The part of `value` that `reads`, with the single values that don't left
/// out (each then takes its default). `None` when nothing is left that does.
/// What was left out is added to `rejected` by its path under `path`.
///
/// A value is tried whole, then entry by entry. One whose entries only read
/// together (a sort mode with its direction) goes whole, under its own name.
pub(crate) fn readable_part(
    value: Value,
    path: &str,
    reads: &dyn Fn(Value) -> bool,
    rejected: &mut Vec<String>,
) -> Option<Value> {
    if reads(value.clone()) {
        return Some(value);
    }
    let before = rejected.len();
    if let Value::Object(entries) = value {
        let mut kept = serde_json::Map::new();
        for (key, entry) in entries {
            let alone =
                |entry: Value| reads(Value::Object([(key.clone(), entry)].into_iter().collect()));
            let path = if path.is_empty() {
                key.clone()
            } else {
                format!("{path}.{key}")
            };
            if let Some(entry) = readable_part(entry, &path, &alone, rejected) {
                kept.insert(key.clone(), entry);
            }
        }
        let kept = Value::Object(kept);
        if reads(kept.clone()) {
            return Some(kept);
        }
    }
    rejected.truncate(before);
    rejected.push(path.to_owned());
    None
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use serde::Deserialize;
    use serde_json::json;

    use super::*;

    #[derive(Debug, Default, PartialEq, Deserialize)]
    #[serde(default)]
    struct Saved {
        volume: f32,
        sort: Option<Sort>,
        keys: HashMap<String, u8>,
    }

    #[derive(Debug, PartialEq, Deserialize)]
    struct Sort {
        by: u8,
        ascending: bool,
    }

    fn read(value: Value) -> (Option<Saved>, Vec<String>) {
        let mut rejected = Vec::new();
        let part = readable_part(
            value,
            "",
            &|v| serde_json::from_value::<Saved>(v).is_ok(),
            &mut rejected,
        );
        (part.map(|v| serde_json::from_value(v).unwrap()), rejected)
    }

    #[test]
    fn a_bad_entry_leaves_its_neighbours() {
        let (saved, rejected) = read(json!({
            "volume": 0.5,
            "sort": { "by": "smell", "ascending": true },
            "keys": { "a": 1, "b": "two" },
            "unknown": [1, 2],
        }));

        assert_eq!(
            saved,
            Some(Saved {
                volume: 0.5,
                sort: None,
                keys: HashMap::from([("a".to_owned(), 1)]),
            })
        );
        assert_eq!(
            rejected,
            ["keys.b", "sort"],
            "the sort goes whole: its direction means nothing alone"
        );
    }

    #[test]
    fn something_else_altogether_reads_as_nothing() {
        let (saved, rejected) = read(json!("gibberish"));

        assert_eq!(saved, None);
        assert_eq!(rejected, [""]);
    }
}
