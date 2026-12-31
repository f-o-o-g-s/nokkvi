#![warn(unreachable_pub)]
#![cfg_attr(
    test,
    allow(
        clippy::unwrap_used,
        clippy::print_stderr,
        reason = "tests unwrap and print freely"
    )
)]
#![cfg_attr(
    test,
    expect(
        clippy::let_underscore_must_use,
        reason = "a test drops a Task it has no question about"
    )
)]
//! Nokkvi
//!
//! A Rust/Iced client for Navidrome music servers.
//!
//! # Module Structure
//!
//! The application is split across multiple files for maintainability:
//! - `main.rs` (this file): Entry point, module declarations, core types
//! - `app_message.rs`: Message enum with all 70+ variants
//! - `update/`: Modular update handlers organized by domain
//! - `app_view.rs`: view() function and rendering helpers
//! - `state.rs`: Consolidated state structs (PlaybackState, ScrobbleState, etc.)

mod app_message;
mod app_view;
mod atomic_u8_enum;
mod config_writer;
mod embedded_svg;
mod hotkeys;
mod layout_view;
mod per_thread;
mod process_liveness;
mod services;
mod state;
#[cfg(test)]
mod test_helpers;
#[cfg(test)]
mod test_session;
mod theme;
mod theme_config;
mod toolbar_view;
mod update;
mod views;
mod visualizer_config;
mod widgets;

// Re-export Message from app_message for use by other modules
use std::time::Duration;

pub use app_message::Message;
#[cfg(target_os = "linux")]
use iced::window::settings::PlatformSpecific;
use iced::{Event, Task, Theme, event, keyboard, time};
use nokkvi_data::{backend::app_service::AppService, types::hotkey_config::HotkeyConfig};
use tracing::debug;

// ============================================================================
// SECTION: Core Enums (KEEP IN main.rs)
// ============================================================================

/// Top-level screen routing
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Screen {
    Login,
    Home,
}

/// Navigation view within Home screen
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum View {
    Albums,
    Queue,
    Songs,
    Artists,
    Genres,
    Playlists,
    Radios,
    History,
    /// What the plays add up to. Always a list, whatever `library_lists` says.
    Stats,
    /// Harbour home / landing view. A start-view-eligible top-level destination
    /// with a place of its own among the navigation's tabs
    /// (`nav_bar::NavFocus::Harbour`) but no `NAV_TABS` entry — so it maps to
    /// `None` in the `View ↔ NavView` conversions. It IS a slot-list view: it
    /// impls `ViewPage` and `view_page(View::Harbour)` returns its page (unlike
    /// Settings, which returns `None`), so the generic slot-list handlers
    /// (navigate / activate / seek) drive it. Rendered by `HarbourPage::view`.
    Harbour,
    Settings,
    /// Playlist editor — a contextual destination with no permanent nav tab
    /// (like `Settings`). Reached only while an edit session is active, via
    /// the contextual "Editing" pill; entering/leaving never disturbs the
    /// live play queue, which keeps its own `Queue` tab.
    PlaylistEditor,
}

impl View {
    /// Every `View` variant, once: [`Self::ordinal`] and the check below the
    /// impl refuse to compile a list that leaves one out or holds one twice.
    pub const ALL: &'static [View] = &[
        View::Albums,
        View::Queue,
        View::Songs,
        View::Artists,
        View::Genres,
        View::Playlists,
        View::Radios,
        View::History,
        View::Stats,
        View::Harbour,
        View::Settings,
        View::PlaylistEditor,
    ];

    /// This view's place in [`Self::ALL`]. Exhaustive, and each arm finds
    /// its view in `ALL` as the code compiles ([`Self::listed_at`]), so a new
    /// variant fails to compile until it has an arm here and a place there.
    pub(crate) const fn ordinal(self) -> usize {
        match self {
            View::Albums => const { Self::listed_at(View::Albums) },
            View::Queue => const { Self::listed_at(View::Queue) },
            View::Songs => const { Self::listed_at(View::Songs) },
            View::Artists => const { Self::listed_at(View::Artists) },
            View::Genres => const { Self::listed_at(View::Genres) },
            View::Playlists => const { Self::listed_at(View::Playlists) },
            View::Radios => const { Self::listed_at(View::Radios) },
            View::History => const { Self::listed_at(View::History) },
            View::Stats => const { Self::listed_at(View::Stats) },
            View::Harbour => const { Self::listed_at(View::Harbour) },
            View::Settings => const { Self::listed_at(View::Settings) },
            View::PlaylistEditor => const { Self::listed_at(View::PlaylistEditor) },
        }
    }

    /// Where `view` first sits in [`Self::ALL`]. Evaluated as the code
    /// compiles (each arm of [`Self::ordinal`]), where a view that sits
    /// nowhere stops the build.
    const fn listed_at(view: View) -> usize {
        let mut place = 0;
        while place < Self::ALL.len() {
            if Self::ALL[place] as usize == view as usize {
                return place;
            }
            place += 1;
        }
        panic!("a View is missing from View::ALL")
    }

    /// The persisted start-view name for this view, or `None` when the view
    /// is not start-view eligible. Exhaustive on purpose — a new view must
    /// decide its eligibility here, and making an existing view eligible is
    /// a product decision (owner sign-off), not a refactor. The user-facing
    /// dropdown options live in the iced-free data crate
    /// (`data/src/services/settings_tables/general.rs`), which cannot
    /// reference `View`; the `view_metadata_tests` drift guard pins the two
    /// lists together.
    pub(crate) const fn start_view_option(self) -> Option<&'static str> {
        match self {
            View::Queue => Some("Queue"),
            View::Albums => Some("Albums"),
            View::Artists => Some("Artists"),
            View::Songs => Some("Songs"),
            View::Genres => Some("Genres"),
            View::Playlists => Some("Playlists"),
            View::History => Some("History"),
            View::Stats => Some("Stats"),
            View::Harbour => Some("Harbour"),
            // None = not start-view eligible: Settings and PlaylistEditor
            // are contextual destinations, and Radios has stayed out of the
            // start-view dropdown since the setting shipped.
            View::Radios | View::Settings | View::PlaylistEditor => None,
        }
    }

    /// Inverse of [`Self::start_view_option`]: resolve a persisted start-view
    /// name to its `View`. `None` for ineligible or unknown names.
    pub(crate) fn from_start_view_name(name: &str) -> Option<View> {
        View::ALL
            .iter()
            .copied()
            .find(|v| v.start_view_option().is_some_and(|n| n == name))
    }
}

// `View::ALL` holds every view once: `View::ordinal` does not compile for a
// view the list leaves out, and this does not for one it holds twice (the
// second copy's place is the first's). Until 2026-12-13 the list was only
// held to a length written here by hand, which a new view left as it was.
const _: () = {
    let mut place = 0;
    while place < View::ALL.len() {
        assert!(
            View::ALL[place].ordinal() == place,
            "View::ALL holds a view twice"
        );
        place += 1;
    }
};

// ============================================================================
// SECTION: Application State (KEEP IN main.rs)
// ============================================================================

/// Root application state container
///
/// This struct holds all global state. Page-specific state lives in the
/// respective page structs (e.g., `AlbumsPage`, `QueuePage`).
pub struct Nokkvi {
    // -------------------------------------------------------------------------
    // Page Components (extracted pages own their internal state)
    // -------------------------------------------------------------------------
    pub login_page: views::LoginPage,
    pub albums_page: views::AlbumsPage,
    pub artists_page: views::ArtistsPage,
    pub genres_page: views::GenresPage,
    pub playlists_page: views::PlaylistsPage,
    pub queue_page: views::QueuePage,
    pub songs_page: views::SongsPage,
    pub radios_page: views::RadiosPage,
    pub history_page: views::HistoryPage,
    pub stats_page: views::StatsPage,
    /// The plays the History view shows.
    pub history: crate::state::HistoryState,
    /// What the plays add up to, for the Stats view.
    pub stats: crate::state::StatsState,
    /// Where Escape leads back to from a view Stats opened.
    pub stats_return: Option<crate::state::StatsReturn>,
    /// Your Year.
    pub recap: crate::state::RecapState,
    /// Love and rating keys pressed in Stats and the History, whose copies are
    /// old.
    pub marks: crate::state::Marks,
    pub settings_page: views::SettingsPage,
    pub similar_page: views::SimilarPage,
    pub harbour_page: views::HarbourPage,

    // -------------------------------------------------------------------------
    // Core Services
    // -------------------------------------------------------------------------
    pub app_service: Option<AppService>,
    pub sfx_engine: nokkvi_data::audio::SfxEngine,
    /// The one open handle on app.redb, from launch (redb locks the file, so
    /// every `AppService` and every saved-account change reuses it). `None`
    /// only when the launch could not open the file, and in tests.
    pub cached_storage: Option<nokkvi_data::services::state_storage::StateStorage>,
    /// The saved accounts and the one in use (`update/accounts.rs`).
    pub accounts: crate::state::AccountsState,
    /// What this launch last told the user config.toml holds that can't be
    /// read, so an account switch doesn't say it again.
    pub told_config_notice: Option<String>,

    // -------------------------------------------------------------------------
    // Screen/Navigation State
    // -------------------------------------------------------------------------
    pub screen: Screen,
    pub current_view: View,
    /// View to restore when closing Settings (captured on Settings open)
    pub pre_settings_view: View,
    /// View to restore when leaving the playlist editor (captured on enter).
    /// Mirrors `pre_settings_view` — the editor is a transient destination, so
    /// save/discard returns the user to wherever they launched the edit from.
    pub editor_return_view: View,

    // -------------------------------------------------------------------------
    // Auto-login flag (credentials stored in LoginPage)
    // -------------------------------------------------------------------------
    pub should_auto_login: bool,
    /// Stored session for JWT-based auto-login.
    pub stored_session: Option<crate::state::StoredSession>,
    /// The authenticated user's Navidrome id, captured at login/resume
    /// success (empty until then, and after logout). The playlist ownership
    /// gate compares this against `PlaylistUIViewData.owner_id` — NEVER
    /// against owner names (Navidrome logins are case-insensitive, so a
    /// "Foogs" login vs a "foogs" owner_name would silently fail).
    pub session_user_id: String,
    /// Smart-playlist rules-editor state that outlives a rules session:
    /// the capability gate, the preview stale-drop counter and the preview
    /// columns.
    pub rules_editor: crate::state::RulesEditorState,

    // -------------------------------------------------------------------------
    // Library Data (consolidated data vectors + counts)
    // -------------------------------------------------------------------------
    pub library: crate::state::LibraryData,

    /// Similar songs state — populated by getSimilarSongs2 / getTopSongs API calls
    pub similar_songs: Option<crate::state::SimilarSongsState>,
    /// Generation counter for stale response rejection
    pub similar_songs_generation: crate::state::StaleDropGen,
    /// The session's generation: bumped by every login, carried forward by
    /// `reset_session_state`. `shell_task` stamps each result with the value
    /// its task was dispatched under (`Message::SessionScoped`), and the root
    /// drops a result from a session that has ended, so a late rejection
    /// cannot log the next session out, and a late reload or toast cannot
    /// act on it.
    pub session_generation: crate::state::StaleDropGen,
    /// The `getArtistInfo2` answers fetched this session (the Artists
    /// view's biography and link), keyed by artist id.
    pub artist_info: crate::state::ArtistInfoState,
    /// The similar artists ListenBrainz and Deezer listed this session for the artists
    /// the Artists view centred, keyed by artist id.
    pub artist_recs: crate::state::ArtistRecsState,
    /// The `getAlbumInfo2` answers fetched this session (the Albums view's
    /// album notes and link), keyed by album id.
    pub album_info: crate::state::AlbumInfoState,

    /// Harbour home view state — discovery shelves + whole-library
    /// search results. Populated on first visit / library-filter change.
    pub harbour: crate::state::HarbourState,

