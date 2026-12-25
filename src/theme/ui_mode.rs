//! Runtime-togglable UI mode flags — the consolidated `UI_MODE` atomics and
//! their typed accessors (track-info strip, nav layout, slot rows, artwork
//! column, toolbar auto-hide, mini-player chrome).

use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, Ordering};

use nokkvi_data::types::player_settings::{RoundedMode, TrackInfoDisplay};
use tracing::debug;

use crate::atomic_u8_enum::{AtomicU8Enum, atomic_u8_enum};

// ============================================================================
// UI Mode Flags (grouped to avoid scattered statics)
// ============================================================================

/// All runtime-togglable UI mode flags, consolidated into one struct.
/// Each flag uses interior atomics for thread-safe lock-free access.
pub(super) struct UiModeFlags {
    /// Light/dark theme toggle
    pub(super) light_mode: AtomicBool,
    /// Rounded corner borders — tri-state (Off / On / PlayerOnly). Backed
    /// by `AtomicU8` via the `atomic_u8_enum!` impl on `RoundedMode`.
    pub(super) rounded_mode: AtomicU8,
    /// Track info display mode (`TrackInfoDisplay` discriminant)
    pub(super) track_info_display: AtomicU8,
    /// Whether a pane of the layout draws the metadata strip right now, so
    /// no bar carries it (see [`strip_in_pane`])
    pub(super) strip_in_pane: AtomicBool,
    /// The player bar's shape (`PlayerBarStyle` discriminant)
    pub(super) player_bar_style: AtomicU8,
    /// Whether a pane of the layout draws the seek bar right now, so the
    /// player bar carries none (see [`seek_in_pane`])
    pub(super) seek_in_pane: AtomicBool,
    /// What the player does at its dock right now (`PlayerDock`
    /// discriminant, see [`player_dock`])
    #[cfg_attr(
        test,
        expect(dead_code, reason = "the test build keeps the flag per thread")
    )]
    pub(super) player_dock: AtomicU8,
    /// Navigation layout (`NavLayout` discriminant: Top / Side / None)
    pub(super) nav_layout: AtomicU8,
    /// Whether a pane of the layout draws the navigation right now, so no
    /// docked bar does (see [`nav_in_pane`])
    pub(super) nav_in_pane: AtomicBool,
    /// Whether the top bar is the one line it shares with a list's toolbar
    /// right now (see [`nav_on_line`])
    #[cfg_attr(
        test,
        expect(dead_code, reason = "the test build keeps the flag per thread")
    )]
    pub(super) nav_on_line: AtomicBool,
    /// Navigation display (`NavDisplayMode` discriminant)
    pub(super) nav_display_mode: AtomicU8,
    /// Target row height for slot lists (`SlotRowHeight` discriminant)
    pub(super) slot_row_height: AtomicU8,
    /// Whether the opacity gradient on non-center slots is enabled
    pub(super) opacity_gradient: AtomicBool,
    /// Whether clickable text links in slot list items are enabled
    pub(super) slot_text_links: AtomicBool,
    /// How the slot-list scrollbar is shown (`ScrollbarVisibility` discriminant:
    /// OnHover / Always / Hidden)
    pub(super) scrollbar_visibility: AtomicU8,
    /// Which icon family the UI renders (`IconSet` discriminant: Lucide / Phosphor)
    pub(super) icon_set: AtomicU8,
    /// Whether volume sliders are displayed horizontally in the player bar
    pub(super) horizontal_volume: AtomicBool,
    /// Whether the view-header toolbar auto-hides to a thin line until hovered
    pub(super) autohide_toolbar: AtomicBool,
    /// Collapsed auto-hide toolbar height in px (user-configurable)
    pub(super) autohide_toolbar_height: AtomicU8,
    /// Whether the collapsed auto-hide toolbar shows a centered accent grip bar
    pub(super) autohide_toolbar_grip: AtomicBool,
    /// What the collapsed auto-hide toolbar shows (Hairline / Hidden / Count strip)
    pub(super) autohide_collapsed_appearance: AtomicU8,
    /// The view-header toolbar's size (Full / Compact)
    pub(super) toolbar_style: AtomicU8,
    /// Whether the mini-player bar shows the volume slider (mini-player mode only)
    pub(super) mini_player_show_volume: AtomicBool,
    /// Whether the mini-player bar shows the mode toggles / kebab menu
    /// (mini-player mode only)
    pub(super) mini_player_show_modes: AtomicBool,
    /// Whether the mini-player bar shows the cover beside the title
    /// (mini-player mode only)
    pub(super) mini_player_show_artwork: AtomicBool,
    /// Seek bar look in every strip mode except MiniPlayer (`SeekbarStyle`
    /// discriminant)
    pub(super) seekbar_style: AtomicU8,
    /// Seek bar look in MiniPlayer mode (`SeekbarStyle` discriminant)
    pub(super) mini_player_seekbar_style: AtomicU8,
    /// Whether the title field is shown in the track info strip
    pub(super) strip_show_title: AtomicBool,
    /// Whether the artist field is shown in the track info strip
    pub(super) strip_show_artist: AtomicBool,
    /// Whether the album field is shown in the track info strip
    pub(super) strip_show_album: AtomicBool,
    /// Whether format info (codec/kHz/kbps) is shown in the track info strip
    pub(super) strip_show_format_info: AtomicBool,
    /// Whether the metastrip renders artist/album/title as a single shared
    /// scrolling unit with one set of bookends.
    pub(super) strip_merged_mode: AtomicBool,
    /// Strip click action (`StripClickAction` discriminant)
    pub(super) strip_click_action: AtomicU8,
    /// Whether `title:` / `artist:` / `album:` labels are prepended to fields
    pub(super) strip_show_labels: AtomicBool,
    /// Strip merged-mode separator (`StripSeparator` discriminant)
    pub(super) strip_separator: AtomicU8,
    /// Whether the metadata text overlay is rendered on the large artwork in Albums view
    pub(super) albums_artwork_overlay: AtomicBool,
    /// Whether the metadata text overlay is rendered on the large artwork in Artists view
    pub(super) artists_artwork_overlay: AtomicBool,
    /// Whether the metadata text overlay is rendered on the large artwork in Songs view
    pub(super) songs_artwork_overlay: AtomicBool,
    /// Whether the metadata text overlay is rendered on the large artwork in Playlists view
    pub(super) playlists_artwork_overlay: AtomicBool,
    /// Artwork column display mode (`ArtworkColumnMode` discriminant)
    pub(super) artwork_column_mode: AtomicU8,
    /// Artwork stretch fit when column mode is AlwaysStretched or
    /// AlwaysVerticalStretched (`ArtworkStretchFit` discriminant)
    pub(super) artwork_column_stretch_fit: AtomicU8,
    /// Cover picture or black backdrop on the now-playing panels
    /// (`ArtworkCover` discriminant)
    pub(super) artwork_cover: AtomicU8,
    /// How a pane layout's Cover and Now Playing panes size the cover
    /// (`CoverPaneFit` discriminant)
    pub(super) cover_pane_fit: AtomicU8,
    /// How Theater Mode sizes the cover (`CoverPaneFit` discriminant)
    pub(super) theater_cover_fit: AtomicU8,
    /// Whether a Native Shape cover's edges stretch across the backdrop
    pub(super) cover_extend_edges: AtomicBool,
    /// Which cover a song shows (`TrackArtwork` discriminant)
    pub(super) track_artwork: AtomicU8,
    /// Artwork column width as fraction of window width (f32 bits, 0.05..=0.80)
    pub(super) artwork_column_width_pct: AtomicU32,
    /// Auto-mode max artwork size as fraction of window short axis
    /// (f32 bits, 0.30..=0.70). Read by the Auto-mode resolver in
    /// base_slot_list_layout.rs to size both the horizontal candidate and the
    /// vertical-portrait fallback.
    pub(super) artwork_auto_max_pct: AtomicU32,
    /// Always-Vertical artwork height as fraction of window height
    /// (f32 bits, 0.10..=0.80). Read by the Always-Vertical resolver branch
    /// in base_slot_list_layout.rs to size the stacked artwork.
    pub(super) artwork_vertical_height_pct: AtomicU32,
}

