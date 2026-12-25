//! The columns of the Queue's List and Albums layouts (`queue_list_columns`).
//!
//! Slots keeps the nine `queue_show_*` flags every view has
//! ([`ViewColumns`]). List and Albums share a set of their own, with Artist
//! among it, stored under ONE key as the names of the columns that show:
//!
//! - Left alone, the set is what Slots shows plus Artist, read live, so a
//!   column ticked in Slots follows. That is what a missing key means, and
//!   `"same_as_slots"` spelled out.
//! - The first tick made in List or Albums writes the whole list, and Slots
//!   stops mattering to it. One key per column could not say this: config.toml
//!   leaves out a key at its default, so a tick that happened to equal the
//!   default would vanish, and an older nokkvi would drop it on its next save.
//! - An empty list is a choice too (titles alone).

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::types::view_columns::ViewColumns;

/// A column of the Queue's List and Albums layouts, in menu order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QueueListColumn {
    Select,
    Index,
    Thumbnail,
    Stars,
    Artist,
    Album,
    Genre,
    Duration,
    Love,
    Plays,
}

impl QueueListColumn {
    /// Every column, in menu order.
    pub const ALL: [Self; 10] = [
        Self::Select,
        Self::Index,
        Self::Thumbnail,
        Self::Stars,
        Self::Artist,
        Self::Album,
        Self::Genre,
        Self::Duration,
        Self::Love,
        Self::Plays,
    ];

    /// Its name in config.toml. A wire key: it never changes.
    pub fn key(self) -> &'static str {
        match self {
            Self::Select => "select",
            Self::Index => "index",
            Self::Thumbnail => "thumbnail",
            Self::Stars => "stars",
            Self::Artist => "artist",
            Self::Album => "album",
            Self::Genre => "genre",
            Self::Duration => "duration",
            Self::Love => "love",
            Self::Plays => "plays",
        }
    }

    /// Its name in the columns menu.
    pub fn label(self) -> &'static str {
        match self {
            Self::Select => "Select",
            Self::Index => "Index",
            Self::Thumbnail => "Thumbnail",
            Self::Stars => "Stars",
            Self::Artist => "Artist",
            Self::Album => "Album",
            Self::Genre => "Genre",
            Self::Duration => "Duration",
            Self::Love => "Love",
            Self::Plays => "Plays",
        }
    }

    /// Whether Slots shows it. Its rows always name the artist.
    pub fn in_slots(self, columns: &ViewColumns) -> bool {
        match self {
            Self::Select => columns.queue_show_select,
            Self::Index => columns.queue_show_index,
            Self::Thumbnail => columns.queue_show_thumbnail,
            Self::Stars => columns.queue_show_stars,
            Self::Artist => true,
            Self::Album => columns.queue_show_album,
            Self::Genre => columns.queue_show_genre,
            Self::Duration => columns.queue_show_duration,
            Self::Love => columns.queue_show_love,
            Self::Plays => columns.queue_show_plays,
        }
    }
}

/// Which columns List and Albums show. See the module docs.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum QueueListColumns {
    /// What Slots shows, plus Artist.
    #[default]
    SameAsSlots,
    /// The names of the ones that show. A name this build doesn't know (a
    /// newer one's column, a typo) shows nothing and stays in the list.
    Own(Vec<String>),
}

impl QueueListColumns {
    /// [`Self::SameAsSlots`] in config.toml.
    const SAME_AS_SLOTS: &str = "same_as_slots";

    /// Whether `column` shows; `in_slots` says what Slots shows.
    pub fn shows(
        &self,
        column: QueueListColumn,
        in_slots: impl Fn(QueueListColumn) -> bool,
    ) -> bool {
        match self {
            Self::SameAsSlots => in_slots(column),
            Self::Own(names) => names.iter().any(|name| name == column.key()),
        }
    }

    /// Show or hide `column`. The first call takes over what Slots shows; the
    /// names stay in menu order, the ones this build doesn't know after them.
    pub fn set(
        &mut self,
        column: QueueListColumn,
        shown: bool,
        in_slots: impl Fn(QueueListColumn) -> bool,
    ) {
        let mut names: Vec<String> = QueueListColumn::ALL
            .into_iter()
            .filter(|&each| {
                if each == column {
                    shown
                } else {
                    self.shows(each, &in_slots)
                }
            })
            .map(|each| each.key().to_string())
            .collect();
        if let Self::Own(written) = self {
            names.extend(
                std::mem::take(written)
                    .into_iter()
                    .filter(|name| QueueListColumn::ALL.iter().all(|each| each.key() != name)),
            );
        }
        *self = Self::Own(names);
    }
}

impl Serialize for QueueListColumns {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::SameAsSlots => serializer.serialize_str(Self::SAME_AS_SLOTS),
            Self::Own(names) => names.serialize(serializer),
        }
    }
}