    // -------------------------------------------------------------------------
    // Consolidated State Structs
    // -------------------------------------------------------------------------
    pub active_playback: crate::state::ActivePlayback,
    pub playback: crate::state::PlaybackState,
    /// Synced-lyrics state: resolved document, active-line cursor, store index.
    pub lyrics: crate::state::LyricsState,
    pub scrobble: crate::state::ScrobbleState,
    /// The play heard now, for nokkvi's own play record.
    pub play_recorder: crate::state::PlayRecorder,
    /// One-seek-in-flight arbitration plus the live Seek Step setting.
    /// See [`crate::state::SeekState`] for why every seek producer goes
    /// through it.
    pub seek: crate::state::SeekState,
    /// Timing + dedup state for scrobbling internet radio directly to the
    /// configured service (ListenBrainz). Separate from `scrobble` because radio
    /// has no duration and no song id — see [`crate::state::RadioScrobbleState`].
    pub radio_scrobble: crate::state::RadioScrobbleState,
    pub modes: crate::state::PlaybackModes,
    pub engine: crate::state::EngineState,
    pub artwork: crate::state::ArtworkState,
    pub window: crate::state::WindowState,
    /// Snapshot of the player bar's responsive layout (which modes have folded
    /// into the kebab and whether the transport row has collapsed to 3 buttons).
    /// Recomputed on `WindowResized` with per-mode hysteresis (see
    /// `widgets::player_bar::compute_layout`) so a slow drag near a threshold
    /// doesn't flicker the layout.
    pub player_bar_layout: crate::widgets::player_bar::PlayerBarLayout,
    /// The form the tabs on One Strip's line were last drawn in, kept for its
    /// hysteresis (`Nokkvi::settle_line_form`).
    pub(crate) nav_line_form: crate::widgets::nav_bar::LineForm,
    /// Theater Mode: the now-playing layout toggled by F11 (see
    /// `update/theater.rs`). Transient, never persisted.
    pub theater: crate::state::TheaterState,
    /// Over the Cover: when the player bar lifted over a cover shows (see
    /// `update/bar_over_cover.rs`). Transient, never persisted.
    pub lifted_bar: crate::state::LiftedBarState,
    /// The Now Playing card's keys, held still under the pointer.
    pub card_hold: crate::state::CardHold,
    /// MilkDrop mode: the preset library, the load pipeline and the state
    /// shared with the render side (see `update/milkdrop.rs`).
    pub milkdrop: crate::state::MilkdropState,
    /// The accent that follows the playing cover (see
    /// `update/dynamic_accent.rs`). Transient, never persisted.
    pub dynamic_accent: crate::state::DynamicAccentState,
    /// The Waveform seek bar's envelopes: the one on screen, the one ready
    /// for the next song, the job in flight (see `update/waveform.rs`).
    pub waveform: crate::state::WaveformState,
    /// Autoplay's fill in flight, retry gate and pending resume (see
    /// `state/autoplay.rs`). Transient, never persisted.
    pub autoplay: crate::state::AutoplayState,
    /// The rows the pane layout's Track Info panel lists for the playing
    /// song, and the fetch for them (see `state/track_info.rs`).
    pub(crate) track_info: crate::state::TrackInfoState,
    pub toast: crate::state::ToastState,
    pub text_input_dialog: crate::widgets::text_input_dialog::TextInputDialogState,
    pub info_modal: crate::widgets::info_modal::InfoModalState,
    pub about_modal: crate::widgets::about_modal::AboutModalState,
    pub eq_modal: crate::widgets::eq_modal::EqModalState,
    /// Default-playlist picker overlay state. `Some` = picker is open.
    pub default_playlist_picker:
        Option<crate::widgets::default_playlist_picker::DefaultPlaylistPickerState>,
    /// Similar Artists modal state. `Some` = the modal is open.
    pub similar_artists_modal:
        Option<crate::widgets::similar_artists_modal::SimilarArtistsModalState>,
    /// Trawl mix builder: the modal, the persistent crate and the search
    /// stale-drop generation.
    pub trawl: crate::state::TrawlState,

    /// The single overlay menu currently open, if any. Mutated only by
    /// `Message::SetOpenMenu` so opening a new menu implicitly closes any
    /// previously open one. See `app_message::OpenMenu` for the variants.
    pub open_menu: Option<crate::app_message::OpenMenu>,
    /// A "more" row just opened its own menu in the "more" menu's place: the
    /// close that menu sends next is dropped (`handle_set_open_menu`).
    pub(crate) menu_handed_over: bool,
    /// The view whose "more" button the menu open now was handed over from,
    /// and the button's bounds (`handle_set_open_menu`): it closes when that
    /// button goes (`settle_open_menu`).
    pub(crate) menu_from_more: Option<(View, iced::Rectangle)>,

    // -------------------------------------------------------------------------
    // Misc State
    // -------------------------------------------------------------------------
    /// The queue's current row (index + entry id), mirrored from the engine.
    pub queue_current: crate::state::QueueCurrent,

    // -------------------------------------------------------------------------
    // Playlist Edit Mode (split-view)
    // -------------------------------------------------------------------------
    /// Active playlist editing session, owning its own track buffer decoupled
    /// from the live play queue. `Some(..)` is the "in edit mode" signal.
    pub playlist_editor: Option<crate::state::PlaylistEditorState>,
    /// Identity of the playlist currently loaded in the queue.
    /// Set on PlayPlaylist, cleared on non-playlist play.
    pub active_playlist_info: Option<crate::state::ActivePlaylistContext>,
    /// Frozen first ≤4 distinct album ids backing the queue strip's 2×2 quad
    /// cover. Snapshotted from the queue head when the playlist context is
    /// entered (queue order == playlist track order at that moment) and left
    /// untouched by later queue mutations — consume-mode advances, queue
    /// sorts, and play-next insertions must not morph the "PLAYING FROM"
    /// thumbnail's identity. Cleared with the context; empty = no quad (the
    /// strip falls back to its single cover).
    pub strip_quad_album_ids: Vec<String>,
    pub browsing_panel: Option<views::BrowsingPanel>,
    pub pane_focus: crate::state::PaneFocus,
    /// The window's pane layout (the main view plus the panels pinned around
    /// it) and its editor's state. Mirrors `settings.pane_layout`.
    pub(crate) layout: crate::state::LayoutState,
    /// Cross-pane drag cluster: active drag + press tracking + pending drop
    /// position (per-field docs on `CrossPaneDragUi`).
    pub cross_pane_drag: crate::state::CrossPaneDragUi,

    // -------------------------------------------------------------------------
    // Audio Visualizer
    // -------------------------------------------------------------------------
    pub visualizer: Option<widgets::visualizer::Visualizer>,
    pub visualizer_config: crate::visualizer_config::SharedVisualizerConfig,
    /// Surfing-boat overlay state (lines-mode only). Phase + last sampled
    /// (x_ratio, y_ratio) + cached themed-logo SVG handle. Stepped by
    /// `update::boat::step_boat` on the per-frame `Message::FrameTick`;
    /// visibility derived from
    /// `settings.visualization_mode == Lines && config.lines.boat`.
    pub boat: crate::widgets::boat::BoatState,
    /// The Harbour Trawl panel's longship + procedural sea.
    pub harbour_scene: crate::state::HarbourScene,
    /// When the transport last ran and the user last moved, for the frame
    /// loop's idle gate (`Nokkvi::frames_wanted`).
    pub idle: crate::state::IdleState,

    // -------------------------------------------------------------------------
    // MPRIS D-Bus Integration
    // -------------------------------------------------------------------------
    pub mpris_connection: Option<services::mpris::MprisConnection>,
    /// Last position (µs) pushed to MPRIS — used to detect seek discontinuities
    pub last_mpris_position_us: i64,
    /// The track id, length and CanSeek last published to MPRIS: what an
    /// MPRIS `SetPosition` call is checked against.
    pub(crate) mpris_track: services::mpris::PublishedTrack,
    /// Discord Rich Presence worker, driven from the playback tick.
    pub(crate) discord: crate::state::DiscordState,
    /// The private mode switch: while it is on, nothing about what plays is
    /// reported. In memory only, so every launch starts with it off.
    pub(crate) private_mode: crate::state::PrivateMode,
    /// Handle to push desktop notifications to the notification service.
    /// `None` until the subscription starts.
    pub notification_connection: Option<services::notifications::NotificationConnection>,
    /// What plays, and whether its song change was announced.
    pub(crate) song_notifier: crate::state::SongNotifier,
    /// The last song a rating reminder fired for — the once-per-track latch
    /// that keeps repeat-one loops (which clear the scrobble latch each lap)
    /// from re-reminding the same track.
    pub last_reminded_song_id: Option<String>,

    // -------------------------------------------------------------------------
    // System Tray (StatusNotifierItem)
    // -------------------------------------------------------------------------
    /// Handle to push state into the tray. Set by each `TrayEvent::Connected`
    /// and dropped by `Nokkvi::tell_tray` at the first change after its thread
    /// ended (Show Tray Icon off, or a desktop without a tray). `None` says
    /// nothing about the setting.
    pub tray_connection: Option<services::tray::TrayConnection>,
    /// Whether the window is currently hidden into the tray.
    pub tray_window_hidden: bool,
    /// Id of the open main window, adopted from each `WindowOpened`. `None`
    /// while it is closed to the tray and in the boot gap before the first
    /// `WindowOpened`; `show_window` checks it before opening a window.
    pub main_window_id: Option<iced::window::Id>,

    // -------------------------------------------------------------------------
    // Hotkey Configuration (loaded from redb, used by subscription)
    // -------------------------------------------------------------------------
    pub hotkey_config: HotkeyConfig,

    // -------------------------------------------------------------------------
    // Persisted player settings (mirrors LivePlayerSettings 1:1 — see
    // data/src/types/player_settings/mod.rs). Loaded from redb on login via
    // `PlayerSettingsLoaded`. Adding a new persisted setting is a one-side
    // edit in `LivePlayerSettings`; this substruct picks it up automatically.
    // -------------------------------------------------------------------------
    pub settings: nokkvi_data::types::player_settings::LivePlayerSettings,

    // -------------------------------------------------------------------------
    // UI runtime flags (NOT persisted to LivePlayerSettings)
    // -------------------------------------------------------------------------
    /// One-shot flag: has start_view been applied yet?
    pub start_view_applied: bool,
    /// Transient flag: suppress the next auto-center triggered by a track change.
    /// Set when a click-initiated play fires, cleared after consumption.
    pub suppress_next_auto_center: bool,
    /// Count of in-flight mode-toggle commits (random / repeat / consume).
    /// Each optimistic toggle handler bumps this before spawning its async
    /// backend commit; the matching `*Toggled` result handler decrements it.
    /// While it is non-zero, the periodic tick stops clobbering the optimistic
    /// mode flags with a stale backend snapshot (the snapshot may predate the
    /// commit). Mirrors the `suppress_next_auto_center` idiom.
    pub pending_mode_commits: u32,
    /// Adds to a playlist that are running or waiting their turn: one add
    /// per playlist runs at a time, so its duplicate check sees the add
    /// before it (see `PlaylistAppendQueue`).
    pub playlist_appends: crate::state::PlaylistAppendQueue,
    /// Find-and-expand chain cluster: in-flight target + center-only flag +
    /// post-load top pin (per-field docs on `PendingExpandState`).
    pub pending_expand: crate::state::PendingExpandState,
    /// What the paged views' lists wait for from the server.
    pub list_loading: crate::state::ListLoading,
    /// Extracted backend server version (e.g. from Navidrome)
    pub server_version: Option<String>,
    /// What nokkvi's own player row on the server forces on its streams (a
    /// transcoding, a max bit rate), read at login and whenever Settings
    /// opens (`AppService::server_player_override`); shown read-only under
    /// Streaming Quality. `None` when it forces nothing or the read failed.
    pub server_player_override: Option<nokkvi_data::types::player_override::PlayerOverride>,
    /// OpenSubsonic extension names advertised by the connected server
    /// (`getOpenSubsonicExtensions`, fetched at login/resume). `None` until
    /// the probe lands — extension-gated features fail safe (hidden).
    pub open_subsonic_extensions: Option<std::collections::HashSet<String>>,

    // -------------------------------------------------------------------------
    // Roulette (slot-machine random pick across slot-list views)
    // -------------------------------------------------------------------------
    /// In-progress roulette spin, if any. Drives the dedicated tick
    /// subscription in `subscription()`.
    pub roulette: Option<crate::state::RouletteState>,
    /// The nav item the keyboard highlights (Focus Navigation, a TV remote's
    /// Menu). While set, the arrows walk the nav bar instead of the list.
    pub(crate) nav_focus: Option<crate::widgets::nav_bar::NavFocus>,
    /// The key press now held down touched the tab highlight (it was up, or
    /// the press raised it), so its repeats are dropped.
    pub(crate) nav_press_held: bool,
    /// The Escape whose key event comes next dropped a dragged nav tab back
    /// (`take_tab_drag_escape`).
    pub(crate) tab_drag_took_escape: bool,
}

// ============================================================================
// SECTION: Default Implementation (KEEP IN main.rs)
// ============================================================================

impl Default for Nokkvi {
    fn default() -> Self {
        // Load server_url + username from config.toml
        let config = nokkvi_data::credentials::load_credentials();

        // Open app.redb once and read what the launch needs from it: the
        // saved accounts, and the session to resume (JWT + subsonic
        // credential). A session resumes only as the server and user it
        // belongs to: a config.toml edited to name another one gets that
        // account's own saved session, or the login screen, so a session's
        // tokens never go anywhere else (`accounts::startup`).
        let storage = match nokkvi_data::credentials::open_session_storage() {
            Ok(storage) => Some(storage),
            Err(e) => {
                tracing::warn!("Could not open app.redb at launch: {e:#}");
                None
            }
        };
        Self::launched(config, storage)
    }
}

