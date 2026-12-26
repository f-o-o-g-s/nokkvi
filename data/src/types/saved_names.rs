//! The check behind the `*_keep_their_saved_names` tests: what a saved word
//! reads as is held against `testdata/saved_names.toml`. A round trip can't
//! see a renamed word, because it reads with the table it wrote with.

use std::fmt::Debug;

/// Every frozen word of `[section]` still reads as what it was saved for, and
/// every one of `all` is written as a frozen word.
pub(crate) fn assert_frozen<T: Debug>(
    section: &str,
    all: impl IntoIterator<Item = T>,
    write: impl Fn(&T) -> String,
    read: impl Fn(&str) -> Option<T>,
) {
    let frozen = section_of(section);
    for (name, saved_for) in &frozen {
        assert_eq!(
            read(name).map(|item| format!("{item:?}")).as_deref(),
            saved_for.as_str(),
            "a user's saved {section} word {name:?} must still be read"
        );
    }
    for item in all {
        let name = write(&item);
        assert_eq!(
            frozen.get(&name).and_then(toml::Value::as_str),
            Some(format!("{item:?}").as_str()),
            "{name:?} is not in saved_names.toml's [{section}]: add its line (a renamed one \
             keeps its old line, and the old word stays readable)"
        );
    }
}

/// The words of one frozen section, as [`assert_frozen`] walks them.
pub(crate) fn section_of(section: &str) -> toml::Table {
    let frozen: toml::Table = toml::from_str(include_str!("../services/testdata/saved_names.toml"))
        .expect("the frozen copy");
    frozen[section].as_table().expect("a section").clone()
}
