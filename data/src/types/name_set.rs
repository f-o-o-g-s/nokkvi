//! Things switched on by name: a setting that is ONE key holding a list, where a
//! flag each would be a dozen (the columns of a view's list, the views shown as
//! lists).

use serde::{Deserialize, Deserializer, Serialize};

/// A thing with a name in config.toml.
pub trait Named: Copy + PartialEq + std::fmt::Debug + 'static {
    /// All of them, in the order a set is written in.
    const ALL: &'static [Self];

    /// Its name in config.toml. A wire key, it never changes.
    fn key(self) -> &'static str;
}

/// The names of the ones that are on. A name this build doesn't know (a newer
/// one's, a typo) means nothing and stays in the set.
#[derive(Clone, PartialEq, Eq, Default, Serialize)]
#[serde(transparent)]
pub struct NameSet(pub Vec<String>);

/// As the plain list it is, so an empty set and a full one already differ in
/// the first line of a settings dump.
impl std::fmt::Debug for NameSet {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

impl NameSet {
    pub fn of<N: Named>(on: impl Iterator<Item = N>) -> Self {
        Self(on.map(|each| each.key().to_string()).collect())
    }

    /// Every name there is.
    pub fn all<N: Named>() -> Self {
        Self::of(N::ALL.iter().copied())
    }

    /// Whether `name` is on.
    pub fn has<N: Named>(&self, name: N) -> bool {
        self.0.iter().any(|each| each == name.key())
    }

    /// The names this build doesn't know.
    pub fn unknown<N: Named>(&self) -> impl Iterator<Item = &String> {
        let unknown = |name: &&String| N::ALL.iter().all(|each| each.key() != *name);
        self.0.iter().filter(unknown)
    }

    /// Switch `name` on or off. The names stay in [`Named::ALL`]'s order, the
    /// ones this build doesn't know after them.
    pub fn set<N: Named>(&mut self, name: N, on: bool) {
        let known = N::ALL.iter().copied();
        let mut set =
            Self::of(known.filter(|&each| if each == name { on } else { self.has(each) }));
        set.0.extend(self.unknown::<N>().cloned());
        *self = set;
    }
}

/// What stands under a key: a word, a list of names, or neither.
pub(crate) enum Written {
    Word(String),
    Names(NameSet),
    Other,
}

/// An entry of the list that is no name is skipped.
impl<'de> Deserialize<'de> for Written {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Item {
            Name(String),
            Other(serde::de::IgnoredAny),
        }
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Value {
            Word(String),
            Names(Vec<Item>),
            Other(serde::de::IgnoredAny),
        }
        Ok(match Value::deserialize(deserializer)? {
            Value::Word(word) => Self::Word(word),
            Value::Names(items) => {
                let names = items.into_iter().filter_map(|item| match item {
                    Item::Name(name) => Some(name),
                    Item::Other(_) => None,
                });
                Self::Names(NameSet(names.collect()))
            }
            Value::Other(_) => Self::Other,
        })
    }
}

/// A value that isn't a list is an error, which costs this key alone
/// (`section_leniently`) and keeps the set in effect: read as an empty list it
/// would switch everything off.
impl<'de> Deserialize<'de> for NameSet {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        match Written::deserialize(deserializer)? {
            Written::Names(set) => Ok(set),
            Written::Word(_) | Written::Other => {
                Err(serde::de::Error::custom("expected a list of names"))
            }
        }
    }
}