/// An entry that is no name is skipped. A value that is neither a list nor the
/// word is an error, which costs this key alone (`section_leniently`) and keeps
/// the set in effect: read as an empty list it would hide every column.
impl<'de> Deserialize<'de> for QueueListColumns {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Item {
            Name(String),
            Other(serde::de::IgnoredAny),
        }
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Written {
            Word(String),
            Names(Vec<Item>),
            Other(serde::de::IgnoredAny),
        }
        match Written::deserialize(deserializer)? {
            Written::Word(word) if word == Self::SAME_AS_SLOTS => Ok(Self::SameAsSlots),
            Written::Names(items) => Ok(Self::Own(
                items
                    .into_iter()
                    .filter_map(|item| match item {
                        Item::Name(name) => Some(name),
                        Item::Other(_) => None,
                    })
                    .collect(),
            )),
            // Another word, and any other type.
            Written::Word(_) | Written::Other(_) => Err(serde::de::Error::custom(
                "expected a list of column names or \"same_as_slots\"",
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shown(columns: &QueueListColumns, slots: &ViewColumns) -> Vec<&'static str> {
        QueueListColumn::ALL
            .into_iter()
            .filter(|&column| columns.shows(column, |c| c.in_slots(slots)))
            .map(QueueListColumn::key)
            .collect()
    }

    fn own(names: &[&str]) -> QueueListColumns {
        QueueListColumns::Own(names.iter().map(ToString::to_string).collect())
    }

    /// Left alone, the set is Slots' with the artist, whatever Slots shows at
    /// that moment.
    #[test]
    fn a_set_left_alone_follows_slots_live() {
        let columns = QueueListColumns::default();
        let mut slots = ViewColumns::shipped();
        assert_eq!(
            shown(&columns, &slots),
            ["thumbnail", "stars", "artist", "duration", "love"]
        );
        slots.queue_show_plays = true;
        slots.queue_show_thumbnail = false;
        assert_eq!(
            shown(&columns, &slots),
            ["stars", "artist", "duration", "love", "plays"]
        );
    }

    /// Each flag of Slots answers for the column of its name.
    #[test]
    fn every_column_but_the_artist_reads_its_own_flag_of_slots() {
        for column in QueueListColumn::ALL {
            let flag = format!("queue_show_{}", column.key());
            for on in [true, false] {
                let mut wire = serde_json::to_value(ViewColumns::default()).expect("serialize");
                let known = wire.get(&flag).is_some();
                assert_eq!(known, column != QueueListColumn::Artist, "{flag}");
                for each in QueueListColumn::ALL {
                    if each != QueueListColumn::Artist {
                        wire[format!("queue_show_{}", each.key())] = (!on).into();
                    }
                }
                if known {
                    wire[&flag] = on.into();
                }
                let slots: ViewColumns = serde_json::from_value(wire).expect("read");
                assert_eq!(column.in_slots(&slots), on || !known, "{flag}");
            }
        }
    }

    /// The first tick takes the whole set over, and Slots says nothing after.
    #[test]
    fn the_first_tick_copies_what_slots_shows() {
        let mut slots = ViewColumns::shipped();
        let mut columns = QueueListColumns::default();
        columns.set(QueueListColumn::Artist, false, |c| c.in_slots(&slots));
        assert_eq!(columns, own(&["thumbnail", "stars", "duration", "love"]));

        slots.queue_show_love = false;
        slots.queue_show_plays = true;
        assert_eq!(
            shown(&columns, &slots),
            ["thumbnail", "stars", "duration", "love"]
        );
        columns.set(QueueListColumn::Index, true, |c| c.in_slots(&slots));
        assert_eq!(
            columns,
            own(&["index", "thumbnail", "stars", "duration", "love"]),
            "in menu order"
        );
    }

    /// A tick that leaves the set as Slots has it is still a choice.
    #[test]
    fn a_tick_that_changes_nothing_still_copies() {
        let slots = ViewColumns::shipped();
        let mut columns = QueueListColumns::default();
        columns.set(QueueListColumn::Artist, true, |c| c.in_slots(&slots));
        assert_eq!(
            columns,
            own(&["thumbnail", "stars", "artist", "duration", "love"])
        );
    }

    #[test]
    fn the_last_tick_taken_off_leaves_an_empty_set() {
        let mut columns = own(&["stars"]);
        columns.set(QueueListColumn::Stars, false, |_| true);
        assert_eq!(columns, own(&[]));
        assert!(shown(&columns, &ViewColumns::default()).is_empty());
    }

    /// A newer nokkvi's column shows nothing here and is still in the list
    /// after a tick, so going back to that nokkvi finds it.
    #[test]
    fn a_name_this_build_does_not_know_is_kept_and_shows_nothing() {
        let mut columns = own(&["bpm", "stars", "stars", "Artist"]);
        assert_eq!(shown(&columns, &ViewColumns::default()), ["stars"]);
        columns.set(QueueListColumn::Love, true, |_| false);
        assert_eq!(columns, own(&["stars", "love", "bpm", "Artist"]));
    }

    #[test]
    fn both_stores_read_back_what_they_wrote() {
        for columns in [
            QueueListColumns::SameAsSlots,
            own(&[]),
            own(&["thumbnail", "artist"]),
        ] {
            let json = serde_json::to_string(&columns).expect("serialize");
            assert_eq!(
                serde_json::from_str::<QueueListColumns>(&json).expect("read"),
                columns
            );
            let table = toml::Table::from_iter([(
                "c".to_string(),
                toml::Value::try_from(&columns).expect("serialize"),
            )]);
            let text = toml::to_string(&table).expect("print");
            let mut read: toml::Table = toml::from_str(&text).expect("parse");
            assert_eq!(
                read.remove("c")
                    .expect("c")
                    .try_into::<QueueListColumns>()
                    .expect("read"),
                columns
            );
        }
    }

    #[test]
    fn a_value_written_by_hand_reads_or_is_refused_whole() {
        for (written, read) in [
            ("[\"stars\", 3, false]", Some(own(&["stars"]))),
            ("\"same_as_slots\"", Some(QueueListColumns::SameAsSlots)),
            ("\"stars, artist\"", None),
            ("7", None),
            ("true", None),
        ] {
            let value: toml::Table = toml::from_str(&format!("c = {written}")).expect(written);
            assert_eq!(
                value["c"].clone().try_into::<QueueListColumns>().ok(),
                read,
                "{written}"
            );
        }
    }
}
