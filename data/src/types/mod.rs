//! Pure domain types — data models shared between backend and UI
//!
//! Entity types (Album, Artist, Song, Genre, Playlist), queue/sort modes,
//! hotkey configuration, user settings, and thread-safe reactive containers.

pub mod accessors;
pub mod active_playlist;
pub mod album;
pub mod artist;
pub mod artist_recs;
pub mod autoplay;
pub mod batch;
pub mod collage_artwork;
pub mod day_picker;
pub mod discography;
pub mod error;
pub mod filter;
pub mod genre;
pub mod history;
pub mod history_facts;
pub mod history_match;
mod history_names;
pub mod history_rows;
pub mod hotkey_config;
pub mod image_info;
pub mod info_modal;
pub mod instant_mix;
pub mod item_kind;
pub mod labeled_enum;
pub mod library;
pub mod library_lists;
pub mod library_query;
pub mod library_search;
pub mod list_columns;
pub mod lyrics;
pub mod name_set;
pub mod next_track_reset;
pub mod one_shot_shuffle;
pub mod paged_buffer;
pub mod pane_layout;
pub mod play_record;
pub mod player_override;
pub mod player_settings;
pub mod player_settings_schema;
pub mod playlist;
pub mod playlist_edit;
pub mod queue;
pub mod queue_sort_mode;
pub mod radio_station;
pub mod reactive;
pub mod rules_session;
#[cfg(test)]
pub(crate) mod saved_names;
pub mod setting_def;
pub mod setting_item;
pub mod setting_value;
pub mod settings;
pub mod settings_data;
pub mod settings_side_effect;
pub mod smart_criteria;
pub mod song;
pub mod song_pool;
pub mod song_source;
pub mod sort_mode;
pub mod stats;
pub mod stream_quality;
pub mod theme_file;
pub mod toast;
pub mod toml_settings;
pub mod toml_views;
pub mod trawl;
pub mod view_columns;
pub mod view_preferences;
pub mod visualizer_config;
pub mod waveform;
pub mod wire_enum;

pub use accessors::Named;
pub use item_kind::ItemKind;
pub use next_track_reset::NextTrackResetEffect;
pub use one_shot_shuffle::OneShotShuffle;
pub use song_source::SongSource;

pub fn deserialize_starred<'de, D>(deserializer: D) -> Result<bool, D::Error>
where
    D: serde::Deserializer<'de>,
{
    use serde::Deserialize;
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum StarredValue {
        Bool(bool),
        String(String),
    }

    match Option::<StarredValue>::deserialize(deserializer)? {
        Some(StarredValue::Bool(b)) => Ok(b),
        Some(StarredValue::String(s)) => Ok(!s.is_empty()),
        None => Ok(false),
    }
}

pub fn deserialize_starred_opt<'de, D>(deserializer: D) -> Result<Option<bool>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    use serde::Deserialize;
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum StarredValue {
        Bool(bool),
        String(String),
    }

    match Option::<StarredValue>::deserialize(deserializer)? {
        Some(StarredValue::Bool(b)) => Ok(Some(b)),
        Some(StarredValue::String(s)) => Ok(Some(!s.is_empty())),
        None => Ok(None),
    }
}
