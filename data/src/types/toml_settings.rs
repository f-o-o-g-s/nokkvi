//! TOML-serializable settings for the `[settings]` section of config.toml.
//!
//! Contains only user-facing preferences. High-frequency values (volume),
//! runtime state (queue, active playlist), and sensitive data (credentials)
//! remain in redb.

use serde::{Deserialize, Serialize, Serializer};

use crate::{
    audio::eq::{CustomEqPreset, EQ_BAND_COUNT, EqBand, EqMode, EqProfile},
    types::{
        list_columns::{
            AlbumsListColumn, ArtistsListColumn, GenresListColumn, LibraryListColumn,
            PlaylistsListColumn, QueueListColumns, SimilarListColumn, SongsListColumn,
        },
        name_set::NameSet,
        player_settings::{
            ArtworkColumnMode, ArtworkCover, ArtworkResolution, ArtworkStretchFit, BitPerfectMode,
            CollapsedAppearance, CoverCardCorners, CoverCardKeys, CoverCardPosition,
            CoverCardSurface, CoverPaneFit, CrossfadeCurve, EnterBehavior, FadeOnSkip, IconSet,
            LibraryPageSize, ListRowHeight, ListSpacing, LyricsAlignment, LyricsBackdropBlur,
            LyricsMode, LyricsOtherLines, LyricsWordHighlight, NavDisplayMode, NavLayout,
            NormalizationLevel, OverCoverStyle, PlayerBarStyle, QueueLayout, RatingReminderTrigger,
            RoundedMode, ScrollbarVisibility, SeekbarStyle, SkipLowRated, SlotRowHeight,
            SongChangeNotification, StreamFormat, StreamMaxBitrate, StripClickAction,
            TheaterControls, ToolbarStyle, TrackArtwork, TrackInfoDisplay, VerboseConfig,
            VisualizationMode, VolumeNormalizationMode, deserialize_bit_perfect_with_bool_compat,
            deserialize_rounded_mode_with_bool_compat, deserialize_string_list_lenient,
            deserialize_verbose_config_with_bool_compat,
        },
        view_columns::ViewColumns,
    },
};