pub(super) static UI_MODE: UiModeFlags = UiModeFlags {
    light_mode: AtomicBool::new(false),
    // What a process holds before `apply_settings_look` runs: the launch
    // applies config.toml's look over the shipped one before the window
    // opens, and every settings load applies it again.
    rounded_mode: AtomicU8::new(RoundedMode::Off as u8),
    track_info_display: AtomicU8::new(TrackInfoDisplay::Off as u8),
    strip_in_pane: AtomicBool::new(false),
    player_bar_style: AtomicU8::new(PlayerBarStyle::Standard as u8),
    seek_in_pane: AtomicBool::new(false),
    player_dock: AtomicU8::new(PlayerDock::Bar as u8),
    nav_layout: AtomicU8::new(NavLayout::Top as u8),
    nav_in_pane: AtomicBool::new(false),
    nav_on_line: AtomicBool::new(false),
    nav_display_mode: AtomicU8::new(NavDisplayMode::TextOnly as u8),
    // What the shipped settings load, so a test's settings load changes no
    // height under another test.
    slot_row_height: AtomicU8::new(SlotRowHeight::Compact as u8),
    opacity_gradient: AtomicBool::new(true),
    slot_text_links: AtomicBool::new(false),
    scrollbar_visibility: AtomicU8::new(ScrollbarVisibility::Always as u8),
    icon_set: AtomicU8::new(IconSet::Phosphor as u8),
    horizontal_volume: AtomicBool::new(false),
    autohide_toolbar: AtomicBool::new(false),
    autohide_toolbar_height: AtomicU8::new(6),
    autohide_toolbar_grip: AtomicBool::new(true),
    autohide_collapsed_appearance: AtomicU8::new(CollapsedAppearance::Hairline as u8),
    toolbar_style: AtomicU8::new(ToolbarStyle::Compact as u8),
    mini_player_show_volume: AtomicBool::new(true),
    mini_player_show_modes: AtomicBool::new(true),
    mini_player_show_artwork: AtomicBool::new(true),
    seekbar_style: AtomicU8::new(SeekbarStyle::Classic as u8),
    mini_player_seekbar_style: AtomicU8::new(SeekbarStyle::MINI_PLAYER_DEFAULT as u8),
    strip_show_title: AtomicBool::new(true),
    strip_show_artist: AtomicBool::new(true),
    strip_show_album: AtomicBool::new(true),
    strip_show_format_info: AtomicBool::new(true),
    strip_merged_mode: AtomicBool::new(false),
    strip_click_action: AtomicU8::new(StripClickAction::GoToQueue as u8),
    strip_show_labels: AtomicBool::new(true),
    strip_separator: AtomicU8::new(StripSeparator::Slash as u8),
    albums_artwork_overlay: AtomicBool::new(true),
    artists_artwork_overlay: AtomicBool::new(true),
    songs_artwork_overlay: AtomicBool::new(true),
    playlists_artwork_overlay: AtomicBool::new(true),
    artwork_column_mode: AtomicU8::new(ArtworkColumnMode::Auto as u8),
    artwork_column_stretch_fit: AtomicU8::new(ArtworkStretchFit::Cover as u8),
    artwork_cover: AtomicU8::new(ArtworkCover::Show as u8),
    cover_pane_fit: AtomicU8::new(CoverPaneFit::Native as u8),
    theater_cover_fit: AtomicU8::new(CoverPaneFit::Native as u8),
    cover_extend_edges: AtomicBool::new(true),
    track_artwork: AtomicU8::new(TrackArtwork::AlbumCover as u8),
    // Initial values mirror the data-crate defaults in
    // `nokkvi_data::types::player_settings::artwork`. `f32::to_bits` is `const`
    // so the bit pattern is derived at compile time — no magic hex.
    artwork_column_width_pct: AtomicU32::new(
        nokkvi_data::types::player_settings::ARTWORK_COLUMN_WIDTH_PCT_DEFAULT.to_bits(),
    ),
    artwork_auto_max_pct: AtomicU32::new(
        nokkvi_data::types::player_settings::ARTWORK_AUTO_MAX_PCT_DEFAULT.to_bits(),
    ),
    artwork_vertical_height_pct: AtomicU32::new(
        nokkvi_data::types::player_settings::ARTWORK_VERTICAL_HEIGHT_PCT_DEFAULT.to_bits(),
    ),
};

atomic_u8_enum! {
    TrackInfoDisplay {
        Off,
        PlayerBar,
        PlayerBarAbove,
        TopBar,
        TopBarUnder,
        MiniPlayer,
    } default Off
}

/// Returns the current track info display mode
#[inline]
pub(crate) fn track_info_display() -> TrackInfoDisplay {
    TrackInfoDisplay::from_u8(UI_MODE.track_info_display.load(Ordering::Relaxed))
}

/// Set track info display mode (call when user changes the setting)
#[inline]
pub(crate) fn set_track_info_display(mode: TrackInfoDisplay) {
    UI_MODE
        .track_info_display
        .store(mode.to_u8(), Ordering::Relaxed);
    debug!(" Track info display changed: {}", mode);
}

/// Test shorthand for one of the six looks the bar had while the mini
/// player was a choice of the strip's place: a place sets the strip there
/// under the Standard bar, and `MiniPlayer` sets the Mini Player style with
/// no strip (what the settings loader makes of that old value). Tests that
/// walk the six, or that set one and put the old one back, use it, so each
/// call leaves both globals agreeing.
#[cfg(test)]
pub(crate) fn set_strip_or_mini(mode: TrackInfoDisplay) {
    if mode == TrackInfoDisplay::MiniPlayer {
        set_track_info_display(TrackInfoDisplay::Off);
        set_player_bar_style(PlayerBarStyle::MiniPlayer);
    } else {
        set_track_info_display(mode);
        set_player_bar_style(PlayerBarStyle::Standard);
    }
}

/// Whether a pane of the layout draws the metadata strip right now (the
/// Metadata Strip panel, ui-layout-bars.md). The strip is drawn in one place,
/// so while this is set no bar carries it, whatever the strip mode says: the
/// three predicates below all answer "no strip here", and the bars' heights
/// follow them.
#[inline]
pub(crate) fn strip_in_pane() -> bool {
    UI_MODE.strip_in_pane.load(Ordering::Relaxed)
}

