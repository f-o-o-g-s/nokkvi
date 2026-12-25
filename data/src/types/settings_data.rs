//! Per-tab settings data passed to the macro-emitted items builders.
//!
//! `define_settings!` emits one `build_<tab>_tab_settings_items(data: &<TabData>)`
//! helper per tab; the helper reads each entry's `ui_meta.read_field` closure
//! against the data struct here. UI-crate hand-written builders (in
//! `src/views/settings/items_*.rs`) construct one of these from live config
//! state and pass it to the helper.
//!
//! These types live in the data crate so `define_settings!` (also in the data
//! crate) can reference them at expansion time. They are iced-free —
//! `Cow<'static, str>` string slots, primitives, and `f64` only. The UI crate
//! re-exports each via `pub(crate) use nokkvi_data::types::settings_data::...;`
//! so existing import paths in the items modules keep resolving.
//!
//! String fields use `Cow<'static, str>` so the same struct accepts either a
//! `&'static str` literal (zero-cost `Cow::Borrowed` in test fixtures) or an
//! owned `String` (live config snapshot in production). `Default` is
//! implemented with a recognizable `"test-default"` sentinel so any path that
//! accidentally reads it in production is obvious.

use std::borrow::Cow;

/// Data needed by the General tab builder.
#[derive(Debug, Clone)]
pub struct GeneralSettingsData {
    pub server_url: Cow<'static, str>,
    pub username: Cow<'static, str>,
    pub start_view: Cow<'static, str>,
    pub stable_viewport: bool,
    pub auto_follow_playing: bool,
    pub enter_behavior: Cow<'static, str>,
    pub enter_shuffle: bool,
    pub harbour_expandable_shelves: bool,
    /// Seconds the Seek Backward / Seek Forward keys jump.
    pub seek_step_secs: i64,
    pub local_music_path: Cow<'static, str>,
    /// Verbose-config mode label ("On" / "Off" / "Clean").
    pub verbose_config: Cow<'static, str>,
    pub library_page_size: Cow<'static, str>,
    pub artwork_resolution: Cow<'static, str>,
    /// Track Artwork label ("Album Cover" / "Track's Own Cover").
    pub track_artwork: Cow<'static, str>,
    pub show_album_artists_only: bool,
    pub similar_artists_online: bool,
    pub similar_artists_deezer: bool,
    pub group_artist_albums: bool,
    pub suppress_library_refresh_toasts: bool,
    pub show_tray_icon: bool,
    pub close_to_tray: bool,
}

impl GeneralSettingsData {
    /// The rows' values for `live`. The two login mirrors (`server_url`,
    /// `username`) are not settings and stay empty: the app fills them from
    /// the login form.
    pub fn from_live(live: &crate::types::player_settings::LivePlayerSettings) -> Self {
        Self {
            server_url: Cow::Borrowed(""),
            username: Cow::Borrowed(""),
            start_view: live.start_view.clone().into(),
            stable_viewport: live.stable_viewport,
            auto_follow_playing: live.auto_follow_playing,
            enter_behavior: live.enter_behavior.as_label().into(),
            enter_shuffle: live.enter_shuffle,
            harbour_expandable_shelves: live.harbour_expandable_shelves,
            seek_step_secs: i64::from(live.seek_step_secs),
            local_music_path: live.local_music_path.clone().into(),
            verbose_config: live.verbose_config.as_label().into(),
            library_page_size: live.library_page_size.as_label().into(),
            artwork_resolution: live.artwork_resolution.as_label().into(),
            track_artwork: live.track_artwork.as_label().into(),
            show_album_artists_only: live.show_album_artists_only,
            similar_artists_online: live.similar_artists_online,
            similar_artists_deezer: live.similar_artists_deezer,
            group_artist_albums: live.group_artist_albums,
            suppress_library_refresh_toasts: live.suppress_library_refresh_toasts,
            show_tray_icon: live.show_tray_icon,
            close_to_tray: live.close_to_tray,
        }
    }
}

impl Default for GeneralSettingsData {
    fn default() -> Self {
        Self {
            server_url: Cow::Borrowed("test-default"),
            username: Cow::Borrowed("test-default"),
            start_view: Cow::Borrowed("test-default"),
            stable_viewport: false,
            auto_follow_playing: false,
            enter_behavior: Cow::Borrowed("test-default"),
            enter_shuffle: false,
            harbour_expandable_shelves: false,
            seek_step_secs: 0,
            local_music_path: Cow::Borrowed("test-default"),
            verbose_config: Cow::Borrowed("test-default"),
            library_page_size: Cow::Borrowed("test-default"),
            artwork_resolution: Cow::Borrowed("test-default"),
            track_artwork: Cow::Borrowed("test-default"),
            show_album_artists_only: false,
            similar_artists_online: false,
            similar_artists_deezer: false,
            group_artist_albums: false,
            suppress_library_refresh_toasts: false,
            show_tray_icon: false,
            close_to_tray: false,
        }
    }
}