/// Settings section in config.toml — user-facing preferences only.
///
/// All enum fields use their existing serde `rename_all` attributes, producing
/// clean snake_case/lowercase TOML values (e.g. `visualization_mode = "bars"`).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct TomlSettings {
    // -- Application --
    pub start_view: String,
    pub enter_behavior: EnterBehavior,
    pub enter_shuffle: bool,
    /// Harbour shelves open to browse their picks instead of playing in one
    /// press.
    pub harbour_expandable_shelves: bool,
    pub local_music_path: String,
    /// Whether Discord Rich Presence is on.
    pub discord_presence: bool,
    /// Discord application id override; empty uses nokkvi's own application.
    pub discord_app_id: String,
    /// How config.toml is written (full / sparse-with-comments / sparse-clean).
    /// Legacy bool values load via the compat shim (`true` → On, `false` → Off).
    #[serde(deserialize_with = "deserialize_verbose_config_with_bool_compat")]
    pub verbose_config: VerboseConfig,
    pub library_page_size: LibraryPageSize,
    pub artwork_resolution: ArtworkResolution,
    pub track_artwork: TrackArtwork,
    pub show_album_artists_only: bool,
    /// Similar artists from ListenBrainz under the centred artist's biography.
    pub similar_artists_online: bool,
    /// Similar artists from Deezer too, blended with ListenBrainz's.
    pub similar_artists_deezer: bool,
    /// Sort an expanded artist's albums under release-type section headers.
    pub group_artist_albums: bool,
    pub suppress_library_refresh_toasts: bool,
    /// Per-view column-visibility toggles — flattened so every
    /// `<view>_show_<col>` key stays a TOP-LEVEL `[settings]` key (pinned by
    /// `toml_column_keys_stay_flat_on_the_toml_wire`). Missing keys fill from
    /// `ViewColumns::default()`.
    #[serde(flatten)]
    pub view_columns: ViewColumns,

    // -- Per-view artwork text overlay toggles --
    pub albums_artwork_overlay: bool,
    pub artists_artwork_overlay: bool,
    pub songs_artwork_overlay: bool,
    pub playlists_artwork_overlay: bool,

    // -- Artwork column layout --
    #[serde(default)]
    pub artwork_column_mode: ArtworkColumnMode,
    #[serde(default)]
    pub artwork_column_stretch_fit: ArtworkStretchFit,
    #[serde(default)]
    pub artwork_cover: ArtworkCover,
    #[serde(default)]
    pub cover_pane_fit: CoverPaneFit,
    #[serde(default)]
    pub theater_cover_fit: CoverPaneFit,
    /// Whether a Native Shape cover's edges stretch across the backdrop.
    pub cover_extend_edges: bool,
    #[serde(default)]
    pub theater_controls: TheaterControls,
    #[serde(default)]
    pub theater_window_fullscreen: bool,
    #[serde(
        default = "default_artwork_column_width_pct",
        serialize_with = "round_f32"
    )]
    pub artwork_column_width_pct: f32,
    /// Auto-mode max artwork size as a fraction of the window's short axis
    /// (0.30..=0.70). Default 0.40. Consulted by the Auto resolver for both
    /// the horizontal candidate and the portrait-fallback vertical candidate.
    #[serde(default = "default_artwork_auto_max_pct", serialize_with = "round_f32")]
    pub artwork_auto_max_pct: f32,
    /// Always-Vertical artwork height as a fraction of window height
    /// (0.10..=0.80). Default 0.40. Consulted by the AlwaysVerticalNative /
    /// AlwaysVerticalStretched resolver branches.
    #[serde(
        default = "default_artwork_vertical_height_pct",
        serialize_with = "round_f32"
    )]
    pub artwork_vertical_height_pct: f32,
    /// Interface Scale: the factor the whole window is drawn at (0.5..=2.0,
    /// default 1.0, a browser's zoom). Read once before the window opens, so
    /// the first frame is drawn at it.
    #[serde(default = "default_ui_scale", serialize_with = "round_f32")]
    pub ui_scale: f32,

    // -- Behavior --
    pub stable_viewport: bool,
    pub auto_follow_playing: bool,
    /// Seconds the Seek Backward / Seek Forward keys jump (1–60, default 5).
    /// Missing keys fill from the container `#[serde(default)]` ->
    /// `TomlSettings::default()`.
    #[serde(default = "default_seek_step_secs")]
    pub seek_step_secs: u32,

    // -- Interface --
    pub light_mode: bool,
    #[serde(deserialize_with = "deserialize_rounded_mode_with_bool_compat")]
    pub rounded_mode: RoundedMode,
    pub nav_layout: NavLayout,
    pub nav_display_mode: NavDisplayMode,
    pub track_info_display: TrackInfoDisplay,
    pub slot_row_height: SlotRowHeight,
    pub opacity_gradient: bool,
    pub slot_text_links: bool,
    /// Whether the accent color follows the playing cover (default false).
    #[serde(default)]
    pub dynamic_accent: bool,
    /// Whether the visualizer gradients follow the playing cover (default false).
    #[serde(default)]
    pub dynamic_visualizer: bool,
    /// How the slot-list scrollbar is shown (default `Always` — a permanent
    /// gutter track). `OnHover` is the transient fade handle; `Hidden` removes
    /// the bar entirely. Missing keys fill from the container `#[serde(default)]`
    /// -> `TomlSettings::default()`, the anchor the sparse-strip round-trip is
    /// pinned against.
    pub scrollbar_visibility: ScrollbarVisibility,
    /// How the Queue lays its rows out (default `Slots`).
    pub queue_layout: QueueLayout,
    /// How many lines a row takes in every list, the Queue's too.
    pub list_row_height: ListRowHeight,
    /// The room a row of a list has on top of what its letters need.
    pub list_spacing: ListSpacing,
    /// The views that draw a list instead of slots, by name (`LibraryList`).
    pub library_lists: NameSet,
    /// The columns of the Queue's List and Albums layouts: a list of names, or
    /// `"same_as_slots"` (as a missing key).
    pub queue_list_columns: QueueListColumns,
    /// The columns of each library view's list, a list of names.
    pub songs_list_columns: NameSet,
    pub albums_list_columns: NameSet,
    pub artists_list_columns: NameSet,
    pub genres_list_columns: NameSet,
    pub playlists_list_columns: NameSet,
    pub similar_list_columns: NameSet,
    /// Which icon family the UI renders (default `Phosphor`). Missing keys fill
    /// from the container `#[serde(default)]` -> `TomlSettings::default()`.
    pub icon_set: IconSet,
    /// The nav tabs' order (tab keys); empty = the built-in order.
    #[serde(deserialize_with = "deserialize_string_list_lenient")]
    pub nav_tab_order: Vec<String>,
    /// The nav items the bars leave out (tab keys, `harbour`, `libraries`);
    /// empty = everything shows.
    #[serde(deserialize_with = "deserialize_string_list_lenient")]
    pub nav_hidden_items: Vec<String>,
    /// The player bar's mode buttons kept in its overflow menu only (mode
    /// keys); empty = every button shows while the bar has room.
    #[serde(deserialize_with = "deserialize_string_list_lenient")]
    pub player_bar_menu_modes: Vec<String>,
    /// Whether a mode button kept in the menu shows in the bar while its
    /// mode is on.
    pub player_bar_show_active_modes: bool,
    /// Whether the player bar shows over the cover (Over the Cover).
    pub player_bar_over_cover: bool,
    /// What Over the Cover draws over the cover (default Card).
    pub player_bar_over_cover_style: OverCoverStyle,
    /// What the Now Playing card is drawn on (absent: Tinted).
    pub player_bar_card_surface: CoverCardSurface,
    /// The Now Playing card's own corners (absent: Match App).
    pub player_bar_card_corners: CoverCardCorners,
    /// Where the Over the Cover card sits on its cover (default Bottom).
    pub player_bar_card_position: CoverCardPosition,
    /// Whether the Now Playing card draws the playing song's stars.
    pub player_bar_card_rating: bool,
    /// Which playback modes have a key on the Now Playing card (default All).
    pub player_bar_card_keys: CoverCardKeys,
    /// Whether the Over the Cover card or bar slides away when idle.
    pub player_bar_over_cover_auto_hide: bool,
    /// Whether 1 to 7 open the tab in that place instead of a fixed view.
    pub number_keys_follow_tab_order: bool,
    /// The window's pane layout as a spec; empty = the main view alone.
    pub pane_layout: String,
    /// The layouts saved under a name, one `"<name>: <spec>"` entry each.
    #[serde(deserialize_with = "deserialize_string_list_lenient")]
    pub saved_layouts: Vec<String>,
    /// Which saved layout a window size asks for: `"w<=900: Name"` entries.
    #[serde(deserialize_with = "deserialize_string_list_lenient")]
    pub layout_rules: Vec<String>,
    /// Whether the gaps between panes resize them only in the layout editor.
    pub lock_pane_sizes: bool,
    /// Whether the top bar and a list's Compact toolbar share one line.
    pub nav_one_strip: bool,
    /// Whether that line shows one view button with a menu in place of the tabs.
    pub nav_view_button: bool,
    /// Whether the app menu button sits at the navigation's end.
    pub nav_menu_at_end: bool,
    pub horizontal_volume: bool,
    /// Whether the view-header toolbar auto-hides to a thin line until hovered
    /// or a sort/search shortcut is used (default false). Missing keys fill from
    /// the container `#[serde(default)]` -> `TomlSettings::default()`, the single
    /// anchor the sparse-strip round-trip is pinned against.
    pub autohide_toolbar: bool,
    /// Collapsed auto-hide toolbar height in px (default 4).
    pub autohide_toolbar_height: u32,
    /// Whether the collapsed auto-hide toolbar shows a centered accent grip bar (default true).
    pub autohide_toolbar_grip: bool,
    /// What the collapsed auto-hide toolbar shows (default Count strip).
    pub autohide_collapsed_appearance: CollapsedAppearance,
    /// The view-header toolbar's size (default Compact).
    pub toolbar_style: ToolbarStyle,
    pub mini_player_show_volume: bool,
    pub mini_player_show_modes: bool,
    pub mini_player_show_artwork: bool,
    /// Seek bar look for every strip mode except MiniPlayer (default Classic).
    pub seekbar_style: SeekbarStyle,
    /// Whether the player is the Now Playing card (absent: the bar).
    pub player_bar_card: bool,
    /// Which player bar is drawn while the player is a bar.
    pub player_bar_style: PlayerBarStyle,
    /// Seek bar look in MiniPlayer mode (default Capsule).
    pub mini_player_seekbar_style: SeekbarStyle,
    /// The UI font. Empty = the bundled Fira Sans; `"system"` = the
    /// desktop's sans-serif (`fc-match sans-serif`); else a family name.
    #[serde(default)]
    pub font_family: String,

    // -- Metadata Strip --
    pub strip_show_title: bool,
    pub strip_show_artist: bool,
    pub strip_show_album: bool,
    pub strip_show_format_info: bool,
    pub strip_merged_mode: bool,
    pub strip_click_action: StripClickAction,
    #[serde(default = "default_true")]
    pub strip_show_labels: bool,
    #[serde(default)]
    pub strip_separator: crate::types::player_settings::StripSeparator,

    // -- Playback --
    pub crossfade_enabled: bool,
    /// Lyrics: Off / On / Auto. On-disk key `lyrics_enabled`, the bool this
    /// replaced; Off and On stay `false` / `true`, so older files load
    /// unchanged, and Auto is `"auto"`.
    #[serde(rename = "lyrics_enabled")]
    pub lyrics_mode: LyricsMode,
    pub lyrics_fetch_online: bool,
    pub lyrics_backdrop_blur: LyricsBackdropBlur,
    pub lyrics_word_highlight: LyricsWordHighlight,
    /// Where lyric lines sit across the lyrics panel (left / center / right).
    pub lyrics_alignment: LyricsAlignment,
    /// Lyric text size, a multiplier on the panel-fit size (0.5..=2.0).
    #[serde(serialize_with = "round_f32")]
    pub lyrics_text_size: f32,
    /// How far the lyric lines around the current one fade.
    pub lyrics_other_lines: LyricsOtherLines,
    #[serde(deserialize_with = "deserialize_bit_perfect_with_bool_compat")]
    pub bit_perfect: BitPerfectMode,
    pub crossfade_duration_secs: u32,
    /// Crossfade gain curve: Equal Power (default) holds loudness flat
    /// through the blend; Constant Gain (cos²/sin²) dips ~3 dB at the
    /// midpoint; Linear is a plain ramp. Missing keys fill from the container
    /// `#[serde(default)]` -> `TomlSettings::default()`.
    pub crossfade_curve: CrossfadeCurve,
    /// Minimum track length in seconds for crossfade eligibility (0–60,
    /// default 10). Shorter tracks play gapless; 0 blends everything with a
    /// known duration.
    pub crossfade_min_track_secs: u32,
    /// Album-continuity gate (default false — opt-in): sequential same-album
    /// tracks play gapless so authored segues stay tight; crossfade still
    /// applies between albums, on shuffle, and on compilations.
    pub crossfade_album_gapless: bool,
    /// Whether new non-bit-perfect streams ramp up their first ~20 ms (the
    /// M2 de-click onset ramp; default true). Off restores an instant,
    /// honest onset. Missing keys fill from the container `#[serde(default)]`
    /// -> `TomlSettings::default()`.
    pub smooth_track_starts: bool,
    /// Whether pause/resume ramp the volume instead of cutting mid-waveform
    /// (default false — opt-in).
    pub fade_on_pause: bool,
    /// Pause/resume ramp length in milliseconds (20–500, default 100).
    pub fade_pause_ms: u32,
    /// Whether stopping playback ramps the volume down instead of cutting
    /// (default false — opt-in). User stops only, not track changes.
    pub fade_on_stop: bool,
    /// Stop ramp length in milliseconds (20–500, default 100).
    pub fade_stop_ms: u32,
    /// Whether radio↔queue switches fade out and back in (~250 ms each way)
    /// instead of hard-cutting (default false — opt-in). The incoming fade
    /// waits for the stream's first real audio.
    pub fade_radio_transitions: bool,
    /// What a manual skip — Next/Previous or clicking a track — does to the
    /// sound (default Off — instant cut): boundary fade or full
    /// skip-crossfade (M7/M10).
    pub fade_on_skip: FadeOnSkip,
    /// "Fade on Skip" length in seconds (1–4, default 2).
    pub fade_skip_secs: u32,
    /// M8 "Skip Silence Between Tracks" (default false — opt-in): early
    /// trigger on a silent outgoing tail + leading-silence trim on prepared
    /// transition decoders. Bit-perfect streams never trim.
    pub skip_silence: bool,
    /// M8 "Gap / Overlap Trim" in seconds (−2..+2, default 0): negative =
    /// blend starts early; positive = silence held between tracks.
    pub crossfade_offset_secs: i32,
    /// M8 "Snap Crossfade to Musical Bars" (default false — opt-in).
    pub crossfade_bar_snap: bool,
    /// Whether the Previous button restarts the current track (instead of
    /// stepping back) once it has played past the threshold. Default false.
    pub rewind_on_previous: bool,
    /// Whether Autoplay appends songs like the last ones played when the
    /// queue runs low. Default false.
    pub autoplay_enabled: bool,
    /// The highest rating Autoplay and Instant Mix leave out of the songs
    /// they pick themselves: "one_star" (the default), "two_stars" or
    /// "three_stars". Unrated songs always stay in.
    pub skip_low_rated: SkipLowRated,
    /// What queue songs stream as: "original" (the default), "opus" or "mp3".
    pub stream_format: StreamFormat,
    /// The bitrate cap, in kbps, a transcoded stream is asked for (64, 96,
    /// 128, 160, 192, 256 or 320; default 128). Used only when
    /// `stream_format` is not "original".
    pub stream_max_bitrate: StreamMaxBitrate,
    /// Volume normalization mode (default: Off). On-disk key is
    /// `volume_normalization_mode`.
    #[serde(rename = "volume_normalization_mode")]
    pub volume_normalization: VolumeNormalizationMode,
    pub normalization_level: NormalizationLevel,
    /// Pre-amp dB applied on top of resolved ReplayGain (default 0.0).
    #[serde(default, serialize_with = "round_f32")]
    pub replay_gain_preamp_db: f32,
    /// Fallback dB for tracks with no ReplayGain tags (default 0.0 = unity).
    #[serde(default, serialize_with = "round_f32")]
    pub replay_gain_fallback_db: f32,
    /// When true, untagged tracks fall through to AGC.
    #[serde(default)]
    pub replay_gain_fallback_to_agc: bool,
    /// When true, clamp gain so `peak * gain <= 1.0`.
    #[serde(default = "default_replay_gain_prevent_clipping")]
    pub replay_gain_prevent_clipping: bool,
    pub visualization_mode: VisualizationMode,
    pub sound_effects_enabled: bool,
    #[serde(serialize_with = "round_f32")]
    pub sfx_volume: f32,

    // -- Scrobbling --
    pub scrobbling_enabled: bool,
    #[serde(serialize_with = "round_f32")]
    pub scrobble_threshold: f32,

    // -- Radio scrobbling (direct to ListenBrainz) --
    pub radio_scrobbling_enabled: bool,
    pub radio_scrobble_threshold_secs: u32,
    pub radio_now_playing_enabled: bool,

    // -- Playlists --
    pub quick_add_to_playlist: bool,
    #[serde(default)]
    pub queue_show_default_playlist: bool,

    // -- Equalizer --
    pub eq_enabled: bool,
    #[serde(serialize_with = "round_f32_array")]
    pub eq_gains: [f32; EQ_BAND_COUNT],
    pub custom_eq_presets: Vec<CustomEqPreset>,
    /// The layout that plays: `eq_mode = "parametric"` or `"graphic"`.
    pub eq_mode: EqMode,
    /// The Parametric layout's band list, written as an array of tables
    /// (`[[settings.eq_bands]]` with `kind`, `freq`, `gain`, `q`, `enabled`)
    /// with tidy numbers; read with `EqBand`'s own serde.
    #[serde(serialize_with = "tidy_eq_bands")]
    pub eq_bands: Vec<EqBand>,
    /// Saved Parametric profiles: `[[settings.eq_profiles]]` with a `name`
    /// and its `[[settings.eq_profiles.bands]]`, the bands as tidy as
    /// `eq_bands`'.
    #[serde(serialize_with = "tidy_eq_profiles")]
    pub eq_profiles: Vec<EqProfile>,

    // -- System tray --
    #[serde(default)]
    pub show_tray_icon: bool,
    #[serde(default)]
    pub close_to_tray: bool,

    // -- Rating reminder --
    #[serde(default)]
    pub rating_reminder_enabled: bool,
    /// Whether to fire a desktop notification when a rating changes via a
    /// hotkey or the `nokkvi rate` IPC verb (default false).
    #[serde(default)]
    pub rating_change_notification_enabled: bool,
    /// Whether to fire a desktop notification when a track is loved/unloved via
    /// the love hotkey or the `nokkvi love` IPC verb (default false).
    #[serde(default)]
    pub love_change_notification_enabled: bool,
    /// When a song change shows a desktop notification (default off).
    #[serde(default)]
    pub song_change_notification: SongChangeNotification,
    #[serde(default)]
    pub rating_reminder_trigger: RatingReminderTrigger,
    #[serde(default = "default_rating_reminder_percent")]
    pub rating_reminder_percent: u32,
}