/// Say whether a pane draws the metadata strip. `Nokkvi::sync_strip_host`
/// says it: it knows when the panel's pane is on screen. `player_pane_least`
/// tries a layout and puts it back.
#[inline]
pub(crate) fn set_strip_in_pane(in_pane: bool) {
    UI_MODE.strip_in_pane.store(in_pane, Ordering::Relaxed);
}

/// Whether a pane of the pane layout draws the seek bar right now (its Seek
/// Bar panel is on screen). The seek bar is drawn in one place, so the player
/// bar then carries none: its row keeps the transport and the modes, and the
/// mini player loses the scrub row and its height
/// (`widgets::player_bar::player_bar_height`).
#[inline]
pub(crate) fn seek_in_pane() -> bool {
    UI_MODE.seek_in_pane.load(Ordering::Relaxed)
}

/// Say whether a pane draws the seek bar. `Nokkvi::sync_seek_host` says it: it
/// knows when the panel's pane is on screen. `player_pane_least` tries a layout
/// and puts it back.
#[inline]
pub(crate) fn set_seek_in_pane(in_pane: bool) {
    UI_MODE.seek_in_pane.store(in_pane, Ordering::Relaxed);
}

/// What the docked player is drawn as (`Nokkvi::docked_face`): what a window
/// edge, or an edge of a pane, keeps room for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PlayerFace {
    /// The player bar, or the Mini Player.
    Bar,
    /// The Now Playing card, in a band of its own along the edge
    /// (`widgets::cover_card::DOCK_BAND`).
    Card,
    /// The same in a window too low for that: the short card, in a band half
    /// as high (`widgets::cover_card::SHORT_DOCK_BAND`).
    ShortCard,
}

/// What the player does at its dock right now (`Nokkvi::player_dock`): its
/// face there, or lifted off it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PlayerDock {
    /// The player bar is docked.
    Bar,
    /// The Now Playing card is.
    Card,
    /// The short one is.
    ShortCard,
    /// Over the Cover lifted the player off its dock: it takes no room from
    /// the content area and is drawn over a cover.
    Lifted,
}

atomic_u8_enum! {
    PlayerDock {
        Bar,
        Card,
        ShortCard,
        Lifted,
    } default Bar
}

/// What the player does at its dock right now. The room every page keeps for
/// it (`widgets::player_bar::player_bar_reserve`) and the metadata strip it
/// carries ([`player_bar_strip_edge`]) follow it.
///
/// The test build keeps it per thread (each test runs on its own): a test
/// that lifts the bar changes every page's room, and the suite's slot-count
/// tests read that room while the Over the Cover tests run beside them.
#[cfg(not(test))]
#[inline]
pub(crate) fn player_dock() -> PlayerDock {
    PlayerDock::from_u8(UI_MODE.player_dock.load(Ordering::Relaxed))
}

/// Say what the player does at its dock. `Nokkvi::sync_bar_host` is the one
/// caller.
#[cfg(not(test))]
#[inline]
pub(crate) fn set_player_dock(dock: PlayerDock) {
    UI_MODE.player_dock.store(dock.to_u8(), Ordering::Relaxed);
}

#[cfg(test)]
thread_local! {
    static PLAYER_DOCK: std::cell::Cell<PlayerDock> =
        const { std::cell::Cell::new(PlayerDock::Bar) };
}

/// [`player_dock`], per test thread.
#[cfg(test)]
pub(crate) fn player_dock() -> PlayerDock {
    PLAYER_DOCK.with(std::cell::Cell::get)
}

/// [`set_player_dock`], per test thread.
#[cfg(test)]
pub(crate) fn set_player_dock(dock: PlayerDock) {
    PLAYER_DOCK.with(|kept| kept.set(dock));
}

/// The edge of the player bar the strip mode puts the metadata strip on,
/// whether or not a pane has taken the strip from the bar. The pane layout
/// sizes its grid by this (the strip's height comes off the bar while the
/// panes are drawn); everything that draws asks [`player_bar_strip_edge`].
#[inline]
pub(crate) fn player_bar_strip_mode_edge() -> Option<PlayerBarStripEdge> {
    // The mini player names the song itself: it carries no strip, whatever
    // the strip's place says.
    if is_mini_player() {
        return None;
    }
    match track_info_display() {
        TrackInfoDisplay::PlayerBar => Some(PlayerBarStripEdge::Below),
        TrackInfoDisplay::PlayerBarAbove => Some(PlayerBarStripEdge::Above),
        TrackInfoDisplay::Off
        | TrackInfoDisplay::TopBar
        | TrackInfoDisplay::TopBarUnder
        // Read only: the settings loader turns it into the Mini Player bar
        // style and no strip (`settle_player_bar_style`).
        | TrackInfoDisplay::MiniPlayer => None,
    }
}

/// Whether the strip mode puts a strip row in the top chrome (under the top
/// nav bar, or above the content where there is none), whether or not a
/// pane has taken the strip, for a navigation that is the top bar
/// (`top_nav`) or is not. The grid-side twin of [`show_top_bar_strip`] and
/// [`show_top_bar_under_strip`]: the pane grid is measured with the strip
/// host and the navigation it will have once it is drawn
/// (`Nokkvi::grid_nav_layout`), never with what is drawn right now.
#[inline]
pub(crate) fn top_strip_row_mode(top_nav: bool) -> bool {
    match track_info_display() {
        TrackInfoDisplay::TopBarUnder => true,
        TrackInfoDisplay::TopBar => !top_nav,
        TrackInfoDisplay::Off
        | TrackInfoDisplay::PlayerBar
        | TrackInfoDisplay::PlayerBarAbove
        // Read only, as above.
        | TrackInfoDisplay::MiniPlayer => false,
    }
}

/// Which edge of the player bar's control row carries the metadata strip.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PlayerBarStripEdge {
    /// `TrackInfoDisplay::PlayerBarAbove`: between the page and the controls.
    Above,
    /// `TrackInfoDisplay::PlayerBar`: under the controls, on the window's
    /// bottom edge.
    Below,
}

/// The edge of the player bar's control row the metadata strip docks on, or
/// `None` when the player bar carries no strip: the active strip mode puts
/// none there, or a pane of the layout draws the strip ([`strip_in_pane`]).
///
/// **Single source of truth** — the match (in
/// [`player_bar_strip_mode_edge`]) is exhaustive, so a new
/// `TrackInfoDisplay` variant has to say whether the player bar carries it.
///
/// A lifted bar ([`PlayerDock::Lifted`]) names the song it plays over a
/// cover: the Standard bar carries the strip above its controls whatever the
/// strip mode says, unless the strip is drawn elsewhere on screen (a Metadata
/// Strip pane, or the top chrome's strip row). The mini player names it
/// itself, and so does the Now Playing card at the dock.
#[inline]
pub(crate) fn player_bar_strip_edge() -> Option<PlayerBarStripEdge> {
    match player_dock() {
        PlayerDock::Bar => docked_player_bar_strip_edge(),
        PlayerDock::Card | PlayerDock::ShortCard => None,
        PlayerDock::Lifted => lifted_player_bar_strip_edge(),
    }
}

