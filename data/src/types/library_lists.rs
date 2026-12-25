//! Which views draw a scrolling list instead of slots (`library_lists`): their
//! names, none by default. The Queue has a layout of its own (`QueueLayout`).

use crate::types::name_set::Named;

macro_rules! define_library_lists {
    ($( $(#[$doc:meta])* $variant:ident ( $key:literal, $label:literal, $setting:literal ) ),* $(,)?) => {
        /// A view that can be a list.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub enum LibraryList {
            $( $(#[$doc])* $variant ),*
        }

        impl Named for LibraryList {
            const ALL: &'static [Self] = &[ $( Self::$variant ),* ];

            fn key(self) -> &'static str {
                match self { $( Self::$variant => $key ),* }
            }
        }

        impl LibraryList {
            /// The view's name.
            pub fn label(self) -> &'static str {
                match self { $( Self::$variant => $label ),* }
            }

            /// The key its badge in Settings writes through.
            pub fn setting_key(self) -> &'static str {
                match self { $( Self::$variant => $setting ),* }
            }

            pub fn from_setting_key(key: &str) -> Option<Self> {
                Self::ALL.iter().copied().find(|list| list.setting_key() == key)
            }
        }
    };
}

define_library_lists! {
    Albums("albums", "Albums", "library_lists.albums"),
    Artists("artists", "Artists", "library_lists.artists"),
    Songs("songs", "Songs", "library_lists.songs"),
    Genres("genres", "Genres", "library_lists.genres"),
    Playlists("playlists", "Playlists", "library_lists.playlists"),
    /// Similar songs, and an artist's top songs.
    Similar("similar", "Similar", "library_lists.similar"),
    Radios("radios", "Radios", "library_lists.radios"),
    PlaylistEditor("playlist_editor", "Playlist Editor", "library_lists.playlist_editor"),
}
