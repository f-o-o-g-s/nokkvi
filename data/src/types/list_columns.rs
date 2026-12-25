//! The columns of the scrolling lists, a set for each view (`<view>_list_columns`).
//!
//! Slots keeps its `<view>_show_*` flags ([`ViewColumns`]). A view's list has a
//! set of its own, with Artist among it where the view names one, stored under
//! ONE key as the names of the columns that show (the Queue's List and Albums
//! share theirs):
//!
//! - Left alone, the set is what Slots shows plus Artist, read live, so a
//!   column ticked in Slots follows. That is what a missing key means, and
//!   `"same_as_slots"` spelled out.
//! - The first tick made in the list writes the whole set, and Slots stops
//!   mattering to it. One key per column could not say this: config.toml
//!   leaves out a key at its default, so a tick that happened to equal the
//!   default would vanish.
//! - An empty list is a choice too (titles alone).

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::types::{
    player_settings::LivePlayerSettings, settings::PersistedPlayerSettings,
    view_columns::ViewColumns,
};

/// A column of a view's list. `define_list_columns!` writes the enums.
pub trait ListColumn: Copy + PartialEq + std::fmt::Debug + Send + 'static {
    /// Every column, in menu order.
    const ALL: &'static [Self];
    /// The setting that holds the view's set, in `[settings]`.
    const SETTING: &'static str;

    /// Its name in config.toml: that of its `<view>_show_*` flag. A wire key,
    /// it never changes.
    fn key(self) -> &'static str;
    /// Its name in the columns menu.
    fn label(self) -> &'static str;
    /// Whether Slots shows it. Its rows always name the artist.
    fn in_slots(self, columns: &ViewColumns) -> bool;
    /// The view's set among the settings.
    fn set_in(settings: &LivePlayerSettings) -> &ListColumns;
    /// The view's set in the store.
    fn stored_in(player: &mut PersistedPlayerSettings) -> &mut ListColumns;
}

/// One enum per view: `Variant("key", "Label") = flag` for a column of Slots,
/// `= always` for the artist, which every Slots row names.
macro_rules! define_list_columns {
    ($(
        $(#[$doc:meta])*
        $name:ident @ $setting:ident {
            $( $variant:ident ( $key:literal, $label:literal ) = $slots:ident ),* $(,)?
        }
    )*) => {$(
        $(#[$doc])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub enum $name {
            $( $variant ),*
        }

        impl ListColumn for $name {
            const ALL: &'static [Self] = &[ $( Self::$variant ),* ];
            const SETTING: &'static str = stringify!($setting);

            fn key(self) -> &'static str {
                match self { $( Self::$variant => $key ),* }
            }

            fn label(self) -> &'static str {
                match self { $( Self::$variant => $label ),* }
            }

            fn in_slots(self, columns: &ViewColumns) -> bool {
                match self { $( Self::$variant => define_list_columns!(@slots columns $slots) ),* }
            }

            fn set_in(settings: &LivePlayerSettings) -> &ListColumns {
                &settings.$setting
            }

            fn stored_in(player: &mut PersistedPlayerSettings) -> &mut ListColumns {
                &mut player.$setting
            }
        }
    )*};
    (@slots $columns:ident always) => { true };
    (@slots $columns:ident $flag:ident) => { $columns.$flag };
}

