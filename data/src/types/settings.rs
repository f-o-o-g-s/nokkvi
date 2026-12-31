use serde::{Deserialize, Serialize};

use crate::{
    audio::eq::{EQ_BAND_COUNT, EqBand, EqMode},
    types::{
        history::HistorySource,
        hotkey_config::HotkeyConfig,
        library_lists::LibraryList,
        list_columns::{
            AlbumsListColumn, ArtistsListColumn, GenresListColumn, HistoryListColumn,
            LibraryListColumn, PlaylistsListColumn, QueueListColumns, SimilarListColumn,
            SongsListColumn,
        },
        name_set::NameSet,
        player_settings::{
            ArtworkColumnMode, ArtworkCover, ArtworkResolution, ArtworkStretchFit, BitPerfectMode,
            CollapsedAppearance, CoverCardCorners, CoverCardKeys, CoverCardPosition,
            CoverCardSurface, CoverPaneFit, CrossfadeCurve, EnterBehavior, FadeOnSkip, IconSet,
            LibraryPageSize, ListRowHeight, ListSpacing, LyricsAlignment, LyricsBackdropBlur,
            LyricsMode, LyricsOtherLines, LyricsWordHighlight, NavDisplayMode, NavLayout,
            NormalizationLevel, OverCoverStyle, PlayerBarStyle, PlayerKeys, PlayerStyle,
            QueueLayout, RatingReminderTrigger, RoundedMode, ScrollbarVisibility, SeekbarStyle,
            SkipLowRated, SlotRowHeight, SongChangeNotification, StreamFormat, StreamMaxBitrate,
            StripClickAction, StripSeparator, TheaterControls, TheaterLyrics, ToolbarStyle,
            TrackArtwork, TrackInfoDisplay, VerboseConfig, VisualizationMode,
            VolumeNormalizationMode, deserialize_bit_perfect_with_bool_compat,
            deserialize_rounded_mode_with_bool_compat, deserialize_string_list_lenient,
            deserialize_verbose_config_with_bool_compat,
        },
        queue::{QueueSortPreferences, SortPreferences},
        queue_sort_mode::QueueSortMode,
        sort_mode::SortMode,
        stats::PeriodKind,
        view_columns::ViewColumns,
    },
};