fn default_replay_gain_prevent_clipping() -> bool {
    true
}

fn default_rating_reminder_percent() -> u32 {
    75
}

fn default_seek_step_secs() -> u32 {
    crate::types::player_settings::SEEK_STEP_DEFAULT_SECS
}
fn default_true() -> bool {
    true
}

fn default_artwork_column_width_pct() -> f32 {
    crate::types::player_settings::ARTWORK_COLUMN_WIDTH_PCT_DEFAULT
}

fn default_artwork_auto_max_pct() -> f32 {
    crate::types::player_settings::ARTWORK_AUTO_MAX_PCT_DEFAULT
}

fn default_artwork_vertical_height_pct() -> f32 {
    crate::types::player_settings::ARTWORK_VERTICAL_HEIGHT_PCT_DEFAULT
}

fn default_ui_scale() -> f32 {
    crate::types::player_settings::UI_SCALE_DEFAULT
}

/// Serialize an f32 rounded to 4 decimal places to avoid f32→f64 representation noise
/// (e.g. 0.8999999761581421 → 0.9).
fn round_f32<S: Serializer>(val: &f32, s: S) -> Result<S::Ok, S::Error> {
    let rounded = (f64::from(*val) * 10_000.0).round() / 10_000.0;
    s.serialize_f64(rounded)
}