impl Nokkvi {
    /// The app as a launch builds it, from config.toml's server and user and
    /// the opened app.redb. Apart from [`Self::default`] so a test can launch
    /// from a database of its own.
    fn launched(
        config: Option<(String, String)>,
        storage: Option<nokkvi_data::services::state_storage::StateStorage>,
    ) -> Self {
        let startup = storage
            .as_ref()
            .map(|storage| nokkvi_data::accounts::startup(storage, config.as_ref()))
            .unwrap_or_default();
        let resume_as = startup
            .resume
            .as_ref()
            .map(|(owner, _)| (owner.server_url.clone(), owner.username.clone()));
        if resume_as.is_none() && config.is_some() {
            tracing::info!(
                target: "nokkvi::auth",
                "No saved session to resume for the account config.toml names"
            );
        }
        let stored_session = startup
            .resume
            .map(|(owner, session)| crate::state::StoredSession {
                server_url: owner.server_url,
                username: owner.username,
                jwt_token: session.jwt_token,
                subsonic_credential: session.subsonic_credential,
            });
        let mut accounts = crate::state::AccountsState {
            list: startup.accounts,
            ..Default::default()
        };
        accounts.refresh_clock();
        // The handle stays open for the whole run: redb locks the file, so
        // every `AppService` and every account change reuses this one
        // (`cached_storage`). A test build drops it instead: its tests share
        // one database path, and whichever test opened it first would hold
        // it against all the others.
        let cached_storage = if cfg!(test) { None } else { storage };
        let should_auto_login = stored_session.is_some();

        debug!(
            " Auto-login (session resume) enabled: {}",
            should_auto_login
        );

        // Create login page with pre-filled server_url and username (no
        // password): config.toml's, else the stored session's, else the default.
        let (server_url, username) = config
            .or(resume_as)
            .unwrap_or_else(|| ("http://localhost:4533".to_string(), String::new()));
        let login_page = views::LoginPage::with_credentials(server_url, username, String::new());

        Self {
            login_page,
            albums_page: views::AlbumsPage::new(),
            artists_page: views::ArtistsPage::new(),
            genres_page: views::GenresPage::new(),
            playlists_page: views::PlaylistsPage::new(),
            queue_page: views::QueuePage::new(),
            songs_page: views::SongsPage::new(),
            radios_page: views::RadiosPage::new(),
            history_page: views::HistoryPage::new(),
            stats_page: views::StatsPage::default(),
            history: crate::state::HistoryState::default(),
            stats: crate::state::StatsState::default(),
            stats_return: None,
            marks: crate::state::Marks::default(),
            recap: crate::state::RecapState::default(),
            settings_page: views::SettingsPage::new(),
            similar_page: views::SimilarPage::new(),
            harbour_page: views::HarbourPage::new(),
            app_service: None,
            cached_storage,
            accounts,
            told_config_notice: None,
            sfx_engine: nokkvi_data::audio::SfxEngine::default(),
            screen: Screen::Login,
            current_view: View::Queue,
            pre_settings_view: View::Queue,
            editor_return_view: View::Queue,
            should_auto_login,
            stored_session,
            session_user_id: String::new(),
            rules_editor: crate::state::RulesEditorState::default(),
            library: crate::state::LibraryData::default(),
            similar_songs: None,
            similar_songs_generation: crate::state::StaleDropGen::default(),
            session_generation: crate::state::StaleDropGen::default(),
            artist_info: crate::state::ArtistInfoState::default(),
            artist_recs: crate::state::ArtistRecsState::default(),
            album_info: crate::state::AlbumInfoState::default(),
            harbour: crate::state::HarbourState::default(),
            // What a fresh install has, until PlayerSettingsLoaded replaces it
            // wholesale (`LivePlayerSettings` derives an all-zero `Default`,
            // which nothing should run on). The Interface Scale is config.toml's,
            // read before the window opens.
            settings: nokkvi_data::types::player_settings::LivePlayerSettings {
                ui_scale: crate::update::startup_ui_scale(),
                ..nokkvi_data::services::settings_tables::shipped_live_settings()
            },
            // UI runtime flags (not persisted)
            start_view_applied: false,
            suppress_next_auto_center: false,
            pending_mode_commits: 0,
            playlist_appends: crate::state::PlaylistAppendQueue::default(),
            pending_expand: crate::state::PendingExpandState::default(),
            list_loading: crate::state::ListLoading::default(),
            server_version: None,
            server_player_override: None,
            open_subsonic_extensions: None,
            // Consolidated state structs with defaults
            active_playback: crate::state::ActivePlayback::default(),
            playback: crate::state::PlaybackState::default(),
            lyrics: crate::state::LyricsState::default(),
            scrobble: crate::state::ScrobbleState::default(),
            play_recorder: crate::state::PlayRecorder::default(),
            seek: crate::state::SeekState::default(),
            radio_scrobble: crate::state::RadioScrobbleState::default(),
            modes: crate::state::PlaybackModes::default(),
            engine: crate::state::EngineState::default(),
            artwork: crate::state::ArtworkState::default(),
            window: crate::state::WindowState::default(),
            player_bar_layout: crate::widgets::player_bar::PlayerBarLayout::default(),
            nav_line_form: crate::widgets::nav_bar::LineForm::default(),
            theater: crate::state::TheaterState::default(),
            lifted_bar: crate::state::LiftedBarState::default(),
            card_hold: crate::state::CardHold::default(),
            milkdrop: crate::state::MilkdropState::default(),
            dynamic_accent: crate::state::DynamicAccentState::default(),
            waveform: crate::state::WaveformState::default(),
            autoplay: crate::state::AutoplayState::default(),
            track_info: crate::state::TrackInfoState::default(),
            // Misc state
            queue_current: crate::state::QueueCurrent::default(),
            playlist_editor: None,
            active_playlist_info: None,
            strip_quad_album_ids: Vec::new(),
            browsing_panel: None,
            pane_focus: crate::state::PaneFocus::Queue,
            layout: crate::state::LayoutState::default(),
            cross_pane_drag: crate::state::CrossPaneDragUi::default(),
            visualizer: None,
            visualizer_config: crate::visualizer_config::create_shared_config(),
            boat: crate::widgets::boat::BoatState::default(),
            harbour_scene: crate::state::HarbourScene::default(),
            idle: crate::state::IdleState::default(),
            mpris_connection: None,
            last_mpris_position_us: 0,
            mpris_track: services::mpris::PublishedTrack::default(),
            discord: crate::state::DiscordState::default(),
            private_mode: crate::state::PrivateMode::default(),
            notification_connection: None,
            song_notifier: crate::state::SongNotifier::default(),
            last_reminded_song_id: None,
            tray_connection: None,
            tray_window_hidden: false,
            main_window_id: None,
            hotkey_config: HotkeyConfig::default(),
            toast: crate::state::ToastState::default(),
            text_input_dialog: crate::widgets::text_input_dialog::TextInputDialogState::default(),
            info_modal: crate::widgets::info_modal::InfoModalState::default(),
            about_modal: crate::widgets::about_modal::AboutModalState::default(),
            eq_modal: crate::widgets::eq_modal::EqModalState::default(),
            default_playlist_picker: None,
            similar_artists_modal: None,
            trawl: crate::state::TrawlState::default(),
            open_menu: None,
            menu_handed_over: false,
            menu_from_more: None,
            roulette: None,
            nav_focus: None,
            nav_press_held: false,
            tab_drag_took_escape: false,
        }
    }
}

// ============================================================================
// SECTION: Iced Application Trait Methods (KEEP IN main.rs)
// ============================================================================

impl Nokkvi {
    /// Whether the connected server advertises the OpenSubsonic
    /// `indexBasedQueue` extension (queue push/pull to the server).
    /// `false` until the login-time probe lands — the feature fails safe.
    pub(crate) fn supports_index_based_queue(&self) -> bool {
        self.open_subsonic_extensions
            .as_ref()
            .is_some_and(|s| s.contains("indexBasedQueue"))
    }

    /// `songLyrics` extension (structured lyrics via `getLyricsBySongId`).
    /// `false` until the login-time probe lands — the server lyrics channel
    /// fails safe to skipped; the store + LRCLIB channels are unaffected.
    pub(crate) fn supports_song_lyrics(&self) -> bool {
        self.open_subsonic_extensions
            .as_ref()
            .is_some_and(|s| s.contains("songLyrics"))
    }

    /// `topSongsByArtistId` extension (`getTopSongs` by artist id). `false`
    /// until the login-time probe lands, so Top Songs falls back to asking by
    /// name.
    pub(crate) fn supports_top_songs_by_artist_id(&self) -> bool {
        self.open_subsonic_extensions.as_ref().is_some_and(|s| {
            s.contains(nokkvi_data::services::api::similar::TopSongsArtist::BY_ID_EXTENSION)
        })
    }

    /// Window title — dynamic based on playback state.
    ///
    /// Daemon-mode signature: the `_window` id is unused because nokkvi only
    /// ever has a single main window.
    pub fn title(&self, _window: iced::window::Id) -> String {
        if self.active_playback.is_radio() {
            let status = if self.playback.playing {
                ""
            } else {
                " (Paused)"
            };
            if let Some(station) = self.active_playback.radio_station() {
                format!("{}{} \u{2014} Nokkvi", station.name, status)
            } else {
                format!("{}{} \u{2014} Nokkvi", self.playback.title, status)
            }
        } else if self.playback.has_track() {
            let status = if self.playback.playing {
                ""
            } else {
                " (Paused)"
            };
            if self.playback.artist.is_empty() {
                format!("{}{} \u{2014} Nokkvi", self.playback.title, status)
            } else {
                format!(
                    "{} - {}{} \u{2014} Nokkvi",
                    self.playback.artist, self.playback.title, status
                )
            }
        } else {
            "Nokkvi".to_string()
        }
    }

    /// Application theme — custom Gruvbox palette for default widget styles.
    ///
    /// Daemon-mode signature: `_window` is unused (single window only).
    pub fn theme(&self, _window: iced::window::Id) -> Theme {
        theme::iced_theme()
    }

