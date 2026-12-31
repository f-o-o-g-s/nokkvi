//! Backend services — API clients, persistence, and domain logic
//!
//! Includes Navidrome API client (`api/`), auth, queue management (redb persistence),
//! playback navigation (QueueNavigator with playback history), settings management,
//! task management, and state storage.

pub mod api;
pub mod api_key;
pub mod auth;
pub mod autoeq;
pub mod config_format;
pub mod deezer_similar;
pub mod discord_rpc;
pub mod font_discovery;
pub mod history_store;
pub mod listenbrainz_history;
pub mod listenbrainz_similar;
pub mod listenbrainz_stats;
pub mod lyrics_source;
pub mod milkdrop_presets;
pub mod navidrome_events;
pub mod play_record_store;
pub mod playback;
pub mod queue;
pub mod radio_art_store;
pub mod radio_scrobble;
pub mod settings;
pub mod settings_tables;
pub mod state_storage;
pub(crate) mod storage_keys;
pub mod task_manager;
pub mod theme_loader;
pub mod toml_settings_io;
pub mod unreadable;
pub mod waveform;