/// Data needed by the Interface tab builder.
#[derive(Debug, Clone, PartialEq)]
pub struct InterfaceSettingsData {
    pub nav_layout: Cow<'static, str>,
    pub nav_display_mode: Cow<'static, str>,
    pub track_info_display: Cow<'static, str>,
    pub slot_row_height: Cow<'static, str>,
    pub horizontal_volume: bool,
    pub autohide_toolbar: bool,
    pub autohide_toolbar_height: i64,
    pub autohide_toolbar_grip: bool,
    pub autohide_collapsed_appearance: Cow<'static, str>,
    pub toolbar_style: Cow<'static, str>,
    pub mini_player_show_volume: bool,
    pub mini_player_show_modes: bool,
    pub mini_player_show_artwork: bool,
    /// Seek bar style label for the normal bar (Classic / Line / Capsule / Cells / Waveform).
    pub seekbar_style: Cow<'static, str>,
    /// Player Style label (Card / Bar / Mini Player): what the player is now,
    /// so what a pane of the layout holds comes before the pick.
    pub player_style: Cow<'static, str>,
    /// Seek bar style label for the mini player.
    pub mini_player_seekbar_style: Cow<'static, str>,
    pub slot_text_links: bool,
    pub number_keys_follow_tab_order: bool,
    /// The nav tabs' order as saved (tab keys; empty = the built-in order):
    /// the Visible Tabs row lists its badges in it.
    pub nav_tab_order: Vec<String>,
    /// The nav items the bars leave out (tab keys, `harbour`, `libraries`):
    /// the badges that read off in Visible Tabs / Visible Buttons.
    pub nav_hidden_items: Vec<String>,
    /// The player bar's mode buttons kept in its overflow menu only (mode
    /// keys): the badges that read off in the two Mode Buttons rows.
    pub player_bar_menu_modes: Vec<String>,
    /// Show Active Mode Buttons toggle.
    pub player_bar_show_active_modes: bool,
    /// Over the Cover toggle.
    pub player_bar_over_cover: bool,
    /// Over the Cover Style label (Card / Bar).
    pub player_bar_over_cover_style: Cow<'static, str>,
    /// Card Surface label (Tinted / Frosted / Theme).
    pub player_bar_card_surface: Cow<'static, str>,
    /// Card Corners label (Match App / Square / Round).
    pub player_bar_card_corners: Cow<'static, str>,
    /// Card Position label (Top / Middle / Bottom).
    pub player_bar_card_position: Cow<'static, str>,
    /// Rating Stars toggle (the Now Playing card's).
    pub player_bar_card_rating: bool,
    /// Card Mode Keys label (All / Only Active / None).
    pub player_bar_card_keys: Cow<'static, str>,
    /// Over the Cover's Auto-Hide toggle.
    pub player_bar_over_cover_auto_hide: bool,
    /// A pane of the layout holds the player, so a pick of the Player Style
    /// changes that pane. No setting: which rows show, and their words.
    pub player_in_pane: bool,
    /// Lock Pane Sizes toggle.
    pub lock_pane_sizes: bool,
    /// One Strip toggle.
    pub nav_one_strip: bool,
    /// Single View Button toggle.
    pub nav_view_button: bool,
    /// App Menu Button at End toggle.
    pub nav_menu_at_end: bool,
    /// Scrollbar visibility label (On hover / Always / Hidden).
    pub scrollbar_visibility: Cow<'static, str>,
    /// Queue layout label (Slots / List / Albums).
    pub queue_layout: Cow<'static, str>,
    pub list_row_height: Cow<'static, str>,
    pub list_spacing: Cow<'static, str>,
    /// The views shown as lists: the lit badges of Show as a List.
    pub library_lists: crate::types::name_set::NameSet,
    /// Icon set label (Lucide / Phosphor).
    pub icon_set: Cow<'static, str>,
    pub font_family: Cow<'static, str>,
    pub strip_show_title: bool,
    pub strip_show_artist: bool,
    pub strip_show_album: bool,
    pub strip_show_format_info: bool,
    pub strip_merged_mode: bool,
    pub strip_show_labels: bool,
    pub strip_separator: Cow<'static, str>,
    pub strip_click_action: Cow<'static, str>,
    pub albums_artwork_overlay: bool,
    pub artists_artwork_overlay: bool,
    pub songs_artwork_overlay: bool,
    pub playlists_artwork_overlay: bool,
    /// Artwork column display mode label (Auto / Always (Native) / Always (Stretched) / Never)
    pub artwork_column_mode: Cow<'static, str>,
    /// Artwork column stretch fit label (Cover / Fill) — only consumed when mode is stretched.
    pub artwork_column_stretch_fit: Cow<'static, str>,
    /// Cover Art label (Show / Hide in Theater Mode / Hide everywhere).
    pub artwork_cover: Cow<'static, str>,
    /// Cover Pane Fit label (Native / Crop to Fill / Stretch).
    pub cover_pane_fit: Cow<'static, str>,
    /// Theater Cover Fit label (Native / Crop to Fill / Stretch).
    pub theater_cover_fit: Cow<'static, str>,
    /// Extend Cover Edges toggle.
    pub cover_extend_edges: bool,
    /// Theater Controls label (Auto-hide / Always shown / Always hidden).
    pub theater_controls: Cow<'static, str>,
    /// Theater Fills the Screen toggle.
    pub theater_window_fullscreen: bool,
    /// Auto-mode max artwork fraction of the window's short axis (0.30..=0.70).
    pub artwork_auto_max_pct: f64,
    /// Always-Vertical artwork height as a fraction of window height (0.10..=0.80).
    pub artwork_vertical_height_pct: f64,
    /// Interface Scale factor (0.5..=2.0), settled (`settle_ui_scale`).
    pub ui_scale: f64,
}