    /// Global subscriptions: tick timer, keyboard, window events
    pub fn subscription(&self) -> iced::Subscription<Message> {
        // 10 times per second for smooth position updates; slowed while the
        // app idles (`Nokkvi::tick_interval`).
        let tick = time::every(self.tick_interval())
            .map(|_| Message::Playback(app_message::PlaybackMessage::Tick));

        // Audio rendering no longer driven by iced subscription.
        // It runs on a dedicated std::thread with a 5ms timer (see engine.rs).

        // Keyboard events: use event::listen_with (not keyboard::listen) to
        // receive ALL key events regardless of widget capture status.
        // keyboard::listen() filters for Status::Ignored, which means focused
        // text_input widgets silently swallow Escape/Enter before our hotkey
        // system ever sees them.
        //
        // A TV remote's OK and consumer Menu become Enter and Menu here, before
        // any handler reads the key (`hotkeys::remote_key_alias`); its Back
        // becomes Escape at the top of the raw-key handler. A character key is
        // rewritten to the US-QWERTY character bindings are stored in when the
        // active layout can't name it (`hotkeys::layout_independent_key`: a
        // Cyrillic `ы` is the S key), so letter hotkeys work on any layout.
        let keyboard = event::listen_with(|event, status, _window| match event {
            Event::Keyboard(keyboard::Event::KeyPressed {
                key,
                physical_key,
                modifiers,
                repeat,
                text,
                ..
            }) => {
                let key = hotkeys::layout_independent_key(
                    hotkeys::remote_key_alias(key, &physical_key),
                    &physical_key,
                );
                let unnamed = hotkeys::unnamed_key_code(&key, &physical_key);
                let typed = hotkeys::typed_char(text.as_deref());
                Some(Message::RawKeyEvent(
                    key, unnamed, modifiers, status, repeat, typed,
                ))
            }
            Event::Keyboard(keyboard::Event::ModifiersChanged(modifiers)) => {
                Some(Message::ModifiersChanged(modifiers))
            }
            Event::Keyboard(keyboard::Event::KeyReleased { .. }) => Some(Message::KeyReleased),
            _ => None,
        });

        let window_events = event::listen_with(|event, status, _window| match event {
            Event::Window(iced::window::Event::Resized(size)) => {
                Some(Message::WindowResized(size.width, size.height))
            }
            // A window that opens scaled says so only here: `Rescaled` is for a
            // change after that.
            Event::Window(
                iced::window::Event::Opened { scale_factor, .. }
                | iced::window::Event::Rescaled(scale_factor),
            ) => Some(Message::ScaleFactorChanged(scale_factor)),
            // Window focus changes: gate the auto-hide toolbar's transient
            // reveals so a mid-reveal toolbar can't strand expanded behind
            // another app's window (its `on_exit` can't fire on an unfocused
            // Wayland surface).
            Event::Window(iced::window::Event::Unfocused) => Some(Message::WindowUnfocused),
            Event::Window(iced::window::Event::Focused) => Some(Message::WindowFocused),
            // The lifted player bar's pointer test reads the cursor stream
            // below; this says the pointer is gone from the window.
            Event::Mouse(iced::mouse::Event::CursorLeft) => Some(Message::CursorLeftWindow),
            // Cross-pane drag mouse tracking (handlers no-op when panel is closed).
            // CursorMoved: skip when a widget (e.g. scrollbar) captured the event —
            // prevents scrollbar drags from exceeding the 5px threshold and
            // activating the cross-pane drag state machine.
            // ButtonPressed/Released: always emit — Iced buttons also capture these,
            // so filtering them would break cross-pane drag initiation.
            Event::Mouse(iced::mouse::Event::CursorMoved { position })
                if status != iced::event::Status::Captured =>
            {
                Some(Message::CrossPaneDrag(
                    app_message::CrossPaneDragMessage::Moved(position),
                ))
            }
            // The moves a widget captured (a slider or a seek handle
            // dragging) go only to the lifted player bar, which tests the
            // hover where the drag ended at its release. Sent from this
            // listener so they arrive in order with that release.
            Event::Mouse(iced::mouse::Event::CursorMoved { position }) => {
                Some(Message::CursorMovedCaptured(position))
            }
            Event::Mouse(iced::mouse::Event::ButtonPressed(iced::mouse::Button::Left)) => Some(
                Message::CrossPaneDrag(app_message::CrossPaneDragMessage::Pressed),
            ),
            Event::Mouse(iced::mouse::Event::ButtonReleased(iced::mouse::Button::Left)) => Some(
                Message::CrossPaneDrag(app_message::CrossPaneDragMessage::Released),
            ),
            _ => None,
        });

        // Forward events to login page for tab navigation when on Login screen
        let login_events = if self.screen == Screen::Login {
            event::listen().map(|e| Message::Login(views::LoginMessage::Event(e)))
        } else {
            iced::Subscription::none()
        };

        // Theater Mode activity: any mouse move, wheel or press (captured or
        // not; a slider drag is activity too) keeps the transient bar and the
        // cursor on screen. Present only while theater is active.
        let theater_events = if self.theater.active {
            event::listen_with(|event, _status, _window| match event {
                Event::Mouse(
                    iced::mouse::Event::CursorMoved { .. } | iced::mouse::Event::ButtonPressed(_),
                ) => Some(Message::Theater(app_message::TheaterMessage::Activity)),
                Event::Mouse(iced::mouse::Event::WheelScrolled { .. }) => {
                    Some(Message::Theater(app_message::TheaterMessage::Wheel))
                }
                _ => None,
            })
        } else {
            iced::Subscription::none()
        };

        // Ambient input: while an idle-gated animation could hold still, any
        // mouse move, wheel, press or key stamps the user as present
        // (`Nokkvi::ambient_input_wanted`). Off while the last input is
        // fresh, so moving the mouse over a running scene raises no message.
        let ambient_input = if self.ambient_input_wanted() {
            event::listen_with(|event, _status, _window| match event {
                Event::Mouse(
                    iced::mouse::Event::CursorMoved { .. }
                    | iced::mouse::Event::WheelScrolled { .. }
                    | iced::mouse::Event::ButtonPressed(_),
                )
                | Event::Keyboard(keyboard::Event::KeyPressed { .. }) => {
                    Some(Message::UserActivity)
                }
                _ => None,
            })
        } else {
            iced::Subscription::none()
        };

        // MPRIS D-Bus server for Linux desktop integration
        #[cfg(target_os = "linux")]
        let mpris = iced::Subscription::run(services::mpris::run).map(Message::Mpris);
        #[cfg(not(target_os = "linux"))]
        let mpris = iced::Subscription::none();

        // System tray (StatusNotifierItem). Conditionally spawned: when the
        // user toggles `show_tray_icon` off, the subscription disappears
        // from the batch and iced cancels it, which drops its event
        // receiver; the tray thread sees that and tears down the ksni
        // service (see `services::tray::pump_commands`).
        #[cfg(target_os = "linux")]
        let tray = if self.settings.show_tray_icon {
            iced::Subscription::run(services::tray::run).map(Message::Tray)
        } else {
            iced::Subscription::none()
        };
        #[cfg(not(target_os = "linux"))]
        let tray = iced::Subscription::none();

        // Desktop notifications. Always running, because `nokkvi now-playing`
        // is answered with every notification setting off; it connects to the
        // session bus only for the first notification. Each setting gates its
        // own sends, so the service only gets the commands the user opted into.
        #[cfg(target_os = "linux")]
        let notifications =
            iced::Subscription::run(services::notifications::run).map(Message::Notification);
        #[cfg(not(target_os = "linux"))]
        let notifications = iced::Subscription::none();

        // Window lifecycle: capture the main window's id on first open and
        // intercept close-button presses so we can branch on the
        // close-to-tray setting.
        let window_open_sub = iced::window::open_events().map(Message::WindowOpened);
        let window_close_sub = iced::window::close_requests().map(Message::WindowCloseRequested);

        // Config file watcher for hot-reloading theme + settings (the
        // [visualizer] section rides the unified SettingsConfigReloaded path:
        // reload_from_toml re-reads it and PlayerSettingsLoaded pushes it to
        // the shared render config).
        let config_watcher = iced::Subscription::run(|| {
            futures::stream::StreamExt::flat_map(
                crate::visualizer_config::config_watcher_subscription(),
                |opt| {
                    if opt.is_some() {
                        futures::stream::iter(vec![
                            Message::ThemeConfigReloaded,
                            Message::SettingsConfigReloaded,
                        ])
                    } else {
                        futures::stream::iter(vec![])
                    }
                },
            )
        });

        // Subscription for the scrobbler's "the same song starts again"
        // events (a lap, or a start by hand). `loop_subscription::run()`
        // reads from the global OnceLock receiver registered at login time;
        // each event names that song and how it came to start again.
        let loop_sub = iced::Subscription::run(services::loop_subscription::run)
            .map(|again| Message::Scrobble(app_message::ScrobbleMessage::SongStartedAgain(again)));

        // Queue-changed subscription: fires after each track auto-advance
        // (post-consume, post-refresh_from_queue). Guarantees the UI gets
        // the correct queue state after consume mode removes a song.
        let queue_changed_sub = iced::Subscription::run(services::queue_changed_subscription::run)
            .map(|()| Message::LoadQueue);

        let sse_sub =
            iced::Subscription::run(services::navidrome_sse::run).map(|event| match event {
                services::navidrome_sse::SseEvent::LibraryChanged(change) => {
                    Message::LibraryChanged(change)
                }
            });

        let task_status_sub = iced::Subscription::run(services::task_subscription::run)
            .map(|(handle, status)| Message::TaskStatusChanged(handle, status));

        // IPC subscription: binds `$XDG_RUNTIME_DIR/nokkvi-{pid}.sock` at boot
        // and yields each incoming request as a `Message::Ipc`. The bind lands
        // seconds into boot, which is why `main()` takes the launch lock before
        // it probes for a live socket.
        let ipc_sub = iced::Subscription::run(services::ipc::run)
            .map(|incoming| Message::Ipc(Box::new(incoming)));

        // Per-frame redraw events drive everything that animates at display
        // refresh (`update::frame::handle_frame_tick`). Only while something
        // moves: a frame message redraws, and the redraw raises the next
        // frame message, so left on it redraws at the monitor's rate while
        // paused (`Nokkvi::frames_wanted` lists the terms).
        let frames = match self.frame_demand() {
            update::FrameDemand::Display => iced::window::frames().map(Message::FrameTick),
            update::FrameDemand::Ambient => {
                time::every(update::AMBIENT_FRAME).map(Message::FrameTick)
            }
            update::FrameDemand::None => iced::Subscription::none(),
        };

        // Roulette spin tick — only armed while a spin is active. Iced
        // tears down the subscription as soon as the batch no longer
        // contains it, so the timer naturally goes dormant on settle/cancel.
        let roulette_tick = if self.roulette.is_some() {
            time::every(Duration::from_millis(16))
                .map(|now| Message::Roulette(app_message::RouletteMessage::Tick(now)))
        } else {
            iced::Subscription::none()
        };

        iced::Subscription::batch(vec![
            tick,
            keyboard,
            window_events,
            login_events,
            theater_events,
            ambient_input,
            mpris,
            tray,
            notifications,
            window_open_sub,
            window_close_sub,
            config_watcher,
            loop_sub,
            queue_changed_sub,
            sse_sub,
            task_status_sub,
            ipc_sub,
            frames,
            roulette_tick,
        ])
    }
}

impl Nokkvi {
    // =========================================================================
    // SECTION: Shell Helpers (KEEP IN main.rs)
    // =========================================================================

    /// Stamp a task result with the session generation it was dispatched
    /// under. The root dispatcher (`Message::SessionScoped`) hands the inner
    /// message on while that session is current and drops it otherwise.
    pub(crate) fn session_scoped(generation: u64, message: Message) -> Message {
        Message::SessionScoped {
            generation,
            message: Box::new(message),
        }
    }

    /// Run an async operation on `AppService`, returning a `Task<Message>`.
    ///
    /// Encapsulates the pervasive pattern:
    /// ```ignore
    /// if let Some(shell) = &self.app_service {
    ///     let shell = shell.clone();
    ///     Task::perform(async move { /* use shell */ }, |result| /* map to Message */)
    /// } else { Task::none() }
    /// ```
    ///
    /// Returns `Task::none()` if `app_service` is not yet initialized (pre-login).
    ///
    /// The mapped message arrives wrapped in `Message::SessionScoped` with the
    /// `session_generation` of dispatch time, so the root can drop a result
    /// from a session that has since ended. A task built on a bare
    /// `Task::perform` over a shell handle is outside that gate, unless it
    /// answers with `Message::Artwork` (`Nokkvi::scope_artwork`).
    pub(crate) fn shell_task<F, Fut, T>(
        &self,
        f: F,
        map: impl FnOnce(T) -> Message + Send + 'static,
    ) -> Task<Message>
    where
        F: FnOnce(AppService) -> Fut + Send + 'static,
        Fut: std::future::Future<Output = T> + Send,
        T: Send + 'static,
    {
        if let Some(shell) = &self.app_service {
            let shell = shell.clone();
            let generation = self.session_generation.current();
            Task::perform(async move { f(shell).await }, move |output| {
                Self::session_scoped(generation, map(output))
            })
        } else {
            // Logged at debug, not warn: this fires during expected transition
            // windows (boot before session resume completes, logout while
            // subscription-driven messages are still in flight) — not just
            // when a caller invokes us in a context they shouldn't. The file
            // log still captures it for diagnosis; stderr stays clean.
            tracing::debug!(
                "shell_task called before app_service initialized (pre-login?) — task dropped"
            );
            Task::none()
        }
    }

    /// [`Self::shell_task`] for work that answers more than once: `f` builds
    /// a stream on `AppService`, and each item it yields becomes one message
    /// through `map`, stamped with the session generation of dispatch time
    /// like a `shell_task` result (the root drops one from an ended session).
    /// The stream stops at the session's teardown (the task manager's
    /// shutdown token), so a long one sends nothing more for an ended session.
    pub(crate) fn shell_stream<F, S, T>(
        &self,
        f: F,
        map: impl Fn(T) -> Message + Send + 'static,
    ) -> Task<Message>
    where
        F: FnOnce(AppService) -> S,
        S: futures::Stream<Item = T> + Send + 'static,
        T: Send + 'static,
    {
        if let Some(shell) = &self.app_service {
            use futures::StreamExt;

            let generation = self.session_generation.current();
            let ended = shell.task_manager().child_token().cancelled_owned();
            Task::run(f(shell.clone()).take_until(ended), move |item| {
                Self::session_scoped(generation, map(item))
            })
        } else {
            tracing::debug!(
                "shell_stream called before app_service initialized (pre-login?) — task dropped"
            );
            Task::none()
        }
    }

    /// Fire-and-forget an async operation on `AppService` via the task manager.
    ///
    /// Encapsulates:
    /// ```ignore
    /// if let Some(shell) = &self.app_service {
    ///     let shell = shell.clone();
    ///     shell.task_manager().spawn_result("label", move || async move { ... });
    /// }
    /// ```
    pub(crate) fn shell_spawn<F, Fut>(&self, label: &'static str, f: F)
    where
        F: FnOnce(AppService) -> Fut + Send + 'static,
        Fut: std::future::Future<Output = anyhow::Result<()>> + Send,
    {
        if let Some(shell) = &self.app_service {
            let shell = shell.clone();
            shell
                .task_manager()
                .spawn_result(label, move || async move { f(shell).await });
        }
    }

    // =========================================================================
    // SECTION: Helpers (KEEP IN main.rs)
    // =========================================================================

    /// The rows the Queue shows: every row, or the ones its search matched,
    /// borrowed (client-side; the view rebuilds at the display's rate, so a
    /// search copies no row). Slot indices index these rows.
    pub fn filter_queue_songs(
        &self,
    ) -> nokkvi_data::utils::search::ShownRows<'_, nokkvi_data::backend::queue::QueueSongUIViewData>
    {
        nokkvi_data::utils::search::shown_rows(
            &self.library.queue_songs,
            &self.queue_page.common.search_query,
        )
    }

    /// Filter radio stations based on search query (client-side).
    /// Returns `Cow::Borrowed` when no search is active (zero-cost).
    pub fn filter_radio_stations(
        &self,
    ) -> std::borrow::Cow<'_, [nokkvi_data::types::radio_station::RadioStation]> {
        nokkvi_data::utils::search::filter_items(
            &self.library.radio_stations,
            &self.radios_page.common.search_query,
        )
    }

    /// The song ids of the Queue's rows. A save reads the queue itself
    /// (`AppService::queue_song_ids`), since the rows lag behind it.
    #[cfg(test)]
    pub fn queue_song_ids(&self) -> Vec<String> {
        self.library
            .queue_songs
            .iter()
            .map(|s| s.id.clone())
            .collect()
    }

