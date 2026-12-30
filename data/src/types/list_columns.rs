//! The columns of the scrolling lists, a set for each view (`<view>_list_columns`).
//!
//! Slots keeps its `<view>_show_*` flags ([`ViewColumns`]). A view's list has a
//! set of its own, with Artist among it where the view names one, stored under
//! ONE key as the names of the columns that show:
//!
//! - A library view's list starts with a fixed set ([`NameSet`],
//!   [`LibraryListColumn::starts`]), whatever Slots shows. That set is what a
//!   missing key means, so it never changes. A new install's may differ
//!   ([`LibraryListColumn::ships`]), and is written out.
//! - The Queue's List and Albums share theirs, and left alone it is what Slots
//!   shows plus Artist, read live, so a column ticked in Slots follows. That is
//!   what a missing key means there, and `"same_as_slots"` spelled out. The
//!   first tick made in the list writes the whole set, and Slots stops
//!   mattering to it. One key per column could not say this: config.toml
//!   leaves out a key at its default, so a tick that happened to equal the
//!   default would vanish.
//! - An empty list is a choice too (names alone).

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::types::{
    name_set::{NameSet, Named, Written},
    player_settings::LivePlayerSettings,
    settings::PersistedPlayerSettings,
    view_columns::ViewColumns,
};

/// A column of a view's list, [`Named`] as its `<view>_show_*` flag where Slots
/// has one and in menu order. `define_list_columns!` writes the enums.
pub trait ListColumn: Named + Send + 'static {
    /// The setting that holds the view's set, in `[settings]`.
    const SETTING: &'static str;

    /// Its name in the columns menu.
    fn label(self) -> &'static str;
    /// Show or hide it in the store.
    fn tick_in(self, player: &mut PersistedPlayerSettings, shown: bool);
}

/// A column of a library view's list.
pub trait LibraryListColumn: ListColumn {
    /// Whether a list nobody ticked anything in shows it. What a missing key
    /// means, so it never changes.
    fn starts(self) -> bool;
    /// The view's set among the settings.
    fn set_in(settings: &LivePlayerSettings) -> &NameSet;

    /// Whether a new install's list shows it, which it writes out.
    fn ships(self) -> bool;

    /// The set a missing key stands for.
    fn starting() -> NameSet {
        NameSet::of(Self::ALL.iter().copied().filter(|column| column.starts()))
    }

    /// The set a new install starts with.
    fn shipped() -> NameSet {
        NameSet::of(Self::ALL.iter().copied().filter(|column| column.ships()))
    }
}

/// One enum per view: `Variant("key", "Label")`, and after it `= flag` for the
/// Queue (the flag of Slots it follows, `always` for the artist, which every
/// Slots row names), `= on` / `= off` for a library view (what a missing key
/// means), with `=> on` / `=> off` after it where a new install's list differs.
macro_rules! define_list_columns {
    ($(
        $(#[$doc:meta])*
        $kind:ident $name:ident @ $setting:ident {
            $( $variant:ident ( $key:literal, $label:literal ) = $start:ident $( => $ship:ident )? ),* $(,)?
        }
    )*) => {$(
        $(#[$doc])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub enum $name {
            $( $variant ),*
        }

        impl Named for $name {
            const ALL: &'static [Self] = &[ $( Self::$variant ),* ];

            fn key(self) -> &'static str {
                match self { $( Self::$variant => $key ),* }
            }
        }

        impl ListColumn for $name {
            const SETTING: &'static str = stringify!($setting);

            fn label(self) -> &'static str {
                match self { $( Self::$variant => $label ),* }
            }

            fn tick_in(self, player: &mut PersistedPlayerSettings, shown: bool) {
                define_list_columns!(@tick $kind self player shown $setting);
            }
        }

        define_list_columns!(@start $kind $name $setting $( $variant $start [$( $ship )?] )*);
    )*};

    (@tick queue $column:ident $player:ident $shown:ident $setting:ident) => {
        let slots = &$player.view_columns;
        $player.$setting.set($column, $shown, |each| each.in_slots(slots));
    };
    (@tick library $column:ident $player:ident $shown:ident $setting:ident) => {
        $player.$setting.set($column, $shown);
    };

    (@start queue $name:ident $setting:ident $( $variant:ident $flag:ident [] )*) => {
        impl $name {
            /// Whether Slots shows it. Its rows always name the artist.
            pub fn in_slots(self, columns: &ViewColumns) -> bool {
                match self {
                    $( Self::$variant => define_list_columns!(@slots columns $flag) ),*
                }
            }
        }
    };
    (@start library $name:ident $setting:ident $( $variant:ident $start:ident [$( $ship:ident )?] )*) => {
        impl LibraryListColumn for $name {
            fn starts(self) -> bool {
                match self { $( Self::$variant => define_list_columns!(@$start) ),* }
            }

            fn ships(self) -> bool {
                match self {
                    $( Self::$variant => define_list_columns!(@ship $start $( $ship )?) ),*
                }
            }

            fn set_in(settings: &LivePlayerSettings) -> &NameSet {
                &settings.$setting
            }
        }
    };

    (@slots $columns:ident always) => { true };
    (@slots $columns:ident $flag:ident) => { $columns.$flag };
    (@ship $start:ident) => { define_list_columns!(@$start) };
    (@ship $start:ident $ship:ident) => { define_list_columns!(@$ship) };
    (@on) => { true };
    (@off) => { false };
}