impl InterfaceSettingsData {
    /// The rows' values for `live`, read straight off the settings. The app
    /// builds its own from the theme atomics instead (they are what the UI
    /// draws with), and those are only as current as the load handler that
    /// fills them, so tests hold the two equal.
    pub fn from_live(live: &crate::types::player_settings::LivePlayerSettings) -> Self {
        Self {
            nav_layout: live.nav_layout.as_label().into(),
            nav_display_mode: live.nav_display_mode.as_label().into(),
            track_info_display: live.track_info_display.as_label().into(),
            slot_row_height: live.slot_row_height.as_label().into(),
            horizontal_volume: live.horizontal_volume,
            autohide_toolbar: live.autohide_toolbar,
            autohide_toolbar_height: i64::from(live.autohide_toolbar_height),
            autohide_toolbar_grip: live.autohide_toolbar_grip,
            autohide_collapsed_appearance: live.autohide_collapsed_appearance.as_label().into(),
            toolbar_style: live.toolbar_style.as_label().into(),
            mini_player_show_volume: live.mini_player_show_volume,
            mini_player_show_modes: live.mini_player_show_modes,
            mini_player_show_artwork: live.mini_player_show_artwork,
            seekbar_style: live.seekbar_style.as_label().into(),
            player_style: live.player_style().as_label().into(),
            mini_player_seekbar_style: live.mini_player_seekbar_style.as_label().into(),
            slot_text_links: live.slot_text_links,
            number_keys_follow_tab_order: live.number_keys_follow_tab_order,
            nav_tab_order: live.nav_tab_order.clone(),
            nav_hidden_items: live.nav_hidden_items.clone(),
            player_bar_menu_modes: live.player_bar_menu_modes.clone(),
            player_bar_show_active_modes: live.player_bar_show_active_modes,
            player_bar_over_cover: live.player_bar_over_cover,
            player_bar_over_cover_style: live.player_bar_over_cover_style.as_label().into(),
            player_bar_card_surface: live.player_bar_card_surface.as_label().into(),
            player_bar_card_corners: live.player_bar_card_corners.as_label().into(),
            player_bar_card_position: live.player_bar_card_position.as_label().into(),
            player_bar_card_rating: live.player_bar_card_rating,
            player_bar_card_keys: live.player_bar_card_keys.as_label().into(),
            player_bar_over_cover_auto_hide: live.player_bar_over_cover_auto_hide,
            // The app's panes know; the settings hold only a layout's text.
            player_in_pane: false,
            lock_pane_sizes: live.lock_pane_sizes,
            nav_one_strip: live.nav_one_strip,
            nav_view_button: live.nav_view_button,
            nav_menu_at_end: live.nav_menu_at_end,
            scrollbar_visibility: live.scrollbar_visibility.as_label().into(),
            queue_layout: live.queue_layout.as_label().into(),
            list_row_height: live.list_row_height.as_label().into(),
            list_spacing: live.list_spacing.as_label().into(),
            library_lists: live.library_lists.clone(),
            icon_set: live.icon_set.as_label().into(),
            font_family: live.font_family.clone().into(),
            strip_show_title: live.strip_show_title,
            strip_show_artist: live.strip_show_artist,
            strip_show_album: live.strip_show_album,
            strip_show_format_info: live.strip_show_format_info,
            strip_merged_mode: live.strip_merged_mode,
            strip_show_labels: live.strip_show_labels,
            strip_separator: live.strip_separator.as_label().into(),
            strip_click_action: live.strip_click_action.as_label().into(),
            albums_artwork_overlay: live.albums_artwork_overlay,
            artists_artwork_overlay: live.artists_artwork_overlay,
            songs_artwork_overlay: live.songs_artwork_overlay,
            playlists_artwork_overlay: live.playlists_artwork_overlay,
            artwork_column_mode: live.artwork_column_mode.as_label().into(),
            artwork_column_stretch_fit: live.artwork_column_stretch_fit.as_label().into(),
            artwork_cover: live.artwork_cover.as_label().into(),
            cover_pane_fit: live.cover_pane_fit.as_label().into(),
            theater_cover_fit: live.theater_cover_fit.as_label().into(),
            cover_extend_edges: live.cover_extend_edges,
            theater_controls: live.theater_controls.as_label().into(),
            theater_window_fullscreen: live.theater_window_fullscreen,
            artwork_auto_max_pct: f64::from(live.artwork_auto_max_pct),
            artwork_vertical_height_pct: f64::from(live.artwork_vertical_height_pct),
            ui_scale: f64::from(crate::types::player_settings::settle_ui_scale(
                live.ui_scale,
            )),
        }
    }
}

impl Default for InterfaceSettingsData {
    fn default() -> Self {
        Self {
            nav_layout: Cow::Borrowed("test-default"),
            nav_display_mode: Cow::Borrowed("test-default"),
            track_info_display: Cow::Borrowed("test-default"),
            slot_row_height: Cow::Borrowed("test-default"),
            horizontal_volume: false,
            autohide_toolbar: false,
            autohide_toolbar_height: 6,
            autohide_toolbar_grip: true,
            autohide_collapsed_appearance: Cow::Borrowed("test-default"),
            toolbar_style: Cow::Borrowed("test-default"),
            mini_player_show_volume: true,
            mini_player_show_modes: true,
            mini_player_show_artwork: true,
            seekbar_style: Cow::Borrowed("test-default"),
            player_style: Cow::Borrowed("Bar"),
            mini_player_seekbar_style: Cow::Borrowed("test-default"),
            slot_text_links: false,
            number_keys_follow_tab_order: false,
            nav_tab_order: Vec::new(),
            nav_hidden_items: Vec::new(),
            player_bar_menu_modes: Vec::new(),
            player_bar_show_active_modes: false,
            player_bar_over_cover: false,
            player_bar_over_cover_style: Cow::Borrowed("test-default"),
            player_bar_card_surface: Cow::Borrowed("test-default"),
            player_bar_card_corners: Cow::Borrowed("test-default"),
            player_bar_card_position: Cow::Borrowed("test-default"),
            player_bar_card_rating: true,
            player_bar_card_keys: Cow::Borrowed("test-default"),
            player_bar_over_cover_auto_hide: true,
            player_in_pane: false,
            lock_pane_sizes: false,
            nav_one_strip: true,
            nav_view_button: false,
            nav_menu_at_end: false,
            scrollbar_visibility: Cow::Borrowed("test-default"),
            queue_layout: Cow::Borrowed("test-default"),
            list_row_height: Cow::Borrowed("test-default"),
            list_spacing: Cow::Borrowed("test-default"),
            library_lists: Default::default(),
            icon_set: Cow::Borrowed("test-default"),
            font_family: Cow::Borrowed("test-default"),
            strip_show_title: false,
            strip_show_artist: false,
            strip_show_album: false,
            strip_show_format_info: false,
            strip_merged_mode: false,
            strip_show_labels: false,
            strip_separator: Cow::Borrowed("test-default"),
            strip_click_action: Cow::Borrowed("test-default"),
            albums_artwork_overlay: false,
            artists_artwork_overlay: false,
            songs_artwork_overlay: false,
            playlists_artwork_overlay: false,
            artwork_column_mode: Cow::Borrowed("test-default"),
            artwork_column_stretch_fit: Cow::Borrowed("test-default"),
            artwork_cover: Cow::Borrowed("test-default"),
            cover_pane_fit: Cow::Borrowed("test-default"),
            theater_cover_fit: Cow::Borrowed("test-default"),
            cover_extend_edges: true,
            theater_controls: Cow::Borrowed("test-default"),
            theater_window_fullscreen: false,
            artwork_auto_max_pct: 0.0,
            artwork_vertical_height_pct: 0.0,
            ui_scale: 0.0,
        }
    }
}