    /// Filter the editor buffer's songs by the editor's own search query.
    ///
    /// Mirrors [`Self::filter_queue_songs`] but reads the editor buffer and the
    /// editor's independent search state. Returns `Cow::Borrowed` (zero-cost)
    /// when no search is active, and an empty borrowed slice when no edit
    /// session exists. Used to map filtered slot indices back to full-buffer
    /// rows during buffer mutations (invariant #1).
    pub fn filter_editor_songs(
        &self,
    ) -> std::borrow::Cow<'_, [nokkvi_data::backend::queue::QueueSongUIViewData]> {
        match self.playlist_editor.as_ref() {
            Some(editor) => {
                nokkvi_data::utils::search::filter_items(&editor.songs, &editor.common.search_query)
            }
            None => std::borrow::Cow::Borrowed(&[]),
        }
    }

    /// Collect song IDs from the playlist editor's buffer, in order.
    ///
    /// Mirrors [`Self::queue_song_ids`] but reads the editor's OWN buffer
    /// (`playlist_editor.songs`) instead of the live queue. Returns an empty
    /// vec when no edit session is active. Always serializes the full ordered
    /// buffer (never the filtered subset) — the save/dirty path relies on this.
    pub fn editor_song_ids(&self) -> Vec<String> {
        self.playlist_editor
            .as_ref()
            .map(|editor| editor.songs.iter().map(|s| s.id.clone()).collect())
            .unwrap_or_default()
    }

    /// Sort queue songs based on current sort mode and sort order (client-side).
    ///
    /// This is the instant half of a queue sort: `apply_queue_sort` also has
    /// the backend reorder the queue itself, and the Queue view takes the
    /// backend's rows at its next reload (a track change, Enter on a row).
    /// Both halves key through `QueueSortMode::sort_key`, which keeps tied
    /// rows in queue order in both directions, so the reload moves nothing.
    ///
    /// Short-circuits when `(mode, ascending, queue_len)` matches the last
    /// applied signature — re-toggling the same sort with no length change is
    /// a no-op.
    ///
    /// `QueueSortMode::Random` is dispatched separately via
    /// `dispatch_random_queue_shuffle`; this method skips it so the cached
    /// signature isn't tied to a non-deterministic order.
    pub fn sort_queue_songs(&mut self) {
        use views::QueueSortMode;

        let sort_mode = self.queue_page.queue_sort_mode;
        if matches!(sort_mode, QueueSortMode::Random) {
            return;
        }
        let ascending = self.queue_page.common.sort_ascending;
        let len = self.library.queue_songs.len();
        let signature = (sort_mode, ascending, len);

        if self.queue_page.last_sort_signature == Some(signature) {
            return;
        }

        debug!(
            " Sorting queue by {:?} ({}, {} items)",
            sort_mode,
            if ascending { "ASC" } else { "DESC" },
            len
        );

        sort_mode.sort_songs(ascending, &mut self.library.queue_songs);

        self.queue_page.last_sort_signature = Some(signature);

        // Reset slot list to first item after resort
        self.queue_page
            .common
            .slot_list
            .set_offset(0, self.library.queue_songs.len());
    }

    /// Whether `library.queue_songs` is currently in `mode` / `ascending`
    /// order — the read-only verification counterpart to [`Self::sort_queue_songs`].
    ///
    /// `handle_queue_loaded` calls this to decide whether a freshly-loaded
    /// queue still reflects an applied sort (keep the dropdown label) or arrived
    /// from elsewhere — play album/playlist, session restore, add/remove, drag,
    /// consume, an SSE refresh — in which case the label reverts to "Unsorted".
    /// A queue of 0 or 1 songs is trivially sorted. `Random` has no
    /// deterministic order to verify, so it always reports `false`. Keys
    /// through `QueueSortMode::sort_key`, as both sorts do.
    pub fn queue_is_sorted(&self, mode: views::QueueSortMode, ascending: bool) -> bool {
        // A shuffled order is not a verifiable sort.
        !matches!(mode, views::QueueSortMode::Random)
            && mode.songs_are_sorted(ascending, &self.library.queue_songs)
    }

    /// Re-evaluate the queue's sort state after an out-of-band order change
    /// (external reload or in-place drag reorder). Two jobs:
    ///
    /// 1. Invalidate the `sort_queue_songs` short-circuit cache
    ///    (`last_sort_signature`). The cache keys on `(mode, ascending, len)`,
    ///    so a same-length reorder leaves a stale signature that would make a
    ///    re-applied sort a no-op (rendering the stale order under the sort
    ///    label). Clearing it forces the next deterministic sort to actually
    ///    run — mirroring how `dispatch_random_queue_shuffle` clears it.
    /// 2. Demote the "sorted" state when the new order no longer reflects the
    ///    applied sort. Demote-only: it never promotes (only `apply_queue_sort`
    ///    does), so a queue that merely coincides with a mode is never shown as
    ///    if the user applied it.
    pub fn revalidate_queue_sorted(&mut self) {
        self.queue_page.last_sort_signature = None;
        if self.queue_page.queue_sorted {
            let mode = self.queue_page.queue_sort_mode;
            let ascending = self.queue_page.common.sort_ascending;
            self.queue_page.queue_sorted = self.queue_is_sorted(mode, ascending);
        }
    }

    /// Sort radio stations based on current sort order (client-side). Same
    /// short-circuit and `sort_by_cached_key` policy as `sort_queue_songs`.
    pub fn sort_radio_stations(&mut self) {
        if !self.order_radio_stations() {
            return;
        }

        // The reverse (or a reload that changed the count) moves every station
        // to a new index, so the click's absolute positions name other stations
        // now. `handle_set_offset` below clears only the focus marker — the
        // selection set and its anchor have to go too, or the ring lands on the
        // wrong station, or nowhere (a non-empty set suppresses the center ring).
        self.radios_page.common.clear_selection_for_refresh();
        self.radios_page
            .common
            .handle_set_offset(0, self.library.radio_stations.len());
    }

    /// Put the stations in the current order, the view's place left alone.
    /// `false` when they are in it already.
    pub(crate) fn order_radio_stations(&mut self) -> bool {
        let ascending = self.radios_page.common.sort_ascending;
        let len = self.library.radio_stations.len();
        let signature = (ascending, len);

        if self.radios_page.last_sort_signature == Some(signature) {
            return false;
        }

        debug!(
            " Sorting radios by Name ({}, {} items)",
            if ascending { "ASC" } else { "DESC" },
            len
        );

        self.library
            .radio_stations
            .sort_by_cached_key(|s| s.name.to_lowercase());
        if !ascending {
            self.library.radio_stations.reverse();
        }

        self.radios_page.last_sort_signature = Some(signature);
        true
    }

    // =========================================================================
    // SECTION: Toast Convenience Methods
    // =========================================================================

    /// Push an Info-level toast notification
    /// Whether a seek can reach the engine: not on a station, and not on a
    /// song the server transcodes on the fly that the engine can't reopen at
    /// an offset (the last tick's `PlaybackState::seekable`).
    pub(crate) fn seek_available(&self) -> bool {
        !self.active_playback.is_radio() && self.playback.seekable
    }

    /// The playhead every seek bar draws: the clock, and whether it moves.
    pub(crate) fn playhead(&self) -> crate::widgets::progress_bar::Playhead {
        use crate::{
            state::SeekRequest,
            widgets::progress_bar::{Motion, PlayId, Playhead},
        };
        let motion = match self.seek.awaited() {
            Some(SeekRequest::Absolute(_)) => Motion::Seeking,
            None if self.transport_running() => Motion::Running,
            // A step's place is not known until it lands.
            Some(SeekRequest::Relative(_)) | None => Motion::Resting,
        };
        Playhead {
            secs: self.playback.playhead_secs(),
            motion,
            play: PlayId {
                row: self
                    .queue_current
                    .entry_id
                    .filter(|_| self.active_playback.is_queue()),
                lap: self.playback.laps,
            },
        }
    }

    pub fn toast_info(&mut self, msg: impl Into<String>) {
        self.toast.push(nokkvi_data::types::toast::Toast::new(
            msg,
            nokkvi_data::types::toast::ToastLevel::Info,
        ));
    }

    /// Push a Success-level toast notification
    pub fn toast_success(&mut self, msg: impl Into<String>) {
        self.toast.push(nokkvi_data::types::toast::Toast::new(
            msg,
            nokkvi_data::types::toast::ToastLevel::Success,
        ));
    }

    /// Push a Warning-level toast notification
    pub fn toast_warn(&mut self, msg: impl Into<String>) {
        self.toast.push(nokkvi_data::types::toast::Toast::new(
            msg,
            nokkvi_data::types::toast::ToastLevel::Warning,
        ));
    }

    /// Push an Error-level toast notification
    pub fn toast_error(&mut self, msg: impl Into<String>) {
        self.toast.push(nokkvi_data::types::toast::Toast::new(
            msg,
            nokkvi_data::types::toast::ToastLevel::Error,
        ));
    }
}

// ============================================================================
// SECTION: Entry Point
// ============================================================================

/// How often freed heap memory is handed back to the system.
#[cfg(target_env = "gnu")]
const HEAP_TRIM_INTERVAL: Duration = Duration::from_secs(30);

/// Hand freed heap memory back to the system every [`HEAP_TRIM_INTERVAL`].
///
/// glibc keeps the pages of freed memory for the next allocation unless
/// they sit at the very top of the heap, so a burst (a long scroll's
/// covers, a big queue built and cleared) left the process as large as its
/// peak for the rest of the session: after a stress run 204 MB of a 716 MB
/// process was freed memory, and one `malloc_trim` returned 156 MB of it.
/// The call took at most 1.6 ms on a 400 MB heap and 0.06 ms with nothing
/// to return, so it runs on a timer of its own thread rather than on a
/// guess at when the app is quiet. Started after the CLI paths have
/// returned: a `nokkvi <verb>` client never gets here.
#[cfg(target_env = "gnu")]
fn spawn_heap_trimmer() {
    let spawned = std::thread::Builder::new()
        .name("heap-trim".into())
        .spawn(|| {
            loop {
                std::thread::sleep(HEAP_TRIM_INTERVAL);
                // Safety: malloc_trim is thread-safe (it takes each arena's
                // lock in turn) and touches only memory the allocator holds
                // as free.
                unsafe { libc::malloc_trim(0) };
            }
        });
    if let Err(err) = spawned {
        tracing::warn!(
            "could not start the heap trim thread ({err}); freed memory stays with the process"
        );
    }
}