// The PersistedPlayerSettings / LivePlayerSettings twins are emitted from
// this ONE field table (M4). Row order == redb serde_json emission order —
// pinned by the golden-bytes tests; see player_settings_schema.rs for the
// full contract. `crate::types::player_settings` re-exports the Live twin.
crate::player_settings_schema! {
    #[serde(default = "default_volume")]
    split volume: f64 | f32 = default_volume(),
    #[serde(default = "default_sfx_volume")]
    split sfx_volume: f64 | f32 = default_sfx_volume(),
    #[serde(default = "default_sound_effects_enabled")]
    same sound_effects_enabled: bool = default_sound_effects_enabled(),
    #[serde(default)]
    same visualization_mode: VisualizationMode = VisualizationMode::default(),
    #[serde(default)]
    persist_only light_mode: bool = false,
    /// Whether scrobbling is enabled (default: true)
    #[serde(default = "default_scrobbling_enabled")]
    same scrobbling_enabled: bool = default_scrobbling_enabled(),
    /// Scrobble threshold as a fraction of track duration (0.25–0.90, default 0.50)
    #[serde(default = "default_scrobble_threshold")]
    split scrobble_threshold: f64 | f32 = default_scrobble_threshold(),
    /// Whether internet-radio tracks are scrobbled directly to ListenBrainz
    /// (default: false — opt-in, requires a configured token)
    #[serde(default)]
    same radio_scrobbling_enabled: bool = false,
    /// Absolute seconds a radio track must play before it scrobbles
    /// (radio has no duration; default 60)
    #[serde(default = "default_radio_scrobble_threshold_secs")]
    same radio_scrobble_threshold_secs: u32 = default_radio_scrobble_threshold_secs(),
    /// Whether to send radio now-playing updates on each ICY track change
    /// (default: true)
    #[serde(default = "default_radio_now_playing_enabled")]
    same radio_now_playing_enabled: bool = default_radio_now_playing_enabled(),
    /// Whether nokkvi keeps its own record of how long each play was heard
    /// and how it ended (default: true). It has nothing to do with scrobbling.
    #[serde(default = "default_keep_listening_time")]
    same keep_listening_time: bool = default_keep_listening_time(),
    /// Start view name ("Queue", "Albums", etc. — default "Harbour")
    #[serde(default = "default_start_view")]
    same start_view: String = default_start_view(),
    /// Stable viewport mode (default: true)
    /// When enabled, clicking items highlights in-place without scrolling,
    /// and playback changes don't auto-scroll the viewport.
    #[serde(default = "default_stable_viewport")]
    same stable_viewport: bool = default_stable_viewport(),
    /// Auto-follow playing track (default: true)
    /// When enabled, the queue view auto-scrolls to the currently playing
    /// track on track changes and queue reload.
    #[serde(default = "default_auto_follow_playing")]
    same auto_follow_playing: bool = default_auto_follow_playing(),
    /// What Enter does when activating items (default: PlayAll)
    #[serde(default)]
    same enter_behavior: EnterBehavior = EnterBehavior::default(),
    /// Whether plain Enter/click layers a one-shot Shuffle Play on top of
    /// `enter_behavior` (default: false). Distinct from the persistent shuffle
    /// MODE — it never writes `queue.shuffle`.
    #[serde(default)]
    same enter_shuffle: bool = false,
    /// Whether a Harbour shelf opens to browse its picks (default: false).
    /// Off, Enter / click plays the shelf in one press: its top album,
    /// artist or genre, or its songs.
    #[serde(default)]
    same harbour_expandable_shelves: bool = false,
    /// Local filesystem prefix for the music library (default: empty = not configured).
    /// Joined with the server-relative song path to form an absolute local path.
    /// e.g. "/music/Library" for local Navidrome, or "/mnt/nas/music" for NFS mounts.
    #[serde(default)]
    same local_music_path: String = String::new(),
    /// Rounded corners mode (default: `PlayerOnly`).
    ///
    /// Field-level shim accepts legacy bool values (`true` → `On`,
    /// `false` → `Off`) for configs written before the tri-state migration.
    #[serde( default, deserialize_with = "deserialize_rounded_mode_with_bool_compat" )]
    same rounded_mode: RoundedMode = RoundedMode::PlayerOnly,
    /// Navigation layout mode (default: Top = horizontal bar)
    #[serde(default)]
    same nav_layout: NavLayout = NavLayout::default(),
    /// Navigation display mode (default: TextAndIcons)
    #[serde(default)]
    same nav_display_mode: NavDisplayMode = NavDisplayMode::TextAndIcons,
    /// Track info display mode (off / player bar / top bar)
    #[serde(default)]
    same track_info_display: TrackInfoDisplay = TrackInfoDisplay::PlayerBarAbove,
    /// Row density of lists and slots (Compact on a new install)
    #[serde(default)]
    same slot_row_height: SlotRowHeight = SlotRowHeight::Compact,
    /// Whether the opacity gradient on non-center slots is enabled (default: false)
    #[serde(default = "default_opacity_gradient")]
    same opacity_gradient: bool = default_opacity_gradient(),
    /// Whether the accent color follows the playing cover (on for a new
    /// install; a missing key is off). The cover's color is fitted to the active theme's backgrounds in
    /// memory; the theme file is never written.
    #[serde(default)]
    same dynamic_accent: bool = true,
    /// Whether the visualizer gradients (Bars, Lines, Scope, themed MilkDrop
    /// presets) follow the playing cover (on for a new install; a missing key
    /// is off). In memory only.
    #[serde(default)]
    same dynamic_visualizer: bool = true,
    /// Whether clickable text links in slot list items are enabled (default: false)
    #[serde(default)]
    same slot_text_links: bool = false,
    /// How the slot-list scrollbar is shown (default `Always` — a permanent
    /// gutter track). `OnHover` is the transient fade handle; `Hidden` removes
    /// the bar entirely.
    #[serde(default)]
    same scrollbar_visibility: ScrollbarVisibility = ScrollbarVisibility::default(),
    /// How the Queue lays its rows out (default `Albums`; a store without the
    /// key was written under `Slots`).
    #[serde(default)]
    same queue_layout: QueueLayout = QueueLayout::Albums,
    /// How many lines a row takes in every list, the Queue's too (default
    /// `OneLine`; a store without the key was written under `TwoLines`). It was
    /// the Queue's alone, and never released so.
    #[serde(default, alias = "queue_row_height")]
    same list_row_height: ListRowHeight = ListRowHeight::OneLine,
    /// The room a row of a list has on top of what its letters need (default
    /// `Medium`; a store without the key was written under `Tight`).
    #[serde(default)]
    same list_spacing: ListSpacing = ListSpacing::Medium,
    /// The views that draw a list instead of slots, by name (default every
    /// one; a store without the key was written under none).
    #[serde(default)]
    same library_lists: NameSet = NameSet::all::<LibraryList>(),
    /// The columns of the Queue's List and Albums layouts: Slots' plus the
    /// artist (the default) until the first tick made there, then a list of
    /// their own.
    #[serde(default)]
    same queue_list_columns: QueueListColumns = QueueListColumns::default(),
    /// The columns of each library view's list, whatever its Slots shows. A
    /// store without the key was written under `starting()`.
    #[serde(default = "SongsListColumn::starting")]
    same songs_list_columns: NameSet = SongsListColumn::shipped(),
    #[serde(default = "AlbumsListColumn::starting")]
    same albums_list_columns: NameSet = AlbumsListColumn::shipped(),
    #[serde(default = "ArtistsListColumn::starting")]
    same artists_list_columns: NameSet = ArtistsListColumn::shipped(),
    #[serde(default = "GenresListColumn::starting")]
    same genres_list_columns: NameSet = GenresListColumn::shipped(),
    #[serde(default = "PlaylistsListColumn::starting")]
    same playlists_list_columns: NameSet = PlaylistsListColumn::shipped(),
    #[serde(default = "SimilarListColumn::starting")]
    same similar_list_columns: NameSet = SimilarListColumn::shipped(),
    #[serde(default = "HistoryListColumn::starting")]
    same history_list_columns: NameSet = HistoryListColumn::shipped(),
    /// Whose log of plays the History view shows.
    #[serde(default)]
    same history_source: HistorySource = HistorySource::Server,
    /// Which stretch of time the Stats view opens on.
    #[serde(default)]
    same stats_period: PeriodKind = PeriodKind::Year,
    /// Which icon family the UI renders (default `Phosphor`). Missing keys fill
    /// from `IconSet::default()` (Phosphor), so configs without the key adopt
    /// Phosphor on upgrade; pick `Lucide` to keep the original outline set.
    #[serde(default)]
    same icon_set: IconSet = IconSet::default(),
    /// The nav tabs' order, as the tabs' keys (`queue`, `albums`, …), set by
    /// dragging a tab along the bar. Empty = the built-in order; the UI drops
    /// unknown keys and appends any tab the list misses.
    #[serde(default, deserialize_with = "deserialize_string_list_lenient")]
    same nav_tab_order: Vec<String> = Vec::new(),
    /// The nav items the bars leave out, as their keys: a tab's key (`queue`,
    /// `albums`, …), `harbour` for Harbour, `libraries` for the
    /// library picker. Set in Settings → Interface → Navigation or from a
    /// tab's right-click menu. Empty = everything shows; the UI drops unknown
    /// keys. Its own key beside `nav_tab_order`, which stays a full order, so
    /// a hidden tab keeps its place and an older build still reads the order.
    #[serde(default, deserialize_with = "deserialize_string_list_lenient")]
    same nav_hidden_items: Vec<String> = Vec::new(),
    /// The player bar's mode buttons the user keeps in the bar's overflow
    /// menu only (mode keys: `shuffle`, `repeat`, `consume`, `autoplay`,
    /// `crossfade`, `bit_perfect`, `eq`, `visualizer`, `sfx`, `lyrics`).
    /// Set in Settings → Interface → Player. Empty = every button shows
    /// while the bar has room; the UI drops unknown keys.
    #[serde(default, deserialize_with = "deserialize_string_list_lenient")]
    same player_bar_menu_modes: Vec<String> = Vec::new(),
    /// Whether a mode button kept in the overflow menu comes back to the
    /// player bar while its mode is on (default: false, it stays in the
    /// menu).
    #[serde(default)]
    same player_bar_show_active_modes: bool = false,
    /// Whether the player bar leaves its dock and shows over the cover
    /// while a cover that can host it is on screen (Over the Cover,
    /// default: false, the bar stays docked).
    #[serde(default)]
    same player_bar_over_cover: bool = false,
    /// What Over the Cover draws over the cover: a card inset over it, or
    /// the player bar itself across its bottom (default: Card).
    #[serde(default)]
    same player_bar_over_cover_style: OverCoverStyle = OverCoverStyle::default(),
    /// What the Over the Cover card is drawn on: the cover's main colour,
    /// toned for the theme's text, or the theme's raised surface (default:
    /// Theme; a store without the key was written under Tinted).
    #[serde(default)]
    same player_bar_card_surface: CoverCardSurface = CoverCardSurface::Theme,
    /// Whether the Now Playing card's own corners follow the app's Rounded
    /// Corners or stay square or round (default: Square; a store without the
    /// key was written under Match App).
    #[serde(default)]
    same player_bar_card_corners: CoverCardCorners = CoverCardCorners::Square,
    /// Where the Over the Cover card sits on its cover: along the top edge,
    /// across the middle or along the bottom edge (default: Bottom).
    #[serde(default)]
    same player_bar_card_position: CoverCardPosition = CoverCardPosition::default(),
    /// Whether the Now Playing card draws five stars for the playing song
    /// beside its heart, which rate it (default: true).
    #[serde(default = "default_true")]
    same player_bar_card_rating: bool = true,
    /// Which playback modes have a key on the Now Playing card: every one,
    /// the ones that are on, or none (default: All).
    #[serde(default)]
    same player_bar_card_keys: CoverCardKeys = CoverCardKeys::default(),
    /// Whether the Over the Cover card (or bar) slides away once the pointer
    /// rests or leaves its cover (default: true). Off, it stays up while it
    /// sits on a cover.
    #[serde(default = "default_true")]
    same player_bar_over_cover_auto_hide: bool = true,
    /// Whether the plain number keys open the tab in that place of the order
    /// shown, like workspace keys, instead of a fixed view (default: false).
    #[serde(default)]
    same number_keys_follow_tab_order: bool = false,
    /// The window's pane layout as a spec (`row(62, main, queue)`, see
    /// `types::pane_layout`), set by the layout editor. A new install starts
    /// with `SHIPPED_LAYOUT`. Empty = the main view alone, which is also what
    /// a store without the key means and what the UI falls back to on a spec
    /// it can't read.
    #[serde(default)]
    same pane_layout: String = crate::types::pane_layout::SHIPPED_LAYOUT.to_string(),
    /// The layouts the user saved under a name, one `"<name>: <spec>"` entry
    /// each (`types::pane_layout::SavedLayouts`, which reads it leniently).
    #[serde(default, deserialize_with = "deserialize_string_list_lenient")]
    same saved_layouts: Vec<String> = Vec::new(),
    /// Which saved layout the window's size asks for, one
    /// `"<conditions>: <name>"` entry each, first match first
    /// (`types::pane_layout::LayoutRules`, which reads it leniently).
    #[serde(default, deserialize_with = "deserialize_string_list_lenient")]
    same layout_rules: Vec<String> = Vec::new(),
    /// Whether the gaps between a pane layout's panes resize them only while
    /// the layout editor is open (default: false, a gap drags at any time).
    #[serde(default)]
    same lock_pane_sizes: bool = false,
    /// Whether the top bar and the Compact toolbar of the list under it share
    /// one line (One Strip; default: true). It acts with the top navigation
    /// and the Compact toolbar only.
    #[serde(default = "default_true")]
    same nav_one_strip: bool = true,
    /// Whether One Strip's line shows one button, the current view's, with a
    /// menu of the others in place of the tabs (Single View Button; default:
    /// true; a store without the key was written under false). It acts only
    /// where the line is drawn.
    #[serde(default)]
    same nav_view_button: bool = true,
    /// Whether the app menu button sits at the END of the navigation (the
    /// top bar's right, the sidebar's bottom) instead of its start.
    #[serde(default)]
    same nav_menu_at_end: bool = false,
    /// Whether crossfade between tracks is enabled (default: true)
    #[serde(default = "default_true")]
    same crossfade_enabled: bool = true,
    /// Lyrics over the Queue cover and in Theater Mode (default: Off). On-disk
    /// key is `lyrics_enabled`, the bool this replaced: `LyricsMode`'s serde
    /// keeps Off and On as `false` / `true`.
    #[serde(default, rename = "lyrics_enabled")]
    same lyrics_mode: LyricsMode = LyricsMode::Off,
    /// Whether the lyrics resolve chain may fetch missing lyrics from LRCLIB
    /// over the internet (default: on — the local store + the server channel
    /// alone cover only what they already hold).
    #[serde(default = "default_true")]
    same lyrics_fetch_online: bool = true,
    /// Cover-art blur strength behind the lyrics overlay (default: off).
    #[serde(default)]
    same lyrics_backdrop_blur: LyricsBackdropBlur = LyricsBackdropBlur::default(),
    /// How the active lyric line lights its words when the sheet carries word
    /// timing (default: sweep).
    #[serde(default)]
    same lyrics_word_highlight: LyricsWordHighlight = LyricsWordHighlight::default(),
    /// Where lyric lines sit across the lyrics panel (default: Center).
    #[serde(default)]
    same lyrics_alignment: LyricsAlignment = LyricsAlignment::Center,
    /// Lyric text size as a multiplier on the panel-fit size (0.5..=2.0,
    /// default 1.0).
    #[serde(default = "default_lyrics_text_size")]
    same lyrics_text_size: f32 = default_lyrics_text_size(),
    /// How far the lyric lines around the current one fade (default: Normal).
    #[serde(default)]
    same lyrics_other_lines: LyricsOtherLines = LyricsOtherLines::default(),
    /// Bit-perfect output mode (Off / Strict / Relaxed): Strict and Relaxed
    /// play at each track's native sample rate with the DSP chain (EQ / software
    /// volume / limiter) bypassed, letting PipeWire switch the device clock.
    /// They differ only on same-rate crossfades. Off by default (opt-in).
    /// Legacy bool records load via the compat shim (true → Strict, false → Off).
    #[serde(default, deserialize_with = "deserialize_bit_perfect_with_bool_compat")]
    same bit_perfect: BitPerfectMode = BitPerfectMode::default(),
    /// Seconds the Seek Backward / Seek Forward keys jump (1–60, default 5).
    #[serde(default = "default_seek_step_secs")]
    same seek_step_secs: u32 = default_seek_step_secs(),
    /// Crossfade duration in seconds (1–12, default 7)
    #[serde(default = "default_crossfade_duration_secs")]
    same crossfade_duration_secs: u32 = default_crossfade_duration_secs(),
    /// Crossfade gain curve (default Equal Power — flat loudness through the
    /// blend for uncorrelated tracks; Constant Gain is the historical
    /// cos²/sin² pair; Linear is a plain ramp)
    #[serde(default)]
    same crossfade_curve: CrossfadeCurve = CrossfadeCurve::default(),
    /// Minimum track length in seconds for crossfade eligibility (0–60,
    /// default 10 — the historical hardcoded floor). Shorter tracks play
    /// gapless; 0 blends everything with a known duration.
    #[serde(default = "default_crossfade_min_track_secs")]
    same crossfade_min_track_secs: u32 = default_crossfade_min_track_secs(),
    /// Album-continuity gate (default false — opt-in): skip the blend when
    /// the next track continues the same album sequentially, so authored
    /// gapless segues stay tight. Crossfade still applies between different
    /// albums, on shuffle, across disc boundaries, and on compilations.
    #[serde(default)]
    same crossfade_album_gapless: bool = false,
    /// Whether new non-bit-perfect streams ramp up their first ~20 ms (the
    /// M2 de-click onset ramp; default true). Off restores an instant,
    /// honest onset. Bit-perfect streams never ramp regardless.
    #[serde(default = "default_true")]
    same smooth_track_starts: bool = true,
    /// Whether pause/resume ramp the volume over `fade_pause_ms` instead of
    /// cutting mid-waveform (default false — opt-in).
    #[serde(default)]
    same fade_on_pause: bool = false,
    /// Pause/resume ramp length in milliseconds (20–500, default 100).
    #[serde(default = "default_transport_fade_ms")]
    same fade_pause_ms: u32 = default_transport_fade_ms(),
    /// Whether stopping playback ramps the volume down over `fade_stop_ms`
    /// instead of cutting (default false — opt-in). Applies to user stops,
    /// not track changes.
    #[serde(default)]
    same fade_on_stop: bool = false,
    /// Stop ramp length in milliseconds (20–500, default 100).
    #[serde(default = "default_transport_fade_ms")]
    same fade_stop_ms: u32 = default_transport_fade_ms(),
    /// Whether radio↔queue switches fade out and back in (~250 ms each way)
    /// instead of hard-cutting (default false — opt-in). The incoming fade
    /// waits for the stream's first real audio.
    #[serde(default)]
    same fade_radio_transitions: bool = false,
    /// What a manual skip — Next/Previous or clicking a track — does to the
    /// sound (default Off — the historical instant cut): Boundary Fade eases
    /// the outgoing track out before the hard load; Crossfade overlaps and
    /// blends into the picked track (M7/M10).
    #[serde(default)]
    same fade_on_skip: FadeOnSkip = FadeOnSkip::default(),
    /// "Fade on Skip" length in seconds (1–4, default 2) — the skip-crossfade
    /// overlap and the Boundary Fade ease-out share it.
    #[serde(default = "default_fade_skip_secs")]
    same fade_skip_secs: u32 = default_fade_skip_secs(),
    /// M8 "Skip Silence Between Tracks" (default false — opt-in): a silent
    /// outgoing tail triggers the next transition early, and a silent lead-in
    /// is dropped from prepared transition decoders. Off plays every recorded
    /// second; bit-perfect streams never trim.
    #[serde(default)]
    same skip_silence: bool = false,
    /// M8 "Gap / Overlap Trim" in seconds (−2..+2, default 0): negative
    /// starts the crossfade early (trims the outgoing tail into the blend);
    /// positive holds that much silence between tracks on gapless joins.
    #[serde(default)]
    same crossfade_offset_secs: i32 = 0,
    /// M8 "Snap Crossfade to Musical Bars" (default false — opt-in): round
    /// the crossfade length to whole 4/4 bars of the outgoing track's BPM tag
    /// so beats line up through the blend. Untagged tracks are unaffected.
    #[serde(default)]
    same crossfade_bar_snap: bool = false,
    /// Whether the Previous button restarts the current track once it has
    /// played past the threshold (default false).
    #[serde(default)]
    same rewind_on_previous: bool = false,
    /// Whether Autoplay keeps the music going when the queue runs low by
    /// appending songs like the last ones played (default false — opt-in).
    #[serde(default)]
    same autoplay_enabled: bool = false,
    /// The Skip Low-Rated Songs setting: the highest rating Autoplay and
    /// Instant Mix leave out of the songs they pick themselves (default One
    /// Star, the rule they always had). Unrated songs always stay in.
    #[serde(default)]
    same skip_low_rated: SkipLowRated = SkipLowRated::OneStar,
    /// What queue songs stream as: Original (the default) plays every file
    /// as it is; Opus / MP3 ask the server for a smaller copy of the songs
    /// `types::stream_quality::stream_params` picks.
    #[serde(default)]
    same stream_format: StreamFormat = StreamFormat::Original,
    /// The bitrate cap a smaller copy is asked for (default 128 kbps). Used
    /// only when `stream_format` is not Original.
    #[serde(default)]
    same stream_max_bitrate: StreamMaxBitrate = StreamMaxBitrate::Kbps128,
    /// Default playlist ID for quick-add (None = no default)
    #[serde(default)]
    same default_playlist_id: Option<String> = None,
    /// Default playlist display name (Settings, the header chips, the row menus)
    #[serde(default)]
    same default_playlist_name: String = String::new(),
    /// Whether the row menus also offer a one-click add to the default playlist
    #[serde(default)]
    same quick_add_to_playlist: bool = false,
    /// Whether the queue view's header shows the default playlist chip (default: false)
    #[serde(default)]
    same queue_show_default_playlist: bool = false,
    /// Whether volume sliders in the player bar are horizontal (default: false = vertical)
    #[serde(default)]
    same horizontal_volume: bool = false,
    /// Whether the view-header toolbar auto-hides to a thin line until hovered
    /// or a sort/search shortcut is used (default: false)
    #[serde(default)]
    same autohide_toolbar: bool = false,
    /// Collapsed auto-hide toolbar height in px (default: 4)
    #[serde(default = "default_autohide_toolbar_height")]
    same autohide_toolbar_height: u32 = default_autohide_toolbar_height(),
    /// Whether the collapsed auto-hide toolbar shows a centered accent grip bar (default: true)
    #[serde(default = "default_true")]
    same autohide_toolbar_grip: bool = true,
    /// What the collapsed auto-hide toolbar shows (default: Count strip)
    #[serde(default)]
    same autohide_collapsed_appearance: CollapsedAppearance = CollapsedAppearance::CountStrip,
    /// The view-header toolbar's size (default: Compact)
    #[serde(default)]
    same toolbar_style: ToolbarStyle = ToolbarStyle::Compact,
    /// Whether the mini-player bar shows the volume slider (default: true).
    /// Only affects `TrackInfoDisplay::MiniPlayer`.
    #[serde(default = "default_true")]
    same mini_player_show_volume: bool = true,
    /// Whether the mini-player bar shows the modes menu (default: true).
    /// Only affects `TrackInfoDisplay::MiniPlayer`.
    #[serde(default = "default_true")]
    same mini_player_show_modes: bool = true,
    /// Whether the mini-player bar shows the cover beside the title (default:
    /// true). Only affects `TrackInfoDisplay::MiniPlayer`.
    #[serde(default = "default_true")]
    same mini_player_show_artwork: bool = true,
    /// Whether the player is the Now Playing card wherever no pane holds it
    /// (default: true; a store without the key was written with the bar). Read
    /// with `player_bar_style` through `player_style()`.
    #[serde(default)]
    same player_bar_card: bool = true,
    /// Which player bar is drawn while the player is a bar (default:
    /// Standard). The mini player was a
    /// choice of `track_info_display` before; `settle_player_bar_style`
    /// carries such a config over.
    #[serde(default)]
    same player_bar_style: PlayerBarStyle = PlayerBarStyle::default(),
    /// How the seek bar is drawn in the Standard player bar
    /// (default: Classic, the handle bar).
    #[serde(default)]
    same seekbar_style: SeekbarStyle = SeekbarStyle::default(),
    /// How the mini player's seek bar is drawn (default: Capsule).
    #[serde(default = "default_mini_player_seekbar_style")]
    same mini_player_seekbar_style: SeekbarStyle = SeekbarStyle::MINI_PLAYER_DEFAULT,
    /// The UI font (default: empty = the bundled Fira Sans; `"system"` = the desktop's sans-serif)
    #[serde(default)]
    same font_family: String = String::new(),
    /// Volume normalization mode (default: Off). On-disk key is
    /// `volume_normalization_mode`.
    #[serde(default, rename = "volume_normalization_mode")]
    same volume_normalization: VolumeNormalizationMode = VolumeNormalizationMode::default(),
    /// AGC target level (default: Normal). Only meaningful when
    /// `volume_normalization == Agc`.
    #[serde(default)]
    same normalization_level: NormalizationLevel = NormalizationLevel::default(),
    /// Pre-amp dB applied on top of resolved ReplayGain (default 0.0).
    #[serde(default)]
    same replay_gain_preamp_db: f32 = 0.0,
    /// Fallback dB for tracks with no ReplayGain tags (default 0.0 = unity).
    #[serde(default)]
    same replay_gain_fallback_db: f32 = 0.0,
    /// When true, untagged tracks fall through to AGC.
    #[serde(default)]
    same replay_gain_fallback_to_agc: bool = false,
    /// When true, clamp gain so `peak * gain <= 1.0` (default true).
    #[serde(default = "default_true")]
    same replay_gain_prevent_clipping: bool = true,
    /// Whether the title field is visible in the track info strip (default: true)
    #[serde(default = "default_true")]
    same strip_show_title: bool = true,
    /// Whether the artist field is visible in the track info strip (default: true)
    #[serde(default = "default_true")]
    same strip_show_artist: bool = true,
    /// Whether the album field is visible in the track info strip (default: true)
    #[serde(default = "default_true")]
    same strip_show_album: bool = true,
    /// Whether format info (codec/kHz/kbps) is visible in the track info strip (default: true)
    #[serde(default = "default_true")]
    same strip_show_format_info: bool = true,
    /// Whether the metastrip renders artist/album/title as a single shared
    /// scrolling unit with one set of bookend separators (default: true).
    #[serde(default)]
    same strip_merged_mode: bool = true,
    /// What happens when clicking the track info strip (default: GoToQueue)
    #[serde(default)]
    same strip_click_action: StripClickAction = StripClickAction::default(),
    /// Whether `title:` / `artist:` / `album:` labels are prepended to each
    /// field in the metadata strip (default: true).
    #[serde(default = "default_true")]
    same strip_show_labels: bool = true,
    /// Visual character used to join visible fields in merged-mode rendering
    /// (default: Slash /).
    #[serde(default)]
    same strip_separator: StripSeparator = StripSeparator::Slash,
    /// Active playlist ID loaded in the queue (None = no playlist context)
    #[serde(default)]
    same active_playlist_id: Option<String> = None,
    /// Active playlist display name
    #[serde(default)]
    same active_playlist_name: String = String::new(),
    /// Active playlist comment/description
    #[serde(default)]
    same active_playlist_comment: String = String::new(),
    /// Active playlist total duration in seconds (0.0 when unknown).
    #[serde(default)]
    same active_playlist_duration: f32 = 0.0,
    /// Active playlist last-updated timestamp (raw ISO-8601; empty when unknown).
    #[serde(default)]
    same active_playlist_updated: String = String::new(),
    /// Active playlist public/private visibility (drives the strip lock chip).
    #[serde(default)]
    same active_playlist_public: bool = false,
    /// Active playlist song count (0 when unknown; strip falls back to queue length).
    #[serde(default)]
    same active_playlist_song_count: u32 = 0,
    /// Whether the 10-band graphic EQ is enabled (master bypass).
    #[serde(default)]
    same eq_enabled: bool = false,
    /// Per-band EQ gain values in dB (-12.0 to +12.0). Indexed by band.
    #[serde(default = "default_eq_gains")]
    same eq_gains: [f32; EQ_BAND_COUNT] = default_eq_gains(),
    /// User-created custom EQ presets.
    #[serde(default)]
    same custom_eq_presets: Vec<crate::audio::eq::CustomEqPreset> = Vec::new(),
    /// Which equalizer layout plays: the ten sliders (`graphic`) or the band
    /// list (`parametric`). Both keep their values while the other plays.
    #[serde(default)]
    same eq_mode: EqMode = EqMode::Graphic,
    /// The Parametric layout's band list, at most `EQ_MAX_BANDS` bands.
    #[serde(default)]
    same eq_bands: Vec<EqBand> = Vec::new(),
    /// Saved, named Parametric band lists (the Parametric view's profile
    /// picker), each held to the band limits like `eq_bands`.
    #[serde(default)]
    same eq_profiles: Vec<crate::audio::eq::EqProfile> = Vec::new(),
    /// How config.toml is written (full / sparse-with-comments / sparse-clean).
    /// Legacy bool records load via the compat shim (`true` → On, `false` → Off).
    #[serde( default, deserialize_with = "deserialize_verbose_config_with_bool_compat" )]
    same verbose_config: VerboseConfig = VerboseConfig::default(),
    /// Library page size controls how many items are fetched at once.
    #[serde(default)]
    same library_page_size: LibraryPageSize = LibraryPageSize::default(),
    /// Artwork resolution for the large panel (Default / High / Ultra / Original)
    #[serde(default)]
    same artwork_resolution: ArtworkResolution = ArtworkResolution::default(),
    /// Which cover a song shows: its album's, or the art in its own file.
    #[serde(default)]
    same track_artwork: TrackArtwork = TrackArtwork::default(),
    /// Whether the Artists view shows only album artists
    #[serde(default = "default_true")]
    same show_album_artists_only: bool = default_true(),
    /// Whether the Artists view lists similar artists from ListenBrainz under
    /// the centred artist's biography (default: on). The lookup sends the
    /// artist's MusicBrainz id to listenbrainz.org; off, nothing is sent and
    /// no list shows.
    #[serde(default = "default_true")]
    same similar_artists_online: bool = default_true(),
    /// Whether the similar-artists list also asks Deezer, blended with
    /// ListenBrainz's (default: on). The lookup sends the artist's name to
    /// api.deezer.com; off, nothing is sent there.
    #[serde(default = "default_true")]
    same similar_artists_deezer: bool = default_true(),
    /// Whether an expanded artist's albums are sorted under release-type
    /// section headers (default: on). Off, they are one list, newest first.
    #[serde(default = "default_true")]
    same group_artist_albums: bool = default_true(),
    /// Whether to suppress the toast notification shown when Navidrome
    /// emits a library-refresh event (default: true = toasts suppressed).
    #[serde(default)]
    same suppress_library_refresh_toasts: bool = true,
    /// Per-view column-visibility toggles — flattened so every
    /// `<view>_show_<col>` key stays a TOP-LEVEL key on the persisted JSON
    /// wire (pinned by `persisted_column_keys_stay_flat_on_the_json_wire`).
    /// Missing keys fill from `ViewColumns::default()`; a new install starts
    /// with `ViewColumns::shipped()`.
    #[serde(flatten)]
    same view_columns: ViewColumns = ViewColumns::shipped(),
    /// Whether the metadata text overlay is rendered on the large artwork in Albums view.
    #[serde(default = "default_true")]
    same albums_artwork_overlay: bool = true,
    /// Whether the metadata text overlay is rendered on the large artwork in Artists view.
    #[serde(default = "default_true")]
    same artists_artwork_overlay: bool = true,
    /// Whether the metadata text overlay is rendered on the large artwork in Songs view.
    #[serde(default = "default_true")]
    same songs_artwork_overlay: bool = true,
    /// Whether the metadata text overlay is rendered on the large artwork in Playlists view.
    #[serde(default = "default_true")]
    same playlists_artwork_overlay: bool = true,
    /// Display mode for the large artwork column (auto / always-native / always-stretched / never).
    #[serde(default)]
    same artwork_column_mode: ArtworkColumnMode = ArtworkColumnMode::default(),
    /// Fit mode used when `artwork_column_mode == AlwaysStretched`.
    #[serde(default)]
    same artwork_column_stretch_fit: ArtworkStretchFit = ArtworkStretchFit::default(),
    /// Cover picture or black backdrop on the now-playing panels.
    #[serde(default)]
    same artwork_cover: ArtworkCover = ArtworkCover::default(),
    /// How a pane layout's Cover and Now Playing panes size the cover.
    #[serde(default)]
    same cover_pane_fit: CoverPaneFit = CoverPaneFit::default(),
    /// How Theater Mode sizes the cover (Native / Crop to Fill / Stretch).
    #[serde(default)]
    same theater_cover_fit: CoverPaneFit = CoverPaneFit::default(),
    /// Where Theater Mode puts a song's lyrics (beside the cover / over it).
    #[serde(default)]
    same theater_lyrics: TheaterLyrics = TheaterLyrics::default(),
    /// Whether a cover at Native Shape (a cover pane, Theater Mode) has its
    /// outer edges stretched across the backdrop beside it (default: true).
    #[serde(default = "default_true")]
    same cover_extend_edges: bool = true,
    /// How Theater Mode shows the player bar (auto-hide / always / never).
    #[serde(default)]
    same theater_controls: TheaterControls = TheaterControls::default(),
    /// Entering Theater Mode also makes the window fullscreen (default: off).
    #[serde(default)]
    same theater_window_fullscreen: bool = false,
    /// Artwork column width as a fraction of window width (0.05..=0.80).
    /// Only consulted in always modes.
    #[serde(default = "default_artwork_column_width_pct")]
    same artwork_column_width_pct: f32 = default_artwork_column_width_pct(),
    /// Auto-mode max artwork size as a fraction of the window's short axis
    /// (0.30..=0.70). Default 0.40. The Auto resolver uses this for both the
    /// horizontal candidate and the portrait-fallback vertical candidate.
    #[serde(default = "default_artwork_auto_max_pct")]
    same artwork_auto_max_pct: f32 = default_artwork_auto_max_pct(),
    /// Always-Vertical artwork height as a fraction of window height
    /// (0.10..=0.80). Default 0.40. Consulted by the AlwaysVerticalNative /
    /// AlwaysVerticalStretched resolver branches.
    #[serde(default = "default_artwork_vertical_height_pct")]
    same artwork_vertical_height_pct: f32 = default_artwork_vertical_height_pct(),
    /// Interface Scale: the factor the whole window is drawn at, like a
    /// browser's zoom (`UI_SCALE_MIN`..=`UI_SCALE_MAX`, default 1.0). The
    /// derived `LivePlayerSettings::default()` leaves it 0.0, so readers go
    /// through `settle_ui_scale`.
    #[serde(default = "default_ui_scale")]
    same ui_scale: f32 = default_ui_scale(),
    /// Whether to register a system tray (StatusNotifierItem) icon.
    /// Requires the compositor to host an SNI tray (e.g. waybar with the
    /// `tray` module on Hyprland; AppIndicator extension on GNOME).
    #[serde(default)]
    same show_tray_icon: bool = false,
    /// When true and `show_tray_icon` is on, pressing the window's close button
    /// hides the window into the tray instead of quitting the app.
    #[serde(default)]
    same close_to_tray: bool = false,
    /// Whether the rate-this-track desktop notification is enabled (default false).
    #[serde(default)]
    same rating_reminder_enabled: bool = false,
    /// Whether a desktop notification fires when a rating changes via a hotkey
    /// or the `nokkvi rate` IPC verb (default false).
    #[serde(default)]
    same rating_change_notification_enabled: bool = false,
    /// Whether a desktop notification fires when a track is loved/unloved via
    /// the love hotkey or the `nokkvi love` IPC verb (default false).
    #[serde(default)]
    same love_change_notification_enabled: bool = false,
    /// When the rating reminder fires (default: on scrobble).
    #[serde(default)]
    same rating_reminder_trigger: RatingReminderTrigger = RatingReminderTrigger::default(),
    /// Percent of track played that fires the reminder in percentage mode
    /// (default 75; `RATING_REMINDER_PERCENT_MIN`..=`_MAX`).
    #[serde(default = "default_rating_reminder_percent")]
    same rating_reminder_percent: u32 = default_rating_reminder_percent(),
    /// Whether nokkvi shows what plays as a Discord Rich Presence (default off).
    #[serde(default)]
    same discord_presence: bool = false,
    /// Discord application id override for Rich Presence (default: empty =
    /// nokkvi's own application, `discord_rpc::NOKKVI_APP_ID`).
    #[serde(default)]
    same discord_app_id: String = String::new(),
    /// When a song change shows a desktop notification (default off).
    #[serde(default)]
    same song_change_notification: SongChangeNotification = SongChangeNotification::default(),
    /// Visualizer behavior config — sourced from the in-memory
    /// `SettingsManager.visualizer` field (config.toml `[visualizer]`-only;
    /// NEVER redb). `PersistedPlayerSettings` deliberately has no twin field.
    live_only visualizer: crate::types::visualizer_config::VisualizerConfig,
}
impl LivePlayerSettings {
    /// [`PersistedPlayerSettings::player_style`], of the settings the app holds.
    pub fn player_style(&self) -> PlayerStyle {
        PlayerStyle::stored(self.player_bar_card, self.player_bar_style)
    }