/// Data needed by the Playback tab builder.
#[derive(Debug, Clone)]
pub struct PlaybackSettingsData {
    pub crossfade_enabled: bool,
    /// Lyrics mode label ("Off" / "On" / "Auto").
    pub lyrics_mode: Cow<'static, str>,
    pub lyrics_fetch_online: bool,
    /// Cover-blur label ("Off" / "Light" / "Medium" / "Heavy").
    pub lyrics_backdrop_blur: Cow<'static, str>,
    /// Word-highlight label ("Off" / "Sweep" / "Word").
    pub lyrics_word_highlight: Cow<'static, str>,
    /// Lyrics alignment label ("Left" / "Center" / "Right").
    pub lyrics_alignment: Cow<'static, str>,
    /// Lyric text size multiplier (0.5..=2.0; the row shows it as a percent).
    pub lyrics_text_size: f64,
    /// Other-lines fade label ("Bright" / "Normal" / "Dim" / "Faint").
    pub lyrics_other_lines: Cow<'static, str>,
    /// Bit-perfect mode label ("Off" / "Strict" / "Relaxed").
    pub bit_perfect: Cow<'static, str>,
    pub crossfade_duration_secs: i64,
    /// Crossfade curve label ("Equal Power" / "Constant Gain" / "Linear").
    pub crossfade_curve: Cow<'static, str>,
    /// Minimum track length (seconds) below which transitions play gapless.
    pub crossfade_min_track_secs: i64,
    /// Whether sequential same-album tracks skip the blend (album-continuity gate).
    pub crossfade_album_gapless: bool,
    /// Whether new non-bit-perfect streams get the ~20 ms de-click onset ramp.
    pub smooth_track_starts: bool,
    /// Whether pause/resume ramp the volume instead of cutting (opt-in).
    pub fade_on_pause: bool,
    /// Pause/resume ramp length in milliseconds (20–500).
    pub fade_pause_ms: i64,
    /// Whether stopping playback ramps the volume down instead of cutting (opt-in).
    pub fade_on_stop: bool,
    /// Stop ramp length in milliseconds (20–500).
    pub fade_stop_ms: i64,
    /// Whether radio↔queue switches fade out and back in instead of hard-cutting (opt-in).
    pub fade_radio_transitions: bool,
    /// "Fade on Skip" mode label ("Off" / "Boundary Fade" / "Crossfade").
    pub fade_on_skip: Cow<'static, str>,
    /// "Fade on Skip" length in seconds (1–4).
    pub fade_skip_secs: i64,
    /// Whether silent tails/lead-ins are skipped at track transitions (M8, opt-in).
    pub skip_silence: bool,
    /// Gap / overlap trim in seconds (−2..+2; negative = overlap, positive = gap).
    pub crossfade_offset_secs: i64,
    /// Whether the crossfade length snaps to whole bars of the outgoing BPM (M8, opt-in).
    pub crossfade_bar_snap: bool,
    /// Whether Previous restarts the current track past the threshold (default false).
    pub rewind_on_previous: bool,
    /// Whether Autoplay adds songs when the queue runs low (default false).
    pub autoplay_enabled: bool,
    /// Skip Low-Rated Songs label ("1 star" / "2 stars and below" / "3 stars and below").
    pub skip_low_rated: Cow<'static, str>,
    /// Stream format label ("Original" / "Opus" / "MP3").
    pub stream_format: Cow<'static, str>,
    /// Max bitrate label ("64 kbps" … "320 kbps").
    pub stream_max_bitrate: Cow<'static, str>,
    /// Volume-normalization mode label ("Off" / "AGC" / "ReplayGain (Track)" / "ReplayGain (Album)")
    pub volume_normalization: Cow<'static, str>,
    pub normalization_level: Cow<'static, str>,
    /// Pre-amp dB applied on top of resolved ReplayGain (rounded to int for UI).
    pub replay_gain_preamp_db: i64,
    /// Fallback dB for tracks with no ReplayGain tags.
    pub replay_gain_fallback_db: i64,
    /// Whether untagged tracks fall through to AGC.
    pub replay_gain_fallback_to_agc: bool,
    /// Whether the resolver clamps gain so peak·gain ≤ 1.0.
    pub replay_gain_prevent_clipping: bool,
    pub scrobbling_enabled: bool,
    /// Scrobble threshold as a fraction (0.25–0.90).
    pub scrobble_threshold: f64,
    /// Whether internet-radio scrobbling (direct to ListenBrainz) is enabled.
    pub radio_scrobbling_enabled: bool,
    /// Absolute seconds a radio track must play before it scrobbles.
    pub radio_scrobble_threshold_secs: i64,
    /// Whether radio now-playing updates are sent.
    pub radio_now_playing_enabled: bool,
    /// Whether Discord Rich Presence is on.
    pub discord_presence: bool,
    /// Discord application id override (empty = nokkvi's own application).
    pub discord_app_id: Cow<'static, str>,
    /// Which layer supplies each radio-scrobble credential (env / config.toml /
    /// redb / unset), so the settings rows show "Saved" vs "Set in config.toml"
    /// vs "Set via env var" — and a GUI clear can warn when a higher layer still
    /// shadows it.
    pub listenbrainz_source: crate::services::radio_scrobble::source::CredSource,
    pub lastfm_credentials_source: crate::services::radio_scrobble::source::CredSource,
    /// Linked Last.fm username, empty when not connected.
    pub lastfm_username: Cow<'static, str>,
    pub quick_add_to_playlist: bool,
    pub default_playlist_name: Cow<'static, str>,
    pub queue_show_default_playlist: bool,
    /// Whether the rate-this-track desktop reminder is enabled.
    pub rating_reminder_enabled: bool,
    /// Whether a desktop notification fires when a rating changes via a hotkey
    /// or the `nokkvi rate` IPC verb.
    pub rating_change_notification_enabled: bool,
    /// Whether a desktop notification fires when a track is loved/unloved via
    /// the love hotkey or the `nokkvi love` IPC verb.
    pub love_change_notification_enabled: bool,
    /// Song change notification label ("Off" / "When Unfocused" / "Always").
    /// The app's own sounds' volume (0..=1; the row shows it as a percent).
    pub sfx_volume: f64,
    pub song_change_notification: Cow<'static, str>,
    /// Reminder trigger label ("On Scrobble" / "Percentage Played").
    pub rating_reminder_trigger: Cow<'static, str>,
    /// Percent of the track played that fires the reminder (percentage mode).
    pub rating_reminder_percent: i64,
    /// What nokkvi's own player row on the server forces on its streams
    /// (`AppService::server_player_override`), shown read-only under
    /// Streaming Quality; `None` hides the row.
    pub server_player_override: Option<crate::types::player_override::PlayerOverride>,
}