pub fn main() -> iced::Result {
    // Cap glibc malloc arenas to 2 before any thread spawns. The default cap
    // (8 × num_cores) hoards ~330 MiB across mostly-empty per-thread arenas
    // over a long session — measured PSS drops from ~1042 MiB to ~703 MiB
    // with this single knob, with no observable contention cost on this
    // workload (audio uses preallocated ring buffers; UI rebuilds are tick-rate).
    #[cfg(target_env = "gnu")]
    {
        // Safety: mallopt is MT-unsafe; called as the first statement in main()
        // before any thread spawns, which makes the call sequenced-before any
        // potential concurrent allocator activity.
        unsafe { libc::mallopt(libc::M_ARENA_MAX, 2) };
    }

    // A binary linked against the test build of the data crate keeps its
    // config, database and cache in a per-process temp dir
    // (`paths::TEST_DIRS`): it would start logged out and forget everything
    // at exit. Only a test harness runs that way, and none reaches this
    // `main`; `cargo build` and `cargo run` link the real dirs.
    if nokkvi_data::utils::paths::TEST_DIRS {
        #[expect(clippy::print_stderr, reason = "command-line error output")]
        {
            eprintln!(
                "nokkvi: this binary was linked for tests and keeps nothing in your real \
                 config. Rebuild it with `cargo build`."
            );
        }
        std::process::exit(2);
    }

    // Handle --version / --help / ping / single-instance probe before tracing
    // init so these short-lived invocations don't truncate
    // ~/.local/state/nokkvi/nokkvi.log and so the IPC client path never
    // initializes iced / PipeWire / Symphonia (the §6.1 fork-before-iced
    // pattern — see ~/nokkvi-new-feats.md).
    let args: Vec<String> = std::env::args().collect();

    // `nokkvi <verb> [arg]` — IPC subcommand. Forwards the verb (and any
    // positional arg, parsed as the verb's expected type) to the long-running
    // instance's socket, prints the response, exits. The verb catalog and the
    // `--help` table are both generated by `define_commands!` in
    // src/update/ipc.rs.
    if let Some(verb) = args.get(1)
        && update::IPC_KNOWN_COMMANDS.contains(&verb.as_str())
    {
        let cmd_args = build_ipc_cli_args(verb, args.get(2).map(String::as_str));
        forward_ipc_command(verb, cmd_args);
        return Ok(());
    }

    for arg in args.iter().skip(1) {
        match arg.as_str() {
            "-V" | "--version" => {
                #[expect(clippy::print_stdout, reason = "command-line output")]
                {
                    println!("{} {}", env!("CARGO_PKG_NAME"), env!("CARGO_PKG_VERSION"));
                }
                return Ok(());
            }
            "-h" | "--help" => {
                print_cli_help();
                return Ok(());
            }
            _ => {}
        }
    }

    // Any path that reaches here is about to start iced: a bare `nokkvi`
    // (the `.desktop` entry, `uwsm app -- nokkvi`, `cargo run`) or args we
    // don't recognize (typos like `nokkvi haha`, unknown flags like
    // `nokkvi --foo`, `cargo run -- whatever`). Probe for a live instance
    // first. A bare launch hands off to it by forwarding `show`, which brings
    // back a window closed to the tray, and exits 0 (an older instance without
    // `show`, or one that never answers, still gets the exit-1 refusal); any
    // other argv shape refuses with exit 1. With nothing running, every shape
    // boots. A second iced startup would waste ~8s of init before crashing on
    // the redb single-instance lock, and before PID-suffixed sockets it also
    // unlinked the live instance's socket on its way down.
    //
    // The launcher's `XDG_ACTIVATION_TOKEN` is not forwarded: iced's Linux
    // window settings have no activation-token field and winit reads one only
    // at window creation, so the running window cannot use it.
    //
    // The probe alone cannot see a launch that is still booting (its socket
    // binds seconds in), so the launch lock comes first: a double-click on the
    // launcher made both launches boot. The winner holds `_instance_lock`
    // until `main` returns. A loser leaves below, before tracing truncates the
    // shared log and before iced starts MPRIS or the tray.
    let (mut instance_lock, launch_lock, lock_error) =
        match nokkvi_ipc::instance_lock::try_acquire() {
            nokkvi_ipc::instance_lock::InstanceLock::Won(file) => {
                (Some(file), LaunchLock::Won, None)
            }
            nokkvi_ipc::instance_lock::InstanceLock::Lost => (None, LaunchLock::Lost, None),
            nokkvi_ipc::instance_lock::InstanceLock::Unavailable(err) => {
                (None, LaunchLock::Unavailable, Some(err))
            }
        };
    let action = second_launch_action(
        &args,
        launch_lock,
        nokkvi_ipc::find_live_socket,
        || std::thread::sleep(SOCKET_WAIT_INTERVAL),
        || match nokkvi_ipc::instance_lock::try_acquire() {
            nokkvi_ipc::instance_lock::InstanceLock::Won(file) => {
                instance_lock = Some(file);
                true
            }
            nokkvi_ipc::instance_lock::InstanceLock::Lost
            | nokkvi_ipc::instance_lock::InstanceLock::Unavailable(_) => false,
        },
    );
    match action {
        SecondLaunch::Boot => {}
        SecondLaunch::ForwardShow(socket) => return hand_off_to_running_instance(&socket),
        SecondLaunch::Refuse(socket) => refuse_second_launch(&socket),
        SecondLaunch::RefuseStarting => refuse_starting_launch(),
    }
    // Held until `main` returns, i.e. for as long as iced runs.
    let _instance_lock = instance_lock;

    // Initialize tracing.
    //
    // Defaults (overridable via RUST_LOG, which applies to both layers):
    //   - stderr: warn+ only — quiet, signal-only output for terminal launches.
    //   - file (~/.local/state/nokkvi/nokkvi.log): full debug context for bug reports.
    //
    //   RUST_LOG=info ./nokkvi             # info+ on terminal and in file
    //   RUST_LOG=debug ./nokkvi            # full debug on both
    //   RUST_LOG=trace ./nokkvi            # very verbose
    //   RUST_LOG=nokkvi::audio=trace       # narrow trace to one module
    use tracing_subscriber::{EnvFilter, Layer, layer::SubscriberExt, util::SubscriberInitExt};

    // Verbose filter used by the file layer when RUST_LOG isn't set. Suppresses
    // third-party noise so the bug-report file stays focused on our own logs.
    let file_default_filter = [
        // Our application: debug level for all diagnostic info
        "nokkvi=debug",
        "nokkvi_data=debug",
        // HTTP client: only show warnings (suppress connection pooling spam)
        "hyper=warn",
        "hyper_util=warn",
        "reqwest=warn",
        // Graphics/GPU: only errors (suppress shader compilation, adapter info)
        "wgpu=error",
        "wgpu_core=error",
        "wgpu_hal=error",
        "naga=error",
        // Iced framework internals: only warnings
        "iced_wgpu=warn",
        "iced_graphics=warn",
        "iced_tiny_skia=warn",
        "iced_core=warn",
        "cosmic_text=warn",
        // Windowing: only warnings (suppress Wayland global binding logs)
        "winit=warn",
        "sctk=warn",
        "calloop=warn",
        // Audio format detection: only warnings
        "symphonia=warn",
        "symphonia_core=warn",
        "symphonia_bundle_flac=warn",
        "symphonia_bundle_mp3=warn",
        // TLS/crypto: only errors
        "rustls=error",
        // Default for anything else not explicitly listed
        "info",
    ]
    .join(",");

    // stderr layer: warn+ by default, plus info-level auth lifecycle and
    // one-time data migrations so terminal launchers see "Resuming session…"
    // / "Login successful" / "Login failed: …" / "moved app.redb …" without
    // needing RUST_LOG. RUST_LOG overrides.
    let stderr_layer =
        tracing_subscriber::fmt::layer()
            .with_target(false)
            .with_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| {
                EnvFilter::new("warn,nokkvi::auth=info,nokkvi::migration=info")
            }));

    // File log layer: full debug context written to ~/.local/state/nokkvi/nokkvi.log.
    // Captures everything for bug reports, including launches from Hyprland keybinds
    // with no visible terminal. Truncated on each startup.
    let file_layer = nokkvi_data::utils::paths::get_log_path()
        .ok()
        .and_then(|path| {
            let file = std::fs::File::create(&path).ok()?;
            // The log captures full debug context (and is attached to bug
            // reports); it can carry sensitive material such as a Last.fm
            // authorize URL on the browser-open-failure fallback. Create it
            // owner-only rather than at the default umask. Best-effort.
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                #[expect(
                    clippy::let_underscore_must_use,
                    reason = "best-effort, and tracing isn't up yet: this is the log it would write to"
                )]
                let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
            }
            Some(
                tracing_subscriber::fmt::layer()
                    .with_target(true)
                    .with_ansi(false)
                    .with_writer(std::sync::Mutex::new(file))
                    .with_filter(
                        EnvFilter::try_from_default_env()
                            .unwrap_or_else(|_| EnvFilter::new(&file_default_filter)),
                    ),
            )
        });

    tracing_subscriber::registry()
        .with(stderr_layer)
        .with(file_layer)
        .init();

    if let Some(err) = lock_error {
        tracing::warn!(
            "could not take the single-instance lock at {} ({err}); a second launch \
             in the next few seconds may also boot",
            nokkvi_ipc::instance_lock::lock_path().display()
        );
    }

    #[cfg(target_env = "gnu")]
    spawn_heap_trimmer();

    // Run the legacy → XDG-state-dir migration now that tracing is up,
    // and before iced::daemon spins up `Nokkvi::default()` (which loads
    // the session from app.redb via `credentials::load_session`).
    nokkvi_data::utils::paths::migrate_to_state_dir();

    // Seed the UI font from config.toml BEFORE the daemon captures its
    // default font — `.default_font()` is evaluated exactly once, and the
    // async settings load lands long after. Without this seed the launch
    // frame rendered the built-in Fira Sans wherever no font was set.
    //
    // The seed fixes only that STARTUP snapshot: because `.default_font()`
    // never re-reads, a font change from Settings → Interface repaints
    // `theme::ui_font()` for helper-routed text while anything relying on the
    // daemon default stays on the launch family until restart. So the
    // invariant every text site owes: render through a helper
    // (`slot_list_text*`, `weighted_ui_font`) or set `.font(theme::ui_font())`
    // explicitly — never lean on the daemon default.
    //
    // The Interface Scale is seeded the same way: iced reads `.scale_factor()`
    // as it creates the window, before the settings load. So is the rest of
    // the look (rounded corners, row density, the strip, ...): a launch that
    // lands on the login screen loads no settings until a login, and drew the
    // atomics' static values there (`theme::apply_settings_look`). The panes,
    // the card and the columns are the app's own state: `boot` starts it on
    // them.
    let startup = nokkvi_data::services::settings::startup_settings();
    update::seed_startup_ui_scale(startup.ui_scale);
    theme::apply_settings_look(&startup);

    // `.settings()` replaces the whole struct, so it comes before the
    // builders below that fill in fonts and antialiasing.
    iced::daemon(move || boot(&startup), Nokkvi::update, Nokkvi::view)
        .settings(iced::Settings {
            line_height: theme::UI_LINE_HEIGHT,
            ..iced::Settings::default()
        })
        .title(Nokkvi::title)
        .default_font(theme::ui_font())
        .font(include_bytes!("../assets/fonts/FiraSans-Medium.ttf").as_slice())
        .font(include_bytes!("../assets/fonts/FiraSans-Bold.ttf").as_slice())
        .subscription(Nokkvi::subscription)
        .scale_factor(Nokkvi::scale_factor)
        .antialiasing(true)
        .run()
}

/// The `switch-view` row of `--help`, built from the same name list the
/// verb's parser accepts and wrapped under the description column.
fn switch_view_help() -> String {
    const WIDTH: usize = 80;
    const INDENT: &str = "                   ";
    let mut out = String::from("  switch-view <v>  Switch the top pane to <v> (");
    let mut line_len = out.len();
    let mut names = crate::update::ipc_switchable_view_names().peekable();
    while let Some(name) = names.next() {
        let sep = if names.peek().is_some() { "/" } else { ")" };
        if line_len + name.len() + sep.len() > WIDTH {
            out.push('\n');
            out.push_str(INDENT);
            line_len = INDENT.len();
        }
        out.push_str(name);
        out.push_str(sep);
        line_len += name.len() + sep.len();
    }
    out
}

/// The verb table of `--help`, from `IPC_CLI_HELP` (one row per verb, beside
/// its handler in `define_commands!`). `switch-view`'s line lists the view
/// names it accepts; a help text with a line break continues under the text
/// column.
fn verb_help() -> String {
    const COLUMN: usize = 16;
    let mut out = String::new();
    for (verb, usage, help) in update::IPC_CLI_HELP {
        if *verb == "switch-view" {
            out.push_str(&switch_view_help());
            out.push('\n');
            continue;
        }
        let name = if usage.is_empty() {
            (*verb).to_string()
        } else {
            format!("{verb} {usage}")
        };
        let mut lines = help.lines();
        if let Some(first) = lines.next() {
            out.push_str(&format!("  {name:<COLUMN$} {first}\n"));
        }
        for rest in lines {
            out.push_str(&format!("  {:<COLUMN$} {rest}\n", ""));
        }
    }
    out
}

/// Print `--help` to stdout. Format follows GNU conventions: usage line,
/// option table, environment vars, file paths, then a docs URL.
#[expect(clippy::print_stdout, reason = "command-line output")]
fn print_cli_help() {
    let name = env!("CARGO_PKG_NAME");
    let version = env!("CARGO_PKG_VERSION");
    let description = env!("CARGO_PKG_DESCRIPTION");
    let repo = env!("CARGO_PKG_REPOSITORY");
    println!("{name} {version} — {description}");
    println!();
    println!("Usage: {name} [OPTIONS] [COMMAND]");
    println!();
    println!("Commands:");
    print!("{}", verb_help());
    println!();
    println!("Running `{name}` with no arguments while an instance is up forwards `show`");
    println!("to it and exits.");
    println!();
    println!("Each command prints a compact JSON result on success (mutating verbs echo");
    println!("their resulting state, e.g. {{\"consume\":true}}); errors print to stderr with a");
    println!("non-zero exit status.");
    println!();
    println!("Options:");
    println!("  -h, --help       Print this help and exit");
    println!("  -V, --version    Print version and exit");
    println!();
    println!("Environment:");
    println!("  RUST_LOG         Override log filter. Examples:");
    println!("                     RUST_LOG=info                  # info+ on terminal and file");
    println!("                     RUST_LOG=debug                 # full debug on both");
    println!("                     RUST_LOG=trace                 # very verbose");
    println!("                     RUST_LOG=nokkvi::audio=trace   # narrow to one module");
    println!();
    println!("Files:");
    #[cfg(debug_assertions)]
    println!("  ~/.config/nokkvi/config.debug.toml    User configuration (TOML, debug build)");
    #[cfg(not(debug_assertions))]
    println!("  ~/.config/nokkvi/config.toml          User configuration (TOML)");
    println!("  ~/.config/nokkvi/themes/              Theme files (.toml)");
    println!("  ~/.config/nokkvi/sfx/                 Sound effect overrides");
    println!("  ~/.local/state/nokkvi/app.redb        Queue, session tokens, structured state");
    println!("  ~/.local/state/nokkvi/nokkvi.log      Log file (truncated on launch)");
    println!();
    println!("Documentation:");
    println!("  {repo}");
}

/// Build the JSON `args` object for one of the arg-taking IPC verbs from a
/// single positional CLI string. Returns `Value::Null` for verbs that don't
/// take args.
///
/// The positional is forwarded verbatim under the expected arg name, so the
/// server-side parser owns absolute-vs-relative dispatch and emits the precise
/// error. Only a truly omitted positional yields an empty args object.
fn build_ipc_cli_args(verb: &str, positional: Option<&str>) -> serde_json::Value {
    let Some(arg_spec) = update::IPC_CLI_ARGS
        .iter()
        .find(|(v, _)| *v == verb)
        .and_then(|(_, spec)| spec.as_ref())
    else {
        // Verbs without a CLI arg slot get a null body — the server's
        // dispatcher arm decides whether that's an error.
        return serde_json::Value::Null;
    };
    let Some(raw) = positional else {
        // Verb expected an arg but the CLI user gave none — forward an
        // empty object so the server's "missing required arg" error fires.
        return serde_json::json!({});
    };

    // Every arg-taking verb forwards its positional VERBATIM as a JSON
    // string. Coercing to a number here would drop the leading `+`/`-` that
    // makes `seek +10`, `volume +0.05` and `rate +1` relative, and it would
    // turn a typo into "missing required arg" instead of the server's precise
    // "must be a number".
    serde_json::json!({ *arg_spec: raw })
}

