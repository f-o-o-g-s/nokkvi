//! App-level state types, grouped by domain.
//!
//! Each sub-module owns one cluster of related state (panes, playback,
//! artwork, …). Everything is re-exported here so callers continue to use
//! `crate::state::Foo` paths without caring which file the type lives in.
//!
//! # Construction convention
//!
//! State holders pick one of three shapes; prefer the simpler one when a
//! type's fields permit it. Don't force a `Default` impl onto a type that
//! doesn't have a sensible empty starting state — the absence is informative.
//!
//! 1. `#[derive(Default)]` — preferred when every field has a `Default`
//!    impl that produces the value the holder should start at. Used by
//!    `EngineState`, `ScrobbleState`, `PlaybackModes`, `LibraryData`,
//!    `LibraryCounts`, `ToastState`, `PaneFocus`, `ActivePlayback`,
//!    `PendingExpandState`.
//!
//! 2. Hand-written `impl Default` — when the holder has a sensible empty
//!    starting state but some field defaults aren't what the holder wants
//!    (e.g. `WindowState::width = 1200.0`,
//!    `CrossPaneDragUi::selection_count = 1`, or a string field that should
//!    start as `"Not Playing"`). Reach for this over `new()` when no
//!    constructor arguments are needed; reserve `new()` for shapes that
//!    genuinely need parameters or `NonZeroUsize` capacities that
//!    `#[derive]` can't express.
//!
//! 3. Neither — for types whose existence on the parent always implies a
//!    populated value (e.g. `StoredSession`, `ActivePlaylistContext`,
//!    `RouletteState`, `CrossPaneDragState`, `RadioPlaybackState`,
//!    `SimilarSongsState`, `PendingExpand`, `PendingTopPin`). The parent
//!    holds these inside `Option<T>` and constructs the inner only when
//!    the feature is actually active, so a blank Default would be a
//!    misleading shape.
//!
//! `ArtworkState` uses pattern (2) because it threads non-zero LRU
//! capacities into `SnapshottedLru::new`; `CollageArtworkCache::new()`
//! exists for the same reason — `#[derive(Default)]` cannot express
//! `NonZeroUsize` capacities at compile time.

mod accounts;
mod album_info;
mod artist_info;
mod artist_recs;
mod artwork;
mod audio;
mod autoplay;
mod centred_fetch;
mod discord;
mod dynamic_accent;
mod harbour;
mod history;
mod idle;
mod layout;
mod library;
mod list_loading;
mod listened;
mod listens;
mod lyrics;
mod milkdrop;
mod panes;
mod pending;
mod play_recorder;
mod playback;
mod playlist_appends;
mod playlist_editor;
mod private_mode;
mod recap;
mod roulette;
mod rules_session;
mod scrobble;
mod seek;
mod session;
mod similar;
mod snapshotted_lru;
mod song_notification;
mod stale_drop;
mod stats;
mod stats_marks;
mod theater;
mod theater_split;
mod toast;
mod track_info;
mod transient_chrome;
mod trawl;
mod waveform;
mod window;

pub(crate) use accounts::*;
pub(crate) use album_info::*;
pub(crate) use artist_info::*;
pub(crate) use artist_recs::*;
pub(crate) use artwork::*;
pub(crate) use audio::*;
pub(crate) use autoplay::*;
pub(crate) use centred_fetch::CENTRE_SETTLE;
pub(crate) use discord::{CoverAnswer, DiscordState};
pub(crate) use dynamic_accent::*;
pub(crate) use harbour::*;
pub(crate) use history::*;
pub(crate) use idle::*;
pub(crate) use layout::*;
pub(crate) use library::*;
pub(crate) use list_loading::*;
pub(crate) use listened::*;
pub(crate) use listens::*;
pub(crate) use lyrics::*;
pub(crate) use milkdrop::*;
pub(crate) use panes::*;
pub(crate) use pending::*;
pub(crate) use play_recorder::*;
pub(crate) use playback::*;
pub(crate) use playlist_appends::*;
pub(crate) use playlist_editor::*;
pub(crate) use private_mode::*;
pub(crate) use recap::*;
pub(crate) use roulette::*;
pub(crate) use rules_session::*;
pub(crate) use scrobble::*;
pub(crate) use seek::*;
pub(crate) use session::*;
pub(crate) use similar::*;
pub(crate) use song_notification::*;
pub(crate) use stale_drop::*;
pub(crate) use stats::*;
pub(crate) use stats_marks::*;
pub(crate) use theater::*;
pub(crate) use theater_split::*;
pub(crate) use toast::*;
pub(crate) use track_info::*;
pub(crate) use transient_chrome::*;
pub(crate) use trawl::*;
pub(crate) use waveform::*;
pub(crate) use window::*;