    /// Keep a pick of `style`. Card leaves the bar's own key alone, so going
    /// back is going back to the bar that was there; a bar writes both.
    pub fn pick_player_style(&mut self, style: PlayerStyle) {
        self.set_player_keys(style.keys(self.player_bar_style));
    }

    /// The two stored keys of the Player Style.
    pub const fn player_keys(&self) -> PlayerKeys {
        (self.player_bar_card, self.player_bar_style)
    }

    pub fn set_player_keys(&mut self, keys: PlayerKeys) {
        (self.player_bar_card, self.player_bar_style) = keys;
    }
}

impl PersistedPlayerSettings {
    /// Carry a config from before the mini player became the player bar's
    /// own style: `track_info_display = "mini_player"` reads as the Mini
    /// Player style with no strip. Runs on every load (the saved state and
    /// config.toml alike, and after the strip's setter), so the read-only
    /// `TrackInfoDisplay::MiniPlayer` never reaches the app.
    pub fn settle_player_bar_style(&mut self) {
        if self.track_info_display == TrackInfoDisplay::MiniPlayer {
            self.track_info_display = TrackInfoDisplay::Off;
            self.player_bar_style = PlayerBarStyle::MiniPlayer;
        }
    }

    /// The Player Style the user picked: what the player is wherever no pane
    /// of the layout holds it.
    pub fn player_style(&self) -> PlayerStyle {
        PlayerStyle::stored(self.player_bar_card, self.player_bar_style)
    }