/// Forward a single IPC verb (with optional structured args) to the running
/// nokkvi instance, print the response, exit.
///
/// Returns on success. Errors print to stderr and call
/// [`std::process::exit`]`(1)` — we don't return `Err(iced::Error)` because the
/// caller would otherwise initialize iced just to surface the error.
///
/// Exit codes:
///   0 — server answered with a non-error response; the `data` payload is
///       printed to stdout (every verb carries one — mutating verbs echo their
///       resulting state, others a JSON ack — so success is never silent).
///   1 — could not reach a running instance, or server returned an error.
fn forward_ipc_command(verb: &str, args: serde_json::Value) {
    let Some(path) = nokkvi_ipc::find_live_socket() else {
        #[expect(clippy::print_stderr, reason = "command-line error output")]
        {
            eprintln!(
                "nokkvi {verb}: no live nokkvi instance found in {}",
                nokkvi_ipc::socket_dir().display()
            );
        }
        std::process::exit(1);
    };
    let request = nokkvi_ipc::IpcRequest::new(1, verb, args);

    match nokkvi_ipc::client::send_request(&path, &request) {
        Ok(response) => print_ipc_response(verb, response),
        Err(err) => {
            #[expect(clippy::print_stderr, reason = "command-line error output")]
            {
                eprintln!("nokkvi {verb}: {err}");
            }
            std::process::exit(1);
        }
    }
}

/// Print a server's answer to `verb` and return, or print its error to
/// stderr and exit 1. Shared by [`forward_ipc_command`] and the bare-launch
/// hand-off.
fn print_ipc_response(verb: &str, response: nokkvi_ipc::IpcResponse) {
    if let Some(err) = response.error {
        #[expect(clippy::print_stderr, reason = "command-line error output")]
        {
            eprintln!(
                "nokkvi {verb}: server returned error: {} ({})",
                err.message, err.code
            );
        }
        std::process::exit(1);
    }
    #[expect(clippy::print_stdout, reason = "command-line output")]
    {
        // Every server success now carries a `data` payload (mutating
        // verbs echo their resulting state; others send `{"ok":true}`),
        // so a successful command is never silent. The `None` branch is
        // a belt-and-suspenders fallback for hand-written/older clients:
        // print a JSON ack rather than nothing. String payloads print
        // unquoted; objects/numbers print as compact JSON.
        let payload = match response.data.as_ref() {
            Some(serde_json::Value::String(s)) => s.clone(),
            Some(other) => other.to_string(),
            None => "{\"ok\":true}".to_string(),
        };
        println!("{payload}");
    }
}

/// What a launch that reached the single-instance probe should do.
#[derive(Debug, PartialEq, Eq)]
enum SecondLaunch {
    /// No live instance: start iced, whatever the argv shape.
    Boot,
    /// A bare `nokkvi` while an instance runs: forward `show` to the probed
    /// socket and exit.
    ForwardShow(std::path::PathBuf),
    /// Unrecognized args while an instance runs: refuse with exit 1.
    Refuse(std::path::PathBuf),
    /// Another launch holds the instance lock but its socket never appeared
    /// (or args were given while it boots): refuse with exit 1.
    RefuseStarting,
}

/// What the launch lock said, without the file (see
/// [`nokkvi_ipc::instance_lock`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LaunchLock {
    /// This launch holds the lock.
    Won,
    /// Another instance holds it: it is booting or running.
    Lost,
    /// No lock could be taken; decide on the socket probe alone.
    Unavailable,
}

/// How often a launch that lost the lock looks for the winner's socket.
const SOCKET_WAIT_INTERVAL: std::time::Duration = std::time::Duration::from_millis(100);
/// How long it looks before refusing. The socket binds a few seconds into
/// boot (inside the iced subscription), so this covers a slow start.
const SOCKET_WAIT_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(15);
/// Probes after the first one: one per [`SOCKET_WAIT_INTERVAL`] in the timeout.
const SOCKET_WAIT_POLLS: u128 = SOCKET_WAIT_TIMEOUT.as_millis() / SOCKET_WAIT_INTERVAL.as_millis();

/// Decide what a launch does once it has got past the known-verb gate and
/// `--version` / `--help`. `lock` is what the launch lock said; `probe` is
/// [`nokkvi_ipc::find_live_socket`], which enumerates `nokkvi-*.sock` in
/// `$XDG_RUNTIME_DIR` (or the `/tmp` fallback) and connect-probes each, so a
/// dead socket file from a `SIGKILL`'d instance reads as `None`; `pause`
/// sleeps [`SOCKET_WAIT_INTERVAL`]; `retry_lock` tries the lock again and
/// says whether this launch now holds it.
///
/// Only a bare `nokkvi` is handed to the running instance: args we don't
/// recognize still refuse, so a typo like `nokkvi nexxt` never quietly shows
/// the window. With no instance running (lock won, or no lock to be had),
/// every argv shape boots as before.
///
/// A launch that LOSES the lock never boots: another instance is booting or
/// running. A bare one probes every [`SOCKET_WAIT_INTERVAL`] for up to
/// [`SOCKET_WAIT_TIMEOUT`] and forwards `show` to the socket once it appears
/// (the running window's `show_window` absorbs a show in its boot gap). If
/// the lock comes free first (the holder crashed or quit), it boots. With
/// args, or when neither happens in time, it refuses. A live socket with the
/// lock won means an instance that predates the lock, handled as before.
fn second_launch_action(
    args: &[String],
    lock: LaunchLock,
    mut probe: impl FnMut() -> Option<std::path::PathBuf>,
    mut pause: impl FnMut(),
    mut retry_lock: impl FnMut() -> bool,
) -> SecondLaunch {
    let bare = args.len() <= 1;
    match (lock, probe()) {
        (_, Some(path)) if bare => SecondLaunch::ForwardShow(path),
        (_, Some(path)) => SecondLaunch::Refuse(path),
        (LaunchLock::Won | LaunchLock::Unavailable, None) => SecondLaunch::Boot,
        (LaunchLock::Lost, None) if !bare => SecondLaunch::RefuseStarting,
        // The winner is still booting: its socket binds seconds in. Wait for
        // it and hand off as a bare second launch does.
        (LaunchLock::Lost, None) => {
            for _ in 0..SOCKET_WAIT_POLLS {
                pause();
                if let Some(path) = probe() {
                    return SecondLaunch::ForwardShow(path);
                }
                // The holder let go with no socket up: it crashed mid-boot,
                // or quit. Nothing runs, so this launch boots.
                if retry_lock() {
                    return SecondLaunch::Boot;
                }
            }
            SecondLaunch::RefuseStarting
        }
    }
}

/// Hand a bare second launch to the running instance: forward `show` to the
/// socket the probe found, print its answer and exit, like `nokkvi show`.
///
/// Two answers keep the old refusal instead: an instance started before `show`
/// existed (the binary was upgraded under it) says `unknown_command`, and one
/// that is stopped or wedged never answers, which the client's response
/// timeout turns into an error rather than a launch that blocks forever.
fn hand_off_to_running_instance(socket: &std::path::Path) -> iced::Result {
    let request = nokkvi_ipc::IpcRequest::new(1, "show", serde_json::Value::Null);
    match nokkvi_ipc::client::send_request(socket, &request) {
        Ok(response) if running_instance_predates_show(&response) => refuse_second_launch(socket),
        Ok(response) => {
            print_ipc_response("show", response);
            Ok(())
        }
        Err(err) => {
            #[expect(clippy::print_stderr, reason = "command-line error output")]
            {
                eprintln!(
                    "nokkvi is already running (socket: {}) but did not answer: {err}",
                    socket.display()
                );
            }
            std::process::exit(1);
        }
    }
}

/// Whether the running instance answered `show` with `unknown_command`,
/// i.e. it predates the verb.
fn running_instance_predates_show(response: &nokkvi_ipc::IpcResponse) -> bool {
    response
        .error
        .as_ref()
        .is_some_and(|err| err.code == "unknown_command")
}

/// Print "already running" and exit with status 1 so this process never
/// reaches iced. Prevents a second instance from tripping redb's exclusive
/// lock at session-load time and crashing partway into boot.
fn refuse_second_launch(socket: &std::path::Path) -> ! {
    #[expect(clippy::print_stderr, reason = "command-line error output")]
    {
        eprintln!(
            "nokkvi is already running (socket: {}). Refusing second launch.",
            socket.display()
        );
    }
    std::process::exit(1);
}

/// Another launch holds the instance lock (it is booting or running) and no
/// socket answered in time, or this launch carries args. Exit 1 so this
/// process never reaches iced.
fn refuse_starting_launch() -> ! {
    #[expect(clippy::print_stderr, reason = "command-line error output")]
    {
        eprintln!(
            "nokkvi is already starting (lock: {}) but its IPC socket is not up. \
             Refusing second launch.",
            nokkvi_ipc::instance_lock::lock_path().display()
        );
    }
    std::process::exit(1);
}

/// Daemon boot: build the initial state and queue a task to open the main
/// window. The resulting window id is delivered through the
/// `iced::window::open_events()` subscription (already wired up), so we
/// `.discard()` the open task's payload here to avoid a double-fire of
/// `Message::WindowOpened`.
///
/// **Auto-login wiring**: when `Nokkvi::default()` finds a stored session in
/// redb it sets `should_auto_login = true`. We fire `Message::ResumeSession`
/// from the boot task here (rather than hijacking the first subscription
/// `Tick` inside `update()`) so the resume kick-off is co-located with state
/// construction. Iced's `run` spawns the boot task BEFORE registering
/// subscriptions (see `reference-iced/winit/src/lib.rs::run` — `runtime.run`
/// happens at line ~119, `runtime.track(... subscriptions ...)` at ~123), so
/// the `ResumeSession` message lands before any `Tick` would fire.
fn boot(
    startup: &nokkvi_data::types::player_settings::LivePlayerSettings,
) -> (Nokkvi, Task<Message>) {
    boot_from(Nokkvi::default(), startup)
}

/// [`boot`] from the app as [`Nokkvi::launched`] builds it: apart so a test
/// can boot one from a database of its own and read what the launch sends.
/// Opening the window is only asked for here; iced does it when it runs the
/// task.
fn boot_from(
    mut state: Nokkvi,
    startup: &nokkvi_data::types::player_settings::LivePlayerSettings,
) -> (Nokkvi, Task<Message>) {
    state.start_on_saved_look(startup);
    let auto_login = state.should_auto_login;
    let (_id, open_task) = iced::window::open(main_window_settings());
    // Fire-and-forget cleanup of MPRIS art cache files for dead nokkvi PIDs.
    // Covers the crash / SIGKILL path where `begin_shutdown`'s `clear()`
    // never ran, and the pre-NF2 `mpris-art-<pid>.jpg` legacy shape that
    // the per-cover-id naming doesn't supersede on its own.
    let sweep_task =
        Task::future(crate::services::mpris_art_writer::sweep_dead_pid_files()).discard();
    // Build the lyrics-store index once at boot (server-independent, so no
    // re-build on login). On Err only the store channel is lost — the server +
    // LRCLIB channels still resolve; the enabled mirror is left untouched.
    let lyrics_index_task = match nokkvi_data::utils::paths::get_lyrics_dir() {
        Ok(dir) => Task::perform(nokkvi_data::types::lyrics::build_index(dir), |idx| {
            Message::LyricsIndexReady(std::sync::Arc::new(idx))
        }),
        Err(e) => {
            tracing::warn!(error = %e, "lyrics dir unavailable; store channel disabled");
            Task::none()
        }
    };
    let task = if auto_login {
        Task::batch([
            open_task.discard(),
            sweep_task,
            lyrics_index_task,
            Task::done(Message::ResumeSession),
        ])
    } else {
        Task::batch([open_task.discard(), sweep_task, lyrics_index_task])
    };
    (state, task)
}

/// Settings for the main window. Reused by `boot()` and by the tray's
/// "show window" path (`set_window_hidden(false)`), which has to recreate
/// the window because Wayland makes `set_visible(false)` a no-op — true
/// hide-to-tray on Wayland requires destroying the surface and opening a
/// fresh one.
pub(crate) fn main_window_settings() -> iced::window::Settings {
    iced::window::Settings {
        #[cfg(target_os = "linux")]
        platform_specific: PlatformSpecific {
            application_id: "org.nokkvi.nokkvi".to_string(),
            ..Default::default()
        },
        // Wide enough for the layout a new install starts with: a cover as
        // wide as the window is tall, and a list of ~500 px beside it, where
        // every control still has its room. A compositor that places windows
        // itself resizes it, and GNOME and KDE cap it to a smaller screen.
        size: iced::Size::new(1280.0, 760.0),
        // Routed via `Message::WindowCloseRequested` so close-to-tray can
        // close + reopen the window instead of exiting the runtime.
        exit_on_close_request: false,
        ..Default::default()
    }
}

#[cfg(test)]
mod main_window_tests {
    /// Closing the window asks the app, which keeps running under Close to
    /// Tray; iced would quit by itself.
    #[test]
    fn closing_the_window_is_left_to_the_app() {
        assert!(!super::main_window_settings().exit_on_close_request);
    }
}