impl PlaybackSettingsData {
    /// The rows' values for `live`. What is not a setting stays neutral: the
    /// radio-scrobble credential sources and the Last.fm name (read from redb
    /// by the app) and the server's player override (asked of the server).
    pub fn from_live(live: &crate::types::player_settings::LivePlayerSettings) -> Self {
        use crate::services::radio_scrobble::source::CredSource;
        Self {
            crossfade_enabled: live.crossfade_enabled,
            lyrics_mode: live.lyrics_mode.as_label().into(),
            lyrics_fetch_online: live.lyrics_fetch_online,
            lyrics_backdrop_blur: live.lyrics_backdrop_blur.as_label().into(),
            lyrics_word_highlight: live.lyrics_word_highlight.as_label().into(),
            lyrics_alignment: live.lyrics_alignment.as_label().into(),
            lyrics_text_size: f64::from(live.lyrics_text_size),
            lyrics_other_lines: live.lyrics_other_lines.as_label().into(),
            bit_perfect: live.bit_perfect.as_label().into(),
            crossfade_duration_secs: i64::from(live.crossfade_duration_secs),
            crossfade_curve: live.crossfade_curve.as_label().into(),
            crossfade_min_track_secs: i64::from(live.crossfade_min_track_secs),
            crossfade_album_gapless: live.crossfade_album_gapless,
            smooth_track_starts: live.smooth_track_starts,
            fade_on_pause: live.fade_on_pause,
            fade_pause_ms: i64::from(live.fade_pause_ms),
            fade_on_stop: live.fade_on_stop,
            fade_stop_ms: i64::from(live.fade_stop_ms),
            fade_radio_transitions: live.fade_radio_transitions,
            fade_on_skip: live.fade_on_skip.as_label().into(),
            fade_skip_secs: i64::from(live.fade_skip_secs),
            skip_silence: live.skip_silence,
            crossfade_offset_secs: i64::from(live.crossfade_offset_secs),
            crossfade_bar_snap: live.crossfade_bar_snap,
            rewind_on_previous: live.rewind_on_previous,
            autoplay_enabled: live.autoplay_enabled,
            skip_low_rated: live.skip_low_rated.as_label().into(),
            stream_format: live.stream_format.as_label().into(),
            stream_max_bitrate: live.stream_max_bitrate.as_label().into(),
            volume_normalization: live.volume_normalization.as_label().into(),
            normalization_level: live.normalization_level.as_label().into(),
            replay_gain_preamp_db: live.replay_gain_preamp_db.round() as i64,
            replay_gain_fallback_db: live.replay_gain_fallback_db.round() as i64,
            replay_gain_fallback_to_agc: live.replay_gain_fallback_to_agc,
            replay_gain_prevent_clipping: live.replay_gain_prevent_clipping,
            scrobbling_enabled: live.scrobbling_enabled,
            scrobble_threshold: f64::from(live.scrobble_threshold),
            radio_scrobbling_enabled: live.radio_scrobbling_enabled,
            radio_scrobble_threshold_secs: i64::from(live.radio_scrobble_threshold_secs),
            radio_now_playing_enabled: live.radio_now_playing_enabled,
            discord_presence: live.discord_presence,
            discord_app_id: live.discord_app_id.clone().into(),
            listenbrainz_source: CredSource::Unset,
            lastfm_credentials_source: CredSource::Unset,
            lastfm_username: Cow::Borrowed(""),
            quick_add_to_playlist: live.quick_add_to_playlist,
            default_playlist_name: live.default_playlist_name.clone().into(),
            queue_show_default_playlist: live.queue_show_default_playlist,
            rating_reminder_enabled: live.rating_reminder_enabled,
            rating_change_notification_enabled: live.rating_change_notification_enabled,
            love_change_notification_enabled: live.love_change_notification_enabled,
            sfx_volume: f64::from(live.sfx_volume),
            song_change_notification: live.song_change_notification.as_label().into(),
            rating_reminder_trigger: live.rating_reminder_trigger.as_label().into(),
            rating_reminder_percent: i64::from(live.rating_reminder_percent),
            server_player_override: None,
        }
    }
}

impl Default for PlaybackSettingsData {
    fn default() -> Self {
        Self {
            crossfade_enabled: false,
            lyrics_mode: Cow::Borrowed("test-default"),
            lyrics_fetch_online: false,
            lyrics_backdrop_blur: Cow::Borrowed("test-default"),
            lyrics_word_highlight: Cow::Borrowed("test-default"),
            lyrics_alignment: Cow::Borrowed("test-default"),
            lyrics_text_size: 0.0,
            lyrics_other_lines: Cow::Borrowed("test-default"),
            bit_perfect: Cow::Borrowed("test-default"),
            crossfade_duration_secs: 0,
            crossfade_curve: Cow::Borrowed("test-default"),
            crossfade_min_track_secs: 0,
            crossfade_album_gapless: false,
            smooth_track_starts: false,
            fade_on_pause: false,
            fade_pause_ms: 0,
            fade_on_stop: false,
            fade_stop_ms: 0,
            fade_radio_transitions: false,
            fade_on_skip: Cow::Borrowed("test-default"),
            fade_skip_secs: 0,
            skip_silence: false,
            crossfade_offset_secs: 0,
            crossfade_bar_snap: false,
            rewind_on_previous: false,
            autoplay_enabled: false,
            skip_low_rated: Cow::Borrowed("test-default"),
            stream_format: Cow::Borrowed("test-default"),
            stream_max_bitrate: Cow::Borrowed("test-default"),
            volume_normalization: Cow::Borrowed("test-default"),
            normalization_level: Cow::Borrowed("test-default"),
            replay_gain_preamp_db: 0,
            replay_gain_fallback_db: 0,
            replay_gain_fallback_to_agc: false,
            replay_gain_prevent_clipping: false,
            scrobbling_enabled: false,
            scrobble_threshold: 0.0,
            radio_scrobbling_enabled: false,
            radio_scrobble_threshold_secs: 0,
            radio_now_playing_enabled: false,
            discord_presence: false,
            discord_app_id: Cow::Borrowed(""),
            listenbrainz_source: crate::services::radio_scrobble::source::CredSource::Unset,
            lastfm_credentials_source: crate::services::radio_scrobble::source::CredSource::Unset,
            lastfm_username: Cow::Borrowed(""),
            quick_add_to_playlist: false,
            default_playlist_name: Cow::Borrowed("test-default"),
            queue_show_default_playlist: false,
            rating_reminder_enabled: false,
            rating_change_notification_enabled: false,
            love_change_notification_enabled: false,
            sfx_volume: 0.0,
            song_change_notification: Cow::Borrowed("test-default"),
            rating_reminder_trigger: Cow::Borrowed("test-default"),
            rating_reminder_percent: 0,
            server_player_override: None,
        }
    }
}

