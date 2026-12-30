//! Navidrome API client — HTTP endpoints for the Subsonic/Native API
//!
//! Per-entity modules (albums, artists, songs, genres, playlists) plus shared
//! star/rating functionality and Subsonic URL helpers.

pub mod album_info;
pub mod albums;
pub mod artist_info;
pub mod artists;
pub mod client;
pub mod genres;
pub mod libraries;
pub mod lyrics;
pub(crate) mod pagination;
pub(crate) mod parse;
pub mod play_queue;
pub mod players;
pub mod playlists;
pub mod radios;
pub mod random;
pub mod rating;
pub mod scrobble;
pub mod scrobble_log;
pub mod similar;
pub mod songs;
pub mod sort;
pub mod star;
pub mod subsonic;
pub mod tags;
#[cfg(any(test, feature = "hermetic-test-dirs"))]
pub mod test_server;
pub mod transcodings;

/// Most requests one level of a load sends to the server at once: an
/// artist's batches of albums, a selection's or a Trawl crate's items. The
/// levels nest, so a selection of four big artists can have sixteen song
/// requests out at once. Four keeps a slow server's queue short while a load
/// of many items still overlaps their round trips.
pub(crate) const CONCURRENT_REQUESTS: usize = 4;