define_list_columns! {
    /// The Queue's List and Albums.
    queue QueueListColumn @ queue_list_columns {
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

    /// The Songs list. Album Headers is no column: with it, songs stand under
    /// their album's header where the sort keeps albums together.
    library SongsListColumn @ songs_list_columns {
        Select("select", "Select") = off,
        Index("index", "Index") = off,
        Thumbnail("thumbnail", "Thumbnail") = on,
        Stars("stars", "Stars") = on => off,
        Artist("artist", "Artist") = on,
        Album("album", "Album") = off,
        Genre("genre", "Genre") = off,
        Duration("duration", "Duration") = on,
        Plays("plays", "Plays") = off,
        Love("love", "Love") = on,
        AlbumHeaders("albumheaders", "Album Headers") = on,
    }

    /// The Albums list. Slots names the year and the length only in a sort by
    /// them.
    library AlbumsListColumn @ albums_list_columns {
        Select("select", "Select") = off,
        Index("index", "Index") = off,
        Thumbnail("thumbnail", "Thumbnail") = on,
        Stars("stars", "Stars") = on => off,
        Artist("artist", "Artist") = on,
        Year("year", "Year") = off => on,
        SongCount("songcount", "Song Count") = off,
        Duration("duration", "Duration") = on => off,
        Plays("plays", "Plays") = off,
        Love("love", "Love") = on,
    }

    /// The Artists list, whose rows are the artists.
    library ArtistsListColumn @ artists_list_columns {
        Select("select", "Select") = off,
        Index("index", "Index") = off,
        Thumbnail("thumbnail", "Thumbnail") = on,
        Stars("stars", "Stars") = on => off,
        AlbumCount("albumcount", "Album Count") = on,
        SongCount("songcount", "Song Count") = on,
        Plays("plays", "Plays") = off,
        Love("love", "Love") = on,
    }

    /// The Genres list.
    library GenresListColumn @ genres_list_columns {
        Select("select", "Select") = off,
        Index("index", "Index") = off,
        Thumbnail("thumbnail", "Thumbnail") = off => on,
        AlbumCount("albumcount", "Album count") = on,
        SongCount("songcount", "Song count") = on,
    }

    /// The Playlists list.
    library PlaylistsListColumn @ playlists_list_columns {
        Select("select", "Select") = off,
        Index("index", "Index") = off,
        Thumbnail("thumbnail", "Thumbnail") = on,
        Stars("stars", "Stars") = off,
        SongCount("songcount", "Song count") = on,
        Duration("duration", "Duration") = on,
        UpdatedAt("updatedat", "Updated at") = off,
        Love("love", "Love") = off,
    }

    /// The list of similar songs and of an artist's top songs.
    library SimilarListColumn @ similar_list_columns {
        Select("select", "Select") = off,
        Index("index", "Index") = off,
        Thumbnail("thumbnail", "Thumbnail") = on,
        Artist("artist", "Artist") = on,
        Album("album", "Album") = off,
        Duration("duration", "Duration") = on,
        Love("love", "Love") = on,
    }

    /// The History list, whose rows are plays.
    library HistoryListColumn @ history_list_columns {
        Select("select", "Select") = off,
        Time("time", "Time Played") = on,
        Thumbnail("thumbnail", "Thumbnail") = on,
        Stars("stars", "Stars") = on => off,
        Artist("artist", "Artist") = on,
        Album("album", "Album") = off,
        Genre("genre", "Genre") = off,
        Duration("duration", "Duration") = on,
        Plays("plays", "Plays") = off,
        Love("love", "Love") = on,
    }
}

/// The columns the Queue's List and Albums show. See the module docs.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum QueueListColumns {
    /// What Slots shows, plus Artist.
    #[default]
    SameAsSlots,
    /// The ones ticked in the list.
    Own(NameSet),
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
            Self::Own(set) => set.has(column),
        }
    }

    /// Show or hide `column`. The first call takes over what Slots shows.
    pub fn set(
        &mut self,
        column: QueueListColumn,
        shown: bool,
        in_slots: impl Fn(QueueListColumn) -> bool,
    ) {
        if matches!(self, Self::SameAsSlots) {
            let shown = QueueListColumn::ALL.iter().copied();
            *self = Self::Own(NameSet::of(shown.filter(|each| in_slots(*each))));
        }
        if let Self::Own(set) = self {
            set.set(column, shown);
        }
    }
}

