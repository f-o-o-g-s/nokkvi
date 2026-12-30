//! Finds the library song a ListenBrainz listen was of: by MusicBrainz
//! recording id first, then by folded artist and title. Pure: it is built from
//! the songs at hand and asks nobody.

use crate::types::history::{HistorySong, ListenText};

/// The songs a listen can be matched to.
#[derive(Debug, Clone, Default)]
pub struct SongIndex {}

impl SongIndex {
    pub fn new<'a>(songs: impl IntoIterator<Item = &'a HistorySong>) -> Self {
        let mut index = Self::default();
        index.extend(songs);
        index
    }

    /// Add more songs, as lookups bring them in.
    pub fn extend<'a>(&mut self, _songs: impl IntoIterator<Item = &'a HistorySong>) {}

    /// The id of the library song `listen` was of.
    pub fn find(&self, _listen: &ListenText) -> Option<&str> {
        None
    }
}