/// The edge [`player_bar_strip_edge`] answers for the bar docked, whether or
/// not it is lifted right now: what the pane grid measures the bar with.
#[inline]
pub(crate) fn docked_player_bar_strip_edge() -> Option<PlayerBarStripEdge> {
    if strip_in_pane() {
        return None;
    }
    player_bar_strip_mode_edge()
}

/// The strip edge of a lifted bar (see [`player_bar_strip_edge`]).
#[inline]
pub(crate) fn lifted_player_bar_strip_edge() -> Option<PlayerBarStripEdge> {
    if strip_in_pane() || is_mini_player() {
        return None;
    }
    match track_info_display() {
        // The top chrome's strip row (or the strip inline in the top bar)
        // names the song already: the strip is drawn in one place.
        TrackInfoDisplay::TopBar | TrackInfoDisplay::TopBarUnder => None,
        TrackInfoDisplay::Off
        | TrackInfoDisplay::PlayerBar
        | TrackInfoDisplay::PlayerBarAbove
        // Read only, as above.
        | TrackInfoDisplay::MiniPlayer => Some(PlayerBarStripEdge::Above),
    }
}

/// Whether the lifted bar names what plays: the mini player always does, the
/// bar while it carries the strip ([`lifted_player_bar_strip_edge`]). A song
/// that changes by itself brings the lifted bar up only then.
#[inline]
pub(crate) fn lifted_bar_names_song() -> bool {
    is_mini_player() || lifted_player_bar_strip_edge().is_some()
}

/// Whether the player bar carries the metadata strip, on either edge of its
/// control row (see [`player_bar_strip_edge`]).
///
/// **Single source of truth** — use this instead of ad-hoc compound checks.
#[inline]
pub(crate) fn show_player_bar_strip() -> bool {
    player_bar_strip_edge().is_some()
}

/// Whether the top bar track info strip should be rendered above content.
///
/// True when the active strip mode renders a strip above the main content in
/// side-nav or none-nav layouts. Both `TopBar` and `TopBarUnder` map to the
/// same above-content position there — they only diverge in top-nav layout
/// (where `TopBar` lives inline in the nav row and `TopBarUnder` becomes its
/// own row below the nav — see [`show_top_bar_under_strip`]).
///
/// **Single source of truth** — use this instead of ad-hoc compound checks.
#[inline]
pub(crate) fn show_top_bar_strip() -> bool {
    matches!(
        track_info_display(),
        TrackInfoDisplay::TopBar | TrackInfoDisplay::TopBarUnder,
    ) && !is_top_nav()
        && !strip_in_pane()
}

/// Whether the player-bar-styled metadata strip should be rendered directly
/// beneath the top nav bar.
///
/// True when `TrackInfoDisplay::TopBarUnder` AND top-nav layout are both
/// active. The other layouts route through [`show_top_bar_strip`] instead.
#[inline]
pub(crate) fn show_top_bar_under_strip() -> bool {
    track_info_display() == TrackInfoDisplay::TopBarUnder && is_top_nav() && !strip_in_pane()
}

// ============================================================================
// Nav Layout Control
// ============================================================================

use nokkvi_data::types::player_settings::{NavDisplayMode, NavLayout};

atomic_u8_enum! {
    NavLayout {
        Top,
        Side,
        None,
    } default Top
}

/// Returns true if the sidebar is drawn: the Nav Layout setting says Side
/// and no pane of the layout draws the navigation ([`nav_in_pane`]).
#[inline]
pub(crate) fn is_side_nav() -> bool {
    nav_layout() == NavLayout::Side && !nav_in_pane()
}

/// Returns true if no navigation bar is drawn: the Nav Layout setting says
/// None (the minimalist layout), or a pane of the layout draws the
/// navigation ([`nav_in_pane`]).
#[inline]
pub(crate) fn is_none_nav() -> bool {
    nav_layout() == NavLayout::None || nav_in_pane()
}

/// Returns true if the top bar is drawn: the Nav Layout setting says Top
/// (the default) and no pane of the layout draws the navigation
/// ([`nav_in_pane`]).
#[inline]
pub(crate) fn is_top_nav() -> bool {
    nav_layout() == NavLayout::Top && !nav_in_pane()
}

/// The Nav Layout SETTING, whatever is drawn. Bytes round-trip through
/// `NavLayout::from_u8` (unknown bytes fall back to `Top`, the declared
/// default; see the `atomic_u8_enum!` macro's defensive-fallback contract).
///
/// What is drawn asks `is_top_nav()` / `is_side_nav()` / `is_none_nav()`,
/// which a Navigation pane on screen overrides. This reader is for what
/// names the setting itself (the Settings row, the layout editor's
/// Navigation choices), for the pane grid's own measure
/// (`Nokkvi::grid_nav_layout`, which must not depend on whether the panes
/// are drawn), and for chrome-math tests saving and restoring it in a
/// single hop.
#[inline]
pub(crate) fn nav_layout() -> NavLayout {
    NavLayout::from_u8(UI_MODE.nav_layout.load(Ordering::Relaxed))
}

/// Set the navigation layout from a NavLayout enum value
#[inline]
pub(crate) fn set_nav_layout(layout: NavLayout) {
    UI_MODE.nav_layout.store(layout.to_u8(), Ordering::Relaxed);
    debug!(" Nav layout changed: nav_layout={}", layout);
}

/// Whether a pane of the pane layout draws the navigation right now (its
/// Navigation panel is on screen, ui-layout-bars.md). The navigation is drawn
/// in one place, so the top bar and the sidebar are then gone whatever the Nav
/// Layout setting says: `is_top_nav()` and `is_side_nav()` answer no and
/// `is_none_nav()` yes, and everything built on them follows.
#[inline]
pub(crate) fn nav_in_pane() -> bool {
    UI_MODE.nav_in_pane.load(Ordering::Relaxed)
}

/// Say whether a pane draws the navigation. `Nokkvi::sync_nav_host` is the
/// one caller: it knows when the panel's pane is on screen.
#[inline]
pub(crate) fn set_nav_in_pane(in_pane: bool) {
    UI_MODE.nav_in_pane.store(in_pane, Ordering::Relaxed);
}

/// Whether the top bar is drawn as one line with the toolbar of the list
/// under it (One Strip), so it is as tall as that line and the list draws no
/// header of its own. What is drawn right now: the pane grid is measured with
/// `Nokkvi::grid_line_pane`.
///
/// Like [`player_dock`], a test build keeps the flag per thread: it changes
/// the height every page is sized by, and the tests run side by side.
#[cfg(not(test))]
#[inline]
pub(crate) fn nav_on_line() -> bool {
    UI_MODE.nav_on_line.load(Ordering::Relaxed)
}

/// Say whether the top bar is that line. `Nokkvi::sync_nav_line` is the one
/// caller.
#[cfg(not(test))]
#[inline]
pub(crate) fn set_nav_on_line(on_line: bool) {
    UI_MODE.nav_on_line.store(on_line, Ordering::Relaxed);
}