/// Write each band at the text precision (`tidied`: hundredths of a hertz and
/// a decibel, thousandths of Q). Rounding a value read back from that text
/// changes nothing, so a re-save never drifts.
fn tidy_eq_bands<S: Serializer>(bands: &[EqBand], s: S) -> Result<S::Ok, S::Error> {
    s.collect_seq(bands.iter().map(|band| crate::audio::eq::tidied(*band)))
}

/// Write each saved profile with its bands at the same text precision as
/// `eq_bands` (see [`tidy_eq_bands`]).
fn tidy_eq_profiles<S: Serializer>(profiles: &[EqProfile], s: S) -> Result<S::Ok, S::Error> {
    s.collect_seq(profiles.iter().map(|profile| {
        EqProfile {
            name: profile.name.clone(),
            bands: profile
                .bands
                .iter()
                .map(|band| crate::audio::eq::tidied(*band))
                .collect(),
        }
    }))
}
/// Serialize an f32 array with each element rounded to 4 decimal places.
fn round_f32_array<S: Serializer, const N: usize>(arr: &[f32; N], s: S) -> Result<S::Ok, S::Error> {
    use serde::ser::SerializeSeq;
    let mut seq = s.serialize_seq(Some(N))?;
    for val in arr {
        let rounded = (f64::from(*val) * 10_000.0).round() / 10_000.0;
        seq.serialize_element(&rounded)?;
    }
    seq.end()
}

/// What each key means when a `[settings]` table leaves it out, and what a save
/// therefore leaves out. **These values never change once released**: a file
/// says nothing about a setting its user never touched, so another value here
/// would change the window of everyone who already uses nokkvi. What a NEW
/// install starts with is `PersistedPlayerSettings::default()`; where the two
/// differ, its first save writes the key out, which any older or newer nokkvi
/// then reads as it stands. `testdata/absent_settings.toml` holds the frozen
/// copy (`an_absent_key_never_changes_its_meaning`).
impl Default for TomlSettings {
    fn default() -> Self {
        Self {
            start_view: "Harbour".to_string(),
            enter_behavior: EnterBehavior::default(),
            enter_shuffle: false,
            harbour_expandable_shelves: false,
            local_music_path: String::new(),
            discord_presence: false,
            discord_app_id: String::new(),
            verbose_config: VerboseConfig::default(),
            library_page_size: LibraryPageSize::default(),
            artwork_resolution: ArtworkResolution::default(),
            track_artwork: TrackArtwork::default(),
            show_album_artists_only: true,
            similar_artists_online: true,
            similar_artists_deezer: true,
            group_artist_albums: true,
            suppress_library_refresh_toasts: true,
            view_columns: ViewColumns::default(),
            albums_artwork_overlay: true,
            artists_artwork_overlay: true,
            songs_artwork_overlay: true,
            playlists_artwork_overlay: true,
            artwork_column_mode: ArtworkColumnMode::default(),
            artwork_column_stretch_fit: ArtworkStretchFit::default(),
            artwork_cover: ArtworkCover::default(),
            cover_pane_fit: CoverPaneFit::default(),
            theater_cover_fit: CoverPaneFit::default(),
            cover_extend_edges: true,
            theater_controls: TheaterControls::default(),
            theater_window_fullscreen: false,
            artwork_column_width_pct: default_artwork_column_width_pct(),
            artwork_auto_max_pct: default_artwork_auto_max_pct(),
            artwork_vertical_height_pct: default_artwork_vertical_height_pct(),
            ui_scale: default_ui_scale(),
            stable_viewport: true,
            auto_follow_playing: true,
            seek_step_secs: default_seek_step_secs(),
            light_mode: false,
            rounded_mode: RoundedMode::On,
            nav_layout: NavLayout::default(),
            nav_display_mode: NavDisplayMode::default(),
            track_info_display: TrackInfoDisplay::PlayerBarAbove,
            slot_row_height: SlotRowHeight::Compact,
            opacity_gradient: false,
            slot_text_links: false,
            dynamic_accent: false,
            dynamic_visualizer: false,
            scrollbar_visibility: ScrollbarVisibility::default(),
            queue_layout: QueueLayout::default(),
            list_row_height: ListRowHeight::default(),
            list_spacing: ListSpacing::default(),
            library_lists: NameSet::default(),
            queue_list_columns: QueueListColumns::default(),
            songs_list_columns: SongsListColumn::starting(),
            albums_list_columns: AlbumsListColumn::starting(),
            artists_list_columns: ArtistsListColumn::starting(),
            genres_list_columns: GenresListColumn::starting(),
            playlists_list_columns: PlaylistsListColumn::starting(),
            similar_list_columns: SimilarListColumn::starting(),
            icon_set: IconSet::default(),
            nav_tab_order: Vec::new(),
            nav_hidden_items: Vec::new(),
            player_bar_menu_modes: Vec::new(),
            player_bar_show_active_modes: false,
            player_bar_over_cover: false,
            player_bar_over_cover_style: OverCoverStyle::default(),
            player_bar_card_surface: CoverCardSurface::default(),
            player_bar_card_corners: CoverCardCorners::default(),
            player_bar_card_position: CoverCardPosition::default(),
            player_bar_card_rating: true,
            player_bar_card_keys: CoverCardKeys::default(),
            player_bar_over_cover_auto_hide: true,
            number_keys_follow_tab_order: false,
            pane_layout: String::new(),
            saved_layouts: Vec::new(),
            layout_rules: Vec::new(),
            lock_pane_sizes: false,
            nav_one_strip: true,
            nav_view_button: false,
            nav_menu_at_end: false,
            horizontal_volume: false,
            autohide_toolbar: false,
            autohide_toolbar_height: 4,
            autohide_toolbar_grip: true,
            autohide_collapsed_appearance: CollapsedAppearance::CountStrip,
            toolbar_style: ToolbarStyle::Compact,
            mini_player_show_volume: true,
            mini_player_show_modes: true,
            mini_player_show_artwork: true,
            seekbar_style: SeekbarStyle::default(),
            player_bar_card: false,
            player_bar_style: PlayerBarStyle::default(),
            mini_player_seekbar_style: SeekbarStyle::MINI_PLAYER_DEFAULT,
            font_family: String::new(),
            strip_show_title: true,
            strip_show_artist: true,
            strip_show_album: true,
            strip_show_format_info: true,
            strip_merged_mode: true,
            strip_click_action: StripClickAction::default(),
            strip_show_labels: true,
            strip_separator: crate::types::player_settings::StripSeparator::Slash,
            crossfade_enabled: true,
            lyrics_mode: LyricsMode::Off,
            lyrics_fetch_online: true,
            lyrics_backdrop_blur: LyricsBackdropBlur::default(),
            lyrics_word_highlight: LyricsWordHighlight::default(),
            lyrics_alignment: LyricsAlignment::Center,
            lyrics_text_size: crate::types::player_settings::LYRICS_TEXT_SIZE_DEFAULT,
            lyrics_other_lines: LyricsOtherLines::default(),
            bit_perfect: BitPerfectMode::default(),
            crossfade_duration_secs: 7,
            crossfade_curve: CrossfadeCurve::default(),
            crossfade_min_track_secs:
                crate::types::player_settings::CROSSFADE_MIN_TRACK_DEFAULT_SECS,
            crossfade_album_gapless: false,
            smooth_track_starts: true,
            fade_on_pause: false,
            fade_pause_ms: crate::types::player_settings::TRANSPORT_FADE_MS_DEFAULT,
            fade_on_stop: false,
            fade_stop_ms: crate::types::player_settings::TRANSPORT_FADE_MS_DEFAULT,
            fade_radio_transitions: false,
            fade_on_skip: FadeOnSkip::default(),
            fade_skip_secs: crate::types::player_settings::FADE_SKIP_SECS_DEFAULT,
            skip_silence: false,
            crossfade_offset_secs: 0,
            crossfade_bar_snap: false,
            rewind_on_previous: false,
            autoplay_enabled: false,
            skip_low_rated: SkipLowRated::OneStar,
            stream_format: StreamFormat::Original,
            stream_max_bitrate: StreamMaxBitrate::Kbps128,
            volume_normalization: VolumeNormalizationMode::default(),
            normalization_level: NormalizationLevel::default(),
            replay_gain_preamp_db: 0.0,
            replay_gain_fallback_db: 0.0,
            replay_gain_fallback_to_agc: false,
            replay_gain_prevent_clipping: true,
            visualization_mode: VisualizationMode::default(),
            sound_effects_enabled: false,
            sfx_volume: 0.68,
            scrobbling_enabled: true,
            scrobble_threshold: 0.50,
            radio_scrobbling_enabled: false,
            radio_scrobble_threshold_secs: 60,
            radio_now_playing_enabled: true,
            quick_add_to_playlist: false,
            queue_show_default_playlist: false,
            eq_enabled: false,
            eq_gains: [0.0; EQ_BAND_COUNT],
            custom_eq_presets: Vec::new(),
            eq_mode: EqMode::Graphic,
            eq_bands: Vec::new(),
            eq_profiles: Vec::new(),
            show_tray_icon: false,
            close_to_tray: false,
            rating_reminder_enabled: false,
            rating_change_notification_enabled: false,
            love_change_notification_enabled: false,
            song_change_notification: SongChangeNotification::default(),
            rating_reminder_trigger: RatingReminderTrigger::default(),
            rating_reminder_percent: 75,
        }
    }
}