#[cfg(test)]
mod cli_help_tests {
    use super::{switch_view_help, verb_help};

    /// Every verb the dispatcher answers is in `--help`. The table comes from
    /// the same rows as the handlers; this pins the rendering (a hand-written
    /// list once lagged the rows).
    #[test]
    fn help_lists_every_ipc_verb() {
        let help = verb_help();
        for verb in crate::update::IPC_KNOWN_COMMANDS {
            let named = |line: &str| {
                let line = line.trim_start();
                line == *verb || line.starts_with(&format!("{verb} "))
            };
            assert!(
                help.lines().any(named),
                "`--help` must list `{verb}`:\n{help}"
            );
        }
    }

    #[test]
    fn switch_view_help_lists_every_switchable_view() {
        let help = switch_view_help();
        for name in crate::update::ipc_switchable_view_names() {
            assert!(
                help.contains(name),
                "`--help` must list switch-view target `{name}`:\n{help}"
            );
        }
    }

    #[test]
    fn switch_view_help_fits_the_help_column_width() {
        for line in switch_view_help().lines() {
            assert!(line.len() <= 80, "help line over 80 columns: {line:?}");
        }
    }
}

#[cfg(test)]
mod build_ipc_cli_args_tests {
    use serde_json::json;

    use super::build_ipc_cli_args;

    #[test]
    fn seek_arg_forwards_as_string() {
        // `seek` joined `volume` / `rate` on `CliArgType::String` so the
        // server-side parser owns absolute-vs-relative dispatch. Coercing to
        // a JSON number here would silently drop the leading `+`/`-` that
        // makes an offset an offset.
        assert_eq!(
            build_ipc_cli_args("seek", Some("30")),
            json!({"position": "30"}),
        );
        assert_eq!(
            build_ipc_cli_args("seek", Some("+10")),
            json!({"position": "+10"}),
        );
        assert_eq!(
            build_ipc_cli_args("seek", Some("-5")),
            json!({"position": "-5"}),
        );
    }

    #[test]
    fn volume_arg_forwards_as_string() {
        // The volume verb's CLI arg is `CliArgType::String` (server-side parser
        // owns absolute-vs-delta dispatch), so the CLI wraps the positional
        // verbatim — no f64 coercion that would silently drop a leading `+`/`-`.
        assert_eq!(
            build_ipc_cli_args("volume", Some("0.7")),
            json!({"value": "0.7"}),
        );
        assert_eq!(
            build_ipc_cli_args("volume", Some("+0.05")),
            json!({"value": "+0.05"}),
        );
        assert_eq!(
            build_ipc_cli_args("volume", Some("-0.1")),
            json!({"value": "-0.1"}),
        );
    }

    #[test]
    fn unparseable_arg_forwards_raw_string_under_expected_key() {
        // The server's parser returns the precise "must be a number" error
        // rather than the misleading "missing required arg" path.
        assert_eq!(
            build_ipc_cli_args("seek", Some("not-a-number")),
            json!({"position": "not-a-number"}),
        );
    }

    #[test]
    fn missing_positional_yields_empty_args_object() {
        assert_eq!(build_ipc_cli_args("seek", None), json!({}));
    }

    #[test]
    fn verbs_without_args_return_json_null() {
        assert_eq!(build_ipc_cli_args("ping", None), serde_json::Value::Null);
        assert_eq!(
            build_ipc_cli_args("ping", Some("ignored")),
            serde_json::Value::Null,
        );
    }

    #[test]
    fn switch_view_forwards_view_string_unchanged() {
        assert_eq!(
            build_ipc_cli_args("switch-view", Some("albums")),
            json!({"view": "albums"}),
        );
        // No numeric coercion — strings stay strings so the server's view
        // parser surfaces the proper "unknown view" error.
        assert_eq!(
            build_ipc_cli_args("switch-view", Some("not-a-view")),
            json!({"view": "not-a-view"}),
        );
    }

    #[test]
    fn switch_view_with_no_positional_yields_empty_args() {
        assert_eq!(build_ipc_cli_args("switch-view", None), json!({}));
    }

    #[test]
    fn rate_forwards_positional_as_delta_string() {
        assert_eq!(
            build_ipc_cli_args("rate", Some("+1")),
            json!({"delta": "+1"}),
        );
        assert_eq!(build_ipc_cli_args("rate", Some("3")), json!({"delta": "3"}),);
        // Garbage is forwarded verbatim — server-side parser owns the
        // precise error message.
        assert_eq!(
            build_ipc_cli_args("rate", Some("loud")),
            json!({"delta": "loud"}),
        );
    }
}

#[cfg(test)]
mod second_launch_tests {
    use std::{cell::Cell, path::PathBuf};

    use nokkvi_ipc::IpcResponse;
    use serde_json::json;

    use super::{
        LaunchLock, SOCKET_WAIT_POLLS, SecondLaunch, running_instance_predates_show,
        second_launch_action,
    };

    fn argv(args: &[&str]) -> Vec<String> {
        args.iter().map(|a| (*a).to_string()).collect()
    }

    fn sock() -> PathBuf {
        PathBuf::from("/run/user/1000/nokkvi-4242.sock")
    }

    /// Decide with a probe that finds the socket from its `appears_on`-th
    /// call (1-based; `None` = never) and a pause that only counts. Returns
    /// the decision, the probe count and the pause count.
    fn decide(
        args: &[&str],
        lock: LaunchLock,
        appears_on: Option<u32>,
    ) -> (SecondLaunch, u32, u32) {
        decide_with(args, lock, appears_on, None)
    }

    /// [`decide`], plus a lock that the winner releases (it exited or
    /// crashed) from the `frees_on`-th retry on.
    fn decide_with(
        args: &[&str],
        lock: LaunchLock,
        appears_on: Option<u32>,
        frees_on: Option<u32>,
    ) -> (SecondLaunch, u32, u32) {
        let probes = Cell::new(0u32);
        let pauses = Cell::new(0u32);
        let retries = Cell::new(0u32);
        let action = second_launch_action(
            &argv(args),
            lock,
            || {
                probes.set(probes.get() + 1);
                appears_on.filter(|&n| probes.get() >= n).map(|_| sock())
            },
            || pauses.set(pauses.get() + 1),
            || {
                retries.set(retries.get() + 1);
                frees_on.is_some_and(|n| retries.get() >= n)
            },
        );
        (action, probes.get(), pauses.get())
    }

    #[test]
    fn bare_launch_with_a_live_instance_forwards_show() {
        // The `.desktop` `Exec=nokkvi`, `uwsm app -- nokkvi` and `cargo run`
        // all arrive as argc == 1. Won + a live socket = an instance that
        // predates the lock (a binary upgraded under it).
        for lock in [LaunchLock::Won, LaunchLock::Unavailable] {
            assert_eq!(
                decide(&["nokkvi"], lock, Some(1)),
                (SecondLaunch::ForwardShow(sock()), 1, 0),
                "the hand-off goes to the socket the probe found ({lock:?})"
            );
        }
    }

    #[test]
    fn bare_launch_that_wins_the_lock_without_an_instance_boots() {
        for lock in [LaunchLock::Won, LaunchLock::Unavailable] {
            assert_eq!(
                decide(&["nokkvi"], lock, None),
                (SecondLaunch::Boot, 1, 0),
                "{lock:?}"
            );
        }
    }

    #[test]
    fn unknown_args_with_a_live_instance_refuse() {
        // A typo like `nokkvi nexxt` must never quietly show the window.
        for args in [["nokkvi", "haha"], ["nokkvi", "--foo"]] {
            for lock in [LaunchLock::Won, LaunchLock::Lost, LaunchLock::Unavailable] {
                assert_eq!(
                    decide(&args, lock, Some(1)),
                    (SecondLaunch::Refuse(sock()), 1, 0),
                    "{args:?} {lock:?}"
                );
            }
        }
    }

    #[test]
    fn unknown_args_without_an_instance_boot() {
        // Today's behaviour: with nothing running, stray args start the app.
        for args in [["nokkvi", "haha"], ["nokkvi", "--foo"]] {
            assert_eq!(
                decide(&args, LaunchLock::Won, None),
                (SecondLaunch::Boot, 1, 0),
                "{args:?}"
            );
        }
    }

    #[test]
    fn a_bare_launch_that_loses_the_lock_waits_for_the_socket_then_forwards_show() {
        assert_eq!(
            decide(&["nokkvi"], LaunchLock::Lost, Some(4)),
            (SecondLaunch::ForwardShow(sock()), 4, 3),
            "three 100 ms pauses, then the socket is there"
        );
    }

    /// The double click: the first launch is still booting, its socket not yet
    /// bound. Booting here is what opened two windows.
    #[test]
    fn a_bare_launch_that_loses_the_lock_refuses_once_the_wait_runs_out() {
        let polls = u32::try_from(SOCKET_WAIT_POLLS).expect("small");
        assert_eq!(polls, 150, "15 s at one probe per 100 ms");
        assert_eq!(
            decide(&["nokkvi"], LaunchLock::Lost, None),
            (SecondLaunch::RefuseStarting, polls + 1, polls)
        );
    }

    #[test]
    fn a_waiting_launch_boots_once_the_winner_lets_go_without_a_socket() {
        // The winner crashed mid-boot, or quit after its socket went away:
        // nothing runs, so the waiting launch takes the lock and boots
        // instead of refusing after 15 s.
        assert_eq!(
            decide_with(&["nokkvi"], LaunchLock::Lost, None, Some(3)),
            (SecondLaunch::Boot, 4, 3),
            "the first probe, then three pause-probe-retry rounds"
        );
    }

    #[test]
    fn a_socket_that_answers_wins_over_a_freed_lock() {
        assert_eq!(
            decide_with(&["nokkvi"], LaunchLock::Lost, Some(2), Some(1)),
            (SecondLaunch::ForwardShow(sock()), 2, 1)
        );
    }

    #[test]
    fn args_while_another_launch_boots_refuse_without_waiting() {
        // The answer is a refusal either way, so it never sits out the wait.
        assert_eq!(
            decide(&["nokkvi", "haha"], LaunchLock::Lost, None),
            (SecondLaunch::RefuseStarting, 1, 0)
        );
    }

    #[test]
    fn an_instance_without_the_show_verb_is_detected() {
        // A binary upgraded under a running older instance: its dispatcher
        // answers `unknown_command`, and the bare launch falls back to the
        // old "already running" refusal instead of echoing a verb the user
        // never typed.
        let old_instance = IpcResponse::err(1, "unknown_command", "unknown command: show");
        assert!(running_instance_predates_show(&old_instance));
    }

    #[test]
    fn a_show_answer_or_another_error_is_not_an_old_instance() {
        let shown = IpcResponse::ok(1, Some(json!({ "window": "opened" })));
        assert!(!running_instance_predates_show(&shown));
        let other = IpcResponse::err(1, "invalid_args", "boom");
        assert!(!running_instance_predates_show(&other));
    }
}

#[cfg(test)]
mod view_metadata_tests {
    use nokkvi_data::{
        services::settings_tables::general::build_general_tab_settings_items,
        types::{
            setting_item::SettingsEntry, setting_value::SettingValue,
            settings_data::GeneralSettingsData,
        },
    };

    use super::View;

    #[test]
    fn start_view_names_round_trip_through_from_start_view_name() {
        for view in View::ALL.iter().copied() {
            if let Some(name) = view.start_view_option() {
                assert_eq!(
                    View::from_start_view_name(name),
                    Some(view),
                    "start-view name {name:?} must round-trip to {view:?}"
                );
            }
        }
    }

    #[test]
    fn from_start_view_name_rejects_ineligible_and_unknown_names() {
        for name in ["Radios", "Settings", "PlaylistEditor", "garbage", ""] {
            assert_eq!(
                View::from_start_view_name(name),
                None,
                "{name:?} must not resolve to a start view"
            );
        }
    }

    /// Drift guard: the start-view dropdown options live in the iced-free
    /// data crate (`data/src/services/settings_tables/general.rs`), which
    /// cannot reference `View` — this test is the only sync net between the
    /// two lists. Set-equality, not order: the table is Queue-first while
    /// `View::ALL` is Albums-first, so order is presentation, not contract.
    #[test]
    fn settings_table_start_view_options_match_view_metadata() {
        let entries = build_general_tab_settings_items(&GeneralSettingsData::default());
        let options = entries
            .iter()
            .find_map(|e| match e {
                SettingsEntry::Item(item) if item.key.as_ref() == "general.start_view" => {
                    match &item.value {
                        SettingValue::Enum { options, .. } => Some(options.clone()),
                        _ => None,
                    }
                }
                _ => None,
            })
            .expect("settings table must expose a general.start_view Enum entry");

        let eligible: Vec<&'static str> = View::ALL
            .iter()
            .filter_map(|v| v.start_view_option())
            .collect();

        assert_eq!(
            options.len(),
            eligible.len(),
            "start-view dropdown {options:?} and View metadata {eligible:?} disagree in size"
        );
        for name in &eligible {
            assert!(
                options.contains(name),
                "{name:?} is start-view eligible per View::start_view_option but missing \
                 from the settings-table options"
            );
        }
        for name in &options {
            assert!(
                eligible.contains(name),
                "settings table offers {name:?} but no View claims it via start_view_option"
            );
        }
    }
}