#[cfg(test)]
thread_local! {
    static NAV_ON_LINE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// [`nav_on_line`], per test thread.
#[cfg(test)]
pub(crate) fn nav_on_line() -> bool {
    NAV_ON_LINE.with(std::cell::Cell::get)
}

/// [`set_nav_on_line`], per test thread.
#[cfg(test)]
pub(crate) fn set_nav_on_line(on_line: bool) {
    NAV_ON_LINE.with(|flag| flag.set(on_line));
}

// ============================================================================
// Nav Display Mode Control
// ============================================================================

atomic_u8_enum! {
    NavDisplayMode {
        TextOnly,
        TextAndIcons,
        IconsOnly,
    } default TextOnly
}

/// Get the current navigation display mode
#[inline]
pub(crate) fn nav_display_mode() -> NavDisplayMode {
    NavDisplayMode::from_u8(UI_MODE.nav_display_mode.load(Ordering::Relaxed))
}

/// Set the navigation display mode from a NavDisplayMode enum value
#[inline]
pub(crate) fn set_nav_display_mode(mode: NavDisplayMode) {
    UI_MODE
        .nav_display_mode
        .store(mode.to_u8(), Ordering::Relaxed);
    debug!(" Nav display mode changed: nav_display_mode={}", mode);
}

// ============================================================================
// Slot Row Height Control
// ============================================================================

/// Get the current target row height for slot lists (in pixels)
#[inline]
pub(crate) fn slot_row_height() -> f32 {
    let variant = slot_row_height_variant();
    variant.to_pixels() as f32
}

use nokkvi_data::types::player_settings::SlotRowHeight;

atomic_u8_enum! {
    SlotRowHeight {
        Compact,
        Default,
        Comfortable,
        Spacious,
    } default Default
}

/// Get the current slot row height enum variant
#[inline]
pub(crate) fn slot_row_height_variant() -> SlotRowHeight {
    SlotRowHeight::from_u8(UI_MODE.slot_row_height.load(Ordering::Relaxed))
}

/// Set the target row height for slot lists
#[inline]
pub(crate) fn set_slot_row_height(height: SlotRowHeight) {
    UI_MODE
        .slot_row_height
        .store(height.to_u8(), Ordering::Relaxed);
    debug!(
        " Slot row height changed: {} ({}px)",
        height.as_label(),
        height.to_pixels()
    );
}

// ============================================================================
// Opacity Gradient Control
// ============================================================================

/// Returns true if the distance-based opacity gradient is enabled on slot lists
#[inline]
pub(crate) fn is_opacity_gradient() -> bool {
    UI_MODE.opacity_gradient.load(Ordering::Relaxed)
}

/// Set opacity gradient state (call when user toggles the setting)
#[inline]
pub(crate) fn set_opacity_gradient(enabled: bool) {
    UI_MODE.opacity_gradient.store(enabled, Ordering::Relaxed);
    debug!(" Opacity gradient changed: opacity_gradient={}", enabled);
}

// ============================================================================
// Clickable Text Links Control
// ============================================================================

/// Returns true if clickable text links in slot list items are enabled
#[inline]
pub(crate) fn is_slot_text_links() -> bool {
    UI_MODE.slot_text_links.load(Ordering::Relaxed)
}

/// Set slot text links state (call when user toggles the setting)
#[inline]
pub(crate) fn set_slot_text_links(enabled: bool) {
    UI_MODE.slot_text_links.store(enabled, Ordering::Relaxed);
    debug!(" Slot text links changed: slot_text_links={}", enabled);
}

// ============================================================================
// Horizontal Volume Control
// ============================================================================

/// Returns true if horizontal volume sliders are enabled in the player bar
#[inline]
pub(crate) fn is_horizontal_volume() -> bool {
    UI_MODE.horizontal_volume.load(Ordering::Relaxed)
}

/// Set horizontal volume slider mode (call when user toggles the setting)
#[inline]
pub(crate) fn set_horizontal_volume(enabled: bool) {
    UI_MODE.horizontal_volume.store(enabled, Ordering::Relaxed);
    debug!(" Horizontal volume changed: horizontal_volume={}", enabled);
}

/// Returns true if the view-header toolbar auto-hides until hovered / shortcut
#[inline]
pub(crate) fn is_autohide_toolbar() -> bool {
    UI_MODE.autohide_toolbar.load(Ordering::Relaxed)
}

/// Set view-header toolbar auto-hide mode (call when user toggles the setting)
#[inline]
pub(crate) fn set_autohide_toolbar(enabled: bool) {
    UI_MODE.autohide_toolbar.store(enabled, Ordering::Relaxed);
    debug!(" Autohide toolbar changed: autohide_toolbar={}", enabled);
}

/// Collapsed auto-hide toolbar height in px (user-configurable).
#[inline]
pub(crate) fn autohide_toolbar_height_px() -> u8 {
    UI_MODE.autohide_toolbar_height.load(Ordering::Relaxed)
}

/// Set the collapsed auto-hide toolbar height in px.
#[inline]
pub(crate) fn set_autohide_toolbar_height_px(px: u8) {
    UI_MODE.autohide_toolbar_height.store(px, Ordering::Relaxed);
}

/// Returns true if the collapsed auto-hide toolbar shows its accent grip bar.
#[inline]
pub(crate) fn is_autohide_toolbar_grip() -> bool {
    UI_MODE.autohide_toolbar_grip.load(Ordering::Relaxed)
}

/// Set whether the collapsed auto-hide toolbar shows its accent grip bar.
#[inline]
pub(crate) fn set_autohide_toolbar_grip(enabled: bool) {
    UI_MODE
        .autohide_toolbar_grip
        .store(enabled, Ordering::Relaxed);
}

use nokkvi_data::types::player_settings::CollapsedAppearance;

atomic_u8_enum! {
    CollapsedAppearance {
        Hairline,
        Hidden,
        CountStrip,
    } default Hairline
}

/// What the collapsed auto-hide toolbar shows (Hairline / Hidden / Count strip).
#[inline]
pub(crate) fn autohide_collapsed_appearance() -> CollapsedAppearance {
    CollapsedAppearance::from_u8(
        UI_MODE
            .autohide_collapsed_appearance
            .load(Ordering::Relaxed),
    )
}

/// Set the collapsed auto-hide toolbar appearance.
#[inline]
pub(crate) fn set_autohide_collapsed_appearance(mode: CollapsedAppearance) {
    UI_MODE
        .autohide_collapsed_appearance
        .store(mode.to_u8(), Ordering::Relaxed);
}

use nokkvi_data::types::player_settings::ToolbarStyle;

atomic_u8_enum! {
    ToolbarStyle {
        Full,
        Compact,
    } default Compact
}

/// Whether every view header is the one-line Compact toolbar: a strip of
/// fixed height that carries the controls itself, so nothing collapses or
/// reveals and Auto-hide does not apply.
#[inline]
pub(crate) fn is_toolbar_compact() -> bool {
    ToolbarStyle::from_u8(UI_MODE.toolbar_style.load(Ordering::Relaxed)) == ToolbarStyle::Compact
}

/// The view-header toolbar's size.
#[inline]
pub(crate) fn toolbar_style() -> ToolbarStyle {
    ToolbarStyle::from_u8(UI_MODE.toolbar_style.load(Ordering::Relaxed))
}

/// Set the view-header toolbar's size.
#[inline]
pub(crate) fn set_toolbar_style(style: ToolbarStyle) {
    UI_MODE
        .toolbar_style
        .store(style.to_u8(), Ordering::Relaxed);
}

use nokkvi_data::types::player_settings::ScrollbarVisibility;

atomic_u8_enum! {
    ScrollbarVisibility {
        OnHover,
        Always,
        Hidden,
    } default Always
}

/// How the slot-list scrollbar is shown (OnHover / Always / Hidden). Read by
/// `wrap_with_scroll_indicator` + `ScrollbarOverlay` at draw time.
#[inline]
pub(crate) fn scrollbar_visibility() -> ScrollbarVisibility {
    ScrollbarVisibility::from_u8(UI_MODE.scrollbar_visibility.load(Ordering::Relaxed))
}

/// Set the slot-list scrollbar visibility mode.
#[inline]
pub(crate) fn set_scrollbar_visibility(mode: ScrollbarVisibility) {
    UI_MODE
        .scrollbar_visibility
        .store(mode.to_u8(), Ordering::Relaxed);
}

use nokkvi_data::types::player_settings::IconSet;

atomic_u8_enum! {
    IconSet {
        Phosphor,
        Lucide,
    } default Phosphor
}

/// Which icon family the UI renders (Lucide / Phosphor). Read by
/// `embedded_svg::get_svg` on every icon lookup; the default Phosphor set
/// remaps each Lucide path through `NAME_MAP`, while the non-default Lucide set
/// short-circuits with a single atomic load and no remap.
#[inline]
pub(crate) fn icon_set() -> IconSet {
    IconSet::from_u8(UI_MODE.icon_set.load(Ordering::Relaxed))
}

/// Set the active icon set (call when the user changes the setting).
///
/// On an actual change, bumps `theme_generation()` so theme-derived caches
/// that depend on the set rebuild — notably the boat's anchor sprite, which
/// `themed_anchor_svg_painted()` renders as the Phosphor or Lucide anchor. Guarded by a
/// swap-and-compare so the unconditional `set_icon_set` on every
/// `PlayerSettingsLoaded` doesn't churn caches when the value is unchanged.
#[inline]
pub(crate) fn set_icon_set(set: IconSet) {
    let prev = UI_MODE.icon_set.swap(set.to_u8(), Ordering::Relaxed);
    if prev != set.to_u8() {
        crate::theme::bump_theme_generation();
        debug!(" Icon set changed: icon_set={}", set.as_label());
    }
}

/// Returns true if the mini-player bar shows the volume slider (mini-player
/// mode only)
#[inline]
pub(crate) fn mini_player_show_volume() -> bool {
    UI_MODE.mini_player_show_volume.load(Ordering::Relaxed)
}

/// Set whether the mini-player bar shows the volume slider (call when the user
/// toggles the setting)
#[inline]
pub(crate) fn set_mini_player_show_volume(shown: bool) {
    UI_MODE
        .mini_player_show_volume
        .store(shown, Ordering::Relaxed);
    debug!("Mini-player show volume changed: mini_player_show_volume={shown}");
}

/// Returns true if the mini-player bar shows the mode toggles / kebab menu
/// (mini-player mode only)
#[inline]
pub(crate) fn mini_player_show_modes() -> bool {
    UI_MODE.mini_player_show_modes.load(Ordering::Relaxed)
}

/// Set whether the mini-player bar shows the mode toggles / kebab menu (call
/// when the user toggles the setting)
#[inline]
pub(crate) fn set_mini_player_show_modes(shown: bool) {
    UI_MODE
        .mini_player_show_modes
        .store(shown, Ordering::Relaxed);
    debug!("Mini-player show modes changed: mini_player_show_modes={shown}");
}

/// Returns true if the mini-player bar shows the cover beside the title
/// (mini-player mode only)
#[inline]
pub(crate) fn mini_player_show_artwork() -> bool {
    UI_MODE.mini_player_show_artwork.load(Ordering::Relaxed)
}

/// Set whether the mini-player bar shows the cover (call when the user toggles
/// the setting)
#[inline]
pub(crate) fn set_mini_player_show_artwork(shown: bool) {
    UI_MODE
        .mini_player_show_artwork
        .store(shown, Ordering::Relaxed);
    debug!("Mini-player show artwork changed: mini_player_show_artwork={shown}");
}

// ============================================================================
// Player Style: the bar's two
// ============================================================================

use nokkvi_data::types::player_settings::PlayerBarStyle;

atomic_u8_enum! {
    PlayerBarStyle {
        Standard,
        MiniPlayer,
    } default Standard
}

/// Which bar the player is drawn as where it is drawn as a bar. The Mini
/// Player only while that is what the player is (`Nokkvi::player_style`): the
/// bar that stands in for the card is the plain one.
#[inline]
pub(crate) fn player_bar_style() -> PlayerBarStyle {
    PlayerBarStyle::from_u8(UI_MODE.player_bar_style.load(Ordering::Relaxed))
}

/// `Nokkvi::sync_player_style` says it; `player_pane_least` tries a layout and
/// puts it back.
#[inline]
pub(crate) fn set_player_bar_style(style: PlayerBarStyle) {
    UI_MODE
        .player_bar_style
        .store(style.to_u8(), Ordering::Relaxed);
}

/// Whether the player is the mini player: a cover and the song's three
/// lines beside the transport, the seek bar a row of its own.
///
/// **Single source of truth**: the mini player was a choice of the Metadata
/// Strip before, and `track_info_display() == MiniPlayer` no longer says so.
#[inline]
pub(crate) fn is_mini_player() -> bool {
    player_bar_style() == PlayerBarStyle::MiniPlayer
}

// ============================================================================
// Seek Bar Style
// ============================================================================

use nokkvi_data::types::player_settings::SeekbarStyle;

atomic_u8_enum! {
    SeekbarStyle {
        Classic,
        Line,
        Capsule,
        Cells,
        Waveform,
    } default Classic
}

/// Seek bar look for every strip mode except MiniPlayer.
#[inline]
pub(crate) fn seekbar_style() -> SeekbarStyle {
    SeekbarStyle::from_u8(UI_MODE.seekbar_style.load(Ordering::Relaxed))
}

/// Set the seek bar look for every strip mode except MiniPlayer.
#[inline]
pub(crate) fn set_seekbar_style(style: SeekbarStyle) {
    UI_MODE
        .seekbar_style
        .store(style.to_u8(), Ordering::Relaxed);
}

/// Seek bar look in MiniPlayer mode.
#[inline]
pub(crate) fn mini_player_seekbar_style() -> SeekbarStyle {
    SeekbarStyle::from_u8(UI_MODE.mini_player_seekbar_style.load(Ordering::Relaxed))
}

/// Set the seek bar look for MiniPlayer mode.
#[inline]
pub(crate) fn set_mini_player_seekbar_style(style: SeekbarStyle) {
    UI_MODE
        .mini_player_seekbar_style
        .store(style.to_u8(), Ordering::Relaxed);
}

/// The seek bar look the player bar draws right now: the mini player's in
/// the Mini Player bar style, the Standard bar's otherwise.
#[inline]
pub(crate) fn active_seekbar_style() -> SeekbarStyle {
    if is_mini_player() {
        mini_player_seekbar_style()
    } else {
        seekbar_style()
    }
}

// ============================================================================
// Strip Field Visibility Controls
// ============================================================================

use nokkvi_data::types::player_settings::{StripClickAction, StripSeparator};

atomic_u8_enum! {
    StripClickAction {
        GoToQueue,
        GoToAlbum,
        GoToArtist,
        CopyTrackInfo,
        DoNothing,
    } default GoToQueue
}

atomic_u8_enum! {
    StripSeparator {
        Dot,
        Bullet,
        Pipe,
        EmDash,
        Slash,
        Bar,
    } default Slash
}

/// Returns true if the title field is visible in the track info strip
#[inline]
pub(crate) fn strip_show_title() -> bool {
    UI_MODE.strip_show_title.load(Ordering::Relaxed)
}

/// Set strip title visibility
#[inline]
pub(crate) fn set_strip_show_title(enabled: bool) {
    UI_MODE.strip_show_title.store(enabled, Ordering::Relaxed);
}

/// Returns true if the artist field is visible in the track info strip
#[inline]
pub(crate) fn strip_show_artist() -> bool {
    UI_MODE.strip_show_artist.load(Ordering::Relaxed)
}

/// Set strip artist visibility
#[inline]
pub(crate) fn set_strip_show_artist(enabled: bool) {
    UI_MODE.strip_show_artist.store(enabled, Ordering::Relaxed);
}

/// Returns true if the album field is visible in the track info strip
#[inline]
pub(crate) fn strip_show_album() -> bool {
    UI_MODE.strip_show_album.load(Ordering::Relaxed)
}

/// Set strip album visibility
#[inline]
pub(crate) fn set_strip_show_album(enabled: bool) {
    UI_MODE.strip_show_album.store(enabled, Ordering::Relaxed);
}

/// Returns true if format info (codec/kHz/kbps) is visible in the track info strip
#[inline]
pub(crate) fn strip_show_format_info() -> bool {
    UI_MODE.strip_show_format_info.load(Ordering::Relaxed)
}

/// Set strip format info visibility
#[inline]
pub(crate) fn set_strip_show_format_info(enabled: bool) {
    UI_MODE
        .strip_show_format_info
        .store(enabled, Ordering::Relaxed);
}

/// Returns true if the metastrip renders artist/album/title as a single
/// shared scrolling unit with one set of bookend separators.
#[inline]
pub(crate) fn strip_merged_mode() -> bool {
    UI_MODE.strip_merged_mode.load(Ordering::Relaxed)
}

/// Set strip merged mode
#[inline]
pub(crate) fn set_strip_merged_mode(enabled: bool) {
    UI_MODE.strip_merged_mode.store(enabled, Ordering::Relaxed);
}

/// Returns the current strip click action
#[inline]
pub(crate) fn strip_click_action() -> StripClickAction {
    StripClickAction::from_u8(UI_MODE.strip_click_action.load(Ordering::Relaxed))
}

/// Set strip click action (call when user changes the setting)
#[inline]
pub(crate) fn set_strip_click_action(action: StripClickAction) {
    UI_MODE
        .strip_click_action
        .store(action.to_u8(), Ordering::Relaxed);
}

/// Returns true if `title:` / `artist:` / `album:` labels are shown in the strip
#[inline]
pub(crate) fn strip_show_labels() -> bool {
    UI_MODE.strip_show_labels.load(Ordering::Relaxed)
}

/// Set strip label visibility
#[inline]
pub(crate) fn set_strip_show_labels(enabled: bool) {
    UI_MODE.strip_show_labels.store(enabled, Ordering::Relaxed);
}

/// Returns the active strip merged-mode field separator
#[inline]
pub(crate) fn strip_separator() -> StripSeparator {
    StripSeparator::from_u8(UI_MODE.strip_separator.load(Ordering::Relaxed))
}

/// Set strip merged-mode field separator
#[inline]
pub(crate) fn set_strip_separator(sep: StripSeparator) {
    UI_MODE
        .strip_separator
        .store(sep.to_u8(), Ordering::Relaxed);
}

// ============================================================================
// Per-View Artwork Text Overlay Controls
// ============================================================================

/// Returns true if the metadata text overlay is shown on the large artwork in Albums view
#[inline]
pub(crate) fn albums_artwork_overlay() -> bool {
    UI_MODE.albums_artwork_overlay.load(Ordering::Relaxed)
}

/// Set the Albums view artwork text overlay visibility
#[inline]
pub(crate) fn set_albums_artwork_overlay(enabled: bool) {
    UI_MODE
        .albums_artwork_overlay
        .store(enabled, Ordering::Relaxed);
}

/// Returns true if the metadata text overlay is shown on the large artwork in Artists view
#[inline]
pub(crate) fn artists_artwork_overlay() -> bool {
    UI_MODE.artists_artwork_overlay.load(Ordering::Relaxed)
}

/// Set the Artists view artwork text overlay visibility
#[inline]
pub(crate) fn set_artists_artwork_overlay(enabled: bool) {
    UI_MODE
        .artists_artwork_overlay
        .store(enabled, Ordering::Relaxed);
}

/// Returns true if the metadata text overlay is shown on the large artwork in Songs view
#[inline]
pub(crate) fn songs_artwork_overlay() -> bool {
    UI_MODE.songs_artwork_overlay.load(Ordering::Relaxed)
}

/// Set the Songs view artwork text overlay visibility
#[inline]
pub(crate) fn set_songs_artwork_overlay(enabled: bool) {
    UI_MODE
        .songs_artwork_overlay
        .store(enabled, Ordering::Relaxed);
}

/// Returns true if the metadata text overlay is shown on the large artwork in Playlists view
#[inline]
pub(crate) fn playlists_artwork_overlay() -> bool {
    UI_MODE.playlists_artwork_overlay.load(Ordering::Relaxed)
}

/// Set the Playlists view artwork text overlay visibility
#[inline]
pub(crate) fn set_playlists_artwork_overlay(enabled: bool) {
    UI_MODE
        .playlists_artwork_overlay
        .store(enabled, Ordering::Relaxed);
}

// ============================================================================
// Artwork Column Layout
// ============================================================================

use nokkvi_data::types::player_settings::{
    ARTWORK_AUTO_MAX_PCT_MAX, ARTWORK_AUTO_MAX_PCT_MIN, ARTWORK_COLUMN_WIDTH_PCT_MAX,
    ARTWORK_COLUMN_WIDTH_PCT_MIN, ARTWORK_VERTICAL_HEIGHT_PCT_MAX, ARTWORK_VERTICAL_HEIGHT_PCT_MIN,
    ArtworkColumnMode, ArtworkCover, ArtworkStretchFit, CoverPaneFit, TrackArtwork,
};

// Encoding NOTE: the bytes are the enum's declaration discriminants and are
// a transient in-process cache encoding only — nothing persists them
// (persistence goes through serde wire strings), so renumbering variants is
// safe. The `atomic_u8_enum!` loader falls back to `Auto` for unknown values
// and the store half is enum-exhaustive (so adding a variant to the
// data-crate enum forces a compile error here).
atomic_u8_enum! {
    ArtworkColumnMode {
        Auto,
        AlwaysNative,
        AlwaysStretched,
        AlwaysVerticalNative,
        AlwaysVerticalStretched,
        Never,
    } default Auto
}

atomic_u8_enum! {
    ArtworkStretchFit {
        Cover,
        Fill,
    } default Cover
}

atomic_u8_enum! {
    ArtworkCover {
        Show,
        HideInTheater,
        HideEverywhere,
    } default Show
}

atomic_u8_enum! {
    CoverPaneFit {
        Native,
        Crop,
        Stretch,
    } default Native
}

atomic_u8_enum! {
    TrackArtwork {
        AlbumCover,
        OwnCover,
    } default AlbumCover
}

/// Returns the active artwork column display mode.
#[inline]
pub(crate) fn artwork_column_mode() -> ArtworkColumnMode {
    ArtworkColumnMode::from_u8(UI_MODE.artwork_column_mode.load(Ordering::Relaxed))
}

/// Set the artwork column display mode (call when user changes the setting).
#[inline]
pub(crate) fn set_artwork_column_mode(mode: ArtworkColumnMode) {
    UI_MODE
        .artwork_column_mode
        .store(mode.to_u8(), Ordering::Relaxed);
}

/// Returns the active artwork stretch fit (only meaningful in AlwaysStretched mode).
#[inline]
pub(crate) fn artwork_column_stretch_fit() -> ArtworkStretchFit {
    ArtworkStretchFit::from_u8(UI_MODE.artwork_column_stretch_fit.load(Ordering::Relaxed))
}

/// Set the artwork stretch fit.
#[inline]
pub(crate) fn set_artwork_column_stretch_fit(fit: ArtworkStretchFit) {
    UI_MODE
        .artwork_column_stretch_fit
        .store(fit.to_u8(), Ordering::Relaxed);
}

/// Returns the Cover Art setting (cover picture or black backdrop on the
/// now-playing panels).
#[inline]
pub(crate) fn artwork_cover() -> ArtworkCover {
    ArtworkCover::from_u8(UI_MODE.artwork_cover.load(Ordering::Relaxed))
}

/// Set the Cover Art setting.
#[inline]
pub(crate) fn set_artwork_cover(cover: ArtworkCover) {
    UI_MODE
        .artwork_cover
        .store(cover.to_u8(), Ordering::Relaxed);
}

/// Returns the Cover Pane Fit setting (how a pane layout's Cover and Now
/// Playing panes size the cover).
#[inline]
pub(crate) fn cover_pane_fit() -> CoverPaneFit {
    CoverPaneFit::from_u8(UI_MODE.cover_pane_fit.load(Ordering::Relaxed))
}

/// Set the Cover Pane Fit setting.
#[inline]
pub(crate) fn set_cover_pane_fit(fit: CoverPaneFit) {
    UI_MODE.cover_pane_fit.store(fit.to_u8(), Ordering::Relaxed);
}

/// Returns the Theater Cover Fit setting (how Theater Mode sizes the
/// cover).
#[inline]
pub(crate) fn theater_cover_fit() -> CoverPaneFit {
    CoverPaneFit::from_u8(UI_MODE.theater_cover_fit.load(Ordering::Relaxed))
}

/// Set the Theater Cover Fit setting.
#[inline]
pub(crate) fn set_theater_cover_fit(fit: CoverPaneFit) {
    UI_MODE
        .theater_cover_fit
        .store(fit.to_u8(), Ordering::Relaxed);
}

/// Returns the Extend Cover Edges setting: whether a cover drawn at Native
/// Shape (a cover pane, Theater Mode) has its outer edges stretched across
/// the backdrop beside it (`widgets::cover_edge_fill`).
#[inline]
pub(crate) fn cover_extend_edges() -> bool {
    UI_MODE.cover_extend_edges.load(Ordering::Relaxed)
}

/// Set the Extend Cover Edges setting.
#[inline]
pub(crate) fn set_cover_extend_edges(enabled: bool) {
    UI_MODE.cover_extend_edges.store(enabled, Ordering::Relaxed);
}

/// Returns the Track Artwork setting (which cover a song shows), for the
/// views that read it without `Nokkvi`; handlers read
/// `Nokkvi.settings.track_artwork`, which this mirrors.
#[inline]
pub(crate) fn track_artwork() -> TrackArtwork {
    TrackArtwork::from_u8(UI_MODE.track_artwork.load(Ordering::Relaxed))
}

/// Set the Track Artwork setting.
#[inline]
pub(crate) fn set_track_artwork(mode: TrackArtwork) {
    UI_MODE.track_artwork.store(mode.to_u8(), Ordering::Relaxed);
}

/// Returns the artwork column width fraction (0.05..=0.80).
#[inline]
pub(crate) fn artwork_column_width_pct() -> f32 {
    f32::from_bits(UI_MODE.artwork_column_width_pct.load(Ordering::Relaxed))
}

/// Set the artwork column width fraction. Clamps into the data-crate range.
#[inline]
pub(crate) fn set_artwork_column_width_pct(pct: f32) {
    let clamped = pct.clamp(ARTWORK_COLUMN_WIDTH_PCT_MIN, ARTWORK_COLUMN_WIDTH_PCT_MAX);
    UI_MODE
        .artwork_column_width_pct
        .store(clamped.to_bits(), Ordering::Relaxed);
}

/// Returns the Auto-mode max artwork fraction (0.30..=0.70). The resolver
/// uses this for both the horizontal candidate and the portrait-fallback
/// vertical candidate.
#[inline]
pub(crate) fn artwork_auto_max_pct() -> f32 {
    f32::from_bits(UI_MODE.artwork_auto_max_pct.load(Ordering::Relaxed))
}

/// Set the Auto-mode max artwork fraction. Clamps into the data-crate range.
#[inline]
pub(crate) fn set_artwork_auto_max_pct(pct: f32) {
    let clamped = pct.clamp(ARTWORK_AUTO_MAX_PCT_MIN, ARTWORK_AUTO_MAX_PCT_MAX);
    UI_MODE
        .artwork_auto_max_pct
        .store(clamped.to_bits(), Ordering::Relaxed);
}

/// Returns the Always-Vertical artwork height fraction (0.10..=0.80). Read
/// by the resolver for AlwaysVerticalNative and AlwaysVerticalStretched.
#[inline]
pub(crate) fn artwork_vertical_height_pct() -> f32 {
    f32::from_bits(UI_MODE.artwork_vertical_height_pct.load(Ordering::Relaxed))
}

/// Set the Always-Vertical artwork height fraction. Clamps into the data-crate range.
#[inline]
pub(crate) fn set_artwork_vertical_height_pct(pct: f32) {
    let clamped = pct.clamp(
        ARTWORK_VERTICAL_HEIGHT_PCT_MIN,
        ARTWORK_VERTICAL_HEIGHT_PCT_MAX,
    );
    UI_MODE
        .artwork_vertical_height_pct
        .store(clamped.to_bits(), Ordering::Relaxed);
}