impl TomlSettings {
    /// Build a `TomlSettings` from a `LivePlayerSettings` (for migration from redb).
    ///
    /// Composition: start from default TOML, apply each tab's macro-emitted
    /// `write_<tab>_toml` (whose `write:`/copy-only closures cover every
    /// user-facing key), then the consolidated `write_columns_tab_toml`
    /// (all 57 column-visibility booleans, including `queue_show_genre` and
    /// `songs_show_genre` that the legacy hand-written body silently
    /// omitted).
    ///
    /// `light_mode` has no writer that sources from `ps` (the value lives
    /// on a UI atomic + `config.toml`, not on `LivePlayerSettings`). To
    /// prevent the whole-section replace in `write_section` from stomping
    /// the targeted writer's prior value, this entry point reads the
    /// current on-disk value and threads it through. Tests use
    /// [`Self::from_player_settings_with_existing`] to pin the merge in isolation.
    pub fn from_player_settings(ps: &crate::types::player_settings::LivePlayerSettings) -> Self {
        let existing_light_mode = crate::services::toml_settings_io::read_toml_settings()
            .ok()
            .flatten()
            .map(|s| s.light_mode);
        Self::from_player_settings_with_existing(ps, existing_light_mode)
    }

    /// Same as [`Self::from_player_settings`], but accepts an `existing_light_mode`
    /// override that the production caller is expected to source from the
    /// on-disk `[settings]` table. Tests pass a known value directly so they
    /// can assert the merge behavior without needing a writable `config.toml`
    /// path (which `get_config_path` does not expose for tests).
    pub fn from_player_settings_with_existing(
        ps: &crate::types::player_settings::LivePlayerSettings,
        existing_light_mode: Option<bool>,
    ) -> Self {
        let mut ts = Self::default();

        // Per-tab macro-emitted writers (define_settings! `write:` closures).
        crate::services::settings_tables::write_general_tab_toml(ps, &mut ts);
        crate::services::settings_tables::write_interface_tab_toml(ps, &mut ts);
        crate::services::settings_tables::write_playback_tab_toml(ps, &mut ts);

        // Consolidated view-column writer (define_settings! `view_columns:`
        // clause) — all 57 column booleans across the 7 slot-list views + the
        // rules preview.
        crate::services::settings_tables::write_columns_tab_toml(ps, &mut ts);

        // `light_mode` is owned by the `SetLightModeAtomic` side-effect
        // handler in the UI crate (targeted `update_config_value` write) and
        // has no `LivePlayerSettings` field to write from. The value is
        // threaded in via `existing_light_mode` below so the whole-section
        // replace doesn't reset it to `false`.

        if let Some(v) = existing_light_mode {
            ts.light_mode = v;
        }

        ts
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Sparse-config round-trip safety: a `[settings]` table with every
    /// default-valued key stripped out must read back as exactly
    /// `TomlSettings::default()`. Equivalent to: an empty table deserializes to
    /// the struct default. If any field's serde fill default (a field-level
    /// `#[serde(default)]` or the container default) diverges from the struct
    /// `Default` impl, this fails — that field would silently drift when the
    /// sparse writer omits it. (This guard caught `strip_separator` flipping
    /// Slash → Dot.)
    /// A hand-written `nav_tab_order` of the wrong type must not fail the
    /// section it sits in.
    #[test]
    fn a_wrongly_typed_tab_order_keeps_the_rest_of_the_section() {
        for (written, read) in [
            ("\"radio, queue\"", vec![]),
            ("7", vec![]),
            ("[1, 2]", vec![]),
            ("[\"radio\", 3]", vec!["radio"]),
            ("[\"radio\", \"queue\"]", vec!["radio", "queue"]),
        ] {
            let text = format!("crossfade_duration_secs = 11\nnav_tab_order = {written}\n");
            let parsed: TomlSettings = toml::from_str(&text).expect(written);
            assert_eq!(parsed.nav_tab_order, read, "{written}");
            assert_eq!(parsed.crossfade_duration_secs, 11, "{written}");
        }
    }

    /// The same for `nav_hidden_items`: a wrongly typed list hides nothing,
    /// a wrongly typed entry is skipped, and an unknown key is kept as text
    /// for the UI to drop (it knows the items).
    #[test]
    fn a_wrongly_typed_hidden_list_keeps_the_rest_of_the_section() {
        for (written, read) in [
            ("\"radio, queue\"", vec![]),
            ("true", vec![]),
            ("7", vec![]),
            ("[1, 2]", vec![]),
            ("[\"radio\", 3, false]", vec!["radio"]),
            ("[\"harbour\", \"bogus\"]", vec!["harbour", "bogus"]),
            ("[\"radio\", \"libraries\"]", vec!["radio", "libraries"]),
        ] {
            let text = format!(
                "crossfade_duration_secs = 11\nnav_hidden_items = {written}\n\
                 nav_tab_order = [\"songs\"]\n"
            );
            let parsed: TomlSettings = toml::from_str(&text).expect(written);
            assert_eq!(parsed.nav_hidden_items, read, "{written}");
            assert_eq!(parsed.nav_tab_order, ["songs"], "{written}");
            assert_eq!(parsed.crossfade_duration_secs, 11, "{written}");
        }
    }

    #[test]
    fn empty_table_deserializes_to_struct_default() {
        let empty: TomlSettings = toml::from_str("").expect("deserialize empty [settings]");
        // TomlSettings has no PartialEq (f32 + Vec<CustomEqPreset>), so compare
        // the serialized forms — identical bytes ⇔ identical field values.
        let from_empty = toml::to_string_pretty(&empty).expect("serialize empty-derived");
        let from_default =
            toml::to_string_pretty(&TomlSettings::default()).expect("serialize default");
        assert_eq!(
            from_empty, from_default,
            "an absent [settings] key must fill from the struct default; a mismatch \
             means that field silently drifts when sparse-stripped"
        );
    }

    #[test]
    fn toml_roundtrip() {
        let settings = TomlSettings::default();
        let toml_str = toml::to_string_pretty(&settings).expect("serialize");
        let parsed: TomlSettings = toml::from_str(&toml_str).expect("deserialize");
        // Spot-check key fields
        assert_eq!(parsed.start_view, "Harbour");
        assert_eq!(parsed.crossfade_duration_secs, 7);
        assert!(parsed.scrobbling_enabled);
        assert_eq!(parsed.eq_gains, [0.0; EQ_BAND_COUNT]);
    }

    #[test]
    fn toml_volume_normalization_mode_serializes_with_mode_key() {
        let settings = TomlSettings::default();
        let toml_str = toml::to_string_pretty(&settings).expect("serialize");
        assert!(
            toml_str.contains("volume_normalization_mode = \"off\""),
            "Expected mode=\"off\", got:\n{toml_str}"
        );
    }

    #[test]
    fn toml_enum_serialization_format() {
        let settings = TomlSettings::default();
        let toml_str = toml::to_string_pretty(&settings).expect("serialize");
        // Verify enums serialize to readable TOML values
        assert!(
            toml_str.contains("visualization_mode = \"bars\""),
            "Expected bars, got:\n{toml_str}"
        );
        assert!(
            toml_str.contains("enter_behavior = \"play_all\""),
            "Expected play_all, got:\n{toml_str}"
        );
        assert!(
            toml_str.contains("nav_layout = \"top\""),
            "Expected top, got:\n{toml_str}"
        );
        assert!(
            toml_str.contains("strip_click_action = \"go_to_queue\""),
            "Expected go_to_queue, got:\n{toml_str}"
        );
    }

    #[test]
    fn toml_roundtrip_queue_column_visibility() {
        let settings = TomlSettings {
            view_columns: ViewColumns {
                queue_show_stars: false,
                queue_show_album: true,
                queue_show_duration: false,
                queue_show_love: false,
                queue_show_plays: true,
                ..ViewColumns::default()
            },
            ..TomlSettings::default()
        };

        let toml_str = toml::to_string_pretty(&settings).expect("serialize");
        let parsed: TomlSettings = toml::from_str(&toml_str).expect("deserialize");
        assert!(!parsed.view_columns.queue_show_stars);
        assert!(parsed.view_columns.queue_show_album);
        assert!(!parsed.view_columns.queue_show_duration);
        assert!(!parsed.view_columns.queue_show_love);
        assert!(parsed.view_columns.queue_show_plays);
    }

    #[test]
    fn toml_queue_show_plays_default_is_off() {
        let settings = TomlSettings::default();
        assert!(!settings.view_columns.queue_show_plays);
    }

    #[test]
    fn toml_show_genre_defaults_are_off() {
        let s = TomlSettings::default();
        assert!(!s.view_columns.queue_show_genre);
        assert!(!s.view_columns.songs_show_genre);
    }

    #[test]
    fn toml_show_genre_roundtrips() {
        let s = TomlSettings {
            view_columns: ViewColumns {
                queue_show_genre: true,
                songs_show_genre: true,
                ..ViewColumns::default()
            },
            ..TomlSettings::default()
        };
        let toml_str = toml::to_string_pretty(&s).expect("serialize");
        let parsed: TomlSettings = toml::from_str(&toml_str).expect("deserialize");
        assert!(parsed.view_columns.queue_show_genre);
        assert!(parsed.view_columns.songs_show_genre);
    }

    /// The frozen copy of what a key left out of `[settings]` means. A new
    /// setting adds its line here; a line already here stays as it is, and a
    /// different start for new installs goes into the schema row
    /// (`PersistedPlayerSettings::default()`) alone.
    #[test]
    fn an_absent_key_never_changes_its_meaning() {
        let frozen: toml::Table =
            toml::from_str(include_str!("../services/testdata/absent_settings.toml"))
                .expect("the frozen copy");
        let now = toml::Value::try_from(TomlSettings::default()).expect("serialize");
        let now = now.as_table().expect("a table");
        for (key, value) in now {
            assert_eq!(frozen.get(key), Some(value), "{key}");
        }
        let gone: Vec<_> = frozen
            .keys()
            .filter(|key| !now.contains_key(*key))
            .collect();
        assert!(gone.is_empty(), "no longer settings: {gone:?}");
    }

    /// A store with a key missing reads it the same way, whichever it is: the
    /// redb copy of an older nokkvi lacks the settings added since.
    #[test]
    fn redb_reads_a_missing_key_as_config_toml_does() {
        let redb: crate::types::settings::PersistedPlayerSettings =
            serde_json::from_str("{}").expect("an empty store");
        let redb = serde_json::to_value(redb).expect("serialize");
        let file = serde_json::to_value(TomlSettings::default()).expect("serialize");
        for key in NEW_INSTALL_KEYS {
            assert_eq!(redb.get(key), file.get(key), "{key}");
        }
    }

    /// The settings a new install starts with that are not what leaving the
    /// key out means: the look it opens on.
    const NEW_INSTALL_KEYS: [&str; 30] = [
        "pane_layout",
        "player_bar_card",
        "player_bar_card_surface",
        "player_bar_card_corners",
        "rounded_mode",
        "nav_view_button",
        "nav_display_mode",
        "dynamic_accent",
        "dynamic_visualizer",
        "queue_layout",
        "library_lists",
        "list_row_height",
        "list_spacing",
        "songs_list_columns",
        "albums_list_columns",
        "artists_list_columns",
        "genres_list_columns",
        "queue_show_index",
        "queue_show_album",
        "albums_show_index",
        "artists_show_index",
        "songs_show_index",
        "genres_show_index",
        "playlists_show_index",
        "similar_show_index",
        "artists_show_stars",
        "artists_show_songcount",
        "artists_show_plays",
        "albums_show_songcount",
        "songs_show_album",
    ];

    /// Only those keys differ, so a new install's file spells out its look and
    /// stays sparse for the rest.
    #[test]
    fn a_new_install_differs_from_an_empty_file_only_in_its_look() {
        let shipped = crate::services::settings_tables::shipped_live_settings();
        let shipped =
            serde_json::to_value(TomlSettings::from_player_settings(&shipped)).expect("serialize");
        let absent = serde_json::to_value(TomlSettings::default()).expect("serialize");
        let mut differs: Vec<_> = absent
            .as_object()
            .expect("an object")
            .iter()
            .filter(|(key, value)| shipped.get(key.as_str()) != Some(value))
            .map(|(key, _)| key.as_str())
            .collect();
        differs.sort_unstable();
        let mut expected = NEW_INSTALL_KEYS;
        expected.sort_unstable();
        assert_eq!(differs, expected);
    }

    /// Every view of a new install is a list of short rows with a little air,
    /// a view that becomes one later too.
    #[test]
    fn a_new_install_shows_every_view_as_a_list() {
        use crate::types::{library_lists::LibraryList, name_set::Named as _};

        let shipped = crate::services::settings_tables::shipped_live_settings();
        for &view in LibraryList::ALL {
            assert!(shipped.library_lists.has(view), "{view:?}");
        }
        assert_ne!(shipped.queue_layout, QueueLayout::Slots);
        assert_eq!(shipped.list_row_height, ListRowHeight::OneLine);
        assert_eq!(shipped.list_spacing, ListSpacing::Medium);
        assert_eq!(shipped.slot_row_height, SlotRowHeight::Compact);
    }

    #[test]
    fn toml_roundtrip_view_column_visibility() {
        let s = TomlSettings {
            view_columns: ViewColumns {
                albums_show_stars: true,
                albums_show_plays: true,
                songs_show_stars: true,
                songs_show_album: false,
                artists_show_plays: false,
                artists_show_love: false,
                ..ViewColumns::default()
            },
            ..TomlSettings::default()
        };

        let toml_str = toml::to_string_pretty(&s).expect("serialize");
        let parsed: TomlSettings = toml::from_str(&toml_str).expect("deserialize");
        assert!(parsed.view_columns.albums_show_stars);
        assert!(parsed.view_columns.albums_show_plays);
        assert!(parsed.view_columns.songs_show_stars);
        assert!(!parsed.view_columns.songs_show_album);
        assert!(!parsed.view_columns.artists_show_plays);
        assert!(!parsed.view_columns.artists_show_love);
    }

    /// True for the 57 per-view column-visibility keys (`<view>_show_<col>`).
    /// `queue_show_default_playlist` (the header chip) is NOT a column; the
    /// `strip_show_*` / `mini_player_show_*` / `*_artwork_overlay` toggles
    /// don't carry a view prefix and never match.
    fn is_view_column_key(key: &str) -> bool {
        const VIEW_PREFIXES: [&str; 8] = [
            "albums_show_",
            "artists_show_",
            "genres_show_",
            "playlists_show_",
            "similar_show_",
            "songs_show_",
            "queue_show_",
            "preview_show_",
        ];
        key != "queue_show_default_playlist" && VIEW_PREFIXES.iter().any(|p| key.starts_with(p))
    }

    /// Wire-format pin: every per-view column toggle serializes as a
    /// TOP-LEVEL `<view>_show_<col>` key inside `[settings]` — never as a
    /// nested `view_columns` table. Existing config.toml files store the
    /// flat shape, and the sparse writer (`toml_settings_io::settings_value`)
    /// prunes against this exact key set. The ViewColumns composition must
    /// preserve it via `#[serde(flatten)]` — this test is intentionally
    /// written without any struct-field access so it survives that refactor
    /// byte-for-byte.
    #[test]
    fn toml_column_keys_stay_flat_on_the_toml_wire() {
        let toml_str = toml::to_string_pretty(&TomlSettings::default()).expect("serialize");
        assert!(
            toml_str.contains("albums_show_stars = "),
            "albums_show_stars must serialize as a flat key, got:\n{toml_str}"
        );
        assert!(
            !toml_str.contains("[view_columns]") && !toml_str.contains("view_columns."),
            "column toggles must not nest under a view_columns table, got:\n{toml_str}"
        );

        // The sparse writer prunes the toml::Value table form — the 57
        // column keys must stay top-level there too, or pruning would stop
        // seeing them and verbose/sparse round-trips would drift.
        let v = toml::Value::try_from(TomlSettings::default()).expect("to toml::Value");
        let table = v.as_table().expect("table");
        assert!(
            !table.contains_key("view_columns"),
            "no nested view_columns key in the toml::Value form"
        );
        let column_keys: Vec<&str> = table
            .keys()
            .map(String::as_str)
            .filter(|k| is_view_column_key(k))
            .collect();
        assert_eq!(
            column_keys.len(),
            57,
            "expected the 57 per-view column keys at the top level, got {column_keys:?}"
        );
    }

    /// Wire-format pin (read direction): a flat top-level column key in an
    /// existing config.toml must land on the matching toggle. Asserted via
    /// re-serialization (no struct-field access) so the test survives the
    /// ViewColumns composition unchanged.
    #[test]
    fn toml_column_keys_deserialize_from_flat_keys() {
        // albums_show_stars defaults to false — the flat key must flip it.
        let parsed: TomlSettings = toml::from_str("albums_show_stars = true").expect("deserialize");
        let v = toml::Value::try_from(parsed).expect("to toml::Value");
        assert_eq!(
            v.get("albums_show_stars"),
            Some(&toml::Value::Boolean(true)),
            "flat albums_show_stars key must land on the toggle"
        );
        // A neighboring default-true column stays at its default.
        assert_eq!(
            v.get("albums_show_love"),
            Some(&toml::Value::Boolean(true)),
            "unrelated columns keep their serde-fill defaults"
        );
    }

    #[test]
    fn toml_strip_merged_mode_default_is_on() {
        let settings = TomlSettings::default();
        assert!(settings.strip_merged_mode);
    }

    #[test]
    fn toml_strip_merged_mode_roundtrip() {
        let settings = TomlSettings {
            strip_merged_mode: false,
            ..TomlSettings::default()
        };
        let toml_str = toml::to_string_pretty(&settings).expect("serialize");
        let parsed: TomlSettings = toml::from_str(&toml_str).expect("deserialize");
        assert!(!parsed.strip_merged_mode);
    }

    #[test]
    fn toml_deserializes_with_missing_fields() {
        // Minimal TOML — all other fields should use defaults
        let minimal = r#"
            start_view = "Albums"
        "#;
        let parsed: TomlSettings = toml::from_str(minimal).expect("deserialize");
        assert_eq!(parsed.start_view, "Albums");
        assert!(parsed.stable_viewport); // default
        assert_eq!(parsed.crossfade_duration_secs, 7); // default
    }

    // ══════════════════════════════════════════════════════════════════
    //  from_player_settings_with_existing — light_mode merge
    // ══════════════════════════════════════════════════════════════════
    //
    // Regression guard: toggling light mode then changing any other
    // general-tab setting used to revert the theme. Root cause was
    // `from_player_settings` starting from `Self::default()` (light_mode
    // = false) and the per-tab writers not touching the field, so the
    // resulting `TomlSettings` always serialized `light_mode = false` and
    // the whole-section `[settings]` replace in `write_section` stomped
    // the targeted writer's prior `light_mode = true`. The fix routes
    // through a seedable helper so the production caller can pass the
    // on-disk value and tests can pin merge behavior in isolation.

    #[test]
    fn from_player_settings_with_existing_preserves_some_true() {
        let ps = crate::types::player_settings::LivePlayerSettings::default();
        let ts = TomlSettings::from_player_settings_with_existing(&ps, Some(true));
        assert!(
            ts.light_mode,
            "Some(true) must override the default — whole-section serialize would otherwise stomp on-disk truth",
        );
    }

    #[test]
    fn from_player_settings_with_existing_preserves_some_false() {
        let ps = crate::types::player_settings::LivePlayerSettings::default();
        let ts = TomlSettings::from_player_settings_with_existing(&ps, Some(false));
        assert!(!ts.light_mode, "Some(false) must be honored");
    }

    #[test]
    fn from_player_settings_with_existing_none_keeps_default() {
        let ps = crate::types::player_settings::LivePlayerSettings::default();
        let ts = TomlSettings::from_player_settings_with_existing(&ps, None);
        assert!(
            !ts.light_mode,
            "None must preserve the struct default — no on-disk source means no override",
        );
    }

    fn parametric_settings() -> TomlSettings {
        use crate::audio::eq::EqBandKind;
        TomlSettings {
            eq_mode: EqMode::Parametric,
            eq_bands: vec![
                EqBand::new(
                    EqBandKind::LowShelf,
                    105.123_456,
                    5.556,
                    std::f64::consts::FRAC_1_SQRT_2,
                ),
                EqBand {
                    enabled: false,
                    ..EqBand::new(EqBandKind::Peak, 3158.0, -1.8, 3.67)
                },
                EqBand::new(EqBandKind::HighPass, 25.0, 0.0, 0.5),
            ],
            ..TomlSettings::default()
        }
    }

    /// A Parametric layout in `[settings]`: text → struct → text keeps the
    /// mode and every band, writes tidy numbers (hundredths of a hertz and a
    /// decibel, thousandths of Q), and a second save of what was read is the
    /// same text, so re-saving never drifts.
    #[test]
    fn parametric_eq_round_trips_through_toml_without_drift() {
        let settings = parametric_settings();
        let first = toml::to_string_pretty(&settings).expect("serialize");
        for needle in [
            "eq_mode = \"parametric\"",
            "[[eq_bands]]",
            "kind = \"low_shelf\"",
            "freq = 105.12\n",
            "gain = 5.56\n",
            "q = 0.707\n",
            "enabled = false\n",
            "kind = \"high_pass\"",
        ] {
            assert!(first.contains(needle), "missing {needle:?} in:\n{first}");
        }

        let read: TomlSettings = toml::from_str(&first).expect("deserialize");
        assert_eq!(read.eq_mode, EqMode::Parametric);
        assert_eq!(read.eq_bands.len(), settings.eq_bands.len());
        for (wrote, got) in settings.eq_bands.iter().zip(&read.eq_bands) {
            assert_eq!(wrote.kind, got.kind);
            assert_eq!(wrote.enabled, got.enabled);
            assert!(
                (wrote.freq - got.freq).abs() <= 0.005,
                "{wrote:?} / {got:?}"
            );
            assert!(
                (wrote.gain - got.gain).abs() <= 0.005,
                "{wrote:?} / {got:?}"
            );
            assert!((wrote.q - got.q).abs() <= 0.0005, "{wrote:?} / {got:?}");
        }

        let second = toml::to_string_pretty(&read).expect("re-serialize");
        assert_eq!(first, second, "re-saving what was read must not drift");
    }

    /// `[[settings.eq_bands]]` is hand-editable: whole numbers read as
    /// numbers, and `gain` / `enabled` may be left out (a pass filter has no
    /// gain; a band is on unless it says otherwise).
    #[test]
    fn hand_written_eq_bands_load() {
        use crate::audio::eq::EqBandKind;
        let text = r#"
eq_mode = "parametric"

[[eq_bands]]
kind = "peak"
freq = 1000
gain = -3
q = 2

[[eq_bands]]
kind = "high_pass"
freq = 30
q = 0.7
"#;
        let ts: TomlSettings = toml::from_str(text).expect("hand-written bands parse");
        assert_eq!(ts.eq_mode, EqMode::Parametric);
        assert_eq!(
            ts.eq_bands,
            vec![
                EqBand::new(EqBandKind::Peak, 1000.0, -3.0, 2.0),
                EqBand::new(EqBandKind::HighPass, 30.0, 0.0, 0.7),
            ]
        );
    }

    fn profile_settings() -> TomlSettings {
        use crate::audio::eq::EqBandKind;
        TomlSettings {
            eq_profiles: vec![
                EqProfile {
                    name: "HD 650".to_string(),
                    bands: vec![
                        EqBand::new(
                            EqBandKind::LowShelf,
                            105.123_456,
                            6.504,
                            std::f64::consts::FRAC_1_SQRT_2,
                        ),
                        EqBand {
                            enabled: false,
                            ..EqBand::new(EqBandKind::Peak, 2263.0, -3.1, 0.85)
                        },
                    ],
                },
                EqProfile {
                    name: "Desk speakers".to_string(),
                    bands: vec![EqBand::new(EqBandKind::HighPass, 45.0, 0.0, 0.5)],
                },
            ],
            ..TomlSettings::default()
        }
    }

    /// Saved profiles in `[settings]`: text -> struct -> text keeps every
    /// name and band, writes the bands as tidy as `eq_bands` (hundredths of
    /// a hertz and a decibel, thousandths of Q), and a second save of what
    /// was read is the same text, so re-saving never drifts.
    #[test]
    fn eq_profiles_round_trip_through_toml_without_drift() {
        let settings = profile_settings();
        let first = toml::to_string_pretty(&settings).expect("serialize");
        for needle in [
            "[[eq_profiles]]",
            "name = \"HD 650\"",
            "[[eq_profiles.bands]]",
            "kind = \"low_shelf\"",
            "freq = 105.12\n",
            "gain = 6.5\n",
            "q = 0.707\n",
            "enabled = false\n",
            "name = \"Desk speakers\"",
            "kind = \"high_pass\"",
        ] {
            assert!(first.contains(needle), "missing {needle:?} in:\n{first}");
        }

        let read: TomlSettings = toml::from_str(&first).expect("deserialize");
        assert_eq!(read.eq_profiles.len(), 2);
        for (wrote, got) in settings.eq_profiles.iter().zip(&read.eq_profiles) {
            assert_eq!(wrote.name, got.name);
            assert_eq!(wrote.bands.len(), got.bands.len());
            for (wrote, got) in wrote.bands.iter().zip(&got.bands) {
                assert_eq!(*got, crate::audio::eq::tidied(*wrote));
            }
        }

        let second = toml::to_string_pretty(&read).expect("re-serialize");
        assert_eq!(first, second, "re-saving what was read must not drift");
        let third: TomlSettings = toml::from_str(&second).expect("deserialize again");
        assert_eq!(
            toml::to_string_pretty(&third).expect("serialize again"),
            second
        );
    }

    /// A hand-written profile may leave its bands out: it reads as an empty
    /// list, and the rest of `[settings]` still loads.
    #[test]
    fn a_hand_written_profile_without_bands_loads_empty() {
        let ts: TomlSettings = toml::from_str(
            r#"
eq_enabled = true

[[eq_profiles]]
name = "Empty"
"#,
        )
        .expect("parses");
        assert!(ts.eq_enabled);
        assert_eq!(ts.eq_profiles.len(), 1);
        assert_eq!(ts.eq_profiles[0].name, "Empty");
        assert!(ts.eq_profiles[0].bands.is_empty());
    }
}