impl Serialize for QueueListColumns {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::SameAsSlots => serializer.serialize_str(Self::SAME_AS_SLOTS),
            Self::Own(set) => set.serialize(serializer),
        }
    }
}

/// As [`NameSet`], and the word.
impl<'de> Deserialize<'de> for QueueListColumns {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        match Written::deserialize(deserializer)? {
            Written::Word(word) if word == Self::SAME_AS_SLOTS => Ok(Self::SameAsSlots),
            Written::Names(set) => Ok(Self::Own(set)),
            // Another word, and any other type.
            Written::Word(_) | Written::Other => Err(serde::de::Error::custom(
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
            .iter()
            .copied()
            .filter(|&column| columns.shows(column, |c| c.in_slots(slots)))
            .map(QueueListColumn::key)
            .collect()
    }

    fn set(names: &[&str]) -> NameSet {
        NameSet(names.iter().map(ToString::to_string).collect())
    }

    fn own(names: &[&str]) -> QueueListColumns {
        QueueListColumns::Own(set(names))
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

    /// A list has a column for every flag of its view's Slots, and `beside` more.
    fn covers_its_flags<C: ListColumn>(beside: &[&str]) {
        let view = C::SETTING
            .strip_suffix("_list_columns")
            .expect("a set's key");
        let flags = serde_json::to_value(ViewColumns::default()).expect("serialize");
        let flags = flags.as_object().expect("flat flags").keys();
        let mut expected: Vec<_> = flags
            // No column: how the rows are made, in Slots and the list alike.
            .filter(|key| *key != "history_show_runs")
            .filter_map(|key| key.strip_prefix(&format!("{view}_show_")))
            .chain(beside.iter().copied())
            .collect();
        let mut named: Vec<_> = C::ALL.iter().map(|column| column.key()).collect();
        expected.sort_unstable();
        named.sort_unstable();
        assert_eq!(named, expected, "{view}");
    }

    #[test]
    fn a_list_has_every_column_of_its_slots() {
        covers_its_flags::<QueueListColumn>(&["artist"]);
        covers_its_flags::<SongsListColumn>(&["artist", "albumheaders"]);
        covers_its_flags::<AlbumsListColumn>(&["artist", "year", "duration"]);
        covers_its_flags::<ArtistsListColumn>(&[]);
        covers_its_flags::<GenresListColumn>(&[]);
        covers_its_flags::<PlaylistsListColumn>(&[]);
        covers_its_flags::<SimilarListColumn>(&["artist"]);
        covers_its_flags::<HistoryListColumn>(&["artist"]);
    }

    /// Each flag of the Queue's Slots answers for the column of its name.
    #[test]
    fn every_column_of_the_queue_but_the_artist_reads_its_own_flag() {
        let flags = serde_json::to_value(ViewColumns::default()).expect("serialize");
        let flags = flags.as_object().expect("flat flags");
        for &column in QueueListColumn::ALL {
            let flag = format!("queue_show_{}", column.key());
            let known = flags.contains_key(&flag);
            assert_eq!(known, column != QueueListColumn::Artist, "{column:?}");
            for on in [true, false] {
                let mut wire: serde_json::Map<_, _> = flags
                    .keys()
                    .map(|key| (key.clone(), (!on).into()))
                    .collect();
                if known {
                    wire.insert(flag.clone(), on.into());
                }
                let slots = serde_json::from_value(wire.into()).expect("read");
                assert_eq!(column.in_slots(&slots), on || !known, "{column:?}");
            }
        }
    }

    /// A new install's lists fit the ~500 px pane it opens on: no stars, as in
    /// its Slots, or a long title pushes the artist off its row. Albums say
    /// their year, and genres have a picture like every other view.
    #[test]
    fn a_new_installs_lists_have_room_for_the_names() {
        assert_eq!(
            SongsListColumn::shipped(),
            set(&["thumbnail", "artist", "duration", "love", "albumheaders"])
        );
        assert_eq!(
            AlbumsListColumn::shipped(),
            set(&["thumbnail", "artist", "year", "love"])
        );
        assert_eq!(
            ArtistsListColumn::shipped(),
            set(&["thumbnail", "albumcount", "songcount", "love"])
        );
        assert_eq!(
            GenresListColumn::shipped(),
            set(&["thumbnail", "albumcount", "songcount"])
        );
        assert_eq!(
            PlaylistsListColumn::shipped(),
            PlaylistsListColumn::starting()
        );
        assert_eq!(SimilarListColumn::shipped(), SimilarListColumn::starting());
        assert_eq!(
            HistoryListColumn::shipped(),
            set(&["time", "thumbnail", "artist", "duration", "love"])
        );
    }

    /// What a missing key means. A config.toml says nothing while its list
    /// looks like this, so a change here changes it for everyone who left it.
    #[test]
    fn the_sets_a_list_starts_with_are_pinned() {
        assert_eq!(
            SongsListColumn::starting(),
            set(&[
                "thumbnail",
                "stars",
                "artist",
                "duration",
                "love",
                "albumheaders"
            ])
        );
        assert_eq!(
            AlbumsListColumn::starting(),
            set(&["thumbnail", "stars", "artist", "duration", "love"])
        );
        assert_eq!(
            ArtistsListColumn::starting(),
            set(&["thumbnail", "stars", "albumcount", "songcount", "love"])
        );
        assert_eq!(
            GenresListColumn::starting(),
            set(&["albumcount", "songcount"])
        );
        assert_eq!(
            PlaylistsListColumn::starting(),
            set(&["thumbnail", "songcount", "duration"])
        );
        assert_eq!(
            SimilarListColumn::starting(),
            set(&["thumbnail", "artist", "duration", "love"])
        );
        assert_eq!(
            HistoryListColumn::starting(),
            set(&["time", "thumbnail", "stars", "artist", "duration", "love"])
        );
    }

    /// A library list's tick changes that column and no other, in menu order.
    #[test]
    fn a_library_lists_tick_changes_its_own_column() {
        let mut columns = AlbumsListColumn::starting();
        columns.0.push("bpm".to_string());
        columns.set(AlbumsListColumn::Year, true);
        columns.set(AlbumsListColumn::Love, false);
        assert_eq!(
            columns,
            set(&["thumbnail", "stars", "artist", "year", "duration", "bpm"])
        );
        assert!(columns.has(AlbumsListColumn::Year));
        assert!(!columns.has(AlbumsListColumn::Love));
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
            let queue = value["c"].clone().try_into::<QueueListColumns>().ok();
            assert_eq!(queue, read, "{written}");
            // A library view's list has no word for following Slots.
            let library = value["c"].clone().try_into::<NameSet>().ok();
            let names = read.and_then(|read| match read {
                QueueListColumns::Own(set) => Some(set),
                QueueListColumns::SameAsSlots => None,
            });
            assert_eq!(library, names, "{written}");
        }
    }
}