define_list_columns! {
    /// The Queue's List and Albums.
    QueueListColumn @ queue_list_columns {
        Select("select", "Select") = queue_show_select,
        Index("index", "Index") = queue_show_index,
        Thumbnail("thumbnail", "Thumbnail") = queue_show_thumbnail,
        Stars("stars", "Stars") = queue_show_stars,
        Artist("artist", "Artist") = always,
        Album("album", "Album") = queue_show_album,
        Genre("genre", "Genre") = queue_show_genre,
        Duration("duration", "Duration") = queue_show_duration,
        Love("love", "Love") = queue_show_love,
        Plays("plays", "Plays") = queue_show_plays,
    }

    /// The Songs list.
    SongsListColumn @ songs_list_columns {
        Select("select", "Select") = songs_show_select,
        Index("index", "Index") = songs_show_index,
        Thumbnail("thumbnail", "Thumbnail") = songs_show_thumbnail,
        Stars("stars", "Stars") = songs_show_stars,
        Artist("artist", "Artist") = always,
        Album("album", "Album") = songs_show_album,
        Genre("genre", "Genre") = songs_show_genre,
        Duration("duration", "Duration") = songs_show_duration,
        Plays("plays", "Plays") = songs_show_plays,
        Love("love", "Love") = songs_show_love,
    }

    /// The Albums list.
    AlbumsListColumn @ albums_list_columns {
        Select("select", "Select") = albums_show_select,
        Index("index", "Index") = albums_show_index,
        Thumbnail("thumbnail", "Thumbnail") = albums_show_thumbnail,
        Stars("stars", "Stars") = albums_show_stars,
        Artist("artist", "Artist") = always,
        SongCount("songcount", "Song Count") = albums_show_songcount,
        Plays("plays", "Plays") = albums_show_plays,
        Love("love", "Love") = albums_show_love,
    }

    /// The Artists list, whose rows are the artists.
    ArtistsListColumn @ artists_list_columns {
        Select("select", "Select") = artists_show_select,
        Index("index", "Index") = artists_show_index,
        Thumbnail("thumbnail", "Thumbnail") = artists_show_thumbnail,
        Stars("stars", "Stars") = artists_show_stars,
        AlbumCount("albumcount", "Album Count") = artists_show_albumcount,
        SongCount("songcount", "Song Count") = artists_show_songcount,
        Plays("plays", "Plays") = artists_show_plays,
        Love("love", "Love") = artists_show_love,
    }

    /// The Genres list.
    GenresListColumn @ genres_list_columns {
        Select("select", "Select") = genres_show_select,
        Index("index", "Index") = genres_show_index,
        Thumbnail("thumbnail", "Thumbnail") = genres_show_thumbnail,
        AlbumCount("albumcount", "Album count") = genres_show_albumcount,
        SongCount("songcount", "Song count") = genres_show_songcount,
    }

    /// The Playlists list.
    PlaylistsListColumn @ playlists_list_columns {
        Select("select", "Select") = playlists_show_select,
        Index("index", "Index") = playlists_show_index,
        Thumbnail("thumbnail", "Thumbnail") = playlists_show_thumbnail,
        Stars("stars", "Stars") = playlists_show_stars,
        SongCount("songcount", "Song count") = playlists_show_songcount,
        Duration("duration", "Duration") = playlists_show_duration,
        UpdatedAt("updatedat", "Updated at") = playlists_show_updatedat,
        Love("love", "Love") = playlists_show_love,
    }

    /// The list of similar songs and of an artist's top songs.
    SimilarListColumn @ similar_list_columns {
        Select("select", "Select") = similar_show_select,
        Index("index", "Index") = similar_show_index,
        Thumbnail("thumbnail", "Thumbnail") = similar_show_thumbnail,
        Artist("artist", "Artist") = always,
        Album("album", "Album") = similar_show_album,
        Duration("duration", "Duration") = similar_show_duration,
        Love("love", "Love") = similar_show_love,
    }
}

/// Which columns a view's list shows. See the module docs.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum ListColumns {
    /// What Slots shows, plus Artist.
    #[default]
    SameAsSlots,
    /// The names of the ones that show. A name this build doesn't know (a
    /// newer one's column, a typo) shows nothing and stays in the list.
    Own(Vec<String>),
}

impl ListColumns {
    /// [`Self::SameAsSlots`] in config.toml.
    const SAME_AS_SLOTS: &str = "same_as_slots";

    /// Whether `column` shows; `in_slots` says what Slots shows.
    pub fn shows<C: ListColumn>(&self, column: C, in_slots: impl Fn(C) -> bool) -> bool {
        match self {
            Self::SameAsSlots => in_slots(column),
            Self::Own(names) => names.iter().any(|name| name == column.key()),
        }
    }

    /// Show or hide `column`. The first call takes over what Slots shows; the
    /// names stay in menu order, the ones this build doesn't know after them.
    pub fn set<C: ListColumn>(&mut self, column: C, shown: bool, in_slots: impl Fn(C) -> bool) {
        let mut names: Vec<String> = C::ALL
            .iter()
            .copied()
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
                    .filter(|name| C::ALL.iter().all(|each| each.key() != name)),
            );
        }
        *self = Self::Own(names);
    }
}

