//! Tests for update handlers.
//!
//! A test looks at what a handler sends on or asks the backend for
//! (`crate::test_session`), as well as at the state it changes.
//! Sub-modules group tests by the handler family they exercise; some files mix
//! a few related concerns where the original single-file section markers had
//! drifted (e.g. `general.rs` covers server version, light mode, task manager,
//! radios, and auth).

/// Take the process-global SSE connection slot for a test that reads it back
/// or needs it steady ([`crate::services::navidrome_sse::own_slot_for_test`]).
pub(super) fn sse_slot_guard() -> crate::services::navidrome_sse::SlotTestGuard {
    crate::services::navidrome_sse::own_slot_for_test()
}

mod account_picker;
mod accounts;
mod album_info;
mod albums_list;
mod artist_info;
mod artist_recs;
mod artists_list;
mod artwork;
mod artwork_064;
mod artwork_drag;
mod autohide_toolbar;
mod autoplay;
mod background_reload;
mod bar_over_cover;
mod boat;
mod card_rating;
mod collage_ids;
mod command_needs;
mod components;
mod cover_card;
mod cross_pane_drag;
mod day_picker;
mod default_playlist_picker;
mod discography;
mod discord;
mod docked_card;
mod drawn;
mod dynamic_accent;
mod editor;
mod editor_list;
mod enter_route;
mod eq_modal;
mod focused_row;
mod frame;
mod general;
mod genres_list;
mod harbour;
mod history;
mod hotkeys;
mod instant_mix;
mod ipc;
mod layout;
mod library;
mod library_lists;
mod library_refresh;
mod list_loading;
mod list_target;
mod list_texts;
mod listens;
mod login_accounts;
mod lyrics;
mod menus;
mod milkdrop;
mod milkdrop_picker;
mod mix_menu;
mod modals;
mod mpris;
mod panel_art;
mod placeholders;
mod playing;
mod playing_cover;
mod stats;
mod stats_listened;
mod stats_lower;
mod stats_marks;
#[macro_use]
mod navigation_macros;
mod nav_line;
mod nav_tabs;
mod navigation;
mod notifications;
mod page_loader;
mod pane_settings;
mod play_record;
mod playback;
mod player_style;
mod playlist_artwork;
mod playlist_favourites;
mod playlists;
mod playlists_list;
mod private_mode;
mod queue;
mod queue_columns;
mod queue_list;
mod queued_marks;
mod radio_artwork;
mod radios_list;
mod recap;
mod redesign_chrome;
mod remote;
mod roulette;
mod row_menus;
mod rules_editor;
mod scrobble;
mod seek;
mod session;
mod settings;
mod settings_chips;
mod settings_number_box;
mod settings_sidebar;
mod settings_slider;
mod similar_artists_modal;
mod similar_list;
mod slot_list;
mod slot_rows;
mod song_notification;
mod songs_list;
mod split_view;
mod star_rating;
mod state;
mod tab_numbers;
mod text_input_dialog;
mod theater;
mod theater_card;
mod theater_split;
mod toolbar;
mod track_artwork;
mod trawl_menu;
mod trawl_modal;
mod visualizer;
mod waveform;
mod window;
mod zoom;
