//! Which views draw a scrolling list instead of slots (`library_lists`): their
//! names (every one on a new install). The Queue has a layout of its own (`QueueLayout`).

use crate::types::name_set::Named;

macro_rules! define_library_lists {
    ($( $(#[$doc:meta])* $variant:ident ( $key:literal, $label:literal ) ),* $(,)?) => {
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

            /// The key its badge in Settings writes through: a `general.` one,
            /// or a click would be written to config.toml under this name.
            pub fn setting_key(self) -> &'static str {
                match self {
                    $( Self::$variant => concat!("general.library_lists.", $key) ),*
                }
            }

            pub fn from_setting_key(key: &str) -> Option<Self> {
                Self::ALL.iter().copied().find(|list| list.setting_key() == key)
            }
        }
    };
}

define_library_lists! {
    Albums("albums", "Albums"),
    Artists("artists", "Artists"),
    Songs("songs", "Songs"),
    Genres("genres", "Genres"),
    Playlists("playlists", "Playlists"),
    /// Similar songs, and an artist's top songs.
    Similar("similar", "Similar"),
    Radios("radios", "Radios"),
    /// Every play of the server's log.
    History("history", "History"),
    PlaylistEditor("playlist_editor", "Playlist Editor"),
}