/// Data needed by the Visualizer tab builder — one slot per macro-emitted
/// row (the `ui_meta.read_field` closures in
/// `settings_tables/visualizer.rs` read these). Populated from the live
/// [`VisualizerConfig`][crate::types::visualizer_config::VisualizerConfig]
/// via the `From<&VisualizerConfig>` impl; enum slots carry WIRE strings
/// (`as_wire_str`), matching the wire-keyed visualizer dropdowns.
#[derive(Debug, Clone)]
pub struct VisualizerSettingsData {
    pub height_percent: f64,
    pub card_height_percent: f64,
    pub card_over_cover: bool,
    pub opacity: f64,
    pub bloom: bool,
    pub bloom_intensity: f64,
    pub beat_reactivity: f64,
    pub crt: f64,
    pub noise_reduction: f64,
    pub lower_cutoff_freq: i64,
    pub higher_cutoff_freq: i64,
    pub auto_sensitivity: bool,
    pub bars_placement: Cow<'static, str>,
    pub waves: bool,
    pub waves_smoothing: i64,
    pub monstercat: f64,
    pub bars_max_bars: i64,
    pub bars_bar_width_min: i64,
    pub bars_bar_width_max: i64,
    pub bars_bar_spacing: i64,
    pub bars_border_width: i64,
    pub bars_led_bars: bool,
    pub bars_led_segment_height_percent: f64,
    pub bars_gradient_mode: Cow<'static, str>,
    pub bars_gradient_orientation: Cow<'static, str>,
    pub bars_peak_gradient_mode: Cow<'static, str>,
    pub bars_peak_mode: Cow<'static, str>,
    pub bars_peak_hold_time: i64,
    pub bars_peak_fade_time: i64,
    pub bars_peak_fall_speed: i64,
    pub bars_peak_height_ratio: i64,
    pub bars_bar_depth_3d: i64,
    pub bars_flash_intensity: f64,
    pub bars_trails: f64,
    pub bars_echo: f64,
    pub bars_reflection: bool,
    pub bars_reflection_below_cover: bool,
    pub bars_horizon: bool,
    pub lines_placement: Cow<'static, str>,
    pub lines_point_count: i64,
    pub lines_line_thickness: f64,
    pub lines_outline_thickness: f64,
    pub lines_outline_opacity: f64,
    pub lines_animation_speed: f64,
    pub lines_gradient_mode: Cow<'static, str>,
    pub lines_fill_opacity: f64,
    pub lines_glow_intensity: f64,
    pub lines_mirror: bool,
    pub lines_style: Cow<'static, str>,
    pub lines_boat: bool,
    pub lines_trails: f64,
    pub lines_echo: f64,
    pub lines_reflection: bool,
    pub lines_reflection_below_cover: bool,
    pub lines_horizon: bool,
    pub scope_placement: Cow<'static, str>,
    pub scope_radius: f64,
    pub scope_sensitivity: f64,
    pub scope_point_count: i64,
    pub scope_line_thickness: f64,
    pub scope_fill_opacity: f64,
    pub scope_glow_intensity: f64,
    pub scope_outline_thickness: f64,
    pub scope_outline_opacity: f64,
    pub scope_gradient_mode: Cow<'static, str>,
    pub scope_animation_speed: f64,
    pub scope_style: Cow<'static, str>,
    pub scope_particles: bool,
    pub scope_particle_count: i64,
    pub scope_particle_speed: f64,
    pub scope_beam: bool,
    pub scope_trails: f64,
    pub scope_echo: f64,
    pub scope_tunnel: bool,
    pub milkdrop_placement: Cow<'static, str>,
    pub milkdrop_preset_interval_secs: i64,
    pub milkdrop_preset_crossfade_secs: f64,
    pub milkdrop_switch_on_track_change: bool,
    pub milkdrop_preset_source: Cow<'static, str>,
    pub milkdrop_render_quality: Cow<'static, str>,
    pub milkdrop_show_preset_names: bool,
}