    /// Clamp every bounded numeric knob into the range its setter enforces.
    ///
    /// Runs after config.toml is applied (startup and hot-reload), because a
    /// hand-edited value never passes through a setter. Same pattern as
    /// `VisualizerConfig::validate`: NaN snaps to the low bound. The bounds are
    /// the shared constants the setters and sliders also use.
    pub fn validate(&mut self) {
        self.settle_player_bar_style();

        use crate::{
            types::player_settings::{
                ARTWORK_AUTO_MAX_PCT_MAX, ARTWORK_AUTO_MAX_PCT_MIN, ARTWORK_COLUMN_WIDTH_PCT_MAX,
                ARTWORK_COLUMN_WIDTH_PCT_MIN, ARTWORK_VERTICAL_HEIGHT_PCT_MAX,
                ARTWORK_VERTICAL_HEIGHT_PCT_MIN, AUTOHIDE_TOOLBAR_HEIGHT_MAX,
                AUTOHIDE_TOOLBAR_HEIGHT_MIN, CROSSFADE_DURATION_MAX_SECS,
                CROSSFADE_DURATION_MIN_SECS, CROSSFADE_MIN_TRACK_MAX_SECS,
                CROSSFADE_MIN_TRACK_MIN_SECS, CROSSFADE_OFFSET_MAX_SECS, CROSSFADE_OFFSET_MIN_SECS,
                FADE_SKIP_SECS_MAX, FADE_SKIP_SECS_MIN, LYRICS_TEXT_SIZE_MAX, LYRICS_TEXT_SIZE_MIN,
                RATING_REMINDER_PERCENT_MAX, RATING_REMINDER_PERCENT_MIN, REPLAY_GAIN_DB_MAX,
                REPLAY_GAIN_DB_MIN, SCROBBLE_THRESHOLD_MAX, SCROBBLE_THRESHOLD_MIN,
                SEEK_STEP_MAX_SECS, SEEK_STEP_MIN_SECS, SFX_VOLUME_MAX, SFX_VOLUME_MIN,
                TRANSPORT_FADE_MS_MAX, TRANSPORT_FADE_MS_MIN,
            },
            utils::clamp::{finite_clamp32, finite_clamp64},
        };

        self.sfx_volume = finite_clamp64(self.sfx_volume, SFX_VOLUME_MIN, SFX_VOLUME_MAX);
        self.scrobble_threshold = finite_clamp64(
            self.scrobble_threshold,
            SCROBBLE_THRESHOLD_MIN,
            SCROBBLE_THRESHOLD_MAX,
        );
        self.radio_scrobble_threshold_secs = self
            .radio_scrobble_threshold_secs
            .clamp(RADIO_SCROBBLE_THRESHOLD_MIN, RADIO_SCROBBLE_THRESHOLD_MAX);
        self.rating_reminder_percent = self
            .rating_reminder_percent
            .clamp(RATING_REMINDER_PERCENT_MIN, RATING_REMINDER_PERCENT_MAX);

        self.seek_step_secs = self
            .seek_step_secs
            .clamp(SEEK_STEP_MIN_SECS, SEEK_STEP_MAX_SECS);
        self.crossfade_duration_secs = self
            .crossfade_duration_secs
            .clamp(CROSSFADE_DURATION_MIN_SECS, CROSSFADE_DURATION_MAX_SECS);
        self.crossfade_min_track_secs = self
            .crossfade_min_track_secs
            .clamp(CROSSFADE_MIN_TRACK_MIN_SECS, CROSSFADE_MIN_TRACK_MAX_SECS);
        self.crossfade_offset_secs = self
            .crossfade_offset_secs
            .clamp(CROSSFADE_OFFSET_MIN_SECS, CROSSFADE_OFFSET_MAX_SECS);
        self.fade_pause_ms = self
            .fade_pause_ms
            .clamp(TRANSPORT_FADE_MS_MIN, TRANSPORT_FADE_MS_MAX);
        self.fade_stop_ms = self
            .fade_stop_ms
            .clamp(TRANSPORT_FADE_MS_MIN, TRANSPORT_FADE_MS_MAX);
        self.fade_skip_secs = self
            .fade_skip_secs
            .clamp(FADE_SKIP_SECS_MIN, FADE_SKIP_SECS_MAX);
        self.replay_gain_preamp_db = finite_clamp32(
            self.replay_gain_preamp_db,
            REPLAY_GAIN_DB_MIN,
            REPLAY_GAIN_DB_MAX,
        );
        self.replay_gain_fallback_db = finite_clamp32(
            self.replay_gain_fallback_db,
            REPLAY_GAIN_DB_MIN,
            REPLAY_GAIN_DB_MAX,
        );
        self.lyrics_text_size = finite_clamp32(
            self.lyrics_text_size,
            LYRICS_TEXT_SIZE_MIN,
            LYRICS_TEXT_SIZE_MAX,
        );

        self.autohide_toolbar_height = self
            .autohide_toolbar_height
            .clamp(AUTOHIDE_TOOLBAR_HEIGHT_MIN, AUTOHIDE_TOOLBAR_HEIGHT_MAX);
        self.artwork_column_width_pct = finite_clamp32(
            self.artwork_column_width_pct,
            ARTWORK_COLUMN_WIDTH_PCT_MIN,
            ARTWORK_COLUMN_WIDTH_PCT_MAX,
        );
        self.artwork_auto_max_pct = finite_clamp32(
            self.artwork_auto_max_pct,
            ARTWORK_AUTO_MAX_PCT_MIN,
            ARTWORK_AUTO_MAX_PCT_MAX,
        );
        self.artwork_vertical_height_pct = finite_clamp32(
            self.artwork_vertical_height_pct,
            ARTWORK_VERTICAL_HEIGHT_PCT_MIN,
            ARTWORK_VERTICAL_HEIGHT_PCT_MAX,
        );
        self.ui_scale = crate::types::player_settings::settle_ui_scale(self.ui_scale);

        for gain in &mut self.eq_gains {
            *gain = crate::audio::eq::clamp_gain(*gain);
        }
        crate::audio::eq::clamp_bands(&mut self.eq_bands);
        for profile in &mut self.eq_profiles {
            crate::audio::eq::clamp_bands(&mut profile.bands);
        }
        // `stream_max_bitrate` needs nothing here: a hand-written number
        // snaps to a listed rate as it deserializes (`StreamMaxBitrate::at_most`).
    }
}