impl Serialize for ListColumns {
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
impl<'de> Deserialize<'de> for ListColumns {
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

    fn shown(columns: &ListColumns, slots: &ViewColumns) -> Vec<&'static str> {
        QueueListColumn::ALL
            .iter()
            .copied()
            .filter(|&column| columns.shows(column, |c| c.in_slots(slots)))
            .map(QueueListColumn::key)
            .collect()
    }

    fn own(names: &[&str]) -> ListColumns {
        ListColumns::Own(names.iter().map(ToString::to_string).collect())
    }

    /// Left alone, the set is Slots' with the artist, whatever Slots shows at
    /// that moment.
    #[test]
    fn a_set_left_alone_follows_slots_live() {
        let columns = ListColumns::default();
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

    /// Each flag of Slots answers for the column of its name, and a list has a
    /// column for every one of the view's flags.
    fn each_column_reads_its_own_flag<C: ListColumn>() {
        let view = C::SETTING
            .strip_suffix("_list_columns")
            .expect("a set's key");
        let flag = |column: C| format!("{view}_show_{}", column.key());
        let flags = serde_json::to_value(ViewColumns::default()).expect("serialize");
        let flags = flags.as_object().expect("flat flags");
        let mut own: Vec<_> = flags
            .keys()
            .filter(|key| key.starts_with(&format!("{view}_show_")))
            .collect();
        let mut named: Vec<_> = C::ALL.iter().map(|column| flag(*column)).collect();
        named.retain(|name| *name != format!("{view}_show_artist"));
        own.sort();
        named.sort();
        assert_eq!(own, named.iter().collect::<Vec<_>>());

        for &column in C::ALL {
            let known = flags.contains_key(&flag(column));
            assert_eq!(known, column.key() != "artist", "{column:?}");
            for on in [true, false] {
                let mut wire: serde_json::Map<_, _> = flags
                    .keys()
                    .map(|key| (key.clone(), (!on).into()))
                    .collect();
                if known {
                    wire.insert(flag(column), on.into());
                }
                let slots = serde_json::from_value(wire.into()).expect("read");
                assert_eq!(column.in_slots(&slots), on || !known, "{column:?}");
            }
        }
    }

    #[test]
    fn every_column_but_the_artist_reads_its_own_flag_of_slots() {
        each_column_reads_its_own_flag::<QueueListColumn>();
        each_column_reads_its_own_flag::<SongsListColumn>();
        each_column_reads_its_own_flag::<AlbumsListColumn>();
        each_column_reads_its_own_flag::<ArtistsListColumn>();
        each_column_reads_its_own_flag::<GenresListColumn>();
        each_column_reads_its_own_flag::<PlaylistsListColumn>();
        each_column_reads_its_own_flag::<SimilarListColumn>();
    }

    /// The first tick takes the whole set over, and Slots says nothing after.
    #[test]
    fn the_first_tick_copies_what_slots_shows() {
        let mut slots = ViewColumns::shipped();
        let mut columns = ListColumns::default();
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
        let mut columns = ListColumns::default();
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
            ListColumns::SameAsSlots,
            own(&[]),
            own(&["thumbnail", "artist"]),
        ] {
            let json = serde_json::to_string(&columns).expect("serialize");
            assert_eq!(
                serde_json::from_str::<ListColumns>(&json).expect("read"),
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
                    .try_into::<ListColumns>()
                    .expect("read"),
                columns
            );
        }
    }

    #[test]
    fn a_value_written_by_hand_reads_or_is_refused_whole() {
        for (written, read) in [
            ("[\"stars\", 3, false]", Some(own(&["stars"]))),
            ("\"same_as_slots\"", Some(ListColumns::SameAsSlots)),
            ("\"stars, artist\"", None),
            ("7", None),
            ("true", None),
        ] {
            let value: toml::Table = toml::from_str(&format!("c = {written}")).expect(written);
            assert_eq!(
                value["c"].clone().try_into::<ListColumns>().ok(),
                read,
                "{written}"
            );
        }
    }
}