impl Default for VisualizerSettingsData {
    fn default() -> Self {
        Self {
            height_percent: 0.0,
            card_height_percent: 0.0,
            card_over_cover: false,
            opacity: 0.0,
            bloom: false,
            bloom_intensity: 0.0,
            beat_reactivity: 0.0,
            crt: 0.0,
            noise_reduction: 0.0,
            lower_cutoff_freq: 0,
            higher_cutoff_freq: 0,
            auto_sensitivity: false,
            bars_placement: Cow::Borrowed("test-default"),
            waves: false,
            waves_smoothing: 0,
            monstercat: 0.0,
            bars_max_bars: 0,
            bars_bar_width_min: 0,
            bars_bar_width_max: 0,
            bars_bar_spacing: 0,
            bars_border_width: 0,
            bars_led_bars: false,
            bars_led_segment_height_percent: 0.0,
            bars_gradient_mode: Cow::Borrowed("test-default"),
            bars_gradient_orientation: Cow::Borrowed("test-default"),
            bars_peak_gradient_mode: Cow::Borrowed("test-default"),
            bars_peak_mode: Cow::Borrowed("test-default"),
            bars_peak_hold_time: 0,
            bars_peak_fade_time: 0,
            bars_peak_fall_speed: 0,
            bars_peak_height_ratio: 0,
            bars_bar_depth_3d: 0,
            bars_flash_intensity: 0.0,
            bars_trails: 0.0,
            bars_echo: 0.0,
            bars_reflection: false,
            bars_reflection_below_cover: false,
            bars_horizon: false,
            lines_placement: Cow::Borrowed("test-default"),
            lines_point_count: 0,
            lines_line_thickness: 0.0,
            lines_outline_thickness: 0.0,
            lines_outline_opacity: 0.0,
            lines_animation_speed: 0.0,
            lines_gradient_mode: Cow::Borrowed("test-default"),
            lines_fill_opacity: 0.0,
            lines_glow_intensity: 0.0,
            lines_mirror: false,
            lines_style: Cow::Borrowed("test-default"),
            lines_boat: false,
            lines_trails: 0.0,
            lines_echo: 0.0,
            lines_reflection: false,
            lines_reflection_below_cover: false,
            lines_horizon: false,
            scope_placement: Cow::Borrowed("test-default"),
            scope_radius: 0.0,
            scope_sensitivity: 0.0,
            scope_point_count: 0,
            scope_line_thickness: 0.0,
            scope_fill_opacity: 0.0,
            scope_glow_intensity: 0.0,
            scope_outline_thickness: 0.0,
            scope_outline_opacity: 0.0,
            scope_gradient_mode: Cow::Borrowed("test-default"),
            scope_animation_speed: 0.0,
            scope_style: Cow::Borrowed("test-default"),
            scope_particles: false,
            scope_particle_count: 0,
            scope_particle_speed: 0.0,
            scope_beam: false,
            scope_trails: 0.0,
            scope_echo: 0.0,
            scope_tunnel: false,
            milkdrop_placement: Cow::Borrowed("test-default"),
            milkdrop_preset_interval_secs: 0,
            milkdrop_preset_crossfade_secs: 0.0,
            milkdrop_switch_on_track_change: false,
            milkdrop_preset_source: Cow::Borrowed("test-default"),
            milkdrop_render_quality: Cow::Borrowed("test-default"),
            milkdrop_show_preset_names: false,
        }
    }
}