fn default_lyrics_text_size() -> f32 {
    crate::types::player_settings::LYRICS_TEXT_SIZE_DEFAULT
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

fn default_eq_gains() -> [f32; EQ_BAND_COUNT] {
    [0.0; EQ_BAND_COUNT]
}

fn default_mini_player_seekbar_style() -> SeekbarStyle {
    SeekbarStyle::MINI_PLAYER_DEFAULT
}
fn default_volume() -> f64 {
    1.0
}
fn default_sfx_volume() -> f64 {
    0.68
}
fn default_sound_effects_enabled() -> bool {
    false
}
fn default_scrobbling_enabled() -> bool {
    true
}
fn default_scrobble_threshold() -> f64 {
    0.50
}
fn default_radio_scrobble_threshold_secs() -> u32 {
    60
}
/// Bounds for the radio listen threshold (seconds). Shared by the setter clamp,
/// the load-time `PersistedPlayerSettings::validate`, and the slider's
/// declared `min`/`max` in the playback settings table.
pub(crate) const RADIO_SCROBBLE_THRESHOLD_MIN: u32 = 20;
pub(crate) const RADIO_SCROBBLE_THRESHOLD_MAX: u32 = 240;
fn default_radio_now_playing_enabled() -> bool {
    true
}
fn default_keep_listening_time() -> bool {
    true
}
fn default_start_view() -> String {
    "Harbour".to_string()
}
fn default_stable_viewport() -> bool {
    true
}
fn default_auto_follow_playing() -> bool {
    true
}
fn default_opacity_gradient() -> bool {
    false
}
fn default_seek_step_secs() -> u32 {
    crate::types::player_settings::SEEK_STEP_DEFAULT_SECS
}
fn default_crossfade_duration_secs() -> u32 {
    7
}
fn default_crossfade_min_track_secs() -> u32 {
    crate::types::player_settings::CROSSFADE_MIN_TRACK_DEFAULT_SECS
}
fn default_transport_fade_ms() -> u32 {
    crate::types::player_settings::TRANSPORT_FADE_MS_DEFAULT
}
fn default_fade_skip_secs() -> u32 {
    crate::types::player_settings::FADE_SKIP_SECS_DEFAULT
}
fn default_autohide_toolbar_height() -> u32 {
    4
}
fn default_true() -> bool {
    true
}
fn default_rating_reminder_percent() -> u32 {
    75
}

/// View sort preferences for all views
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ViewPreferences {
    #[serde(default = "default_albums_prefs")]
    pub albums: SortPreferences,
    #[serde(default = "default_artists_prefs")]
    pub artists: SortPreferences,
    #[serde(default = "default_songs_prefs")]
    pub songs: SortPreferences,
    #[serde(default = "default_genres_prefs")]
    pub genres: SortPreferences,
    #[serde(default = "default_playlists_prefs")]
    pub playlists: SortPreferences,
    #[serde(default = "default_queue_prefs")]
    pub queue: QueueSortPreferences,
}

fn default_albums_prefs() -> SortPreferences {
    SortPreferences::new(SortMode::RecentlyAdded, false)
}

fn default_artists_prefs() -> SortPreferences {
    SortPreferences::new(SortMode::Name, true)
}

fn default_songs_prefs() -> SortPreferences {
    SortPreferences::new(SortMode::RecentlyAdded, false)
}

fn default_genres_prefs() -> SortPreferences {
    SortPreferences::new(SortMode::Name, true)
}

fn default_playlists_prefs() -> SortPreferences {
    SortPreferences::new(SortMode::UpdatedAt, false)
}

fn default_queue_prefs() -> QueueSortPreferences {
    QueueSortPreferences::new(QueueSortMode::Album, true)
}

impl Default for ViewPreferences {
    fn default() -> Self {
        Self {
            albums: default_albums_prefs(),
            artists: default_artists_prefs(),
            songs: default_songs_prefs(),
            genres: default_genres_prefs(),
            playlists: default_playlists_prefs(),
            queue: default_queue_prefs(),
        }
    }
}

/// Combined user settings (player + view preferences + hotkeys)
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct UserSettings {
    #[serde(default)]
    pub player: PersistedPlayerSettings,
    #[serde(default)]
    pub views: ViewPreferences,
    #[serde(default)]
    pub hotkeys: HotkeyConfig,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strip_merged_mode_missing_field_defaults_to_serde_false() {
        // Pre-feature redb rows have no `strip_merged_mode` key, so serde fills
        // it via the field-level `#[serde(default)]` — which resolves to
        // `bool::default()` (false), not the struct-level Default (true).
        // This pin keeps the serde-vs-struct distinction explicit for future
        // changes to the shipped default.
        let json = r#"{}"#;
        let parsed: PersistedPlayerSettings = serde_json::from_str(json).expect("deserialize");
        assert!(!parsed.strip_merged_mode);
    }

    #[test]
    fn replay_gain_prevent_clipping_defaults_to_true_for_missing_field() {
        let json = r#"{}"#;
        let parsed: PersistedPlayerSettings = serde_json::from_str(json).expect("deserialize");
        assert!(parsed.replay_gain_prevent_clipping);
    }

    /// True for the 67 per-view column-visibility keys (`<view>_show_<col>`).
    /// `queue_show_default_playlist` (the header chip) is NOT a column; the
    /// `strip_show_*` / `mini_player_show_*` / `*_artwork_overlay` toggles
    /// don't carry a view prefix and never match.
    fn is_view_column_key(key: &str) -> bool {
        const VIEW_PREFIXES: [&str; 9] = [
            "history_show_",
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
    /// TOP-LEVEL `<view>_show_<col>` key on the persisted JSON object —
    /// never nested under a `view_columns` map. Older redb rows store the
    /// flat shape; a nested shape would silently re-default every column on
    /// load. The ViewColumns composition must preserve this via
    /// `#[serde(flatten)]` — this test is intentionally written without any
    /// struct-field access so it survives that refactor byte-for-byte.
    #[test]
    fn persisted_column_keys_stay_flat_on_the_json_wire() {
        let v = serde_json::to_value(PersistedPlayerSettings::default()).expect("serialize");
        let obj = v.as_object().expect("JSON object");

        assert!(
            !obj.contains_key("view_columns"),
            "column toggles must flatten to top-level keys, not nest under view_columns"
        );
        let column_keys: Vec<&str> = obj
            .keys()
            .map(String::as_str)
            .filter(|k| is_view_column_key(k))
            .collect();
        assert_eq!(
            column_keys.len(),
            67,
            "expected the 67 per-view column keys at the top level, got {column_keys:?}"
        );
    }

    /// Wire-format pin (read direction): a flat top-level column key in a
    /// pre-refactor redb row must land on the matching toggle. Asserted via
    /// re-serialization (no struct-field access) so the test survives the
    /// ViewColumns composition unchanged.
    #[test]
    fn persisted_column_keys_deserialize_from_flat_json() {
        // albums_show_stars defaults to false — the flat key must flip it.
        let parsed: PersistedPlayerSettings =
            serde_json::from_str(r#"{"albums_show_stars": true}"#).expect("deserialize");
        let v = serde_json::to_value(parsed).expect("serialize");
        assert_eq!(
            v.get("albums_show_stars"),
            Some(&serde_json::Value::Bool(true)),
            "flat albums_show_stars key must land on the toggle"
        );
    }

    /// Wire-format pin (defaults): the serde fill value for a MISSING column
    /// key is `ViewColumns::default()`, the frozen reading config.toml has for
    /// it too, never what a new install starts with (`ViewColumns::shipped`):
    /// an upgrade would silently flip columns for existing users.
    #[test]
    fn persisted_missing_column_keys_fill_with_what_absence_means() {
        let filled: PersistedPlayerSettings = serde_json::from_str("{}").expect("deserialize");
        let filled = serde_json::to_value(filled).expect("serialize filled");
        let defaults = serde_json::to_value(ViewColumns::default()).expect("serialize defaults");

        let mut checked = 0_usize;
        for (key, default_value) in defaults.as_object().expect("object") {
            if is_view_column_key(key) {
                assert_eq!(
                    filled.get(key),
                    Some(default_value),
                    "serde fill for missing `{key}` diverges from config.toml's"
                );
                checked += 1;
            }
        }
        assert_eq!(checked, 67, "expected to check all 67 column keys");
    }
}