impl From<&crate::types::visualizer_config::VisualizerConfig> for VisualizerSettingsData {
    fn from(c: &crate::types::visualizer_config::VisualizerConfig) -> Self {
        Self {
            height_percent: f64::from(c.height_percent),
            card_height_percent: f64::from(c.card_height_percent),
            card_over_cover: c.card_over_cover,
            opacity: f64::from(c.opacity),
            bloom: c.bloom,
            bloom_intensity: f64::from(c.bloom_intensity),
            beat_reactivity: f64::from(c.beat_reactivity),
            crt: f64::from(c.crt),
            noise_reduction: c.noise_reduction,
            lower_cutoff_freq: c.lower_cutoff_freq as i64,
            higher_cutoff_freq: c.higher_cutoff_freq as i64,
            auto_sensitivity: c.auto_sensitivity,
            bars_placement: Cow::Borrowed(c.bars.placement.as_wire_str()),
            waves: c.waves,
            waves_smoothing: c.waves_smoothing as i64,
            monstercat: c.monstercat,
            bars_max_bars: c.bars.max_bars as i64,
            bars_bar_width_min: c.bars.bar_width_min as i64,
            bars_bar_width_max: c.bars.bar_width_max as i64,
            bars_bar_spacing: c.bars.bar_spacing as i64,
            bars_border_width: c.bars.border_width as i64,
            bars_led_bars: c.bars.led_bars,
            bars_led_segment_height_percent: f64::from(c.bars.led_segment_height_percent),
            bars_gradient_mode: Cow::Borrowed(c.bars.gradient_mode.as_wire_str()),
            bars_gradient_orientation: Cow::Borrowed(c.bars.gradient_orientation.as_wire_str()),
            bars_peak_gradient_mode: Cow::Borrowed(c.bars.peak_gradient_mode.as_wire_str()),
            bars_peak_mode: Cow::Borrowed(c.bars.peak_mode.as_wire_str()),
            bars_peak_hold_time: c.bars.peak_hold_time as i64,
            bars_peak_fade_time: c.bars.peak_fade_time as i64,
            bars_peak_fall_speed: c.bars.peak_fall_speed as i64,
            bars_peak_height_ratio: c.bars.peak_height_ratio as i64,
            bars_bar_depth_3d: c.bars.bar_depth_3d as i64,
            bars_flash_intensity: f64::from(c.bars.flash_intensity),
            bars_trails: f64::from(c.bars.trails),
            bars_echo: f64::from(c.bars.echo),
            bars_reflection: c.bars.reflection,
            bars_reflection_below_cover: c.bars.reflection_below_cover,
            bars_horizon: c.bars.horizon,
            lines_placement: Cow::Borrowed(c.lines.placement.as_wire_str()),
            lines_point_count: c.lines.point_count as i64,
            lines_line_thickness: f64::from(c.lines.line_thickness),
            lines_outline_thickness: f64::from(c.lines.outline_thickness),
            lines_outline_opacity: f64::from(c.lines.outline_opacity),
            lines_animation_speed: f64::from(c.lines.animation_speed),
            lines_gradient_mode: Cow::Borrowed(c.lines.gradient_mode.as_wire_str()),
            lines_fill_opacity: f64::from(c.lines.fill_opacity),
            lines_glow_intensity: f64::from(c.lines.glow_intensity),
            lines_mirror: c.lines.mirror,
            lines_style: Cow::Borrowed(c.lines.style.as_wire_str()),
            lines_boat: c.lines.boat,
            lines_trails: f64::from(c.lines.trails),
            lines_echo: f64::from(c.lines.echo),
            lines_reflection: c.lines.reflection,
            lines_reflection_below_cover: c.lines.reflection_below_cover,
            lines_horizon: c.lines.horizon,
            scope_placement: Cow::Borrowed(c.scope.placement.as_wire_str()),
            scope_radius: f64::from(c.scope.radius),
            scope_sensitivity: f64::from(c.scope.sensitivity),
            scope_point_count: c.scope.point_count as i64,
            scope_line_thickness: f64::from(c.scope.line_thickness),
            scope_fill_opacity: f64::from(c.scope.fill_opacity),
            scope_glow_intensity: f64::from(c.scope.glow_intensity),
            scope_outline_thickness: f64::from(c.scope.outline_thickness),
            scope_outline_opacity: f64::from(c.scope.outline_opacity),
            scope_gradient_mode: Cow::Borrowed(c.scope.gradient_mode.as_wire_str()),
            scope_animation_speed: f64::from(c.scope.animation_speed),
            scope_style: Cow::Borrowed(c.scope.style.as_wire_str()),
            scope_particles: c.scope.particles,
            scope_particle_count: c.scope.particle_count as i64,
            scope_particle_speed: f64::from(c.scope.particle_speed),
            scope_beam: c.scope.beam,
            scope_trails: f64::from(c.scope.trails),
            scope_echo: f64::from(c.scope.echo),
            scope_tunnel: c.scope.tunnel,
            milkdrop_placement: Cow::Borrowed(c.milkdrop.placement.as_wire_str()),
            milkdrop_preset_interval_secs: i64::from(c.milkdrop.preset_interval_secs),
            milkdrop_preset_crossfade_secs: f64::from(c.milkdrop.preset_crossfade_secs),
            milkdrop_switch_on_track_change: c.milkdrop.switch_on_track_change,
            milkdrop_preset_source: Cow::Borrowed(c.milkdrop.preset_source.as_wire_str()),
            milkdrop_render_quality: Cow::Borrowed(c.milkdrop.render_quality.as_wire_str()),
            milkdrop_show_preset_names: c.milkdrop.show_preset_names,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn general_settings_data_default_uses_test_sentinel() {
        let data = GeneralSettingsData::default();
        assert_eq!(data.server_url.as_ref(), "test-default");
        assert_eq!(data.username.as_ref(), "test-default");
        assert_eq!(data.start_view.as_ref(), "test-default");
        assert_eq!(data.enter_behavior.as_ref(), "test-default");
        assert_eq!(data.local_music_path.as_ref(), "test-default");
        assert_eq!(data.library_page_size.as_ref(), "test-default");
        assert_eq!(data.artwork_resolution.as_ref(), "test-default");
        assert_eq!(data.verbose_config.as_ref(), "test-default");
        assert!(!data.stable_viewport);
        assert!(!data.auto_follow_playing);
        assert!(!data.show_album_artists_only);
        assert!(!data.suppress_library_refresh_toasts);
        assert!(!data.show_tray_icon);
        assert!(!data.close_to_tray);
    }

    #[test]
    fn interface_settings_data_default_uses_test_sentinel() {
        let data = InterfaceSettingsData::default();
        assert_eq!(data.nav_layout.as_ref(), "test-default");
        assert_eq!(data.nav_display_mode.as_ref(), "test-default");
        assert_eq!(data.track_info_display.as_ref(), "test-default");
        assert_eq!(data.slot_row_height.as_ref(), "test-default");
        assert_eq!(data.font_family.as_ref(), "test-default");
        assert_eq!(data.strip_separator.as_ref(), "test-default");
        assert_eq!(data.strip_click_action.as_ref(), "test-default");
        assert_eq!(data.artwork_column_mode.as_ref(), "test-default");
        assert_eq!(data.artwork_column_stretch_fit.as_ref(), "test-default");
        assert_eq!(data.artwork_auto_max_pct, 0.0);
        assert_eq!(data.artwork_vertical_height_pct, 0.0);
        assert!(!data.horizontal_volume);
        assert!(!data.slot_text_links);
        assert!(!data.number_keys_follow_tab_order);
    }

    #[test]
    fn visualizer_settings_data_default_uses_sentinel() {
        let data = VisualizerSettingsData::default();
        assert_eq!(data.bars_gradient_mode.as_ref(), "test-default");
        assert_eq!(data.scope_style.as_ref(), "test-default");
        assert!(!data.auto_sensitivity);
        assert_eq!(data.noise_reduction, 0.0);
        assert_eq!(data.bars_max_bars, 0);
    }

    #[test]
    fn visualizer_settings_data_from_config_carries_wire_strings_and_casts() {
        let mut cfg = crate::types::visualizer_config::VisualizerConfig::default();
        cfg.bars.gradient_mode = crate::types::visualizer_config::BarsGradientMode::Static;
        cfg.bars.bar_width_min = 7.0; // f32 config field surfaced as an Int row
        cfg.noise_reduction = 0.42;
        let data = VisualizerSettingsData::from(&cfg);
        assert_eq!(data.bars_gradient_mode.as_ref(), "static");
        assert_eq!(data.bars_bar_width_min, 7);
        assert_eq!(data.noise_reduction, 0.42);
        assert!(data.bloom);
    }

    #[test]
    fn playback_settings_data_default_uses_test_sentinel() {
        let data = PlaybackSettingsData::default();
        assert_eq!(data.volume_normalization.as_ref(), "test-default");
        assert_eq!(data.normalization_level.as_ref(), "test-default");
        assert_eq!(data.default_playlist_name.as_ref(), "test-default");
        assert_eq!(data.crossfade_duration_secs, 0);
        assert_eq!(data.scrobble_threshold, 0.0);
        assert_eq!(data.replay_gain_preamp_db, 0);
        assert_eq!(data.replay_gain_fallback_db, 0);
        assert!(!data.crossfade_enabled);
        assert!(!data.rewind_on_previous);
        assert!(!data.autoplay_enabled);
        assert!(!data.replay_gain_fallback_to_agc);
        assert!(!data.replay_gain_prevent_clipping);
        assert!(!data.scrobbling_enabled);
        assert!(!data.quick_add_to_playlist);
        assert!(!data.queue_show_default_playlist);
    }
}
